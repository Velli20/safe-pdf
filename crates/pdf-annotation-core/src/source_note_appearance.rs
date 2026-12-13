//! The note icon a Text annotation without a normal appearance is drawn with: a yellow
//! speech bubble with three lines on a square of fixed size, placed at the lower-left
//! corner of its `/Rect` whatever the rectangle's size.
use crate::pdf_data::{NativeAnnotation, SourceAnnotation};
use pdf_content_stream::ContentStream;
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_object_reader::LazyHandle;
use pdf_resources::form::FormXObject;

/// Width and height of the generated note icon, in page units.
const NOTE_ICON_SIZE: i16 = 20;

/// The icon in its `NOTE_ICON_SIZE` square box: a yellow fill and black 1-unit stroke, the
/// bubble outline with its tip at the bottom, and three lines across it.
const NOTE_ICON_CONTENT: &[u8] = b"1 1 0 rg 0 0 0 RG 1 w\n\
0.5 4.5 m 0.5 19.5 l 19.5 19.5 l 19.5 4.5 l 8.5 4.5 l 6.5 0.5 l 4.5 4.5 l 0.5 4.5 l\n\
2.5 15.75 m 17.5 15.75 l\n\
2.5 12 m 17.5 12 l\n\
2.5 8.25 m 17.5 8.25 l\n\
B*\n";

impl SourceAnnotation {
    /// Whether this is a Text note with a `/Rect` but no normal appearance, which is drawn
    /// with the generated note icon.
    pub(crate) fn draws_note_icon(&self) -> bool {
        matches!(self.kind, NativeAnnotation::Text(_))
            && self.rect.is_some()
            && self
                .appearance
                .as_ref()
                .is_none_or(|appearance| appearance.normal.is_none())
    }

    /// The rectangle this annotation is drawn in: the note icon's square at the
    /// lower-left corner of `/Rect` when [`Self::draws_note_icon`], else `/Rect` as written.
    pub(crate) fn drawn_rect(&self) -> Option<Rect> {
        let rect = self.rect?;
        if !self.draws_note_icon() {
            return Some(rect);
        }
        let corner = rect.normalized();
        let size = f32::from(NOTE_ICON_SIZE);
        Some(Rect {
            left: corner.left,
            top: corner.top,
            right: corner.left + size,
            bottom: corner.top + size,
        })
    }

    /// The generated note icon form when [`Self::draws_note_icon`]; `None` otherwise.
    pub(crate) fn note_icon_appearance(&self) -> Option<LazyHandle<FormXObject>> {
        if !self.draws_note_icon() {
            return None;
        }
        let size = f32::from(NOTE_ICON_SIZE);
        Some(LazyHandle::from(FormXObject {
            bbox: Some(Rect::from([0.0, 0.0, size, size])),
            matrix: Transform::identity(),
            resources: None,
            content_stream: ContentStream::parse(NOTE_ICON_CONTENT),
            group: None,
        }))
    }
}

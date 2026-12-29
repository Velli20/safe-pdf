//! The note icon a Text annotation without a normal appearance is drawn with: a yellow
//! speech bubble with three lines on a square of fixed size, placed at the lower-left
//! corner of its `/Rect` whatever the rectangle's size.
use crate::{
    note_icon::NoteIcon,
    pdf_data::{NativeAnnotation, SourceAnnotation},
};
use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_object_reader::LazyHandle;
use pdf_resources::form::{FormAttributes, FormXObject};

/// The paint of the icon: a yellow fill and a black 1-unit stroke.
const NOTE_ICON_PAINT: &[u8] = b"1 1 0 rg 0 0 0 RG 1 w";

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
        Some(Rect {
            left: corner.left,
            top: corner.top,
            right: corner.left + NoteIcon::BOUNDS.width(),
            bottom: corner.top + NoteIcon::BOUNDS.height(),
        })
    }

    /// The generated note icon form when [`Self::draws_note_icon`]; `None` otherwise.
    pub(crate) fn note_icon_appearance(&self) -> Option<LazyHandle<FormXObject>> {
        if !self.draws_note_icon() {
            return None;
        }
        let mut content_stream = ContentStream::parse(NOTE_ICON_PAINT);
        let operators = &mut content_stream.operators;
        PdfOperatorVariant::append_path(&NoteIcon::path(), operators);
        operators.push(PdfOperatorVariant::FillAndStrokePathEvenOdd);
        Some(LazyHandle::from(FormXObject {
            attributes: FormAttributes {
                bbox: Some(NoteIcon::BOUNDS),
                matrix: Transform::identity(),
                group: None,
            },
            resources: None,
            content_stream,
        }))
    }
}

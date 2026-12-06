//! The note icon a Text annotation without a normal appearance is drawn with: a yellow
//! speech bubble with three lines on a square of fixed size, placed at the lower-left
//! corner of its `/Rect` whatever the rectangle's size.
use crate::pdf_data::{NativeAnnotation, SourceAnnotation};
use pdf_graphics::rect::Rect;
use pdf_object_reader::{
    Dictionary, StreamObject, object_variant::ObjectVariant, pdf_array::PdfArray,
    pdf_object::PdfObject, pdf_string::PdfString, string_kind::StringKind,
};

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

    /// The generated note icon stream when [`Self::draws_note_icon`]; `None` otherwise.
    pub(crate) fn note_icon_appearance(&self) -> Option<PdfObject> {
        if !self.draws_note_icon() {
            return None;
        }
        let name = |bytes: &[u8]| PdfString::from(bytes, StringKind::Name);
        let size = ObjectVariant::Integer(i64::from(NOTE_ICON_SIZE));
        let origin = ObjectVariant::Integer(0);
        let bbox = PdfArray::new([origin.clone(), origin, size.clone(), size]);
        let dictionary = Dictionary::from_entries([
            (b"Type".as_slice(), name(b"XObject")),
            (b"Subtype".as_slice(), name(b"Form")),
            (b"BBox".as_slice(), ObjectVariant::Array(bbox)),
        ]);
        let stream = StreamObject::new(0, 0, dictionary, NOTE_ICON_CONTENT);
        Some(PdfObject::new(ObjectVariant::Stream(stream)))
    }
}

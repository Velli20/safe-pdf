//! Whether and how a live annotation is shown.
use crate::{
    engine::DocumentView, kind::AnnotationKind, metadata::AnnotationFlags, models::Annotation,
};
use pdf_optional_content::OptionalContentState;

impl Annotation {
    /// Whether this annotation is shown: live flags permit display, the payload has
    /// geometry to place, and `optional_content` does not hide it. Unknown subtypes
    /// without usable bounds are never shown, nor are invisible-flagged unknown subtypes
    /// without a normal appearance.
    pub fn is_displayed(&self, optional_content: &OptionalContentState) -> bool {
        if !self.metadata.is_visible() || !self.is_presentable() {
            return false;
        }
        // Optional content hides an annotation without altering its flags.
        self.optional_content()
            .is_none_or(|content| optional_content.is_visible(content))
    }

    /// Whether there is something to show. Only unknown subtypes may lack it: they need a
    /// rectangle and, when flagged invisible, a normal appearance to draw.
    fn is_presentable(&self) -> bool {
        if !matches!(self.content.payload, AnnotationKind::Unknown { .. }) {
            return true;
        }
        if self.content.bounds.is_none() {
            return false;
        }
        !self.metadata.flags.contains(AnnotationFlags::INVISIBLE) || self.has_normal_appearance()
    }

    /// Whether this is a popup with no text to show, neither its own nor its parent's.
    pub(crate) fn is_blank_popup(&self, view: &DocumentView<'_>) -> bool {
        let AnnotationKind::Popup { parent, .. } = self.content.payload else {
            return false;
        };
        if !self.content.text.is_empty() {
            return false;
        }
        let parent = parent.and_then(|id| view.annotation(id));
        parent.is_none_or(|parent| parent.content.text.is_empty())
    }

    /// Whether this annotation's appearance is painted at its fixed source rectangle instead
    /// of a native presentation: source ink without strokes, and link, caret or unknown
    /// subtypes that carry a normal appearance.
    pub fn is_drawn_from_appearance(&self) -> bool {
        match &self.content.payload {
            AnnotationKind::Ink(strokes) => strokes.is_empty(),
            AnnotationKind::Link(_) | AnnotationKind::Caret(_) | AnnotationKind::Unknown { .. } => {
                self.has_normal_appearance()
            }
            _ => false,
        }
    }

    /// Whether this shape (square, circle, line, polygon or polyline) or text markup
    /// (highlight, underline, squiggly or strikeout) still holds the content adopted from its
    /// source, whose normal appearance then shows it as authored, including colors, cloudy
    /// borders, line endings and blend modes an overlay above the page cannot reproduce. Any
    /// edit that changes the content ends this.
    pub(crate) fn shows_source_content(&self) -> bool {
        if self.content_edited || !self.has_normal_appearance() {
            return false;
        }
        self.content.payload.is_shape() || self.content.payload.is_text_markup()
    }

    /// Whether the page canvas paints this annotation's source appearance at its source
    /// rectangle: always for [`Self::is_drawn_from_appearance`] (including links with a
    /// normal appearance), and for shapes and text markup while they show their source
    /// content.
    pub(crate) fn paints_source_appearance(&self) -> bool {
        self.is_drawn_from_appearance() || self.shows_source_content()
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        AnnotationOverlay, PresentationState, kind::AnnotationKind, pdf_data::SourceAnnotation,
    };
    use pdf_graphics::{QuarterTurn, rect::Rect, size::Size, viewport::PageViewport};
    use pdf_object_reader::{
        Dictionary, EmptySource, ObjectReader, StreamObject, object_id::ObjectId,
        object_variant::ObjectVariant, pdf_array::PdfArray, pdf_string::PdfString,
        string_kind::StringKind,
    };

    #[test]
    fn invisible_flag_does_not_hide_signature_widget_appearance() {
        let name = |bytes: &[u8]| PdfString::from(bytes, StringKind::Name);
        let appearance = StreamObject::new(2, 0, Dictionary::from_entries([]), b"q Q".to_vec());
        // `/F 133` is Invisible | Print | Locked.
        let widget = ObjectVariant::Dictionary(Dictionary::from_entries([
            (b"Subtype".as_slice(), name(b"Widget")),
            (b"FT".as_slice(), name(b"Sig")),
            (b"F".as_slice(), ObjectVariant::Integer(133)),
            (
                b"Rect".as_slice(),
                ObjectVariant::Array(PdfArray::new(
                    [460, 645, 500, 685].map(ObjectVariant::Integer),
                )),
            ),
            (
                b"AP".as_slice(),
                ObjectVariant::Dictionary(Dictionary::from_entries([(
                    b"N".as_slice(),
                    ObjectVariant::Stream(appearance),
                )])),
            ),
        ]));
        let source: SourceAnnotation = ObjectReader::new(EmptySource).read(&widget).unwrap();
        let overlay = AnnotationOverlay::new([std::slice::from_ref(&source)], None, None).unwrap();
        let appearances = overlay
            .painted_appearances(0, PresentationState::default())
            .unwrap();
        assert_eq!(appearances.len(), 1);
    }

    #[test]
    fn open_popup_without_text_is_not_shown() {
        let name = |bytes: &[u8]| PdfString::from(bytes, StringKind::Name);
        let rect = |edges: [i64; 4]| {
            ObjectVariant::Array(PdfArray::new(edges.map(ObjectVariant::Integer)))
        };
        let reader = ObjectReader::new(EmptySource);
        let note = |object: u32, contents: &[u8]| {
            let mut source: SourceAnnotation = reader
                .read(&ObjectVariant::Dictionary(Dictionary::from_entries([
                    (b"Subtype".as_slice(), name(b"Text")),
                    (b"Rect".as_slice(), rect([170, 776, 190, 796])),
                    (
                        b"Contents".as_slice(),
                        PdfString::from(contents, StringKind::Literal),
                    ),
                ])))
                .unwrap();
            source.object_number = Some(object);
            source
        };
        let popup = |parent: u32| -> SourceAnnotation {
            reader
                .read(&ObjectVariant::Dictionary(Dictionary::from_entries([
                    (b"Subtype".as_slice(), name(b"Popup")),
                    (b"Rect".as_slice(), rect([473, 676, 653, 796])),
                    (b"Open".as_slice(), ObjectVariant::Boolean(true)),
                    (
                        b"Parent".as_slice(),
                        ObjectVariant::Reference(ObjectId::new(parent, 0)),
                    ),
                ])))
                .unwrap()
        };
        let sources = [note(5, b""), popup(5), note(7, b"Comment"), popup(7)];
        let mut overlay = AnnotationOverlay::new([sources.as_slice()], None, None).unwrap();
        let page = Rect {
            left: 0.0,
            top: 0.0,
            right: 595.0,
            bottom: 842.0,
        };
        let viewport = PageViewport::new(page, QuarterTurn::None, Size::new(595.0, 842.0)).unwrap();
        let prepared = overlay.prepare(0, &viewport, 0).unwrap();
        let popups = prepared
            .entries()
            .iter()
            .filter(|entry| matches!(entry.content, AnnotationKind::Popup { .. }))
            .map(|entry| entry.visible)
            .collect::<Vec<_>>();
        assert_eq!(popups, [false, true]);
    }
}

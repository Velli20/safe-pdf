//! Normalize one live annotation from the source record that describes it.
//!
//! Bounds, style and text are resolved the same way for every subtype; the payload is the
//! part of the record only its subtype has. Widgets need the binding their field group
//! assigned and popups the live identity of their parent.
use crate::{
    error::SourceAdoptionError,
    kind::AnnotationKind,
    metadata::AnnotationMetadata,
    models::{AnnotationContent, AnnotationId, NewAnnotation, PageIndex},
    pdf_data::{NativeAnnotation, SourceAnnotation},
    style::ResolvedStyle,
    widgets::WidgetBinding,
};

impl NewAnnotation {
    /// Draft adopting `source` onto `page`, retaining the source in its metadata.
    ///
    /// # Errors
    /// Propagates [`AnnotationContent::from_source`] errors.
    pub fn from_source(
        page: PageIndex,
        source: &SourceAnnotation,
        binding: Option<WidgetBinding>,
        parent: Option<AnnotationId>,
    ) -> Result<Self, SourceAdoptionError> {
        Ok(Self {
            page,
            metadata: AnnotationMetadata::from_source(source),
            content: AnnotationContent::from_source(source, binding, parent)?,
        })
    }
}

impl AnnotationContent {
    /// Live content for `source`, placed by [`SourceAnnotation::placement`] and styled by
    /// [`ResolvedStyle::from_source`].
    ///
    /// Widgets require `binding`; popups take their live `parent`, if any.
    ///
    /// # Errors
    /// Returns `Validation` for an unusable resolved style, `MissingRect` or `InvalidRect`
    /// for kinds that need a usable rectangle, `InvalidTextString` for undecodable
    /// contents, and `InvalidSourceField` for a widget without a binding.
    /// The content itself is validated when the engine accepts it.
    pub fn from_source(
        source: &SourceAnnotation,
        binding: Option<WidgetBinding>,
        parent: Option<AnnotationId>,
    ) -> Result<Self, SourceAdoptionError> {
        Ok(Self {
            style: ResolvedStyle::from_source(source)?,
            bounds: source.placement()?,
            text: source.contents()?,
            payload: AnnotationKind::from_source(source.kind.clone(), binding, parent)?,
        })
    }
}

impl AnnotationKind {
    /// Live payload of the subtype record `source`.
    ///
    /// # Errors
    /// Returns `InvalidSourceField` for a widget without a `binding`.
    fn from_source(
        source: NativeAnnotation,
        binding: Option<WidgetBinding>,
        parent: Option<AnnotationId>,
    ) -> Result<Self, SourceAdoptionError> {
        Ok(match source {
            NativeAnnotation::Text(v) => Self::TextNote(*v),
            NativeAnnotation::Highlight(v) => Self::Highlight(v.quad_points),
            NativeAnnotation::Underline(v) => Self::Underline(v.quad_points),
            NativeAnnotation::Squiggly(v) => Self::Squiggly(v.quad_points),
            NativeAnnotation::StrikeOut(v) => Self::StrikeOut(v.quad_points),
            NativeAnnotation::Ink(v) => Self::Ink(v.ink_list.strokes),
            NativeAnnotation::FreeText(v) => Self::FreeText(v.decoration),
            NativeAnnotation::Link(v) => Self::Link(v.interaction),
            NativeAnnotation::Line(v) => Self::Line(v.path),
            NativeAnnotation::Polygon(v) => Self::Polygon(v.path),
            NativeAnnotation::PolyLine(v) => Self::PolyLine(v.path),
            NativeAnnotation::Square(_) => Self::Square,
            NativeAnnotation::Circle(_) => Self::Circle,
            // A stamp without a name keeps an empty name rather than approximating one.
            NativeAnnotation::Stamp(v) => Self::Stamp(v.name.unwrap_or_default()),
            NativeAnnotation::Caret(v) => Self::Caret(*v),
            NativeAnnotation::Popup(v) => Self::Popup {
                parent,
                open: v.open.unwrap_or(false),
            },
            NativeAnnotation::Widget(_) => {
                Self::Widget(binding.ok_or(SourceAdoptionError::InvalidSourceField {
                    reason: "widget without field binding",
                })?)
            }
            NativeAnnotation::Unknown { subtype } => Self::Unknown { subtype },
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        AnnotationOverlay,
        pdf_data::{InkAnnotation, InkList, NativeAnnotation, SourceAnnotation},
    };
    use pdf_graphics::{
        AlphaConstant, QuarterTurn, rect::Rect, size::Size, viewport::PageViewport,
    };

    #[test]
    fn ink_without_strokes_or_rect_is_not_adopted() {
        let ink = SourceAnnotation {
            object_number: Some(6),
            opacity: AlphaConstant::OPAQUE,
            subtype: b"Ink".as_slice().into(),
            rect: None,
            contents: None,
            name: None,
            flags: None,
            appearance: None,
            appearance_state: None,
            border: None,
            color: None,
            struct_parent: None,
            optional_content: None,
            kind: NativeAnnotation::Ink(Box::new(InkAnnotation {
                ink_list: InkList {
                    strokes: Vec::new(),
                },
                border_style: None,
                interior_color: None,
            })),
        };
        let mut overlay = AnnotationOverlay::new([std::slice::from_ref(&ink)], None, None).unwrap();
        let page = Rect {
            left: 0.0,
            top: 0.0,
            right: 612.0,
            bottom: 792.0,
        };
        let viewport = PageViewport::new(page, QuarterTurn::None, Size::new(612.0, 792.0)).unwrap();
        let prepared = overlay.prepare(0, &viewport, 0).unwrap();
        assert!(prepared.entries().is_empty());
    }
}

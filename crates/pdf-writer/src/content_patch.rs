//! New operators for a part of an existing content stream.

use std::ops::Range;

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::{PaintTarget, rect::Rect};
use pdf_page_content::ColorSource;

use crate::{
    content_builder::ContentBuilder, object_edit::ObjectStyle, resource_builder::ResourceBuilder,
};

/// Collects the operators that replace some of `source`.
pub(crate) struct ContentPatch<'a> {
    /// The existing content.
    source: &'a ContentStream,
    /// The new operators so far.
    pub(crate) content: ContentBuilder,
}

impl<'a> ContentPatch<'a> {
    /// Starts without operators.
    pub(crate) fn new(source: &'a ContentStream) -> Self {
        Self {
            source,
            content: ContentBuilder::default(),
        }
    }

    /// The existing content.
    pub(crate) fn source(&self) -> &'a ContentStream {
        self.source
    }

    /// The operator `index` of the existing content.
    pub(crate) fn existing(&self, index: usize) -> Option<&'a PdfOperatorVariant> {
        self.source.operators.get(index)
    }

    /// Appends `operator`.
    pub(crate) fn push(&mut self, operator: PdfOperatorVariant) {
        self.content.push(operator);
    }

    /// Appends the operator `index` of the existing content.
    pub(crate) fn repeat_one(&mut self, index: usize) {
        self.repeat(index..index.saturating_add(1));
    }

    /// Appends existing operators.
    pub(crate) fn repeat(&mut self, operators: Range<usize>) {
        let repeated = self.source.operators.get(operators).unwrap_or_default();
        self.content.extend_from_slice(repeated);
    }

    /// Restricts what follows to `area`, which is normalized.
    pub(crate) fn clip_to(&mut self, area: &Rect) {
        self.push(PdfOperatorVariant::Rectangle {
            x: area.left,
            y: area.top,
            width: area.width(),
            height: area.height(),
        });
        self.push(PdfOperatorVariant::ClipNonZero);
        self.push(PdfOperatorVariant::EndPath);
    }

    /// Selects the colors that `style` has.
    pub(crate) fn select_colors(&mut self, style: &ObjectStyle, resources: &mut ResourceBuilder) {
        if let Some(fill) = &style.fill {
            self.content
                .select_color(fill, PaintTarget::Fill, resources);
        }
        if let Some(stroke) = &style.stroke {
            self.content
                .select_color(stroke, PaintTarget::Stroke, resources);
        }
    }

    /// Selects the color again that `source` set.
    pub(crate) fn restore_color(&mut self, source: ColorSource, target: PaintTarget) {
        match (source.space, target) {
            (Some(space), _) => self.repeat_one(space),
            (None, PaintTarget::Fill) => self.push(PdfOperatorVariant::SetGrayFill { gray: 0.0 }),
            (None, PaintTarget::Stroke) => {
                self.push(PdfOperatorVariant::SetGrayStroke { gray: 0.0 });
            }
        }
        if let Some(color) = source.color {
            self.repeat_one(color);
        }
    }
}

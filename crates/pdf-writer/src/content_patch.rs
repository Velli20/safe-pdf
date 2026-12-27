//! New operators for a part of an existing content stream.

use std::ops::Range;

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_page_content::ColorSource;

use crate::{color::ColorSpec, content_builder::ContentBuilder, resource_builder::ResourceBuilder};

/// What a color is used for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ColorUse {
    /// Filling interiors.
    Fill,
    /// Stroking outlines.
    Stroke,
}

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

    /// The operator `index` of the existing content.
    pub(crate) fn existing(&self, index: usize) -> Option<&'a PdfOperatorVariant> {
        self.source.operators.get(index)
    }

    /// Appends `operator`.
    pub(crate) fn push(&mut self, operator: PdfOperatorVariant) {
        self.content.push(operator);
    }

    /// Appends existing operators.
    pub(crate) fn repeat(&mut self, operators: Range<usize>) {
        let repeated = self.source.operators.get(operators).unwrap_or_default();
        self.content.extend_from_slice(repeated);
    }

    /// Selects `color`.
    pub(crate) fn select_color(
        &mut self,
        color: &ColorSpec,
        usage: ColorUse,
        resources: &mut ResourceBuilder,
    ) {
        let selected = color.select(resources);
        let (space, color) = match usage {
            ColorUse::Fill => (
                PdfOperatorVariant::SetNonStrokingColorSpace {
                    name: selected.space,
                },
                PdfOperatorVariant::SetNonStrokingColor(selected.operands),
            ),
            ColorUse::Stroke => (
                PdfOperatorVariant::SetStrokeColorSpace {
                    name: selected.space,
                },
                PdfOperatorVariant::SetStrokingColor(selected.operands),
            ),
        };
        self.push(space);
        self.push(color);
    }

    /// Selects the color again that `source` set.
    pub(crate) fn restore_color(&mut self, source: ColorSource, usage: ColorUse) {
        match (source.space, usage) {
            (Some(space), _) => self.repeat(space..space.saturating_add(1)),
            (None, ColorUse::Fill) => self.push(PdfOperatorVariant::SetGrayFill { gray: 0.0 }),
            (None, ColorUse::Stroke) => {
                self.push(PdfOperatorVariant::SetGrayStroke { gray: 0.0 });
            }
        }
        if let Some(color) = source.color {
            self.repeat(color..color.saturating_add(1));
        }
    }
}

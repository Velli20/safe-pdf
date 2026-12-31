//! Checks of what content streams draw.

use pdf_color_space::device_color::DeviceColor;
use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::{
    PdfTextItem,
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};

use crate::{
    conformance::{Conformance, ConformanceViolation},
    object_rules::STRING_LIMIT,
    output_profiles::OutputProfiles,
    report::ObjectReport,
};

/// The most graphics states PDF/A-2 allows to be saved at once.
const SAVED_STATE_LIMIT: usize = 28;

/// What a marked-content sequence says about its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ContentMark {
    /// It belongs to a structure element.
    Tagged,
    /// It is decoration.
    Artifact,
    /// Something else, such as the layer it is on.
    Other,
}

impl ContentMark {
    /// What the start of marked content with the tag `tag` says when it has no identifier.
    fn of_tag(tag: &[u8]) -> Self {
        match tag {
            b"Artifact" => Self::Artifact,
            _ => Self::Other,
        }
    }
}

impl From<&BeginMarkedContentWithProps> for ContentMark {
    fn from(begin: &BeginMarkedContentWithProps) -> Self {
        match begin.property_list() {
            Some(MarkedContentProperties::Inline(properties))
                if properties.get(b"MCID").is_some() =>
            {
                Self::Tagged
            }
            _ => Self::of_tag(begin.tag()),
        }
    }
}

/// Checks one content stream.
pub(crate) struct ContentRules<'a, 'report> {
    /// Whether the content is that of a page. Other content is tagged where it is drawn.
    is_page: bool,
    /// The output conditions.
    output: &'a OutputProfiles,
    /// Receives what is wrong.
    report: &'a mut ObjectReport<'report>,
    /// The open marked-content sequences.
    marks: Vec<ContentMark>,
    /// The number of saved graphics states.
    saved_states: usize,
}

impl<'a, 'report> ContentRules<'a, 'report> {
    /// Creates the rules for the content of a page, form or pattern.
    pub(crate) fn new(
        is_page: bool,
        output: &'a OutputProfiles,
        report: &'a mut ObjectReport<'report>,
    ) -> Self {
        Self {
            is_page,
            output,
            report,
            marks: Vec::new(),
            saved_states: 0,
        }
    }

    /// Checks `content`.
    pub(crate) fn check(mut self, content: &ContentStream) {
        let conformance = self.report.conformance();
        for operator in &content.operators {
            if conformance.is_accessible() && self.is_page {
                self.check_marks(operator);
            }
            if conformance.is_archival() {
                self.check_colors(operator);
                self.check_inline_image(operator);
            }
            if conformance.is_pdf_a2() {
                self.check_limits(operator);
            }
        }
    }

    /// Checks that everything drawn is tagged or an artifact.
    fn check_marks(&mut self, operator: &PdfOperatorVariant) {
        match operator {
            PdfOperatorVariant::BeginMarkedContent { tag } => {
                self.begin(ContentMark::of_tag(tag.as_bytes()));
            }
            PdfOperatorVariant::BeginMarkedContentWithProps(begin) => self.begin(begin.into()),
            PdfOperatorVariant::EndMarkedContent => {
                self.marks.pop();
            }
            _ if operator.paints() => {
                let is_marked = self.marks.iter().any(|mark| *mark != ContentMark::Other);
                self.report
                    .require(is_marked, ConformanceViolation::UntaggedContent);
            }
            _ => {}
        }
    }

    /// Opens a marked-content sequence.
    fn begin(&mut self, mark: ContentMark) {
        let opposite = match mark {
            ContentMark::Tagged => Some(ContentMark::Artifact),
            ContentMark::Artifact => Some(ContentMark::Tagged),
            ContentMark::Other => None,
        };
        // PDF 2.0 has artifacts within the structure.
        if self.report.conformance() == Conformance::PdfUa1
            && opposite.is_some_and(|opposite| self.marks.contains(&opposite))
        {
            self.report.add(ConformanceViolation::MisnestedArtifact);
        }
        self.marks.push(mark);
    }

    /// Checks that the colors selected have a meaning.
    fn check_colors(&mut self, operator: &PdfOperatorVariant) {
        let color =
            match operator {
                PdfOperatorVariant::SetStrokeColorSpace { name }
                | PdfOperatorVariant::SetNonStrokingColorSpace { name } => {
                    DeviceColor::from_name(name.as_bytes())
                }
                PdfOperatorVariant::SetGrayFill { .. }
                | PdfOperatorVariant::SetGrayStroke { .. } => Some(DeviceColor::Gray),
                PdfOperatorVariant::SetRGBFill { .. } | PdfOperatorVariant::SetRGBStroke { .. } => {
                    Some(DeviceColor::Rgb)
                }
                PdfOperatorVariant::SetCMYKFill { .. }
                | PdfOperatorVariant::SetCMYKStroke { .. } => Some(DeviceColor::Cmyk),
                PdfOperatorVariant::InlineImage(image) => image.device_color(),
                _ => None,
            };
        if let Some(color) = color {
            self.output.check_device_color(color, self.report);
        }
    }

    /// Checks how an inline image is drawn.
    fn check_inline_image(&mut self, operator: &PdfOperatorVariant) {
        if let PdfOperatorVariant::InlineImage(image) = operator {
            self.report.require(
                !image.is_interpolated(),
                ConformanceViolation::InterpolatedImage,
            );
        }
    }

    /// Checks the length of strings and the number of saved graphics states.
    fn check_limits(&mut self, operator: &PdfOperatorVariant) {
        let is_within = match operator {
            PdfOperatorVariant::SaveGraphicsState => {
                self.saved_states = self.saved_states.saturating_add(1);
                self.saved_states <= SAVED_STATE_LIMIT
            }
            PdfOperatorVariant::RestoreGraphicsState => {
                self.saved_states = self.saved_states.saturating_sub(1);
                true
            }
            PdfOperatorVariant::ShowTextArray { elements } => {
                elements.iter().all(|item| match item {
                    PdfTextItem::Text(text) => text.len() <= STRING_LIMIT,
                    PdfTextItem::Adjustment(_) => true,
                })
            }
            _ => true,
        };
        self.report
            .require(is_within, ConformanceViolation::LimitExceeded);
    }
}

/// Tells operators that draw from those that prepare for it.
trait PaintingOperator {
    /// Whether the operator leaves marks on the page.
    fn paints(&self) -> bool;
}

impl PaintingOperator for PdfOperatorVariant {
    fn paints(&self) -> bool {
        matches!(
            self,
            Self::StrokePath
                | Self::CloseStrokePath
                | Self::FillPathNonZero
                | Self::FillPathEvenOdd
                | Self::FillAndStrokePathNonZero
                | Self::FillAndStrokePathEvenOdd
                | Self::CloseFillAndStrokePathNonZero
                | Self::CloseFillAndStrokePathEvenOdd
                | Self::ShowText { .. }
                | Self::MoveNextLineShowText { .. }
                | Self::SetSpacingMoveShowText { .. }
                | Self::ShowTextArray { .. }
                | Self::InvokeXObject { .. }
                | Self::InlineImage(_)
                | Self::PaintShading { .. }
        )
    }
}

//! Marked content.

use pdf_content_stream_operators::marked_content_operators::{
    BeginMarkedContentWithProps, MarkedContentProperties,
};
use pdf_object_reader::{EmptySource, ObjectReader, object_variant::ObjectVariant};
use pdf_resources::{marked_content::MarkedContentEntries, resources::Resources};

/// The tag of content that is not part of the document proper.
const ARTIFACT: &[u8] = b"Artifact";

/// Part of a content stream that is marked, as to tag it.
#[derive(Debug, Clone)]
pub struct ContentMark {
    /// The operator that begins it.
    pub operator: usize,
    /// The index of the marked content it is in.
    pub parent: Option<usize>,
    /// Whether it is an artifact, such as a page number, which readers leave out.
    pub is_artifact: bool,
    /// Whether its properties are written in the content stream itself.
    pub is_inline: bool,
    /// What its properties say.
    pub entries: MarkedContentEntries,
}

impl ContentMark {
    /// Content that the operator with the index `operator` marks with `tag` only.
    pub(crate) fn plain(operator: usize, tag: &[u8]) -> Self {
        Self {
            operator,
            parent: None,
            is_artifact: tag == ARTIFACT,
            is_inline: false,
            entries: MarkedContentEntries::default(),
        }
    }

    /// Content that `begin`, the operator with the index `operator`, marks. Its properties can be
    /// in `resources`.
    pub(crate) fn with_properties(
        operator: usize,
        begin: &BeginMarkedContentWithProps,
        resources: &Resources,
    ) -> Self {
        let properties = begin.property_list();
        let entries = match properties {
            Some(MarkedContentProperties::Inline(properties)) => {
                let properties = ObjectVariant::Dictionary(properties.clone());
                ObjectReader::new(EmptySource).read(&properties).ok()
            }
            Some(MarkedContentProperties::Named(name)) => {
                resources.marked_content.get(name).cloned()
            }
            None => None,
        };
        Self {
            is_inline: matches!(properties, Some(MarkedContentProperties::Inline(_))),
            entries: entries.unwrap_or_default(),
            ..Self::plain(operator, begin.tag())
        }
    }

    /// The marked content of `marks` that starts with the one at `innermost`, from the inside out.
    pub(crate) fn around(marks: &[Self], innermost: Option<usize>) -> impl Iterator<Item = &Self> {
        let innermost = innermost.and_then(|index| marks.get(index));
        std::iter::successors(innermost, |mark| marks.get(mark.parent?))
    }
}

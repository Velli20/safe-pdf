//! What content in an area is painted with.

use bytes::Bytes;
use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_document_edit::edited_objects::EditedObjects;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName,
    stream::StreamObject,
};
use pdf_page_content::{ColorSource, PageObject};

use crate::{redaction_tree::DrawnNode, resource_builder::ResourceCategory};

/// The types of shadings that are gradients along a line or between circles, which show nothing
/// but colors.
const GRADIENT_TYPES: [i64; 2] = [2, 3];

/// Tells whether paint can stay in a document when part of what it paints is removed.
pub(crate) struct PaintCheck<'a> {
    /// The content.
    pub(crate) node: &'a DrawnNode,
    /// Reads its resources.
    pub(crate) reader: &'a ObjectReader<EditedObjects<'a>>,
}

impl PaintCheck<'_> {
    /// Whether `object` is painted with a pattern whose cell or mesh would keep what an area
    /// covers.
    pub(crate) fn is_indivisible(&self, object: &PageObject) -> bool {
        [object.fill, object.stroke]
            .into_iter()
            .any(|source| self.has_picture(source))
    }

    /// The data of the patterns and meshes that `object` is painted with, which must not stay when
    /// the object is removed.
    pub(crate) fn pictures(&self, object: &PageObject) -> Vec<Bytes> {
        [object.fill, object.stroke]
            .into_iter()
            .filter_map(|source| self.pattern(source))
            .filter_map(|pattern| self.picture(pattern))
            .collect()
    }

    /// The data of the tiling pattern or mesh `pattern`.
    fn picture(&self, pattern: &ObjectVariant) -> Option<Bytes> {
        if let Ok(cell) = self.reader.read::<StreamObject>(pattern) {
            return Some(cell.data);
        }
        let entries: Dictionary = self.reader.read(pattern).ok()?;
        let mesh: StreamObject = self.reader.lenient(&entries, b"Shading")?;
        Some(mesh.data)
    }

    /// The pattern that `source` chose, if it is one.
    fn pattern(&self, source: ColorSource) -> Option<&ObjectVariant> {
        let operators = &self.node.content.stream.operators;
        let (Operator::SetStrokingColor(color) | Operator::SetNonStrokingColor(color)) =
            operators.get(source.color?)?
        else {
            return None;
        };
        let name = color.pattern.as_ref()?;
        self.node.resources.get(ResourceCategory::Pattern, name)
    }

    /// Whether the color that `source` chose is a pattern that can show a picture.
    fn has_picture(&self, source: ColorSource) -> bool {
        let Some(pattern) = self.pattern(source) else {
            return false;
        };
        let pattern: Option<Dictionary> = self.reader.read(pattern).ok();
        let shading: Option<Dictionary> =
            pattern.and_then(|pattern| self.reader.lenient(&pattern, b"Shading"));
        shading.is_none_or(|shading| !self.is_gradient(&shading))
    }

    /// Whether the shading resource `name` can show a picture.
    pub(crate) fn is_picture(&self, name: &PdfName) -> bool {
        let shading = self.node.resources.get(ResourceCategory::Shading, name);
        let shading: Option<Dictionary> =
            shading.and_then(|shading| self.reader.read(shading).ok());
        shading.is_none_or(|shading| !self.is_gradient(&shading))
    }

    /// Whether `shading` is a gradient.
    fn is_gradient(&self, shading: &Dictionary) -> bool {
        let kind: Option<i64> = self.reader.lenient(shading, b"ShadingType");
        kind.is_some_and(|kind| GRADIENT_TYPES.contains(&kind))
    }
}

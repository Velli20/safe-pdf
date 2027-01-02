//! Decoding of the attributes of structure elements.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, object_kind::ObjectKind,
    pdf_array::PdfArray, pdf_name::PdfName,
};

use crate::{
    structure_role::{HeaderScope, ListNumbering, StructureRole},
    structure_tree::CellSpan,
};

/// What the attributes of an element state, as far as it matters for reading.
#[derive(Debug, Clone, Default)]
pub(crate) struct ElementAttributes {
    /// How the items of a list are labeled.
    numbering: Option<ListNumbering>,
    /// The cells that a table header describes.
    scope: Option<HeaderScope>,
    /// The number of columns a cell covers.
    columns: Option<usize>,
    /// The number of rows a cell covers.
    rows: Option<usize>,
    /// Whether a cell lists its headers.
    pub(crate) lists_headers: bool,
}

impl ElementAttributes {
    /// These attributes, with those of `fallback` that they do not state.
    pub(crate) fn or(self, fallback: Self) -> Self {
        Self {
            numbering: self.numbering.or(fallback.numbering),
            scope: self.scope.or(fallback.scope),
            columns: self.columns.or(fallback.columns),
            rows: self.rows.or(fallback.rows),
            lists_headers: self.lists_headers || fallback.lists_headers,
        }
    }

    /// The rows and columns a cell covers.
    pub(crate) fn cell_span(&self) -> CellSpan {
        CellSpan {
            columns: self.columns.unwrap_or(1).max(1),
            rows: self.rows.unwrap_or(1).max(1),
        }
    }

    /// The type `role` with what the attributes add to it.
    pub(crate) fn describe(&self, role: StructureRole) -> StructureRole {
        match role {
            StructureRole::List(numbering) => {
                StructureRole::List(self.numbering.unwrap_or(numbering))
            }
            StructureRole::TableHeader(scope) => {
                StructureRole::TableHeader(self.scope.unwrap_or(scope))
            }
            StructureRole::Custom { name, standard } => StructureRole::Custom {
                name,
                standard: Box::new(self.describe(*standard)),
            },
            role => role,
        }
    }
}

/// One attribute dictionary. What is damaged is left out.
impl FromPdfObject for ElementAttributes {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        let headers: Option<PdfArray> = dictionary.lenient(b"Headers");
        Ok(Self {
            numbering: dictionary.lenient(b"ListNumbering"),
            scope: dictionary.lenient(b"Scope"),
            columns: dictionary.lenient(b"ColSpan"),
            rows: dictionary.lenient(b"RowSpan"),
            lists_headers: headers.is_some_and(|headers| !headers.is_empty()),
        })
    }
}

/// The attribute dictionaries of an element or class, combined.
#[derive(Default)]
pub(crate) struct AttributeList(pub(crate) ElementAttributes);

/// One dictionary, or an array of them between which revision numbers can stand.
impl FromPdfObject for AttributeList {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if context.object().kind() != ObjectKind::Array {
            return Ok(Self(context.decode()?));
        }
        let listed = context.array()?.lenient_all::<ElementAttributes>();
        let combined = listed.into_iter().reduce(ElementAttributes::or);
        Ok(Self(combined.unwrap_or_default()))
    }
}

/// The names of the attribute classes an element belongs to.
#[derive(Default)]
pub(crate) struct ClassNames(pub(crate) Vec<PdfName>);

/// One name, or an array of them between which revision numbers can stand.
impl FromPdfObject for ClassNames {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if context.object().kind() != ObjectKind::Array {
            return Ok(Self(vec![context.decode()?]));
        }
        Ok(Self(context.array()?.lenient_all()))
    }
}

/// Reads the name of a numbering. Those that PDF 2.0 adds are read as the ones they refine.
impl FromPdfObject for ListNumbering {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        Ok(match name.as_bytes() {
            b"Disc" | b"Unordered" => Self::Disc,
            b"Circle" => Self::Circle,
            b"Square" => Self::Square,
            b"Decimal" | b"Ordered" => Self::Decimal,
            b"UpperRoman" => Self::UpperRoman,
            b"LowerRoman" => Self::LowerRoman,
            b"UpperAlpha" => Self::UpperAlpha,
            b"LowerAlpha" => Self::LowerAlpha,
            _ => Self::None,
        })
    }
}

/// Reads the name of a scope.
impl FromPdfObject for HeaderScope {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let name = context.decode::<PdfName>()?;
        Ok(match name.as_bytes() {
            b"Row" => Self::Row,
            b"Column" => Self::Column,
            b"Both" => Self::Both,
            _ => Self::Unstated,
        })
    }
}

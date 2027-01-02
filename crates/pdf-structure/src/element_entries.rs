//! Decoding of structure elements. What is damaged is left out.

use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, dictionary::Dictionary,
    object_id::ObjectId, object_kind::ObjectKind, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_name::PdfName,
};

use crate::element_attributes::{AttributeList, ClassNames, ElementAttributes};

/// The content that the root or an element lists. It is not decoded with it, since a tree can be
/// deeper than decoders may nest.
#[derive(Default)]
pub(crate) struct KidList {
    /// The array that holds the kids, if it is an object of its own.
    pub(crate) object: Option<ObjectId>,
    /// The kids.
    pub(crate) kids: Vec<ObjectVariant>,
}

/// How `/K` states the content.
enum StatedKids {
    /// As an array.
    Several(PdfArray),
    /// As the only kid.
    One(ObjectVariant),
}

impl FromPdfObject for StatedKids {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if context.object().kind() == ObjectKind::Array {
            return Ok(Self::Several(context.decode()?));
        }
        Ok(Self::One(context.object().clone()))
    }
}

/// Reads the entry `/K` of a dictionary.
impl FromPdfObject for KidList {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        let object = dictionary.reference(b"K");
        Ok(match dictionary.lenient(b"K") {
            None => Self::default(),
            Some(StatedKids::Several(kids)) => Self {
                object,
                kids: kids.into_iter().collect(),
            },
            Some(StatedKids::One(kid)) => Self {
                object: None,
                kids: vec![object.map_or(kid, ObjectVariant::Reference)],
            },
        })
    }
}

/// The entries of a structure element.
pub(crate) struct ElementEntries {
    /// The type.
    pub(crate) role: Option<PdfName>,
    /// The namespace of the type.
    pub(crate) namespace: Option<Namespace>,
    /// The page of the content that does not state its own.
    pub(crate) page: Option<ObjectId>,
    /// The content.
    pub(crate) kids: KidList,
    /// A description read out instead of the content.
    pub(crate) alternative_text: Option<String>,
    /// The text the content stands for.
    pub(crate) actual_text: Option<String>,
    /// What an abbreviation stands for.
    pub(crate) expansion: Option<String>,
    /// The natural language.
    pub(crate) language: Option<String>,
    /// The attributes of the element itself.
    pub(crate) attributes: ElementAttributes,
    /// The classes whose attributes it has as well.
    pub(crate) classes: Vec<PdfName>,
}

impl FromPdfObject for ElementEntries {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let kids = context.reborrow().decode()?;
        let mut dictionary = context.dictionary()?;
        let AttributeList(attributes) = dictionary.lenient(b"A").unwrap_or_default();
        let ClassNames(classes) = dictionary.lenient(b"C").unwrap_or_default();
        Ok(Self {
            role: dictionary.lenient(b"S"),
            namespace: dictionary.lenient(b"NS"),
            page: dictionary.reference(b"Pg"),
            kids,
            alternative_text: dictionary.lenient(b"Alt"),
            actual_text: dictionary.lenient(b"ActualText"),
            expansion: dictionary.lenient(b"E"),
            language: dictionary.lenient(b"Lang"),
            attributes,
            classes,
        })
    }
}

/// The namespace of a structure type.
#[derive(Clone)]
pub(crate) struct Namespace {
    /// The types it maps to others.
    pub(crate) roles: Dictionary,
}

impl FromPdfObject for Namespace {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        Ok(Self {
            roles: dictionary.lenient(b"RoleMapNS").unwrap_or_default(),
        })
    }
}

/// What an element lists as its content.
pub(crate) enum Kid {
    /// Marked content.
    Marked {
        /// The page, when it is not that of the element.
        page: Option<ObjectId>,
        /// The form XObject whose content it is.
        form: Option<ObjectId>,
        /// The identifier.
        identifier: u32,
    },
    /// An annotation or XObject.
    Object {
        /// The page, when it is not that of the element.
        page: Option<ObjectId>,
        /// The object.
        object: ObjectId,
        /// Whether it is drawn as a part of the page.
        is_external: bool,
    },
    /// Another element, or something unknown.
    Element,
}

/// Tells whether an object is a stream, as XObjects are and annotations are not.
struct IsStream(bool);

impl FromPdfObject for IsStream {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self(context.object().kind() == ObjectKind::Stream))
    }
}

impl FromPdfObject for Kid {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if context.object().kind() != ObjectKind::Dictionary {
            return Ok(Self::Marked {
                page: None,
                form: None,
                identifier: context.decode()?,
            });
        }
        let mut dictionary = context.dictionary()?;
        let page = dictionary.reference(b"Pg");
        let kind: Option<PdfName> = dictionary.lenient(b"Type");
        match kind.as_ref().map(PdfName::as_bytes) {
            Some(b"MCR") => Ok(Self::Marked {
                page,
                form: dictionary.reference(b"Stm"),
                identifier: dictionary.required(b"MCID")?,
            }),
            Some(b"OBJR") => {
                let IsStream(is_external) = dictionary.required(b"Obj")?;
                Ok(dictionary
                    .reference(b"Obj")
                    .map_or(Self::Element, |object| Self::Object {
                        page,
                        object,
                        is_external,
                    }))
            }
            _ => Ok(Self::Element),
        }
    }
}

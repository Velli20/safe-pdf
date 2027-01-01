use crate::resources::Resources;
use pdf_color_space::device_color::DeviceColor;
use pdf_content_stream::ContentStream;
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectHandle, ObjectReadError, ReadResult,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_name::PdfName,
};
use pdf_object_writer::{
    DictionaryEncoder, ObjectStore, ObjectWriteResult, ToPdfEntries, ToPdfObject,
};

/// How a form XObject is placed and composited, whatever it draws.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FormAttributes {
    /// Normalized form bounds; absent when the form dictionary omits `/BBox`, in which
    /// case the form is not clipped.
    pub bbox: Option<Rect>,
    /// The form's `/Matrix`, the identity when it is absent.
    pub matrix: Transform,
    /// The form's transparency `/Group`, which composites as one object: a soft mask
    /// active at `Do` applies to its result, not to its contents. Without one, its objects
    /// are painted one by one, as if drawn in place.
    pub group: Option<TransparencyGroup>,
}

impl FormAttributes {
    /// Returns the `/BBox` mapped through `/Matrix` into the user space the form is
    /// invoked in, or `None` when the form has no `/BBox`.
    pub fn bounds(&self) -> Option<Rect> {
        self.bbox.map(|bbox| self.matrix.map_rect(&bbox))
    }
}

/// A parsed Form XObject, including deferred resource graph edges.
pub struct FormXObject {
    /// How the form is placed and composited.
    pub attributes: FormAttributes,
    /// Resources needed to paint the form.
    pub resources: Option<ObjectHandle<Resources>>,
    /// The key under which the parent tree of the document lists the structure elements that the
    /// form's marked content belongs to.
    pub structure_key: Option<i64>,
    /// Parsed form operators; empty for a dictionary-only form.
    pub content_stream: ContentStream,
}

/// A form's transparency group: a `/Group` dictionary whose `/S` is `/Transparency`,
/// the only group kind PDF defines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransparencyGroup {
    /// Whether `/I` makes the group isolated, so its contents composite against a
    /// transparent backdrop instead of the group's backdrop.
    pub isolated: bool,
    /// Whether `/K` makes it a knockout group, whose objects replace earlier ones instead
    /// of blending with them. The renderer does not apply it.
    pub knockout: bool,
}

impl ToPdfObject for TransparencyGroup {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Group");
        dictionary.name(b"S", b"Transparency");
        dictionary.entry(b"I", &self.isolated)?;
        dictionary.entry(b"K", &self.knockout)?;
        if self.isolated {
            // Luminosity masks need their group to state the space it is blended in. Other
            // groups inherit theirs.
            dictionary.name(b"CS", DeviceColor::Rgb.name());
        }
        Ok(dictionary.finish())
    }
}

/// Rejects a group whose `/S` is not `/Transparency`.
impl FromPdfObject for TransparencyGroup {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        let subtype = dictionary.required::<PdfName>(b"S")?;
        if subtype.as_bytes() != b"Transparency" {
            return Err(ObjectReadError::Decode {
                target: "transparency group",
                source: format!(
                    "unsupported group subtype {}",
                    String::from_utf8_lossy(subtype.as_bytes())
                )
                .into(),
            });
        }
        Ok(Self {
            // A malformed /I leaves the group non-isolated.
            isolated: dictionary.lenient::<bool>(b"I").unwrap_or(false),
            // Likewise, a malformed /K leaves it a non-knockout group.
            knockout: dictionary.lenient::<bool>(b"K").unwrap_or(false),
        })
    }
}

/// Reads the attributes from the dictionary of a form.
impl FromPdfObject for FormAttributes {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let mut entries = context.entries()?;
        Ok(Self {
            // A malformed /BBox leaves the form unclipped.
            bbox: entries
                .lenient::<Rect>(b"BBox")
                .map(|bbox| bbox.normalized()),
            matrix: entries.optional(b"Matrix")?.unwrap_or_default(),
            // A malformed or non-transparency /Group leaves the form an ordinary one.
            group: entries.lenient(b"Group"),
        })
    }
}

/// Writes the attributes that differ from their defaults, for the dictionary of a form.
impl ToPdfEntries for FormAttributes {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"BBox", self.bbox)?;
        if self.matrix != Transform::identity() {
            dictionary.entry(b"Matrix", &self.matrix)?;
        }
        dictionary.optional(b"Group", self.group)
    }
}

/// Reads a form's metadata before its content, so a form of the wrong shape fails
/// before any operators are parsed.
impl FromPdfObject for FormXObject {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let attributes = context.reborrow().decode()?;
        // Retain deferred handles so recursive resource graphs can finish decoding.
        let mut entries = context.entries()?;
        let resources = entries.optional(b"Resources")?;
        let structure_key = entries.lenient(b"StructParents");
        let content_stream = match context.object().kind() {
            // Dictionary-only forms have no drawing operators.
            ObjectKind::Dictionary => ContentStream::default(),
            _ => context.decode()?,
        };
        Ok(Self {
            attributes,
            resources,
            structure_key,
            content_stream,
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use std::collections::BTreeMap;

    use pdf_graphics::transform::Transform;
    use pdf_object_reader::{
        EmptySource, dictionary::Dictionary, object_variant::ObjectVariant, stream::StreamObject,
    };

    use super::FormXObject;

    #[test]
    fn read_xobject_normalizes_inverted_bbox() {
        let dictionary = Dictionary::from_iter(BTreeMap::from([
            (
                Vec::from(b"BBox"),
                ObjectVariant::Array(
                    vec![
                        ObjectVariant::Real(265.077),
                        ObjectVariant::Real(71.8304),
                        ObjectVariant::Real(301.321),
                        ObjectVariant::Real(43.3206),
                    ]
                    .into(),
                ),
            ),
            (
                Vec::from(b"Subtype"),
                pdf_object_reader::pdf_string::PdfString::from(
                    b"Form",
                    pdf_object_reader::string_kind::StringKind::Name,
                ),
            ),
        ]));
        let stream = StreamObject::new(7, 0, dictionary.clone(), Vec::new());

        let reader = pdf_object_reader::ObjectReader::new(EmptySource);

        let form = reader
            .read::<FormXObject>(&ObjectVariant::Stream(stream))
            .expect("form xobject should parse");

        let bbox = form.attributes.bbox.expect("form bbox should be present");
        assert_eq!(bbox.left, 265.077);
        assert_eq!(bbox.top, 43.3206);
        assert_eq!(bbox.right, 301.321);
        assert_eq!(bbox.bottom, 71.8304);
    }

    #[test]
    fn empty_from_dictionary_creates_empty_content_stream() {
        let dictionary = Dictionary::from_iter(BTreeMap::from([
            (
                Vec::from(b"BBox"),
                ObjectVariant::Array(
                    vec![
                        ObjectVariant::Real(0.0),
                        ObjectVariant::Real(0.0),
                        ObjectVariant::Real(10.0),
                        ObjectVariant::Real(10.0),
                    ]
                    .into(),
                ),
            ),
            (
                Vec::from(b"Subtype"),
                pdf_object_reader::pdf_string::PdfString::from(
                    b"Form",
                    pdf_object_reader::string_kind::StringKind::Name,
                ),
            ),
            (
                Vec::from(b"Matrix"),
                ObjectVariant::Array(
                    vec![
                        ObjectVariant::Real(2.0),
                        ObjectVariant::Real(0.0),
                        ObjectVariant::Real(0.0),
                        ObjectVariant::Real(3.0),
                        ObjectVariant::Real(4.0),
                        ObjectVariant::Real(5.0),
                    ]
                    .into(),
                ),
            ),
        ]));

        let reader = pdf_object_reader::ObjectReader::new(EmptySource);

        let form = reader
            .read::<FormXObject>(
                &pdf_object_reader::object_variant::ObjectVariant::Dictionary(dictionary.clone()),
            )
            .expect("dictionary-only form should parse");

        let bbox = form.attributes.bbox.expect("form bbox should be present");
        assert_eq!(bbox.left, 0.0);
        assert_eq!(bbox.top, 0.0);
        assert_eq!(bbox.right, 10.0);
        assert_eq!(bbox.bottom, 10.0);
        assert_eq!(
            form.attributes.matrix,
            Transform::from_row(2.0, 0.0, 0.0, 3.0, 4.0, 5.0)
        );
        assert!(form.content_stream.operators.is_empty());
    }
}

use crate::resources::Resources;
use pdf_content_stream::ContentStream;
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectHandle, ReadResult,
    object_variant::ObjectVariant, pdf_name::PdfName,
};

/// A parsed Form XObject, including deferred resource graph edges.
pub struct FormXObject {
    /// Normalized form bounds; absent when the form dictionary omits `/BBox`, in which
    /// case the form is not clipped.
    pub bbox: Option<Rect>,
    /// Optional form transformation.
    pub matrix: Option<Transform>,
    /// Resources needed to paint the form.
    pub resources: Option<ObjectHandle<Resources>>,
    /// Parsed form operators.
    pub content_stream: ContentStream,
    /// The form's `/Group`. A transparency group composites as one object: a soft mask
    /// active at `Do` applies to its result, not to its contents.
    pub group: Option<FormGroup>,
}

impl FormXObject {
    /// Returns the `/BBox` mapped through `/Matrix` into the user space the form is
    /// invoked in, or `None` when the form has no `/BBox`.
    pub fn bounds(&self) -> Option<Rect> {
        let bbox = self.bbox.as_ref()?;
        Some(self.matrix.map_or(*bbox, |matrix| matrix.map_rect(bbox)))
    }
}

/// A form's `/Group` dictionary, whose `/S` names the kind of group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormGroup {
    /// A transparency group (`/S /Transparency`).
    Transparency {
        /// Whether `/I` makes the group isolated, so its contents composite against a
        /// transparent backdrop instead of the group's backdrop.
        isolated: bool,
    },
    /// A group of a kind other than transparency.
    Other,
}

impl FromPdfObject for FormGroup {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut dictionary = context.dictionary()?;
        let subtype = dictionary.required::<PdfName>(b"S")?;
        if subtype.as_bytes() != b"Transparency" {
            return Ok(Self::Other);
        }
        Ok(Self::Transparency {
            // A malformed /I leaves the group non-isolated.
            isolated: dictionary.lenient::<bool>(b"I").unwrap_or(false),
        })
    }
}

impl FromPdfObject for FormXObject {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let content_stream = match context.object() {
            // Dictionary-only forms still receive an ID, but have no drawing operators.
            ObjectVariant::Dictionary(_) => ContentStream {
                operators: Vec::new(),
                id: context.content_stream_ids().next_id()?,
            },
            _ => context.reborrow().decode::<ContentStream>()?,
        };
        // Both stream-backed and dictionary-only forms expose the same metadata.
        let mut context = context.dictionary()?;
        Ok(Self {
            // A malformed /BBox, or one whose coordinates overflow `f32`, leaves the form
            // unclipped.
            bbox: context
                .lenient::<Rect>(b"BBox")
                .filter(|bbox| {
                    [bbox.left, bbox.top, bbox.right, bbox.bottom]
                        .iter()
                        .all(|value| value.is_finite())
                })
                .map(|bbox| bbox.normalized()),
            matrix: context.optional(b"Matrix")?,
            // Retain deferred handles so recursive resource graphs can finish decoding.
            resources: context.optional(b"Resources")?,
            content_stream,
            // A malformed /Group leaves the form an ordinary one.
            group: context.lenient::<FormGroup>(b"Group"),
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

        let bbox = form.bbox.expect("form bbox should be present");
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

        let bbox = form.bbox.expect("form bbox should be present");
        assert_eq!(bbox.left, 0.0);
        assert_eq!(bbox.top, 0.0);
        assert_eq!(bbox.right, 10.0);
        assert_eq!(bbox.bottom, 10.0);
        assert_eq!(
            form.matrix,
            Some(Transform::from_row(2.0, 0.0, 0.0, 3.0, 4.0, 5.0))
        );
        assert_eq!(form.content_stream.id, 0);
        assert!(form.content_stream.operators.is_empty());
    }
}

//! The signatures of a document with the fields that hold them.

use pdf_object_reader::{
    ObjectAccess, ObjectSource, ReadResult, object_id::ObjectId, object_kind::ObjectKind,
    object_variant::ObjectVariant,
};

use crate::{
    document_state::DocumentState,
    form_nodes::{FormNode, FormNodes},
    modification_policy::{CertificationLevel, FieldLock, ModificationPolicy},
    signature_dictionary::SignatureDictionary,
    signed_bytes::SignaturePlace,
};

/// A signature field that holds a signature.
pub(crate) struct SignatureField {
    /// The full name.
    pub(crate) name: String,
    /// Where the signature is.
    pub(crate) place: SignaturePlace,
    /// The signature, or why it cannot be read.
    pub(crate) signature: ReadResult<SignatureDictionary>,
    /// The fields that this one locks once it is signed.
    lock: Option<FieldLock>,
}

impl SignatureField {
    /// The signature fields of `document` that hold a signature, in the order they were signed.
    pub(crate) fn list<S: ObjectSource>(document: &DocumentState<S>) -> Vec<Self> {
        let nodes = FormNodes::read(document).nodes.into_iter();
        let mut fields: Vec<_> = nodes
            .filter(|(_, node)| node.is_signature())
            .filter_map(|(number, node)| Self::read(number, node, document))
            .collect();
        fields.sort_by_key(Self::signed_end);
        fields
    }

    /// Reads the field `node` in the object `number`; `None` when it holds no signature.
    fn read<S: ObjectSource>(
        number: u32,
        node: FormNode,
        document: &DocumentState<S>,
    ) -> Option<Self> {
        let value = node.entries.get(b"V")?;
        let resolved = document.reader.session().resolve(value);
        if resolved.is_ok_and(|value| value.kind() == ObjectKind::Null) {
            return None;
        }
        let place = match value {
            ObjectVariant::Reference(id) => SignaturePlace {
                object: *id,
                is_in_field: false,
            },
            _ => SignaturePlace {
                object: ObjectId::new(number, 0),
                is_in_field: true,
            },
        };
        Some(Self {
            place,
            signature: document.reader.read(value),
            lock: document.reader.lenient(&node.entries, b"Lock"),
            name: node.name,
        })
    }

    /// Where the signed part of the file ends, which is later for later signatures.
    fn signed_end(&self) -> i64 {
        let signature = self.signature.as_ref();
        signature.map_or(i64::MAX, SignatureDictionary::signed_end)
    }

    /// The changes after this signature that it permits. `fields` are all signatures of the
    /// document: earlier ones can restrict it further.
    pub(crate) fn policy(&self, fields: &[Self]) -> ModificationPolicy {
        let end = self.signed_end();
        let earlier = fields.iter().filter(|field| field.signed_end() <= end);
        let levels = earlier.filter_map(|field| field.signature.as_ref().ok()?.certification());
        let level = levels.min();
        let locks = self.signature.iter().flat_map(SignatureDictionary::locks);
        ModificationPolicy {
            level: level.unwrap_or(CertificationLevel::FormFillingAndAnnotations),
            locks: locks.chain(&self.lock).cloned().collect(),
        }
    }
}

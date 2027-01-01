//! The objects of a document at one time.

use std::collections::{BTreeMap, BTreeSet};

use pdf_document::document_revision::DocumentRevision;
use pdf_object_reader::{
    ObjectReader, ObjectSource, dictionary::Dictionary, object_id::ObjectId,
    object_variant::ObjectVariant, pdf_object::PdfObject,
};

/// The number that stands for the trailer, which is in no object. No object has it.
pub(crate) const TRAILER: u32 = 0;

/// The entries of a trailer that lead to objects of the document.
const TRAILER_LINKS: [&[u8]; 3] = [b"Root", b"Info", b"Encrypt"];

/// The objects of a document at one time, and the trailer that leads to them.
pub struct DocumentState<S: ObjectSource> {
    /// Reads the objects.
    pub(crate) reader: ObjectReader<S>,
    /// The trailer, with only the entries that lead to objects.
    pub(crate) trailer: Dictionary,
}

impl<S: ObjectSource> DocumentState<S> {
    /// The document that `trailer` leads to in `objects`.
    pub fn new(objects: S, trailer: &Dictionary) -> Self {
        let links = TRAILER_LINKS.into_iter();
        let links = links.filter_map(|key| Some((key, trailer.get(key)?.clone())));
        Self {
            reader: ObjectReader::new(objects),
            trailer: links.collect(),
        }
    }

    /// The object `number`, or `None` when there is none or it is null.
    pub(crate) fn object(&self, number: u32) -> Option<PdfObject> {
        let object = self.reader.source().read_object(ObjectId::new(number, 0));
        object
            .ok()
            .flatten()
            .filter(|object| *object.value() != ObjectVariant::Null)
    }

    /// The entries of the dictionary or stream `number`, which are none when it is something
    /// else.
    pub(crate) fn entries(&self, number: u32) -> Dictionary {
        let object = self.object(number);
        let entries = object
            .as_ref()
            .and_then(|object| object.value().dictionary().ok());
        entries.cloned().unwrap_or_default()
    }

    /// The entries of the catalog.
    pub(crate) fn catalog(&self) -> Dictionary {
        let catalog = self.reader.lenient(&self.trailer, b"Root");
        catalog.unwrap_or_default()
    }

    /// The objects that the trailer leads to, with those that refer to each.
    pub(crate) fn referrers(&self) -> BTreeMap<u32, BTreeSet<u32>> {
        let mut referrers = BTreeMap::<u32, BTreeSet<u32>>::new();
        let mut pending = vec![TRAILER];
        while let Some(number) = pending.pop() {
            let references = match number {
                TRAILER => References::in_entries(&self.trailer),
                _ => self
                    .object(number)
                    .map(|object| References::in_value(object.value()))
                    .unwrap_or_default(),
            };
            for reference in references.numbers {
                let known = referrers.entry(reference).or_default();
                if known.is_empty() {
                    pending.push(reference);
                }
                known.insert(number);
            }
        }
        referrers
    }
}

impl<'a> From<&'a DocumentRevision>
    for DocumentState<&'a pdf_object_collection::object_collection::ObjectCollection>
{
    fn from(revision: &'a DocumentRevision) -> Self {
        Self::new(revision.objects.source(), &revision.trailer.dictionary)
    }
}

/// The objects that a value refers to.
#[derive(Debug, Default)]
pub(crate) struct References {
    /// Their numbers.
    pub(crate) numbers: BTreeSet<u32>,
}

impl References {
    /// The objects that `value` refers to, also in arrays and dictionaries within it.
    pub(crate) fn in_value(value: &ObjectVariant) -> Self {
        Self::in_values([value])
    }

    /// The objects that `entries` refer to.
    pub(crate) fn in_entries(entries: &Dictionary) -> Self {
        Self::in_values(entries.iter().map(|(_, value)| value))
    }

    /// The objects that `values` refer to.
    pub(crate) fn in_values<'v>(values: impl IntoIterator<Item = &'v ObjectVariant>) -> Self {
        let mut numbers = BTreeSet::new();
        let mut pending: Vec<_> = values.into_iter().collect();
        while let Some(value) = pending.pop() {
            match value {
                ObjectVariant::Reference(id) => {
                    numbers.insert(id.number);
                }
                ObjectVariant::Array(values) => pending.extend(values.iter()),
                ObjectVariant::Dictionary(entries) => {
                    pending.extend(entries.iter().map(|(_, value)| value));
                }
                ObjectVariant::Stream(stream) => {
                    pending.extend(stream.dictionary.iter().map(|(_, value)| value));
                }
                _ => {}
            }
        }
        Self { numbers }
    }
}

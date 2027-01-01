//! Marked content around what is removed.

use std::{collections::BTreeSet, ops::Range};

use pdf_content_stream_operators::{
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant as Operator,
};
use pdf_document_edit::edited_objects::EditedObjects;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, inline_bytes::InlineBytes, object_id::ObjectId,
    object_variant::ObjectVariant, pdf_name::PdfName, text_string,
};

use crate::{
    redaction_tree::DrawnNode,
    resource_builder::{ResourceBuilder, ResourceCategory},
};

/// The entries that state a text for content or describe it.
pub(crate) const STATED_TEXTS: [&[u8]; 4] = [b"ActualText", b"Alt", b"E", b"T"];

/// Content that a structure element refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct MarkedPlace {
    /// The page or form that draws it.
    pub(crate) content: ObjectId,
    /// Its identifier there.
    pub(crate) identifier: i64,
}

/// A sequence of marked content.
#[derive(Debug, Clone)]
pub(crate) struct MarkedSequence {
    /// The operators from the one that begins it to the one that ends it, without the latter.
    pub(crate) operators: Range<usize>,
    /// The identifier that structure elements refer to it by.
    pub(crate) identifier: Option<i64>,
    /// The texts that its properties state for it.
    pub(crate) texts: Vec<String>,
}

impl MarkedSequence {
    /// The sequences of `node`, in the order they begin. One that never ends lasts to the end of
    /// the content.
    pub(crate) fn read_all(
        node: &DrawnNode,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Vec<Self> {
        let operators = &node.content.stream.operators;
        let mut sequences: Vec<Self> = Vec::new();
        let mut open = Vec::new();
        for (index, operator) in operators.iter().enumerate() {
            let properties = match operator {
                Operator::BeginMarkedContent { .. } => Dictionary::default(),
                Operator::BeginMarkedContentWithProps(begin) => {
                    properties_of(begin, &node.resources, reader)
                }
                Operator::EndMarkedContent => {
                    let ended: Option<usize> = open.pop();
                    if let Some(sequence) = ended.and_then(|ended| sequences.get_mut(ended)) {
                        sequence.operators.end = index;
                    }
                    continue;
                }
                _ => continue,
            };
            open.push(sequences.len());
            sequences.push(Self {
                operators: index..operators.len(),
                identifier: reader.lenient(&properties, b"MCID"),
                texts: stated_texts(&properties, reader),
            });
        }
        sequences
    }

    /// Where structure elements find it in `content`.
    pub(crate) fn place(&self, content: ObjectId) -> Option<MarkedPlace> {
        let identifier = self.identifier?;
        Some(MarkedPlace {
            content,
            identifier,
        })
    }
}

/// The texts that `entries` state for something.
pub(crate) fn stated_texts(
    entries: &Dictionary,
    reader: &ObjectReader<EditedObjects<'_>>,
) -> Vec<String> {
    let texts = STATED_TEXTS.iter();
    texts
        .filter_map(|key| {
            let text: InlineBytes = reader.lenient(entries, key)?;
            text_string::decode(&text).ok()
        })
        .collect()
}

/// The properties that `begin` gives marked content.
fn properties_of(
    begin: &BeginMarkedContentWithProps,
    resources: &ResourceBuilder,
    reader: &ObjectReader<EditedObjects<'_>>,
) -> Dictionary {
    match begin.property_list() {
        Some(MarkedContentProperties::Inline(properties)) => properties.clone(),
        Some(MarkedContentProperties::Named(name)) => {
            let named = resources.get(ResourceCategory::Properties, name);
            let named = named.and_then(|named| reader.read(named).ok());
            named.unwrap_or_default()
        }
        None => Dictionary::default(),
    }
}

/// The operator `begin` without the texts that its properties state. Properties of a layer have
/// none and stay as they are.
pub(crate) fn without_texts(
    begin: &BeginMarkedContentWithProps,
    resources: &ResourceBuilder,
    reader: &ObjectReader<EditedObjects<'_>>,
) -> BeginMarkedContentWithProps {
    let mut properties = properties_of(begin, resources, reader);
    let removed: BTreeSet<&[u8]> = STATED_TEXTS
        .into_iter()
        .filter(|key| properties.take(key).is_some())
        .collect();
    if removed.is_empty() {
        return begin.clone();
    }
    // Content streams cannot refer to objects.
    let direct = properties
        .into_iter()
        .filter(|(_, value)| !matches!(value, ObjectVariant::Reference(_)))
        .collect();
    let tag = PdfName::from_bytes(begin.tag());
    BeginMarkedContentWithProps::new(tag, Some(MarkedContentProperties::Inline(direct)))
}

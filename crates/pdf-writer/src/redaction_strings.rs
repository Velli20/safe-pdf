//! Redaction of the objects of a document that pages do not draw.

use std::sync::Arc;

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, pdf_string::PdfString, stream::StreamObject, text_string,
};
use pdf_page_content::TextQuery;

use crate::{
    edited_document::EditedDocument, redaction::AttachedFiles, redaction_markup::MarkupText,
    redaction_report::RedactionReport,
};

/// Entries with pictures or private copies of content, which are always removed: thumbnails, data
/// of the producer, forms in another format and records of the web pages content comes from.
const COPIES: [&[u8]; 6] = [
    b"Thumb",
    b"PieceInfo",
    b"XFA",
    b"SpiderInfo",
    b"IDS",
    b"URLS",
];
/// Entries that hold attached files, or lists of them.
const ATTACHMENTS: [&[u8]; 3] = [b"EF", b"AF", b"EmbeddedFiles"];
/// Entries that hold text with markup.
const RICH_TEXTS: [&[u8]; 2] = [b"RV", b"RC"];

/// Removes text from the strings of a document.
pub(crate) struct StringRedactor<'a> {
    /// The texts to remove.
    pub(crate) texts: &'a [TextQuery],
    /// What becomes of attached files.
    pub(crate) attachments: AttachedFiles,
    /// What was removed.
    pub(crate) report: &'a mut RedactionReport,
}

impl StringRedactor<'_> {
    /// Changes the objects of `document`.
    pub(crate) fn run(&mut self, document: &mut EditedDocument) {
        let source = Arc::clone(&document.source);
        let original = source.objects().source().map.iter();
        let mut changed = Vec::new();
        for (number, object) in original {
            if document.assets.objects.get(*number).is_none() {
                changed.extend(self.changed(ObjectId::new(*number, 0), object));
            }
        }
        for (id, object) in document.assets.objects.iter() {
            changed.extend(self.changed(id, object));
        }
        for ChangedObject { id, object } in changed {
            document.assets.objects.replace(id, object);
        }
    }

    /// The object `id` as it is afterwards, if it changes.
    fn changed(&mut self, id: ObjectId, object: &ObjectVariant) -> Option<ChangedObject> {
        let object = self.redact(object)?;
        Some(ChangedObject { id, object })
    }

    /// `object` without the texts; `None` when it has none.
    fn redact(&mut self, object: &ObjectVariant) -> Option<ObjectVariant> {
        match object {
            ObjectVariant::String(string) if !object.is_name() => {
                let bytes = self.redact_string(string)?;
                Some(PdfString::from(bytes, string.kind()))
            }
            ObjectVariant::Array(array) => self.redact_array(array).map(ObjectVariant::Array),
            ObjectVariant::Dictionary(entries) => {
                self.redact_entries(entries).map(ObjectVariant::Dictionary)
            }
            ObjectVariant::Stream(stream) => self.redact_stream(stream),
            _ => None,
        }
    }

    /// `string` without the texts.
    fn redact_string(&mut self, string: &PdfString) -> Option<Vec<u8>> {
        // Others are found when the new file is checked.
        let mut text = text_string::decode(string.as_bytes()).ok()?;
        let mut is_changed = false;
        for query in self.texts {
            for range in query.occurrences_in(&text).into_iter().rev() {
                text.replace_range(range, "");
                is_changed = true;
            }
        }
        if !is_changed {
            return None;
        }
        self.report.strings = self.report.strings.saturating_add(1);
        Some(text_string::encode(&text))
    }

    /// `array` without the texts.
    fn redact_array(&mut self, array: &PdfArray) -> Option<PdfArray> {
        // The colors of a palette are no text.
        let first = array.first();
        if first.is_some_and(|first| *first == ObjectVariant::name_from_bytes(b"Indexed")) {
            return None;
        }
        let mut is_changed = false;
        let elements: Vec<ObjectVariant> = array
            .iter()
            .map(|element| match self.redact(element) {
                Some(changed) => {
                    is_changed = true;
                    changed
                }
                None => element.clone(),
            })
            .collect();
        is_changed.then(|| PdfArray::new(elements))
    }

    /// `entries` without the texts, copies of content and attached files.
    fn redact_entries(&mut self, entries: &Dictionary) -> Option<Dictionary> {
        // The signature itself is no text.
        let is_signature = entries.get(b"ByteRange").is_some();
        let mut is_changed = false;
        let mut redacted = Dictionary::default();
        for (key, value) in entries.iter() {
            if self.drops(key, value, entries) {
                is_changed = true;
                continue;
            }
            let value = if is_signature && key == b"Contents" {
                None
            } else {
                self.redact(value)
            }
            .inspect(|_| is_changed = true)
            .unwrap_or_else(|| value.clone());
            redacted.insert(key, value);
        }
        is_changed.then_some(redacted)
    }

    /// Whether the entry `key` with `value` is left out of `entries`.
    fn drops(&mut self, key: &[u8], value: &ObjectVariant, entries: &Dictionary) -> bool {
        if COPIES.contains(&key) {
            return true;
        }
        // Every page has its own resources by now. Those of its ancestors can have the originals
        // of what was removed.
        if key == b"Resources" && entries.get(b"Kids").is_some() {
            return true;
        }
        if ATTACHMENTS.contains(&key) && self.attachments == AttachedFiles::Remove {
            if key == b"EF" {
                let count = &mut self.report.removed_attachments;
                *count = count.saturating_add(1);
            }
            return true;
        }
        if RICH_TEXTS.contains(&key)
            && let ObjectVariant::String(string) = value
            && let Ok(text) = text_string::decode(string.as_bytes())
        {
            let text = MarkupText::new(&text);
            let is_dropped = self.texts.iter().any(|query| text.has(query));
            self.report.metadata = self.report.metadata.saturating_add(is_dropped.into());
            return is_dropped;
        }
        false
    }

    /// `stream` without the texts. Metadata with one of them is removed as a whole, since it can
    /// have it in several places and forms.
    fn redact_stream(&mut self, stream: &StreamObject) -> Option<ObjectVariant> {
        let kind = stream.dictionary.get(b"Type");
        if kind.is_some_and(|kind| *kind == ObjectVariant::name_from_bytes(b"Metadata")) {
            let text = MarkupText::decode(&stream.data).filter(|_| stream.filters_applied());
            let has_text = |text: MarkupText| self.texts.iter().any(|query| text.has(query));
            if text.is_none_or(has_text) {
                self.report.metadata = self.report.metadata.saturating_add(1);
                return Some(ObjectVariant::Null);
            }
        }
        let dictionary = self.redact_entries(&stream.dictionary)?;
        let mut stream = stream.clone();
        stream.dictionary = dictionary;
        Some(ObjectVariant::Stream(stream))
    }
}

/// An object with another value.
struct ChangedObject {
    /// Its identity.
    id: ObjectId,
    /// The value.
    object: ObjectVariant,
}

//! The check of a redacted file.
//!
//! It reads the written bytes like any other file and knows nothing of how they came about but what
//! had to be removed.

use std::collections::BTreeSet;

use bytes::Bytes;
use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::{
    PdfTextItem, marked_content_operators::MarkedContentProperties,
    variants::PdfOperatorVariant as Operator,
};
use pdf_document::{document::PdfDocument, reader::PdfReader};
use pdf_filter::image_payload::ImagePayload;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName,
    pdf_string::PdfString, stream::StreamObject, text_string,
};
use pdf_page_content::{PageContent, TextQuery};
use pdf_resources::resources::Resources;
use pdf_text_engine::FontSystem;

use crate::{
    redaction::{AttachedFiles, Redaction, RepeatedText, SharedContent, UnreadableText},
    redaction_area_check::AreaCheck,
    redaction_bytes::EncodedTexts,
    redaction_findings::RedactionFindings,
    redaction_markup::MarkupText,
    redaction_names::is_defined,
    redaction_report::RedactionProblem,
};

/// Checks a new file.
pub(crate) struct RedactionCheck<'a> {
    /// What had to be removed.
    pub(crate) redaction: &'a Redaction,
    /// What was found while it was, to which the check adds.
    pub(crate) findings: &'a mut RedactionFindings,
    /// Loads fonts.
    pub(crate) fonts: &'a FontSystem,
}

/// What a file is searched for.
struct SearchedTexts<'a> {
    /// The texts to remove.
    texts: &'a [TextQuery],
    /// The same as bytes.
    encoded: EncodedTexts,
    /// The texts from areas, unless they can stay elsewhere.
    covered: Vec<TextQuery>,
    /// The files that are attached, which are not searched.
    attached: BTreeSet<ObjectId>,
}

impl RedactionCheck<'_> {
    /// Reads `file`, which `password` opens, and adds to the findings whatever should not be in it.
    pub(crate) fn run(&mut self, file: Bytes, password: Option<&[u8]>) {
        let report = match PdfReader.read_with_report(file, password) {
            Ok(report) => report,
            Err(error) => {
                self.refuse(error.to_string());
                return;
            }
        };
        if let Some(diagnostic) = report.diagnostics().first() {
            self.refuse(format!("{diagnostic:?}"));
        }
        let document = report.document();
        let trailer = &document.origin().trailer().dictionary;
        if trailer.get(b"Prev").is_some() {
            self.refuse("it has an earlier revision".to_owned());
        }

        let covered = match self.redaction.repeated_text {
            RepeatedText::Keep => Vec::new(),
            RepeatedText::Refuse | RepeatedText::Remove => self.findings.covered_queries(),
        };
        let searched = SearchedTexts {
            texts: &self.redaction.texts,
            encoded: EncodedTexts::new(&self.redaction.texts),
            covered,
            attached: self.attached_files(document),
        };
        let mut objects: Vec<_> = document.objects().source().map.iter().collect();
        objects.sort_by_key(|(number, _)| **number);
        for (number, object) in objects {
            let id = ObjectId::new(*number, 0);
            let checked = &mut self.findings.report.checked_objects;
            *checked = checked.saturating_add(1);
            self.check_values(id, object, &searched);
            if let ObjectVariant::Stream(stream) = object
                && !searched.attached.contains(&id)
            {
                self.check_stream(id, stream, document, &searched);
            }
            self.check_content(id, object, document);
        }
        for area in &self.redaction.areas {
            let check = AreaCheck::new(document, area, &self.redaction.areas, self.fonts);
            if check.is_none_or(|check| !check.is_clear()) {
                let problem = RedactionProblem::RemainingContent(area.page);
                self.findings.add_problem(problem);
            }
        }
    }

    /// Records that the file cannot be checked.
    fn refuse(&mut self, reason: String) {
        self.findings
            .add_problem(RedactionProblem::Unchecked(reason));
    }

    /// Counts the attached files of `document` and returns their objects.
    fn attached_files(&mut self, document: &PdfDocument) -> BTreeSet<ObjectId> {
        let mut attached = BTreeSet::new();
        let mut pending: Vec<&ObjectVariant> = document.objects().source().map.values().collect();
        while let Some(value) = pending.pop() {
            let entries = match value {
                ObjectVariant::Dictionary(entries) => entries,
                ObjectVariant::Stream(stream) => &stream.dictionary,
                ObjectVariant::Array(array) => {
                    pending.extend(array.iter());
                    continue;
                }
                _ => continue,
            };
            pending.extend(entries.iter().map(|(_, value)| value));
            let files: Option<Dictionary> = document.objects().lenient(entries, b"EF");
            attached.extend(
                files
                    .iter()
                    .flat_map(Dictionary::iter)
                    .filter_map(|(_, file)| match file {
                        ObjectVariant::Reference(file) => Some(*file),
                        _ => None,
                    }),
            );
        }
        if self.redaction.attachments == AttachedFiles::Keep {
            self.findings.report.kept_attachments = attached.len();
        } else if !attached.is_empty() {
            let problem = RedactionProblem::Attachments(attached.len());
            self.findings.add_problem(problem);
        }
        attached
    }

    /// Searches the strings and names in `value`, part of the object `id`.
    fn check_values(&mut self, id: ObjectId, value: &ObjectVariant, searched: &SearchedTexts<'_>) {
        match value {
            ObjectVariant::String(string) if value.is_name() => {
                self.check_name(id, string.as_bytes());
            }
            ObjectVariant::String(string) => self.check_string(id, string, searched),
            ObjectVariant::Array(array) => {
                for element in array.iter() {
                    self.check_values(id, element, searched);
                }
            }
            ObjectVariant::Dictionary(entries) => self.check_entries(id, entries, searched),
            ObjectVariant::Stream(stream) => self.check_entries(id, &stream.dictionary, searched),
            _ => {}
        }
    }

    /// Searches the keys and values of `entries`.
    fn check_entries(&mut self, id: ObjectId, entries: &Dictionary, searched: &SearchedTexts<'_>) {
        for (key, value) in entries.iter() {
            self.check_name(id, key);
            self.check_values(id, value, searched);
        }
    }

    /// Searches a name.
    fn check_name(&mut self, object: ObjectId, name: &[u8]) {
        let name = String::from_utf8_lossy(name);
        let mut texts = self.redaction.texts.iter();
        let has_text = texts.any(|query| query.occurs_in(&name));
        if has_text && !is_defined(&name) && !self.redaction.kept_names.contains(name.as_ref()) {
            self.findings.add_problem(RedactionProblem::Name {
                object,
                name: name.into_owned(),
            });
        }
    }

    /// Searches a string.
    fn check_string(&mut self, id: ObjectId, string: &PdfString, searched: &SearchedTexts<'_>) {
        let bytes = string.as_bytes();
        let decoded = text_string::decode(bytes).ok();
        let markup = decoded.as_deref().map(MarkupText::new);
        let has = |query: &TextQuery| markup.as_ref().is_some_and(|text| text.has(query));
        if searched.texts.iter().any(has) || searched.encoded.are_in(bytes, false) {
            self.findings
                .add_problem(RedactionProblem::RemainingText(id));
        }
        if searched.covered.iter().any(has) {
            self.findings
                .add_problem(RedactionProblem::RepeatedText(id));
        }
    }

    /// Searches the data of `stream`, as it is stored and decoded.
    fn check_stream(
        &mut self,
        id: ObjectId,
        stream: &StreamObject,
        document: &PdfDocument,
        searched: &SearchedTexts<'_>,
    ) {
        if self.redaction.shared_content == SharedContent::Refuse
            && !stream.data.is_empty()
            && self.findings.originals.contains(&stream.data)
        {
            self.findings
                .add_problem(RedactionProblem::SharedContent(id));
        }
        let entries = &stream.dictionary;
        let subtype: Option<PdfName> = document.objects().lenient(entries, b"Subtype");
        let is_image = subtype.is_some_and(|subtype| subtype.as_bytes() == b"Image");
        if is_image {
            let images = &mut self.findings.report.unsearched_images;
            *images = images.saturating_add(1);
        }
        let mut has_text = searched.encoded.are_in(&stream.data, true);
        if !stream.filters_applied() {
            let value = ObjectVariant::Stream(stream.clone());
            match document.objects().read::<ImagePayload>(&value) {
                Ok(
                    ImagePayload::Samples(data)
                    | ImagePayload::Dct { samples: data, .. }
                    | ImagePayload::Jpx(data),
                ) => has_text |= searched.encoded.are_in(&data, true),
                Err(error) => self.refuse(format!("stream {} is damaged: {error}", id.number)),
            }
        } else {
            has_text |= searched.encoded.are_in(&stream.data, is_binary(entries));
        }
        let markup = MarkupText::decode(&stream.data)
            .filter(|_| stream.filters_applied() && !is_content(entries));
        if let Some(markup) = markup {
            has_text |= searched.texts.iter().any(|query| markup.has(query));
            if searched.covered.iter().any(|query| markup.has(query)) {
                self.findings
                    .add_problem(RedactionProblem::RepeatedText(id));
            }
        }
        if has_text {
            self.findings
                .add_problem(RedactionProblem::RemainingText(id));
        }
    }

    /// Reads the content that the object `id` holds through its fonts and searches it.
    fn check_content(&mut self, id: ObjectId, object: &ObjectVariant, document: &PdfDocument) {
        if self.redaction.texts.is_empty() {
            return;
        }
        let entries = match object {
            ObjectVariant::Dictionary(entries) => entries,
            ObjectVariant::Stream(stream) => &stream.dictionary,
            _ => return,
        };
        let objects = document.objects();
        let named = |key: &[u8]| objects.lenient::<PdfName>(entries, key);
        let is_named =
            |key: &[u8], name: &[u8]| named(key).is_some_and(|found| found.as_bytes() == name);
        let streams: Vec<ContentStream> = if object.is_stream() {
            if !is_content(entries) {
                return;
            }
            match objects.read(object) {
                Ok(stream) => vec![stream],
                Err(error) => {
                    self.refuse(format!("content {} is damaged: {error}", id.number));
                    return;
                }
            }
        } else if is_named(b"Type", b"Page") {
            objects.lenient(entries, b"Contents").into_iter().collect()
        } else if is_named(b"Subtype", b"Type3") {
            let procedures: Option<Dictionary> = objects.lenient(entries, b"CharProcs");
            let procedures = procedures.unwrap_or_default();
            let procedures = procedures.iter();
            procedures
                .filter_map(|(_, procedure)| objects.read(procedure).ok())
                .collect()
        } else {
            return;
        };
        let resources: Resources = match objects.optional(entries, b"Resources") {
            Ok(resources) => resources.unwrap_or_default(),
            Err(error) => {
                self.refuse(format!("resources of {} are damaged: {error}", id.number));
                return;
            }
        };
        for stream in streams {
            self.check_drawn(id, &PageContent::read(stream, &resources, self.fonts));
        }
    }

    /// Searches `content`, which the object `id` holds.
    fn check_drawn(&mut self, id: ObjectId, content: &PageContent) {
        let texts = &self.redaction.texts;
        let is_shown = texts
            .iter()
            .any(|query| !content.glyphs_showing(query).is_empty());
        let encoded = EncodedTexts::new(texts);
        let mut operators = content.stream.operators.iter();
        if is_shown || operators.any(|operator| has_text(operator, texts, &encoded)) {
            self.findings
                .add_problem(RedactionProblem::RemainingText(id));
        }

        let unreadable = content
            .objects
            .iter()
            .filter_map(|object| object.text())
            .map(|text| {
                let glyphs = text.glyphs.iter();
                let unknown = glyphs.filter(|glyph| {
                    let characters = glyph.unicode.as_slice();
                    characters.is_empty() || characters.contains(&char::REPLACEMENT_CHARACTER)
                });
                // Text with a font that cannot be used has no glyphs at all.
                unknown.count().max(text.glyphs.is_empty().into())
            })
            .fold(0_usize, usize::saturating_add);
        let count = &mut self.findings.report.unreadable_glyphs;
        *count = count.saturating_add(unreadable);
        if unreadable > 0 && self.redaction.unreadable_text == UnreadableText::Refuse {
            self.findings.add_problem(RedactionProblem::UnreadableText {
                object: id,
                glyphs: unreadable,
            });
        }
    }
}

/// Whether the codes that `operator` shows are one of `texts` as they are, or the properties it
/// gives marked content state one.
fn has_text(operator: &Operator, texts: &[TextQuery], encoded: &EncodedTexts) -> bool {
    if let Some(items) = operator.shown_text() {
        let codes = items.iter().filter_map(|item| match item {
            PdfTextItem::Text(codes) => Some(codes.as_bytes()),
            PdfTextItem::Adjustment(_) => None,
        });
        return encoded.are_in(&codes.collect::<Vec<_>>().concat(), false);
    }
    let Operator::BeginMarkedContentWithProps(begin) = operator else {
        return false;
    };
    let Some(MarkedContentProperties::Inline(properties)) = begin.property_list() else {
        return false;
    };
    properties.iter().any(|(_, value)| match value {
        ObjectVariant::String(string) => text_string::decode(string.as_bytes())
            .is_ok_and(|text| texts.iter().any(|query| query.occurs_in(&text))),
        _ => false,
    })
}

/// Whether the stream with `entries` draws something: a form or a tiling pattern.
fn is_content(entries: &Dictionary) -> bool {
    let is_form = entries
        .get(b"Subtype")
        .is_some_and(|subtype| *subtype == ObjectVariant::name_from_bytes(b"Form"));
    is_form || entries.get(b"PatternType").is_some()
}

/// Whether the stream with `entries` is a font program, a profile or samples, in which short texts
/// occur by chance.
fn is_binary(entries: &Dictionary) -> bool {
    let has = |key: &[u8]| entries.get(key).is_some();
    has(b"Length1") || has(b"N") || has(b"BitsPerSample") || has(b"BitsPerCoordinate") || {
        let subtype = entries.get(b"Subtype");
        let programs: [&[u8]; 3] = [b"Type1C", b"CIDFontType0C", b"OpenType"];
        programs.into_iter().any(|program| {
            subtype.is_some_and(|subtype| *subtype == ObjectVariant::name_from_bytes(program))
        })
    }
}

//! The search of the objects of a redacted file for what should not be in them.

use std::collections::BTreeSet;

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::{
    PdfTextItem, marked_content_operators::MarkedContentProperties,
    variants::PdfOperatorVariant as Operator,
};
use pdf_document::document::PdfDocument;
use pdf_filter::image_payload::ImagePayload;
use pdf_font::glyph_name_to_unicode::glyph_name_to_unicode;
use pdf_object_reader::{
    ReadResult, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_name::PdfName, pdf_string::PdfString, stream::StreamObject, text_string,
};
use pdf_page_content::{PageContent, TextQuery};
use pdf_resources::resources::Resources;
use pdf_text_engine::FontSystem;

use crate::{
    redaction::Redaction, redaction_bytes::EncodedTexts, redaction_findings::RedactionFindings,
    redaction_markup::MarkupText, redaction_names::is_defined, redaction_report::RedactionProblem,
};

/// The subtypes of streams that are font programs.
const FONT_PROGRAMS: [&[u8]; 3] = [b"Type1C", b"CIDFontType0C", b"OpenType"];

/// Searches every object of a file.
pub(crate) struct ObjectSearch<'a> {
    /// What had to be removed.
    pub(crate) redaction: &'a Redaction,
    /// The file.
    pub(crate) document: &'a PdfDocument,
    /// Loads fonts.
    pub(crate) fonts: &'a FontSystem,
    /// The texts to remove as bytes.
    pub(crate) encoded: EncodedTexts,
    /// The texts from areas, unless they can stay elsewhere.
    pub(crate) covered: Vec<TextQuery>,
    /// The files that are attached, which are not searched.
    pub(crate) attached: BTreeSet<ObjectId>,
    /// What was found.
    pub(crate) findings: &'a mut RedactionFindings,
}

impl ObjectSearch<'_> {
    /// Searches all objects in the order of their numbers.
    pub(crate) fn run(&mut self) {
        let mut objects: Vec<_> = self.document.objects().source().map.iter().collect();
        objects.sort_by_key(|(number, _)| **number);
        for (number, object) in objects {
            let id = ObjectId::new(*number, 0);
            let checked = &mut self.findings.report.checked_objects;
            *checked = checked.saturating_add(1);
            self.check_values(id, object);
            if let ObjectVariant::Stream(stream) = object
                && !self.attached.contains(&id)
            {
                self.check_stream(id, stream);
            }
            self.check_content(id, object);
        }
    }

    /// Searches the strings and names in `value`, part of the object `id`.
    fn check_values(&mut self, id: ObjectId, value: &ObjectVariant) {
        match value {
            ObjectVariant::String(string) if value.is_name() => {
                self.check_name(id, string.as_bytes());
            }
            ObjectVariant::String(string) => self.check_string(id, string),
            ObjectVariant::Array(array) => {
                for element in array.iter() {
                    self.check_values(id, element);
                }
            }
            ObjectVariant::Dictionary(entries) => self.check_entries(id, entries),
            ObjectVariant::Stream(stream) => self.check_entries(id, &stream.dictionary),
            _ => {}
        }
    }

    /// Searches the keys and values of `entries`.
    fn check_entries(&mut self, id: ObjectId, entries: &Dictionary) {
        for (key, value) in entries.iter() {
            self.check_name(id, key);
            match value {
                ObjectVariant::Array(names) if key == b"Differences" => {
                    let others = names.iter().filter(|name| !is_known_glyph(name));
                    others.for_each(|name| self.check_values(id, name));
                }
                _ => self.check_values(id, value),
            }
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
    fn check_string(&mut self, id: ObjectId, string: &PdfString) {
        let bytes = string.as_bytes();
        let decoded = text_string::decode(bytes).ok();
        let markup = decoded.as_deref().map(MarkupText::new);
        let has = |query: &TextQuery| markup.as_ref().is_some_and(|text| text.has(query));
        if self.redaction.texts.iter().any(has) || self.encoded.are_in(bytes, false) {
            self.findings
                .add_problem(RedactionProblem::RemainingText(id));
        }
        if self.covered.iter().any(has) {
            self.findings
                .add_problem(RedactionProblem::RepeatedText(id));
        }
    }

    /// Searches the data of `stream`, as it is stored and decoded.
    fn check_stream(&mut self, id: ObjectId, stream: &StreamObject) {
        if !self.redaction.keeps_shared_content
            && !stream.data.is_empty()
            && self.findings.originals.contains(&stream.data)
        {
            self.findings
                .add_problem(RedactionProblem::SharedContent(id));
        }
        let kind: Option<PdfName> = self.document.objects().lenient(&stream.dictionary, b"Type");
        if kind.is_some_and(|kind| kind.as_bytes() == b"ObjStm") {
            // The objects in it are searched themselves, where names that can stay are known.
            return;
        }
        if self.has_subtype(&stream.dictionary, &[b"Image"]) {
            let images = &mut self.findings.report.unsearched_images;
            *images = images.saturating_add(1);
        }
        let is_in_data = self.encoded.are_in(&stream.data, true) || self.is_in_decoded(id, stream);
        if self.is_in_markup(id, stream) || is_in_data {
            self.findings
                .add_problem(RedactionProblem::RemainingText(id));
        }
    }

    /// Whether a text to remove is in the data of `stream` once it is decoded.
    fn is_in_decoded(&mut self, id: ObjectId, stream: &StreamObject) -> bool {
        if stream.filters_applied() {
            let is_binary = self.is_binary(&stream.dictionary);
            return self.encoded.are_in(&stream.data, is_binary);
        }
        let value = ObjectVariant::Stream(stream.clone());
        match self.document.objects().read::<ImagePayload>(&value) {
            Ok(
                ImagePayload::Samples(data)
                | ImagePayload::Dct { samples: data, .. }
                | ImagePayload::Jpx(data),
            ) => self.encoded.are_in(&data, true),
            Err(error) => {
                let reason = format!("stream {} is damaged: {error}", id.number);
                self.findings.add_unchecked(reason);
                false
            }
        }
    }

    /// Whether a text to remove is in `stream` when that is text, perhaps with markup. Reports
    /// texts from areas.
    fn is_in_markup(&mut self, id: ObjectId, stream: &StreamObject) -> bool {
        if !stream.filters_applied() || self.is_content(&stream.dictionary) {
            return false;
        }
        let Some(markup) = MarkupText::decode(&stream.data) else {
            return false;
        };
        if self.covered.iter().any(|query| markup.has(query)) {
            self.findings
                .add_problem(RedactionProblem::RepeatedText(id));
        }
        self.redaction.texts.iter().any(|query| markup.has(query))
    }

    /// Reads the content that the object `id` holds through its fonts and searches it.
    fn check_content(&mut self, id: ObjectId, object: &ObjectVariant) {
        if self.redaction.texts.is_empty() {
            return;
        }
        let streams = match self.content_of(object) {
            Ok(streams) if streams.is_empty() => return,
            Ok(streams) => streams,
            Err(error) => {
                let reason = format!("content {} is damaged: {error}", id.number);
                self.findings.add_unchecked(reason);
                return;
            }
        };
        let resources = match object {
            ObjectVariant::Dictionary(entries) => self.resources_of(entries),
            ObjectVariant::Stream(stream) => self.resources_of(&stream.dictionary),
            _ => return,
        };
        match resources {
            Ok(resources) => {
                for stream in streams {
                    self.check_drawn(id, &PageContent::read(stream, &resources, self.fonts));
                }
            }
            Err(error) => {
                let reason = format!("resources of {} are damaged: {error}", id.number);
                self.findings.add_unchecked(reason);
            }
        }
    }

    /// The content streams that `object` is or has, if it is a page, a font, a form or a pattern.
    fn content_of(&self, object: &ObjectVariant) -> ReadResult<Vec<ContentStream>> {
        let objects = self.document.objects();
        let entries = match object {
            ObjectVariant::Stream(stream) if self.is_content(&stream.dictionary) => {
                return Ok(vec![objects.read(object)?]);
            }
            ObjectVariant::Dictionary(entries) => entries,
            _ => return Ok(Vec::new()),
        };
        let kind: Option<PdfName> = objects.lenient(entries, b"Type");
        if kind.is_some_and(|kind| kind.as_bytes() == b"Page") {
            return Ok(objects.lenient(entries, b"Contents").into_iter().collect());
        }
        if !self.has_subtype(entries, &[b"Type3"]) {
            return Ok(Vec::new());
        }
        let procedures: Option<Dictionary> = objects.lenient(entries, b"CharProcs");
        let procedures = procedures.unwrap_or_default();
        let streams = procedures.iter();
        Ok(streams
            .filter_map(|(_, procedure)| objects.read(procedure).ok())
            .collect())
    }

    /// The resources that `entries` state.
    fn resources_of(&self, entries: &Dictionary) -> ReadResult<Resources> {
        let resources = self.document.objects().optional(entries, b"Resources")?;
        Ok(resources.unwrap_or_default())
    }

    /// Searches `content`, which the object `id` holds.
    fn check_drawn(&mut self, id: ObjectId, content: &PageContent) {
        let mut texts = self.redaction.texts.iter();
        let is_shown = texts.any(|query| !content.glyphs_showing(query).is_empty());
        let mut operators = content.stream.operators.iter();
        if is_shown || operators.any(|operator| self.is_in_operator(operator)) {
            self.findings
                .add_problem(RedactionProblem::RemainingText(id));
        }

        let unreadable = unreadable_glyphs(content);
        let count = &mut self.findings.report.unreadable_glyphs;
        *count = count.saturating_add(unreadable);
        if unreadable > 0 && !self.redaction.keeps_unreadable_text {
            self.findings.add_problem(RedactionProblem::UnreadableText {
                object: id,
                glyphs: unreadable,
            });
        }
    }

    /// Whether the codes that `operator` shows are one of the texts as they are, or the properties it
    /// gives marked content state one.
    fn is_in_operator(&self, operator: &Operator) -> bool {
        if let Some(items) = operator.shown_text() {
            let codes = items.iter().filter_map(|item| match item {
                PdfTextItem::Text(codes) => Some(codes.as_bytes()),
                PdfTextItem::Adjustment(_) => None,
            });
            return self
                .encoded
                .are_in(&codes.collect::<Vec<_>>().concat(), false);
        }
        let Operator::BeginMarkedContentWithProps(begin) = operator else {
            return false;
        };
        let Some(MarkedContentProperties::Inline(properties)) = begin.property_list() else {
            return false;
        };
        properties.iter().any(|(_, value)| match value {
            ObjectVariant::String(string) => {
                text_string::decode(string.as_bytes()).is_ok_and(|text| {
                    self.redaction
                        .texts
                        .iter()
                        .any(|query| query.occurs_in(&text))
                })
            }
            _ => false,
        })
    }

    /// Whether the stream with `entries` draws something: a form or a tiling pattern.
    fn is_content(&self, entries: &Dictionary) -> bool {
        self.has_subtype(entries, &[b"Form"]) || entries.get(b"PatternType").is_some()
    }

    /// Whether the stream with `entries` is a font program, a profile or samples, in which short
    /// texts occur by chance.
    fn is_binary(&self, entries: &Dictionary) -> bool {
        let has = |key: &[u8]| entries.get(key).is_some();
        has(b"Length1")
            || has(b"N")
            || has(b"BitsPerSample")
            || has(b"BitsPerCoordinate")
            || self.has_subtype(entries, &FONT_PROGRAMS)
    }

    /// Whether the subtype that `entries` state is one of `names`.
    fn has_subtype(&self, entries: &Dictionary, names: &[&[u8]]) -> bool {
        let subtype: Option<PdfName> = self.document.objects().lenient(entries, b"Subtype");
        subtype.is_some_and(|subtype| names.contains(&subtype.as_bytes()))
    }
}

/// Whether `name` is that of a glyph in every font.
fn is_known_glyph(name: &ObjectVariant) -> bool {
    match name {
        ObjectVariant::String(glyph) if name.is_name() => {
            glyph_name_to_unicode(glyph.as_bytes()).is_some()
        }
        _ => false,
    }
}

/// How many glyphs of `content` have an unknown meaning.
fn unreadable_glyphs(content: &PageContent) -> usize {
    let texts = content.objects.iter().filter_map(|object| object.text());
    let counts = texts.map(|text| {
        let glyphs = text.glyphs.iter();
        let unknown = glyphs.filter(|glyph| {
            let characters = glyph.unicode.as_slice();
            characters.is_empty() || characters.contains(&char::REPLACEMENT_CHARACTER)
        });
        // Text with a font that cannot be used has no glyphs at all.
        unknown.count().max(text.glyphs.is_empty().into())
    });
    counts.fold(0, usize::saturating_add)
}

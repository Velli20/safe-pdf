//! The text of a page, for searching it.

use std::{ops::Range, sync::Arc};

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_document::page::PdfPage;
use pdf_graphics::{geometry::Bounds, quad::Quad};
use pdf_resources::{form::FormXObject, resource::Resource, resources::Resources};
use pdf_text_engine::{FontSystem, MissingCharacters};

use crate::{
    content_interpreter::ContentInterpreter,
    content_place::ContentPlace,
    line_builder::LineBuilder,
    page_object::{PageObject, PageObjectId, PageObjectKind},
    text_line::{LineCharacter, TextLine},
    text_match::TextMatch,
    text_query::{Needle, TextQuery},
};

/// How deep forms are read within others, as when they are drawn.
const DEEPEST_FORM: usize = 40;
/// How many forms of a page are read. Nested ones can repeat each other without limit.
const MOST_FORMS: usize = 4096;
/// How many characters a match tells of the text on each side of it.
const CONTEXT_LENGTH: usize = 40;

/// The text of a page, including that in its form XObjects.
///
/// Text in hidden layers belongs to it. Text in annotations and form fields does not.
#[derive(Clone, Default)]
pub struct PageText {
    /// The text of the page itself, followed by that of the forms on it.
    parts: Vec<TextPart>,
}

impl PageText {
    /// Reads the text that `content`, the parsed content of `page`, shows. A page without content
    /// or a usable page box has none.
    ///
    /// Like drawing, this is best-effort: text with unusable fonts and damaged forms are left
    /// out, as are forms nested deeper or more often than real documents do.
    #[must_use]
    pub fn read(page: &PdfPage, content: Option<&ContentStream>, fonts: &FontSystem) -> Self {
        let (Some(content), Some((visible, _))) = (content, page.page_bounds(None)) else {
            return Self::default();
        };
        let resources = page.resources.clone().unwrap_or_default();
        let place = ContentPlace::within(visible);
        TextReader::new(fonts, None).read_all(content, &resources, &place)
    }

    /// Reads the text that `content`, that of the appearance of an annotation, shows with
    /// `resources`. Fonts they lack are taken from `fallback_fonts`. Positions are in the
    /// coordinates of the appearance.
    #[must_use]
    pub fn read_appearance(
        content: &ContentStream,
        resources: &Resources,
        fallback_fonts: Option<&Resources>,
        fonts: &FontSystem,
    ) -> Self {
        let place = ContentPlace::default();
        TextReader::new(fonts, fallback_fonts).read_all(content, resources, &place)
    }

    /// The characters that no available font can draw. Those of invisible text, such as the
    /// recognized text of a scan, are not among them, nor are those that the document does not
    /// name.
    #[must_use]
    pub fn missing_characters(&self) -> MissingCharacters {
        let mut missing = MissingCharacters::default();
        for object in self.parts.iter().flat_map(|part| &part.objects) {
            if let PageObjectKind::Text(text) = &object.kind {
                missing.extend(text.missing_characters());
            }
        }
        missing
    }

    /// Where `query` occurs, without overlaps, in drawing order; what is in forms comes after the
    /// rest. It is only found within lines, and not where it is outside the visible box of the
    /// page or of its form, or outside the bounds of the clip it is drawn in.
    ///
    /// Text is compared in the order it is drawn, which for text from right to left can be the
    /// reverse of how it is read. Vertical text is only found within one text object.
    ///
    /// Ligatures such as `\u{FB01}` are the same as the letters they stand for.
    #[must_use]
    pub fn find(&self, query: &TextQuery) -> Vec<TextMatch> {
        let needle = query.without_ligatures().needle();
        let parts = self.parts.iter();
        parts.flat_map(|part| part.find(&needle)).collect()
    }
}

/// The text of one content stream.
#[derive(Clone)]
struct TextPart {
    /// What the content stream paints.
    objects: Vec<PageObject>,
    /// The lines its text forms.
    lines: Vec<TextLine>,
}

impl TextPart {
    /// The matches that can be seen.
    fn find(&self, needle: &Needle) -> Vec<TextMatch> {
        let mut matches = Vec::new();
        for line in &self.lines {
            let found = needle.occurrences(line);
            matches.extend(
                found
                    .into_iter()
                    .filter_map(|range| self.found(line, range)),
            );
        }
        matches
    }

    /// Describes the characters `range` of `line`, unless they cannot be seen.
    fn found(&self, line: &TextLine, range: Range<usize>) -> Option<TextMatch> {
        let characters = line.characters.get(range.clone())?;
        let areas = self.areas(characters);
        if !areas.iter().any(|area| area.is_visible) {
            return None;
        }
        let before = range.start.saturating_sub(CONTEXT_LENGTH)..range.start;
        let after_end = range.end.saturating_add(CONTEXT_LENGTH);
        let after = range.end..after_end.min(line.characters.len());
        Some(TextMatch {
            text: line.text_in(range)?,
            before: line.text_in(before)?,
            after: line.text_in(after)?,
            quads: areas.into_iter().map(|area| area.quad).collect(),
        })
    }

    /// The areas of `characters`, one for each text object that shows some of them.
    fn areas(&self, characters: &[LineCharacter]) -> Vec<MatchArea> {
        let glyphs: Vec<_> = characters.iter().filter_map(|found| found.glyph).collect();
        let runs = glyphs.chunk_by(|glyph, next| glyph.object == next.object);
        runs.filter_map(|run| {
            let object = run.first()?.object;
            self.area(object, run.iter().map(|position| position.glyph))
        })
        .collect()
    }

    /// The area of `glyphs` of the text object `id`.
    fn area(&self, id: PageObjectId, glyphs: impl Iterator<Item = usize>) -> Option<MatchArea> {
        let object = self.objects.get(id.0)?;
        let PageObjectKind::Text(text) = &object.kind else {
            return None;
        };
        let cells = glyphs.filter_map(|glyph| text.glyphs.get(glyph).map(|glyph| glyph.cell));
        let cell = cells.reduce(|area, cell| area.union(&cell))?;
        let text_to_page = object.transform.post_concatenated(&text.start.matrix);
        let quad = Quad::from(cell).transformed(&text_to_page);
        // The bounds of the object are those of the part inside the clip.
        let seen = object
            .bounds
            .zip(quad.bounds())
            .and_then(|(visible, bounds)| visible.intersection(&bounds));
        Some(MatchArea {
            quad,
            is_visible: seen.is_some(),
        })
    }
}

/// The area of the part of a match that one text object shows.
struct MatchArea {
    /// The area in page space.
    quad: Quad,
    /// Whether some of it can be seen.
    is_visible: bool,
}

/// Collects the text of a page and its forms.
struct TextReader<'a> {
    /// Loads fonts and lays out text.
    fonts: &'a FontSystem,
    /// Where fonts are that the resources of the content lack.
    fallback_fonts: Option<&'a Resources>,
    /// What was read so far.
    parts: Vec<TextPart>,
    /// The forms around what is read now.
    open_forms: Vec<Arc<FormXObject>>,
    /// How many more forms are read.
    forms_left: usize,
}

impl<'a> TextReader<'a> {
    /// Starts without any text.
    fn new(fonts: &'a FontSystem, fallback_fonts: Option<&'a Resources>) -> Self {
        Self {
            fonts,
            fallback_fonts,
            parts: Vec::new(),
            open_forms: Vec::new(),
            forms_left: MOST_FORMS,
        }
    }

    /// Reads the text that `content` shows at `place`, including that in its forms.
    fn read_all(
        mut self,
        content: &ContentStream,
        resources: &Resources,
        place: &ContentPlace,
    ) -> PageText {
        self.read(&content.operators, resources, place);
        PageText { parts: self.parts }
    }

    /// Reads the text that `operators` show at `place`, and then that of the forms they paint.
    fn read(&mut self, operators: &[Operator], resources: &Resources, place: &ContentPlace) {
        let objects = ContentInterpreter::new(resources, self.fonts)
            .with_fallback_fonts(self.fallback_fonts)
            .starting_at(place)
            .interpret(operators);
        let forms: Vec<PageObject> = objects
            .iter()
            .filter(|object| matches!(object.kind, PageObjectKind::Form))
            .cloned()
            .collect();
        let lines = LineBuilder::build(&objects);
        let lines: Vec<_> = lines.into_iter().map(TextLine::without_ligatures).collect();
        if !lines.is_empty() {
            self.parts.push(TextPart { objects, lines });
        }
        for object in &forms {
            self.read_form(object, operators, resources, place);
        }
    }

    /// Reads the text of the form that `object`, one of those `operators` paint at `place`,
    /// stands for.
    fn read_form(
        &mut self,
        object: &PageObject,
        operators: &[Operator],
        resources: &Resources,
        place: &ContentPlace,
    ) {
        let Some(forms_left) = self.forms_left.checked_sub(1) else {
            return;
        };
        self.forms_left = forms_left;
        let Some(Operator::InvokeXObject { name }) = operators.get(object.operators.start) else {
            return;
        };
        let Some(resource) = resources.xobject(name) else {
            return;
        };
        let Resource::Form(form) = resource.as_ref() else {
            return;
        };
        let Ok(form) = form.get() else {
            return;
        };
        // Damaged forms can contain themselves. Like drawing, this does not follow them.
        let is_open = self.open_forms.iter().any(|open| Arc::ptr_eq(open, &form));
        if is_open || self.open_forms.len() >= DEEPEST_FORM {
            return;
        }
        let place = place.of_form(object, &form);
        if place.is_hidden() {
            return;
        }
        // A form without resources uses those of the content that paints it.
        let own = form.resources.as_ref().and_then(|own| own.get().ok());
        let resources = own.as_deref().unwrap_or(resources);
        self.open_forms.push(Arc::clone(&form));
        self.read(&form.content_stream.operators, resources, &place);
        self.open_forms.pop();
    }
}

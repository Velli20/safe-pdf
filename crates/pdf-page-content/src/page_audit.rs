//! What the content of a page lacks for readers that cannot see it.

use pdf_content_stream::ContentStream;
use pdf_document::page::PdfPage;
use pdf_font::font::FontSource;
use pdf_graphics::rect::Rect;
use pdf_structure::{DocumentStructure, StructureElementId};
use pdf_text_engine::FontSystem;

use crate::{
    content_parts::PartReader,
    content_place::ContentPlace,
    page_object::{PageObject, PageObjectKind},
    reading_objects::{Membership, ObjectCollector},
    text_object::{TextFont, TextObject},
};

/// Characters that say nothing about the glyph they are given for.
const MEANINGLESS: [char; 3] = ['\0', '\u{FEFF}', '\u{FFFE}'];

/// Something that is wrong with the content of a page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContentFlaw {
    /// What is wrong.
    pub kind: ContentFlawKind,
    /// Where it can be seen; `None` when it is hidden or outside of the page.
    pub bounds: Option<Rect>,
}

/// What is wrong with the content of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentFlawKind {
    /// It neither belongs to a structure element nor is an artifact.
    Untagged,
    /// Tagged content and an artifact contain each other.
    MisnestedArtifact,
    /// The font of visible text is not in the document, so that it can look different elsewhere.
    UnembeddedFont,
    /// The document does not say what a glyph stands for.
    UnmappedGlyph,
    /// The font has no glyph for a character.
    MissingGlyph,
}

/// The flaws and places of the content of a page, including that of its forms.
///
/// Objects that follow each other with the same flaw are listed as one.
#[derive(Debug, Clone, Default)]
pub struct PageAudit {
    /// The flaws, in drawing order for each kind.
    pub flaws: Vec<ContentFlaw>,
    /// Where the content of structure elements is, in drawing order.
    pub tagged: Vec<TaggedArea>,
}

/// Where part of the content of a structure element is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaggedArea {
    /// The element.
    pub element: StructureElementId,
    /// The extent; `None` when it cannot be seen.
    pub bounds: Option<Rect>,
}

/// Collects the flaws of one kind.
struct FlawRun {
    /// The kind.
    kind: ContentFlawKind,
    /// The flaw that the last object has.
    open: Option<ContentFlaw>,
}

impl PageAudit {
    /// Examines `content`, the parsed content of `page`, by the tags in `structure`, that of its
    /// document. Like drawing, this is best-effort: damaged forms are left out.
    #[must_use]
    pub fn read(
        page: &PdfPage,
        content: Option<&ContentStream>,
        structure: &DocumentStructure,
        fonts: &FontSystem,
    ) -> Self {
        let (Some(content), Some(visible)) = (content, page.page_bounds(None)) else {
            return Self::default();
        };
        let resources = page.resources.clone().unwrap_or_default();
        let place = ContentPlace::within(*visible.bounds());
        let parts = PartReader::new(fonts, None).read_all(&content.operators, &resources, &place);
        let collector = ObjectCollector::new(parts, page.object_id, structure);

        let mut flaws = Vec::new();
        for kind in ContentFlawKind::ALL {
            let mut run = FlawRun { kind, open: None };
            for (part, object) in collector.painted_objects() {
                let is_flawed = match object.text() {
                    Some(text) => text.has_flaw(kind),
                    None => false,
                } || match kind {
                    ContentFlawKind::Untagged => {
                        matches!(collector.membership(part, object.mark), Membership::Unknown)
                    }
                    ContentFlawKind::MisnestedArtifact => collector.is_misnested(part, object.mark),
                    _ => false,
                };
                run.visit(object, is_flawed, &mut flaws);
            }
            flaws.extend(run.open);
        }
        let tagged = collector.painted_objects().filter_map(|(part, object)| {
            let Membership::Element(tagged) = collector.membership(part, object.mark) else {
                return None;
            };
            Some(TaggedArea {
                element: tagged.element,
                bounds: object.bounds,
            })
        });
        Self {
            tagged: tagged.collect(),
            flaws,
        }
    }
}

impl ContentFlawKind {
    /// Every kind.
    const ALL: [Self; 5] = [
        Self::Untagged,
        Self::MisnestedArtifact,
        Self::UnembeddedFont,
        Self::UnmappedGlyph,
        Self::MissingGlyph,
    ];
}

impl FlawRun {
    /// Continues with `object`. A flaw that ends before it is added to `flaws`.
    fn visit(&mut self, object: &PageObject, is_flawed: bool, flaws: &mut Vec<ContentFlaw>) {
        if !is_flawed {
            flaws.extend(self.open.take());
            return;
        }
        let bounds = match self.open.and_then(|open| open.bounds) {
            Some(open) => Some(object.bounds.map_or(open, |bounds| open.union(&bounds))),
            None => object.bounds,
        };
        self.open = Some(ContentFlaw {
            kind: self.kind,
            bounds,
        });
    }
}

impl ObjectCollector<'_> {
    /// Whether content in the marked content `mark` of the content stream `part` is both in an
    /// artifact and in content that an element refers to.
    fn is_misnested(&self, part: usize, mark: Option<usize>) -> bool {
        if !self.marks(part, mark).any(|mark| mark.is_artifact) {
            return false;
        }
        let mut tagged = self.marks(part, mark).filter(|mark| !mark.is_artifact);
        tagged.any(|mark| {
            let identifier = mark.entries.identifier;
            identifier.is_some_and(|identifier| self.tagged(part, identifier).is_some())
        })
    }
}

impl TextObject {
    /// Whether the text has a flaw of the kind `kind`, as far as its font and glyphs tell.
    fn has_flaw(&self, kind: ContentFlawKind) -> bool {
        let is_painted = self.rendering_mode.paint_mode().is_some();
        match kind {
            ContentFlawKind::Untagged | ContentFlawKind::MisnestedArtifact => false,
            ContentFlawKind::UnembeddedFont => {
                is_painted && self.font.as_ref().is_none_or(|font| !font.is_embedded())
            }
            ContentFlawKind::UnmappedGlyph => self.glyphs.iter().any(|glyph| {
                let characters = glyph.unicode.as_slice();
                characters.is_empty() || characters.iter().any(|one| MEANINGLESS.contains(one))
            }),
            ContentFlawKind::MissingGlyph => is_painted && self.missing_characters().count() > 0,
        }
    }
}

impl TextFont {
    /// Whether the document holds the glyphs of the font.
    #[must_use]
    pub fn is_embedded(&self) -> bool {
        let spec = self.handle.spec();
        spec.is_type3() || matches!(spec.source(), Some(FontSource::Memory { .. }))
    }
}

impl PageObject {
    /// Whether it is a form.
    pub(crate) fn is_form(&self) -> bool {
        matches!(self.kind, PageObjectKind::Form)
    }
}

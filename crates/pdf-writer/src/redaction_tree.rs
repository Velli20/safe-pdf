//! Content streams with those that they draw.

use std::collections::BTreeMap;

use bytes::Bytes;
use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::{
    color_operators::ColorOperands, variants::PdfOperatorVariant as Operator,
};
use pdf_document_edit::edited_objects::EditedObjects;
use pdf_graphics::{rect::Rect, transform::Transform};
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};
use pdf_page_content::{ColorSource, PageContent, PageObject, PageObjectId, PageObjectKind};
use pdf_resources::{form::FormXObject, resources::Resources};
use pdf_text_engine::FontSystem;

use crate::{
    error::WriteResult,
    page_editor::PageEntries,
    redaction_findings::RedactionFindings,
    redaction_report::RedactionProblem,
    resource_builder::{ResourceBuilder, ResourceCategory},
};

/// How deeply content can be nested.
const DEEPEST: usize = 24;
/// How many content streams a page can draw, counting each use.
const MOST_DRAWN: usize = 20_000;
/// The extent of content that nothing is known to restrict, far beyond that of any page.
const UNBOUNDED: Rect = Rect {
    left: -1e6,
    top: -1e6,
    right: 1e6,
    bottom: 1e6,
};

/// A content stream with those that it draws.
pub(crate) struct DrawnNode {
    /// The object of the page or stream.
    pub(crate) object: ObjectId,
    /// Its entries.
    pub(crate) entries: Dictionary,
    /// The data of the streams that hold its operators.
    pub(crate) data: Vec<Bytes>,
    /// What it draws.
    pub(crate) content: PageContent,
    /// What it uses, including inherited resources.
    pub(crate) resources: ResourceBuilder,
    /// Whether the resources are its own, not those of the content around it.
    pub(crate) has_own_resources: bool,
    /// The streams that it draws, by the operator that does so.
    pub(crate) parts: BTreeMap<usize, DrawnPart>,
}

/// A content stream that another one draws.
pub(crate) struct DrawnPart {
    /// How it is drawn.
    pub(crate) kind: PartKind,
    /// The stream.
    pub(crate) node: DrawnNode,
}

/// How a content stream is drawn by another one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PartKind {
    /// As a form XObject.
    Form,
    /// As the soft mask of a graphics state.
    SoftMask,
    /// As the cell of a tiling pattern, which is repeated in places that are not tracked.
    Pattern,
}

/// A content stream that an operator draws or selects.
struct FoundPart {
    /// How it is drawn.
    kind: PartKind,
    /// The stream.
    object: ObjectId,
}

/// A content stream to read, with where it is drawn.
struct PartSource<'a> {
    /// How it is drawn.
    kind: PartKind,
    /// The stream.
    object: ObjectId,
    /// What draws it, for its position.
    drawn_by: &'a PageObject,
}

/// Reads content streams with all that they draw.
pub(crate) struct TreeReader<'a> {
    /// Reads objects.
    reader: ObjectReader<EditedObjects<'a>>,
    /// Loads fonts.
    fonts: &'a FontSystem,
    /// How many streams have been read.
    count: usize,
    /// What was found, which gets those that are nested too deeply, or drawn too often.
    findings: &'a mut RedactionFindings,
}

impl<'a> TreeReader<'a> {
    /// Reads from `objects`.
    pub(crate) fn new(
        objects: EditedObjects<'a>,
        fonts: &'a FontSystem,
        findings: &'a mut RedactionFindings,
    ) -> Self {
        Self {
            reader: objects.reader(),
            fonts,
            count: 0,
            findings,
        }
    }

    /// Reads what a page draws.
    ///
    /// # Errors
    /// Fails when something it draws cannot be read.
    pub(crate) fn read_page(mut self, page: PageEntries) -> WriteResult<DrawnNode> {
        let stream: Option<ContentStream> = self.reader.optional(&page.entries, b"Contents")?;
        let resources: Resources = self.reader.read(&page.resources.dictionary())?;
        let content = PageContent::read(stream.unwrap_or_default(), &resources, self.fonts);
        let mut node = DrawnNode {
            object: page.object,
            data: self.contents(&page.entries)?,
            entries: page.entries,
            content,
            resources: page.resources,
            has_own_resources: true,
            parts: BTreeMap::new(),
        };
        self.read_parts(&mut node, 0)?;
        Ok(node)
    }

    /// The data of the contents of the page with `entries`, a stream or several.
    fn contents(&self, entries: &Dictionary) -> WriteResult<Vec<Bytes>> {
        let Some(contents) = entries.get(b"Contents") else {
            return Ok(Vec::new());
        };
        if let Ok(stream) = self.reader.read::<StreamObject>(contents) {
            return Ok(vec![stream.data]);
        }
        let streams: Option<Vec<StreamObject>> = self.reader.optional(entries, b"Contents")?;
        let streams = streams.into_iter().flatten();
        Ok(streams.map(|stream| stream.data).collect())
    }

    /// Reads what the form `object` draws where nothing is known about its position, as for the
    /// appearance of an annotation.
    ///
    /// # Errors
    /// Fails when it is not a form, or something it draws cannot be read.
    pub(crate) fn read_appearance(mut self, object: ObjectId) -> WriteResult<DrawnNode> {
        let around = DrawnNode {
            object,
            entries: Dictionary::default(),
            data: Vec::new(),
            content: PageContent::default(),
            resources: ResourceBuilder::default(),
            has_own_resources: true,
            parts: BTreeMap::new(),
        };
        let source = PartSource {
            kind: PartKind::Form,
            object,
            drawn_by: &placed_object(0, Transform::identity()),
        };
        self.read_part(&around, &source, 0)
    }

    /// Reads the streams that `node` draws, which is `depth` levels deep.
    fn read_parts(&mut self, node: &mut DrawnNode, depth: usize) -> WriteResult<()> {
        let mut transforms = vec![node.content.place.transform];
        let mut parts = BTreeMap::new();
        let painted: BTreeMap<usize, &PageObject> = node
            .content
            .objects
            .iter()
            .map(|object| (object.operators.start, object))
            .collect();
        for (index, operator) in node.content.stream.operators.iter().enumerate() {
            let current = transforms.last().copied().unwrap_or_default();
            match operator {
                Operator::SaveGraphicsState => transforms.push(current),
                Operator::RestoreGraphicsState if transforms.len() > 1 => {
                    transforms.pop();
                }
                Operator::ConcatMatrix { matrix } => {
                    if let Some(transform) = transforms.last_mut() {
                        transform.post_concat(matrix);
                    }
                }
                _ => {}
            }
            let placed = placed_object(index, current);
            let Some(FoundPart { kind, object }) = self.part_of(node, index, operator, &painted)
            else {
                continue;
            };
            let source = PartSource {
                kind,
                object,
                drawn_by: painted.get(&index).copied().unwrap_or(&placed),
            };
            self.count = self.count.saturating_add(1);
            if depth >= DEEPEST || self.count > MOST_DRAWN {
                let problem = RedactionProblem::NestedContent(object);
                self.findings.add_problem(problem);
                continue;
            }
            let part = self.read_part(node, &source, depth.saturating_add(1))?;
            parts.insert(index, DrawnPart { kind, node: part });
        }
        node.parts = parts;
        Ok(())
    }

    /// The stream that `operator` draws or selects, and how; `None` when it does neither.
    fn part_of(
        &self,
        node: &DrawnNode,
        index: usize,
        operator: &Operator,
        painted: &BTreeMap<usize, &PageObject>,
    ) -> Option<FoundPart> {
        let named = |category, name| node.resources.get(category, name);
        let (kind, object) = match operator {
            Operator::InvokeXObject { name } => {
                let PageObjectKind::Form = painted.get(&index)?.kind else {
                    return None;
                };
                let ObjectVariant::Reference(form) = named(ResourceCategory::XObject, name)? else {
                    return None;
                };
                (PartKind::Form, *form)
            }
            Operator::SetGraphicsStateFromDict { dict_name } => {
                let state = named(ResourceCategory::GraphicsState, dict_name)?;
                let state: Dictionary = self.reader.read(state).ok()?;
                let mask: Dictionary = self.reader.lenient(&state, b"SMask")?;
                (PartKind::SoftMask, mask.reference(b"G")?)
            }
            Operator::SetStrokingColor(color) | Operator::SetNonStrokingColor(color) => {
                (PartKind::Pattern, self.tiling_pattern(node, color)?)
            }
            _ => return None,
        };
        Some(FoundPart { kind, object })
    }

    /// The tiling pattern that `color` selects, if it does.
    fn tiling_pattern(&self, node: &DrawnNode, color: &ColorOperands) -> Option<ObjectId> {
        let name = color.pattern.as_ref()?;
        let pattern = node.resources.get(ResourceCategory::Pattern, name)?;
        let ObjectVariant::Reference(object) = pattern else {
            return None;
        };
        let StreamObject {
            dictionary: entries,
            ..
        } = self.reader.read_indirect(*object).ok()?;
        let kind: i64 = self.reader.lenient(&entries, b"PatternType")?;
        (kind == 1).then_some(*object)
    }

    /// Reads the stream `source`, which `around` draws, and what it draws itself.
    fn read_part(
        &mut self,
        around: &DrawnNode,
        source: &PartSource<'_>,
        depth: usize,
    ) -> WriteResult<DrawnNode> {
        let StreamObject {
            dictionary: entries,
            data,
            ..
        } = self.reader.read_indirect(source.object)?;
        let own: Option<ResourceBuilder> = self.reader.optional(&entries, b"Resources")?;
        let has_own_resources = own.is_some();
        let resources = own.unwrap_or_else(|| around.resources.clone());
        let used: Resources = self.reader.read(&resources.dictionary())?;
        let content = if source.kind == PartKind::Pattern {
            let stream = self.reader.read_indirect(source.object)?;
            PageContent::read(stream, &used, self.fonts)
        } else {
            let form: FormXObject = self.reader.read_indirect(source.object)?;
            around
                .content
                .read_form(source.drawn_by, form, &used, self.fonts)
        };
        let mut node = DrawnNode {
            object: source.object,
            entries,
            data: vec![data],
            content,
            resources,
            has_own_resources,
            parts: BTreeMap::new(),
        };
        self.read_parts(&mut node, depth)?;
        Ok(node)
    }
}

/// Stands for what the operator `index` draws, in the user space that `transform` maps to page
/// space.
fn placed_object(index: usize, transform: Transform) -> PageObject {
    PageObject {
        id: PageObjectId(usize::MAX),
        kind: PageObjectKind::Form,
        operators: index..index.saturating_add(1),
        bounds: Some(UNBOUNDED),
        clip: None,
        transform,
        scope: None,
        mark: None,
        fill: ColorSource::default(),
        stroke: ColorSource::default(),
    }
}

//! Objects of a page that were copied to be drawn elsewhere.

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::{PaintMode, rect::Rect, transform::Transform};
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, dictionary::Dictionary,
    object_id::ObjectId, pdf_name::PdfName,
};
use pdf_page_content::{ColorSource, PageContent, PageObject, PageObjectId, PageObjectKind};
use pdf_text_engine::FontSystem;

use crate::{
    content_builder::ContentBuilder,
    content_sections::ContentSections,
    drawing_order::ObjectArranger,
    edited_document::EditedDocument,
    error::{WriteError, WriteResult},
    form_editor::DrawnObjects,
    named_resource::NamedResource,
    object_changes::{ObjectChanges, ObjectCopy},
    object_edit::ObjectEdit,
    object_relocation::ObjectRelocation,
    object_writer::ObjectWriter,
    resource_builder::{ResourceBuilder, ResourceCategory},
    text_rewriter::RewriteContext,
};

/// The bounds of objects that can be seen anywhere, within what viewers support.
const UNKNOWN_BOUNDS: Rect = Rect {
    left: -14_400.0,
    top: -14_400.0,
    right: 14_400.0,
    bottom: 14_400.0,
};
/// How far objects can at least reach out of their known bounds, as italic glyphs and mitered
/// corners do.
const OVERHANG: f32 = 36.0;

/// Objects of a page or form XObject, as they looked when they were copied with
/// [`DocumentEditor::copy_objects`](crate::DocumentEditor::copy_objects).
///
/// They can be pasted any number of times, also into other documents and after the original
/// changed. They share the objects of the document they are from, which therefore stays in memory.
#[derive(Clone)]
pub struct CopiedObjects {
    /// Draws them in page space, in the graphics state a page starts with.
    pub(crate) operators: Vec<PdfOperatorVariant>,
    /// What the operators name, and the color spaces that stand for those of devices. All
    /// resources of the content they are from when `lends_resources`.
    pub(crate) resources: ResourceBuilder,
    /// Whether something they draw finds its resources in those of the content around it, so that
    /// the names have to stay.
    pub(crate) lends_resources: bool,
    /// Whether one of them is a form XObject.
    pub(crate) has_form: bool,
    /// The document they are from, as it was then.
    pub(crate) source: EditedDocument,
    /// Its pages.
    pub(crate) pages: Vec<ObjectId>,
    /// Encloses the visible part of them, in page space.
    pub(crate) bounds: Rect,
}

impl CopiedObjects {
    /// Copies the objects `ids` that `drawn` holds. It is that of a page or form of `source`,
    /// which has the pages `pages`.
    ///
    /// # Errors
    /// Fails when there is no such object, or one cannot be drawn elsewhere and look the same.
    pub(crate) fn new(
        drawn: DrawnObjects,
        ids: &[PageObjectId],
        mut source: EditedDocument,
        pages: Vec<ObjectId>,
        fonts: &FontSystem,
    ) -> WriteResult<Self> {
        let DrawnObjects {
            content,
            mut resources,
        } = drawn;
        let operators = &content.stream.operators;
        let sections = ContentSections::read(operators, &resources, &source.reader());
        let arranger = ObjectArranger::new(&content, &sections, ids)?;
        arranger.check_copyable()?;
        for object in &arranger.objects {
            check_own_colors(&content, object)?;
        }
        let bounds = visible_bounds(&arranger.objects);
        let mut objects = arranger.objects.iter();
        let has_form = objects.any(|object| matches!(object.kind, PageObjectKind::Form));
        let copies = arranger.ids.into_iter().map(|object| ObjectCopy {
            object,
            edit: ObjectEdit::default(),
        });
        let mut changes = ObjectChanges::default();
        changes.copies.extend(copies);

        let context = RewriteContext {
            assets: &mut source.assets,
            resources: &mut resources,
            fonts,
        };
        let mut writer = ObjectWriter::new(&content.stream, context);
        let copies =
            ObjectRelocation::new(&content, &sections, &changes)?.draw_copies(&mut writer)?;
        let mut drawing = ContentBuilder::default();
        let place = content.place.transform;
        if place != Transform::identity() {
            drawing.push(PdfOperatorVariant::ConcatMatrix { matrix: place });
        }
        drawing.extend_from_slice(copies.operators());
        let mut operators = drawing.operators().to_vec();
        let used = resources.keep_used(&mut operators);
        let lends_resources = used.lends_resources(&source);
        Ok(Self {
            operators,
            resources: if lends_resources { resources } else { used },
            lends_resources,
            has_form,
            source,
            pages,
            bounds,
        })
    }
}

/// Encloses what can be seen of `objects`.
fn visible_bounds(objects: &[&PageObject]) -> Rect {
    let bounds: Option<Vec<Rect>> = objects.iter().map(|object| object.bounds).collect();
    let bounds = bounds.unwrap_or_default().into_iter();
    bounds
        .reduce(|bounds, other| bounds.union(&other))
        .map_or(UNKNOWN_BOUNDS, |bounds| {
            // Glyphs reach further the larger they are.
            bounds.inset(-OVERHANG.max(bounds.height()))
        })
}

/// Fails when `object` of `content` is painted in a color that was set outside of the form it is
/// in, and so is not known.
fn check_own_colors(content: &PageContent, object: &PageObject) -> WriteResult<()> {
    let is_inherited = |source: ColorSource| source.space.is_none() && !content.place.starts_black;
    let mode = object.kind.paint_mode();
    let fills = mode.is_some_and(PaintMode::fills);
    let strokes = mode.is_some_and(PaintMode::strokes);
    if (fills && is_inherited(object.fill)) || (strokes && is_inherited(object.stroke)) {
        return Err(WriteError::UneditableObject(
            "its color is set outside of the form",
        ));
    }
    Ok(())
}

/// The entries that tell whether an object draws with the resources of the content around it.
struct ResourceKind {
    /// Its `/Subtype`.
    subtype: Option<PdfName>,
    /// Whether it has `/Resources`.
    has_resources: bool,
}

impl FromPdfObject for ResourceKind {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let mut entries = context.entries()?;
        Ok(Self {
            subtype: entries.lenient(b"Subtype"),
            has_resources: entries.lenient::<Dictionary>(b"Resources").is_some(),
        })
    }
}

impl ResourceBuilder {
    /// The resources that `operators` name, and the color spaces that stand for those of devices.
    /// Operators whose resource is missing have no effect and are removed.
    fn keep_used(&self, operators: &mut Vec<PdfOperatorVariant>) -> Self {
        let mut used = self.default_color_spaces();
        operators.retain_mut(|operator| {
            let Some(NamedResource { category, name }) = NamedResource::of(operator) else {
                return true;
            };
            if let Some(resource) = self.get(category, name) {
                used.insert(category, name.clone(), resource.clone());
                return true;
            }
            let PdfOperatorVariant::BeginMarkedContentWithProps(begin) = operator else {
                return false;
            };
            // What ends it stays.
            let tag = PdfName::from_bytes(begin.tag());
            *operator = PdfOperatorVariant::BeginMarkedContent { tag };
            true
        });
        used
    }

    /// Whether a form or Type 3 font among these, which are of `document`, has no resources of its
    /// own.
    fn lends_resources(&self, document: &EditedDocument) -> bool {
        let reader = document.reader();
        let borrows = |category, subtype: &[u8]| {
            self.of_category(category).any(|resource| {
                reader.read(resource).is_ok_and(|kind: ResourceKind| {
                    let own = kind.subtype.as_ref().map(PdfName::as_bytes);
                    own == Some(subtype) && !kind.has_resources
                })
            })
        };
        borrows(ResourceCategory::XObject, b"Form") || borrows(ResourceCategory::Font, b"Type3")
    }
}

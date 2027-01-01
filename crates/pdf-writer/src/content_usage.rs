//! What the content of all pages uses, and how large it draws images.

use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::{Size, transform::Transform};
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ReadResult, dictionary::Dictionary,
    object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName,
};

use crate::{
    edited_document::EditedDocument,
    error::WriteResult,
    page_editor::PageEditor,
    reachable_objects::ReachableObjects,
    resource_builder::{ResourceBuilder, ResourceCategory, UsedResources},
};

/// How deep forms in forms are followed.
const MAX_DEPTH: usize = 24;
/// How many external objects are followed in a document, counting each use.
const MAX_DRAWS: usize = 200_000;

/// The entries of the catalog that lead to pages, or only describe what they draw.
const UNDRAWN_ENTRIES: [&[u8]; 2] = [b"Pages", b"StructTreeRoot"];
/// The entries of pages that are read as content, or lead to other pages.
const CONTENT_ENTRIES: [&[u8]; 3] = [b"Contents", b"Resources", b"Parent"];

/// What the content of all pages uses.
pub(crate) struct ContentUsage {
    /// The images that only page content and the forms in it draw, with the largest size in points
    /// that each is drawn at.
    pub(crate) images: BTreeMap<ObjectId, Size>,
    /// The forms that the pages draw.
    pub(crate) forms: BTreeSet<ObjectId>,
    /// The objects that the content names, except for those in `others`.
    named: BTreeSet<ObjectId>,
    /// The objects that anything else leads to, such as annotations, fonts and patterns.
    others: BTreeSet<ObjectId>,
}

/// Collects [`ContentUsage`].
struct UsageCollector<'a> {
    /// The document.
    document: &'a EditedDocument,
    /// What is found.
    others: ReachableObjects<'a>,
    /// The images drawn, with the largest size of each.
    images: BTreeMap<ObjectId, Size>,
    /// The external objects read so far.
    external: BTreeMap<ObjectId, Rc<ExternalObject>>,
    /// The objects that content names.
    named: BTreeSet<ObjectId>,
    /// The external objects that can still be followed.
    remaining: usize,
}

/// What an external object draws.
enum ExternalObject {
    /// An image.
    Image,
    /// Other content.
    Form {
        /// Maps its coordinates to those of the content around it.
        matrix: Transform,
        /// Its own resources.
        resources: Option<ResourceBuilder>,
        /// Its operators.
        content: ContentStream,
    },
    /// Nothing that is known.
    Unknown,
}

/// Content that is followed.
#[derive(Clone, Copy)]
struct DrawnContentRef<'a> {
    /// Its operators.
    operators: &'a [PdfOperatorVariant],
    /// The resources they name.
    resources: &'a ResourceBuilder,
    /// Maps its coordinates to points on the page.
    transform: Transform,
    /// How many forms it is in.
    depth: usize,
}

/// Why the usage is not known. It is the same as if everything was used.
struct UsageUnknown;

impl FromPdfObject for ExternalObject {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let mut dictionary = context.reborrow();
        let mut entries = dictionary.entries()?;
        let subtype: Option<PdfName> = entries.lenient(b"Subtype");
        match subtype.as_ref().map(PdfName::as_bytes) {
            Some(b"Image") => Ok(Self::Image),
            Some(b"Form") => Ok(Self::Form {
                matrix: entries.lenient(b"Matrix").unwrap_or_default(),
                resources: entries.optional(b"Resources")?,
                content: context.decode()?,
            }),
            _ => Ok(Self::Unknown),
        }
    }
}

impl ContentUsage {
    /// Finds what the pages of `editor` use. `None` when that cannot be told for certain, since
    /// something cannot be read, draws with the resources of other content or is nested too deeply.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn read(editor: &PageEditor<'_>) -> WriteResult<Option<Self>> {
        let pages = editor.tree.pages();
        let objects = editor.document.objects();
        let listed = pages.iter().copied().collect();
        let mut collector = UsageCollector {
            document: editor.document,
            others: ReachableObjects::new(objects, listed),
            images: BTreeMap::new(),
            external: BTreeMap::new(),
            named: BTreeSet::new(),
            remaining: MAX_DRAWS,
        };
        collector.add_entries(&editor.document.catalog()?, &UNDRAWN_ENTRIES);
        for index in 0..pages.len() {
            if collector.add_page(editor, index).is_err() {
                return Ok(None);
            }
        }
        Ok(collector.finish())
    }

    /// Whether anything uses the object `id`.
    pub(crate) fn is_used(&self, id: ObjectId) -> bool {
        self.named.contains(&id) || self.is_used_elsewhere(id)
    }

    /// Whether anything but page content and the forms in it leads to the object `id`.
    pub(crate) fn is_used_elsewhere(&self, id: ObjectId) -> bool {
        self.others.contains(&id)
    }
}

impl UsageCollector<'_> {
    /// Adds what `entries` lead to, except for those with the keys `left_out`.
    fn add_entries(&mut self, entries: &Dictionary, left_out: &[&[u8]]) {
        for (_, value) in entries.iter().filter(|(key, _)| !left_out.contains(key)) {
            self.others.add(value);
        }
    }

    /// Adds what the page at `index` uses.
    fn add_page(&mut self, editor: &PageEditor<'_>, index: usize) -> Result<(), UsageUnknown> {
        let page = editor.entries(index).map_err(|_| UsageUnknown)?;
        self.add_entries(&page.entries, &CONTENT_ENTRIES);
        let reader = self.document.reader();
        let content: Option<ContentStream> = reader
            .optional(&page.entries, b"Contents")
            .map_err(|_| UsageUnknown)?;
        let content = content.unwrap_or_default();
        // The unit of page coordinates, in points.
        let unit: f32 = reader.lenient(&page.entries, b"UserUnit").unwrap_or(1.0);
        self.add_names(&content.operators, &page.resources);
        self.follow(DrawnContentRef {
            operators: &content.operators,
            resources: &page.resources,
            transform: Transform::from_scale(unit, unit),
            depth: 0,
        })
    }

    /// Adds the resources that `operators` name among `resources`.
    fn add_names(&mut self, operators: &[PdfOperatorVariant], resources: &ResourceBuilder) {
        for (category, name) in UsedResources::of(operators).iter() {
            let Some(resource) = resources.get(category, name) else {
                continue;
            };
            if category != ResourceCategory::XObject {
                self.others.add(resource);
            } else if let ObjectVariant::Reference(id) = resource {
                self.named.insert(*id);
            }
        }
    }

    /// Finds the images that `content` draws, also in forms.
    fn follow(&mut self, content: DrawnContentRef<'_>) -> Result<(), UsageUnknown> {
        let mut transform = content.transform;
        let mut saved = Vec::new();
        for operator in content.operators {
            match operator {
                PdfOperatorVariant::SaveGraphicsState => saved.push(transform),
                PdfOperatorVariant::RestoreGraphicsState => {
                    transform = saved.pop().unwrap_or(transform);
                }
                PdfOperatorVariant::ConcatMatrix { matrix } => {
                    transform.post_concat(matrix);
                }
                PdfOperatorVariant::InvokeXObject { name } => {
                    let named = content.resources.get(ResourceCategory::XObject, name);
                    if let Some(ObjectVariant::Reference(id)) = named {
                        self.draw(
                            *id,
                            DrawnContentRef {
                                transform,
                                ..content
                            },
                        )?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Adds the external object `id`, which is drawn by content in the state `around`.
    fn draw(&mut self, id: ObjectId, around: DrawnContentRef<'_>) -> Result<(), UsageUnknown> {
        self.remaining = self.remaining.checked_sub(1).ok_or(UsageUnknown)?;
        let external = self.external(id)?;
        let (matrix, own_resources, content) = match &*external {
            ExternalObject::Image => {
                let size = around.transform.axis_scales();
                let largest = self.images.entry(id).or_insert(size);
                *largest = Size::new(
                    largest.width.max(size.width),
                    largest.height.max(size.height),
                );
                return Ok(());
            }
            ExternalObject::Form {
                matrix,
                resources,
                content,
            } => (matrix, resources, content),
            ExternalObject::Unknown => return Ok(()),
        };
        let depth = around.depth.saturating_add(1);
        if depth > MAX_DEPTH {
            return Err(UsageUnknown);
        }
        if own_resources.is_none() {
            self.add_names(&content.operators, around.resources);
        }
        let mut transform = around.transform;
        transform.post_concat(matrix);
        self.follow(DrawnContentRef {
            operators: &content.operators,
            resources: own_resources.as_ref().unwrap_or(around.resources),
            transform,
            depth,
        })
    }

    /// Reads the external object `id`, once.
    fn external(&mut self, id: ObjectId) -> Result<Rc<ExternalObject>, UsageUnknown> {
        if let Some(known) = self.external.get(&id) {
            return Ok(Rc::clone(known));
        }
        let reader = self.document.reader();
        let external: ExternalObject = reader.read_indirect(id).map_err(|_| UsageUnknown)?;
        if let ExternalObject::Form {
            resources: Some(resources),
            content,
            ..
        } = &external
        {
            self.add_names(&content.operators, resources);
        }
        let external = Rc::new(external);
        self.external.insert(id, Rc::clone(&external));
        Ok(external)
    }

    /// What was found, unless something uses resources that it does not have.
    fn finish(self) -> Option<ContentUsage> {
        if self.others.borrows_resources() {
            return None;
        }
        let forms = self.external.iter();
        let forms =
            forms.filter(|(_, external)| matches!(***external, ExternalObject::Form { .. }));
        let forms = forms.map(|(id, _)| *id).collect();
        let others = self.others;
        let mut images = self.images;
        images.retain(|id, _| !others.contains(*id));
        Some(ContentUsage {
            images,
            forms,
            named: self.named,
            others: others.into_found(),
        })
    }
}

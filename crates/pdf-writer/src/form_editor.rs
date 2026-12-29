//! Changes to what form XObjects draw.

use std::mem;

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_graphics::QuarterTurn;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};
use pdf_object_writer::{DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult};
use pdf_page_content::{PageContent, PageObjectId, PageObjectKind};
use pdf_resources::{form::FormXObject, resources::Resources};
use pdf_text_engine::FontSystem;

use crate::{
    content_builder::ContentBuilder,
    content_edit::ContentEdit,
    content_splices::ContentSplices,
    drawn_content::DrawnContent,
    edited_document::EditedDocument,
    error::{WriteError, WriteResult},
    form_uses::FormUses,
    page_content_editor::PageContentEditor,
    page_editor::{PageEditor, PageEntries},
    resource_builder::{ResourceBuilder, ResourceCategory},
};

/// The entries that link a form to the structure tree.
const STRUCTURE_ENTRIES: [&[u8]; 2] = [b"StructParent", b"StructParents"];
/// The entries that tell how the data of a stream was stored.
const STORAGE_ENTRIES: [&[u8]; 3] = [b"Filter", b"DecodeParms", b"Length"];

/// A form of a page, with everything around it.
pub(crate) struct OpenForm {
    /// The page.
    page: PageEntries,
    /// What it draws.
    drawn: DrawnObjects,
    /// The clockwise turn the page is displayed with.
    rotation: QuarterTurn,
    /// The forms from the one on the page to the one that is open.
    levels: Vec<FormLevel>,
}

/// What a page or form draws.
pub(crate) struct DrawnObjects {
    /// The content.
    pub(crate) content: PageContent,
    /// What it uses, including inherited resources.
    pub(crate) resources: ResourceBuilder,
}

/// A form that is open.
struct FormLevel {
    /// The object holding it.
    object: ObjectId,
    /// The entries of its stream.
    entries: Dictionary,
    /// What it draws.
    drawn: DrawnObjects,
    /// Whether the resources are its own, not those of the content around it.
    has_own_resources: bool,
    /// The operator of the content around it that paints it.
    painted_by: usize,
    /// Whether nothing else paints it.
    has_single_use: bool,
}

impl OpenForm {
    /// Opens the form at the end of `path` on the page at `index`. The path starts with a form on
    /// the page, and each one after it is in the one before.
    ///
    /// # Errors
    /// Fails when there is no such page or form, or something cannot be read.
    pub(crate) fn open(
        editor: &PageEditor<'_>,
        index: usize,
        path: &[PageObjectId],
        fonts: &FontSystem,
    ) -> WriteResult<Self> {
        let mut page = editor.entries(index)?;
        let content = editor.read_content(&page, fonts)?;
        let resources = mem::take(&mut page.resources);
        let mut open = Self {
            drawn: DrawnObjects { content, resources },
            rotation: editor.displayed_rotation(index)?,
            page,
            levels: Vec::with_capacity(path.len()),
        };
        for id in path {
            let level = open.read_level(*id, editor.document, fonts)?;
            open.levels.push(level);
        }
        Ok(open)
    }

    /// What the form draws; what the page does when none is open.
    pub(crate) fn into_drawn(mut self) -> DrawnObjects {
        match self.levels.pop() {
            Some(form) => form.drawn,
            None => self.drawn,
        }
    }

    /// The objects holding the open forms.
    pub(crate) fn objects(&self) -> Vec<ObjectId> {
        self.levels.iter().map(|form| form.object).collect()
    }

    /// The object holding the form; `None` when none is open.
    pub(crate) fn object(&self) -> Option<ObjectId> {
        self.levels.last().map(|form| form.object)
    }

    /// Reads the form that the object `id` of the innermost content stands for.
    fn read_level(
        &self,
        id: PageObjectId,
        document: &EditedDocument,
        fonts: &FontSystem,
    ) -> WriteResult<FormLevel> {
        let around = match self.levels.last() {
            Some(form) => &form.drawn,
            None => &self.drawn,
        };
        let object = around
            .content
            .object(id)
            .ok_or(WriteError::UnknownPageObject(id))?;
        if !matches!(object.kind, PageObjectKind::Form) {
            return Err(WriteError::UneditableObject("it is not a form"));
        }
        let painted_by = object.operators.start;
        let operator = around.content.stream.operators.get(painted_by);
        let Some(PdfOperatorVariant::InvokeXObject { name }) = operator else {
            return Err(WriteError::UneditableObject("it is not a form"));
        };
        let resource = around.resources.get(ResourceCategory::XObject, name);
        let Some(ObjectVariant::Reference(form)) = resource else {
            return Err(WriteError::UneditableObject("its form cannot be found"));
        };

        let pending = document.pending_fonts()?;
        let reader = document.objects().with_pending(&pending).reader();
        let StreamObject {
            dictionary: entries,
            ..
        } = reader.read_indirect(*form)?;
        let own: Option<ResourceBuilder> = reader.optional(&entries, b"Resources")?;
        let has_own_resources = own.is_some();
        let resources = own.unwrap_or_else(|| around.resources.clone());
        let used: Resources = reader.read(&resources.dictionary())?;
        let existing: FormXObject = reader.read_indirect(*form)?;
        Ok(FormLevel {
            object: *form,
            entries,
            drawn: DrawnObjects {
                content: around.content.read_form(object, existing, &used, fonts),
                resources,
            },
            has_own_resources,
            painted_by,
            has_single_use: document.single_use_forms.contains(form),
        })
    }

    /// Makes the changes that `edit` does to the form, or to the page when none is open.
    ///
    /// # Errors
    /// Fails without changing what the document draws when `edit` does, the content cannot be
    /// written, or the form cannot be changed for `uses`.
    pub(crate) fn edit<T>(
        self,
        document: &mut EditedDocument,
        uses: FormUses,
        fonts: &FontSystem,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        let Self {
            page,
            drawn,
            rotation,
            levels,
        } = self;
        let Some(form) = levels.last() else {
            let content = ContentEdit {
                content: &drawn.content,
                resources: drawn.resources,
                page: Some(ObjectRef::from_id(page.object)),
                rotation,
                fonts,
            };
            return content.run(document, edit, |document, edited| {
                page.replace_content(document, edited)
            });
        };
        match uses {
            FormUses::All => form.check_shared_change()?,
            FormUses::This => levels.iter().try_for_each(FormLevel::check_copyable)?,
        }
        let content = ContentEdit {
            content: &form.drawn.content,
            resources: form.drawn.resources.clone(),
            page: None,
            rotation,
            fonts,
        };
        content.run(document, edit, |document, edited| {
            // The change can have drawn a form in this one again, but not those that are open.
            let single = levels.iter().filter(|form| form.has_single_use);
            document
                .single_use_forms
                .extend(single.map(|form| form.object));
            match uses {
                FormUses::All => form.replace(document, &edited),
                FormUses::This => replace_use(page, &drawn, &levels, document, edited),
            }
        })
    }
}

/// Makes `edited` what the innermost of `levels` draws where it is on `page`, which draws
/// `page_drawn`. Forms that are used elsewhere are copied.
///
/// # Errors
/// Fails when no object numbers are left or an operand cannot be written.
fn replace_use(
    page: PageEntries,
    page_drawn: &DrawnObjects,
    levels: &[FormLevel],
    document: &mut EditedDocument,
    mut edited: DrawnContent,
) -> WriteResult<()> {
    let mut inner = levels.iter().rev().peekable();
    while let Some(form) = inner.next() {
        if form.has_single_use {
            return form.replace(document, &edited);
        }
        let copy = form.copy(document, &edited)?;
        let around = match inner.peek() {
            Some(outer) => &outer.drawn,
            None => page_drawn,
        };
        let mut resources = around.resources.clone();
        let mut paint = ContentBuilder::default();
        paint.push(PdfOperatorVariant::InvokeXObject {
            name: resources.name(copy),
        });
        let mut splices = ContentSplices::new(&around.content.stream.operators);
        splices.replace_one(form.painted_by, paint);
        edited = DrawnContent {
            operators: splices.encode()?.into(),
            resources,
        };
    }
    page.replace_content(document, edited)
}

impl FormLevel {
    /// Fails when a change to the form would change what names in it mean in other places.
    fn check_shared_change(&self) -> WriteResult<()> {
        if self.has_own_resources {
            return Ok(());
        }
        Err(WriteError::UneditableObject(
            "its form uses the resources of each place that draws it, so only one use can change",
        ))
    }

    /// Fails when the form has tags, which a copy could not have as well.
    fn check_copyable(&self) -> WriteResult<()> {
        let mut links = STRUCTURE_ENTRIES.iter();
        let is_tagged = links.any(|key| self.entries.get(key).is_some());
        if is_tagged && !self.has_single_use {
            return Err(WriteError::TaggedForm);
        }
        Ok(())
    }

    /// The form with other content.
    ///
    /// # Errors
    /// Fails when the resources cannot be written.
    fn stream(
        &self,
        edited: &DrawnContent,
        objects: &mut ObjectStore,
    ) -> ObjectWriteResult<ObjectVariant> {
        let mut entries = self.entries.clone();
        for key in STORAGE_ENTRIES {
            entries.take(key);
        }
        edited.to_stream(DictionaryEncoder::extending(entries, objects))
    }

    /// Changes what the form draws wherever it is used.
    ///
    /// # Errors
    /// Fails when the resources cannot be written.
    fn replace(&self, document: &mut EditedDocument, edited: &DrawnContent) -> WriteResult<()> {
        let objects = &mut document.assets.objects;
        let form = self.stream(edited, objects)?;
        objects.replace(self.object, form);
        Ok(())
    }

    /// Adds a copy of the form that draws something else, for a single use.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    fn copy(
        &self,
        document: &mut EditedDocument,
        edited: &DrawnContent,
    ) -> WriteResult<ObjectRef<FormXObject>> {
        let objects = &mut document.assets.objects;
        let form = self.stream(edited, objects)?;
        let copy = objects.allocate()?;
        objects.replace(copy, form);
        document.single_use_forms.insert(copy);
        Ok(ObjectRef::from_id(copy))
    }
}

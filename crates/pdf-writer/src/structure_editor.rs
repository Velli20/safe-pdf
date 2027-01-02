//! Changes to the tags of an existing document.

use std::collections::BTreeMap;

use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_reader::{dictionary::Dictionary, object_id::ObjectId, pdf_array::PdfArray};
use pdf_object_writer::PdfVersion;
use pdf_page_content::{PageContent, PageObjectId};
use pdf_structure::{
    DocumentStructure, StructureContent, StructureElement, StructureElementId, StructureRole,
    StructureTree,
};
use pdf_text_engine::FontSystem;

use crate::{
    error::{WriteError, WriteResult},
    page_editor::PageEditor,
    page_marks::PageMarks,
    structure_update::StructureUpdate,
    tag_suggester::TagSuggester,
    tag_suggestion::{SuggestedContent, SuggestedElement, TagSuggestion},
};

/// Changes the logical structure of an existing document: what its content is, in which order it is
/// read and what is said instead of it.
///
/// Elements are changed, moved and added through [`Self::tree`]. Content gets to them with
/// [`Self::tag`] and [`Self::tag_annotation`]. What is drawn stays the same.
///
/// The changes are written together at the end, so the identities of elements and of the objects
/// on the pages stay the same until then. See
/// [`DocumentEditor::edit_structure`](crate::DocumentEditor::edit_structure).
pub struct StructureEditor<'a> {
    /// The pages.
    pages: PageEditor<'a>,
    /// Loads the fonts of the pages.
    fonts: &'a FontSystem,
    /// The structure as it was before.
    original: DocumentStructure,
    /// The structure as changed so far.
    structure: DocumentStructure,
    /// The pages that were looked at, by index.
    marks: BTreeMap<usize, PageMarks>,
}

impl<'a> StructureEditor<'a> {
    /// Starts to change `structure`, that of the document with the pages `pages`.
    pub(crate) fn new(
        pages: PageEditor<'a>,
        structure: DocumentStructure,
        fonts: &'a FontSystem,
    ) -> Self {
        Self {
            pages,
            fonts,
            original: structure.clone(),
            structure,
            marks: BTreeMap::new(),
        }
    }

    /// The structure. Only its tree, language and declaration follow the changes: what it knows
    /// about single pages is from before.
    #[must_use]
    pub fn structure(&self) -> &DocumentStructure {
        &self.structure
    }

    /// The elements, to change what they are and say, and their order.
    pub fn tree(&mut self) -> &mut StructureTree {
        &mut self.structure.tree
    }

    /// Changes the natural language of the document, such as `en-US`, which elements can differ
    /// from.
    pub fn set_language(&mut self, language: Option<String>) {
        self.structure.language = language;
    }

    /// Declares that the document follows the conventions of tagged PDF, so that readers rely on
    /// its tags. All its content should be tagged or marked as an artifact then.
    pub fn declare_tagged(&mut self) {
        self.structure.is_marked = true;
    }

    /// The number of pages.
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.pages.tree.pages().len()
    }

    /// What the page at `page` draws.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn page_content(&mut self, page: usize) -> WriteResult<&PageContent> {
        Ok(&self.marks(page)?.content)
    }

    /// The objects of the page at `page` that neither belong to an element nor are artifacts.
    ///
    /// # Errors
    /// Fails as [`Self::page_content`] does.
    pub fn untagged_objects(&mut self, page: usize) -> WriteResult<Vec<PageObjectId>> {
        let unmarked = self.marks(page)?.unmarked();
        Ok(unmarked.map(|object| object.id).collect())
    }

    /// Adds `objects`, which the page at `page` draws, to the end of the content of `element`.
    /// They are read in the order they are drawn in. Call this once for each part of them that is
    /// to be read before the next.
    ///
    /// A form is tagged as a whole.
    ///
    /// # Errors
    /// Fails when there is no such page, object or element, or an object belongs to an element or
    /// is an artifact already.
    pub fn tag(
        &mut self,
        page: usize,
        objects: &[PageObjectId],
        element: StructureElementId,
    ) -> WriteResult<()> {
        let role = self.structure.tree.element(element)?.role.clone();
        let tag = role.name(PdfVersion::V1_7)?;
        for marked in self.marks(page)?.tag(objects, &tag)? {
            let content = StructureContent::Marked(marked);
            self.structure.tree.attach(element, content);
        }
        Ok(())
    }

    /// Marks `objects`, which the page at `page` draws, as artifacts: decoration that is not read,
    /// such as page numbers and rules.
    ///
    /// # Errors
    /// Fails as [`Self::tag`] does.
    pub fn tag_artifact(&mut self, page: usize, objects: &[PageObjectId]) -> WriteResult<()> {
        self.marks(page)?.tag_artifact(objects)
    }

    /// Adds `annotation`, which is on the page at `page`, to the end of the content of `element`.
    /// The tab key then goes through the annotations of the page in the order of the elements.
    ///
    /// # Errors
    /// Fails when there is no such page, annotation or element, or the annotation belongs to an
    /// element already.
    pub fn tag_annotation(
        &mut self,
        page: usize,
        annotation: ObjectId,
        element: StructureElementId,
    ) -> WriteResult<()> {
        self.structure.tree.element(element)?;
        if !self.annotations(page)?.contains(&annotation) {
            return Err(WriteError::UnknownTaggedObject(annotation));
        }
        let tagged = self.structure.tree.object_elements();
        if tagged.contains_key(&annotation) {
            return Err(WriteError::AnnotationAlreadyTagged(annotation));
        }
        let holder = self.marks(page)?.page();
        let tree = &mut self.structure.tree;
        tree.attach_annotation(element, annotation, holder);
        self.pages.document.edit_dictionary(holder, |page| {
            page.insert(b"Tabs", ObjectVariant::name_from_bytes(b"S"));
        })
    }

    /// Guesses tags for what has none, from the places, sizes and repetition of what the pages
    /// draw. Nothing changes until [`Self::apply`].
    ///
    /// The result needs a person to check it: a program cannot tell what an image shows, and can
    /// take a large line for a heading.
    ///
    /// # Errors
    /// Fails when a page cannot be read.
    pub fn suggest_tags(&mut self) -> WriteResult<TagSuggestion> {
        let tagged = self.structure.tree.object_elements();
        let mut suggester = TagSuggester::default();
        for index in 0..self.page_count() {
            let page = self.pages.revised_page(index)?;
            let listed = self.annotations(index)?;
            let untagged = listed.into_iter().filter(|id| !tagged.contains_key(id));
            let marks = self.marks(index)?;
            suggester.add_page(index, marks, page.page(), &untagged.collect::<Vec<_>>());
        }
        Ok(suggester.finish())
    }

    /// Adds the elements of `suggestion`, which [`Self::suggest_tags`] returned and the caller may
    /// have changed, after the others, and marks its artifacts.
    ///
    /// # Errors
    /// Fails as [`Self::tag`] and [`Self::tag_annotation`] do.
    pub fn apply(&mut self, suggestion: &TagSuggestion) -> WriteResult<()> {
        let tree = &mut self.structure.tree;
        let parent = if tree.roots().is_empty() {
            Some(tree.add(None, StructureElement::new(StructureRole::Document)))
        } else {
            tree.document_element()
        };
        for element in &suggestion.elements {
            self.add_suggested(element, parent)?;
        }
        for artifacts in &suggestion.artifacts {
            self.tag_artifact(artifacts.page, &artifacts.objects)?;
        }
        Ok(())
    }

    /// Adds `suggested` with what is in it below `parent`.
    fn add_suggested(
        &mut self,
        suggested: &SuggestedElement,
        parent: Option<StructureElementId>,
    ) -> WriteResult<()> {
        let element = self.structure.tree.add(parent, suggested.to_element());
        for content in &suggested.content {
            match content {
                SuggestedContent::Objects(objects) => self.tag(suggested.page, objects, element)?,
                SuggestedContent::Annotation(annotation) => {
                    self.tag_annotation(suggested.page, *annotation, element)?;
                }
                SuggestedContent::Element(child) => self.add_suggested(child, Some(element))?,
            }
        }
        Ok(())
    }

    /// The marks of the page at `index`.
    fn marks(&mut self, index: usize) -> WriteResult<&mut PageMarks> {
        use std::collections::btree_map::Entry;
        match self.marks.entry(index) {
            Entry::Occupied(known) => Ok(known.into_mut()),
            Entry::Vacant(unknown) => {
                let marks = PageMarks::open(&self.pages, index, &self.original, self.fonts)?;
                Ok(unknown.insert(marks))
            }
        }
    }

    /// The annotations of the page at `index`, without those that no other object can refer to.
    fn annotations(&self, index: usize) -> WriteResult<Vec<ObjectId>> {
        let page: Dictionary = self.pages.entries(index)?.entries;
        let listed: Option<PdfArray> = self.pages.document.reader().lenient(&page, b"Annots");
        let listed = listed.into_iter().flatten();
        Ok(listed
            .filter_map(|annotation| match annotation {
                ObjectVariant::Reference(id) => Some(id),
                _ => None,
            })
            .collect())
    }

    /// Writes the changes into the document.
    ///
    /// # Errors
    /// Fails when an element is invalid or something cannot be written.
    pub(crate) fn finish(self) -> WriteResult<()> {
        let document = self.pages.document;
        for marks in self.marks.into_values() {
            marks.write(document)?;
        }
        StructureUpdate::new(&self.original, &self.structure).write(document)
    }
}

//! Changes to the content of a page or form XObject.

use pdf_graphics::QuarterTurn;
use pdf_object_writer::ObjectRef;
use pdf_page_content::{PageContent, PageObjectKind};
use pdf_text_engine::FontSystem;

use crate::{
    content_effects::ContentEffects,
    content_rewriter::ContentRewriter,
    content_sections::ContentSections,
    edited_document::EditedDocument,
    error::WriteResult,
    marked_page::MarkedPage,
    object_changes::ObjectChanges,
    page::Page,
    page_content_editor::{PageChanges, PageContentEditor},
    resource_builder::ResourceBuilder,
    text_rewriter::RewriteContext,
};

/// Existing content to change.
pub(crate) struct ContentEdit<'a> {
    /// The content.
    pub(crate) content: &'a PageContent,
    /// What it uses.
    pub(crate) resources: ResourceBuilder,
    /// The page it is that of; `None` for a form, in which nothing can be tagged.
    pub(crate) page: Option<ObjectRef<Page>>,
    /// The clockwise turn the page it is on is displayed with.
    pub(crate) rotation: QuarterTurn,
    /// Loads the fonts of existing text.
    pub(crate) fonts: &'a FontSystem,
}

/// Content after an edit that changed it.
pub(crate) struct EditedContent {
    /// The encoded operators.
    pub(crate) operators: Vec<u8>,
    /// What they use.
    pub(crate) resources: ResourceBuilder,
}

impl ContentEdit<'_> {
    /// Makes the changes that `edit` does, lets `store` put the new content into `document`, and
    /// returns what `edit` does. Without changes, there is nothing to store.
    ///
    /// # Errors
    /// Fails when `edit` or `store` does, or the content cannot be written.
    pub(crate) fn run<T>(
        self,
        document: &mut EditedDocument,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
        store: impl FnOnce(&mut EditedDocument, EditedContent) -> WriteResult<()>,
    ) -> WriteResult<T> {
        let operators = &self.content.stream.operators;
        let sections = ContentSections::read(operators, &self.resources, &document.reader());
        let effects = ContentEffects::of(&sections);
        let used = &effects.marked_content;
        let marked_page = self.page.map(|page| MarkedPage::new(page, used.clone()));
        let mut editor = PageContentEditor::new(
            self.content,
            &sections,
            &mut document.assets,
            marked_page,
            self.resources,
            self.rotation,
        );
        let result = edit(&mut editor);
        let PageChanges {
            objects,
            added,
            mut resources,
            repeats_form,
        } = editor.into_changes();
        let written = result.and_then(|result| {
            if objects.is_empty() && added.is_empty() {
                return Ok(result);
            }
            let context = RewriteContext {
                assets: &mut document.assets,
                resources: &mut resources,
                fonts: self.fonts,
            };
            let rewriter = ContentRewriter::new(self.content, &sections, context);
            let rewritten = rewriter.rewrite(&objects)?;
            let effects = if rewritten.returns_to_start {
                effects.undone()
            } else {
                effects
            };
            let operators = effects.follow(rewritten.bytes, &added)?;
            if repeats_form || copies_form(self.content, &objects) {
                document.single_use_forms.clear();
            }
            let edited = EditedContent {
                operators,
                resources,
            };
            store(document, edited)?;
            Ok(result)
        });
        if written.is_err() {
            document.assets.structure.forget_marked(added.marked());
        }
        written
    }
}

/// Whether `changes` to `content` draw a form a second time.
fn copies_form(content: &PageContent, changes: &ObjectChanges) -> bool {
    changes.copies.iter().any(|copy| {
        let object = content.object(copy.object);
        object.is_some_and(|object| matches!(object.kind, PageObjectKind::Form))
    })
}

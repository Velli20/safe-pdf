//! What a browser host edits: the content of a page, or of a form XObject on it.

use std::collections::BTreeSet;

use pdf_graphics::transform::Transform;
use pdf_page_content::PageObjectId;
use pdf_writer::{
    ChangedPages, CopiedObjects, DocumentEditor, FormUses, PageContentEditor, WriteResult,
};
use serde::Deserialize;

use crate::error::WebResult;

/// The content to edit, as the host sends it in JSON. Without a form, it is that of the page.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct WebContentTarget {
    /// The way to a form: the identity of a form on the page, then that of a form in it, and so on.
    pub form: Vec<usize>,
    /// Whether every other place that draws the form changes too, also on other pages. Otherwise
    /// only this one does.
    pub all_uses: bool,
}

impl WebContentTarget {
    /// Decodes a target from JSON; the content of the page when there is none.
    ///
    /// # Errors
    /// Fails when `json` is not one.
    pub fn from_json(json: Option<&str>) -> WebResult<Self> {
        match json {
            Some(json) => Ok(serde_json::from_str(json)?),
            None => Ok(Self::default()),
        }
    }

    /// The way to the form.
    pub(crate) fn path(&self) -> Vec<PageObjectId> {
        self.form.iter().copied().map(PageObjectId).collect()
    }

    /// Finds the content on the page that is at `page` in the document of `editor`.
    ///
    /// # Errors
    /// Fails when there is no such page or form, or something cannot be read.
    pub(crate) fn locate(
        &self,
        editor: &DocumentEditor,
        page: usize,
    ) -> WriteResult<EditedContent> {
        let form = self.path();
        let is_shared = self.all_uses && !form.is_empty();
        let pages = if is_shared {
            // Reading does not change the document, but can load its page tree.
            editor.clone().pages_with_form(page, &form)?
        } else {
            BTreeSet::from([page])
        };
        Ok(EditedContent {
            page,
            form,
            uses: if is_shared {
                FormUses::All
            } else {
                FormUses::This
            },
            pages,
        })
    }
}

/// The content that a change is for, with pages given by the index they had then.
pub(crate) struct EditedContent {
    /// The page.
    page: usize,
    /// The way to the form on it.
    form: Vec<PageObjectId>,
    /// The uses of the form that change.
    uses: FormUses,
    /// The pages that can draw something else afterwards.
    pages: BTreeSet<usize>,
}

impl EditedContent {
    /// Makes the changes that `edit` does, and returns what it does.
    ///
    /// # Errors
    /// Fails without changing anything when the content is not there, or `edit` fails.
    pub(crate) fn edit<T>(
        &self,
        editor: &mut DocumentEditor,
        edit: impl FnOnce(&mut PageContentEditor<'_>) -> WriteResult<T>,
    ) -> WriteResult<T> {
        editor.edit_form_content(self.page, &self.form, self.uses, edit)
    }

    /// Draws `copied`, mapped through `matrix`, above everything in it.
    ///
    /// # Errors
    /// Fails without changing anything when the content is not there, or cannot have the objects.
    pub(crate) fn paste(
        &self,
        editor: &mut DocumentEditor,
        copied: &CopiedObjects,
        matrix: &Transform,
    ) -> WriteResult<()> {
        editor.paste_objects(self.page, &self.form, self.uses, copied, matrix)
    }

    /// The pages that a change to it affects.
    pub(crate) fn changed_pages(&self) -> ChangedPages {
        ChangedPages::contents(self.pages.clone())
    }
}

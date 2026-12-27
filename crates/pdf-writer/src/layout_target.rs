//! The documents that laid out content is drawn on.

use pdf_annotation_core::{
    models::{NewAnnotation, PageIndex},
    pdf_data::ExplicitDestination,
};
use pdf_object_writer::ObjectRef;

use crate::{
    annotation_object::AnnotationObject,
    content_canvas::ContentCanvas,
    document_assets::DocumentAssets,
    document_builder::DocumentBuilder,
    document_editor::DocumentEditor,
    error::WriteResult,
    page::{Page, PageSetup},
};

/// Where the pages of a flow go.
pub(crate) enum FlowTarget<'a> {
    /// After the pages of a new document.
    New(&'a mut DocumentBuilder),
    /// Between the pages of an existing document.
    Existing {
        /// The document.
        editor: &'a mut DocumentEditor,
        /// The index of the next page.
        index: usize,
    },
}

impl FlowTarget<'_> {
    /// The document's objects, fonts and structure.
    pub(crate) fn assets(&mut self) -> &mut DocumentAssets {
        match self {
            Self::New(document) => document.assets(),
            Self::Existing { editor, .. } => editor.assets(),
        }
    }

    /// Adds the next page, with the content `draw` gives it.
    ///
    /// # Errors
    /// Fails when an existing document has fewer pages than should be before this one, or
    /// `draw` does.
    pub(crate) fn draw_page(
        &mut self,
        setup: PageSetup,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<ObjectRef<Page>> {
        match self {
            Self::New(document) => document.draw_page(setup, draw),
            Self::Existing { editor, index } => {
                let page = editor.insert_page(*index, setup, draw)?;
                *index = index.saturating_add(1);
                Ok(page)
            }
        }
    }

    /// The index of the page added last.
    ///
    /// # Errors
    /// Fails when there are more pages than annotations can name.
    pub(crate) fn last_page(&self) -> WriteResult<PageIndex> {
        let count = match self {
            Self::New(document) => document.page_count(),
            Self::Existing { index, .. } => *index,
        };
        Ok(PageIndex(u32::try_from(count.saturating_sub(1))?))
    }

    /// Adds `links` to `page`, the page added last, and returns their objects in the same
    /// order.
    ///
    /// # Errors
    /// Fails when a link is invalid or no object numbers are left.
    pub(crate) fn add_links(
        &mut self,
        page: ObjectRef<Page>,
        links: &[NewAnnotation],
    ) -> WriteResult<Vec<ObjectRef<AnnotationObject>>> {
        match self {
            Self::New(document) => links
                .iter()
                .map(|link| document.add_annotation(link, None))
                .collect(),
            Self::Existing { editor, .. } => editor.add_links(page, links),
        }
    }

    /// Gives a place in the document a name that links can use.
    ///
    /// # Errors
    /// Fails when a place of an existing document has the name, or no object numbers are left.
    pub(crate) fn name_destination(
        &mut self,
        name: &str,
        destination: ExplicitDestination,
    ) -> WriteResult<()> {
        match self {
            Self::New(document) => document.name_destination(name, destination),
            Self::Existing { editor, .. } => editor.name_destination(name, destination),
        }
    }
}

//! Reading documents into blocks for export.

use std::sync::Arc;

use pdf_export::{DocumentBlocks, DocumentProperties, DocumentReader};
use pdf_page_content::PageContent;
use pdf_writer::DocumentEditor;

use crate::{Document, Error};

impl Document {
    /// Reads the pages with these zero-based indices as headings, paragraphs, lists, tables and
    /// images, which can be written as Markdown or a Word file:
    ///
    /// ```no_run
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let document = safe_pdf::Document::open(std::fs::read("file.pdf")?)?;
    /// let blocks = document.blocks(0..document.page_count())?;
    /// std::fs::write("file.docx", blocks.to_word()?)?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The documentation of [`export`](crate::export) tells how they are found, and what is left
    /// out.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub fn blocks(&self, pages: impl IntoIterator<Item = usize>) -> Result<DocumentBlocks, Error> {
        let renderer = self.renderer();
        let fonts = renderer.font_system();
        let mut reader = DocumentReader::default();
        for index in pages {
            let page = renderer.page(index)?;
            let stream = renderer.content_stream(index)?.unwrap_or_default();
            let resources = page.resources.clone().unwrap_or_default();
            let content = PageContent::read(stream, &resources, fonts);
            reader.add_page(page, content, fonts);
        }
        // Damaged metadata does not make the pages unreadable.
        let editor = DocumentEditor::new(Arc::clone(renderer.document()));
        let metadata = editor.metadata().ok().flatten().unwrap_or_default();
        Ok(reader.finish(DocumentProperties {
            title: metadata.title,
            authors: metadata.authors,
            language: metadata.language,
            ..DocumentProperties::default()
        }))
    }
}

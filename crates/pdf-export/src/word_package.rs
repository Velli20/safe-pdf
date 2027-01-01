//! Writing of Word files.

use crate::{
    document_block::DocumentBlocks,
    error::ExportError,
    word_parts::{CONTENT_TYPES, PACKAGE_RELATIONSHIPS, document_relationships},
    word_writer::WordWriter,
    zip_archive::ZipArchive,
};

impl DocumentBlocks {
    /// Writes the blocks as a Word file (`.docx`).
    ///
    /// Headings, list items and tables are such in Word too, so that they can be changed there. Text
    /// flows on pages of the size of the first one; where the pages of the document end is not kept.
    ///
    /// # Errors
    /// Fails when the file would be too large for its format.
    pub fn to_word(&self) -> Result<Vec<u8>, ExportError> {
        let mut writer = WordWriter::new(self);
        for block in &self.blocks {
            writer.write(block);
        }
        let mut archive = ZipArchive::default();
        archive.add("[Content_Types].xml", CONTENT_TYPES)?;
        archive.add("_rels/.rels", PACKAGE_RELATIONSHIPS)?;
        archive.add("word/document.xml", writer.finish())?;
        archive.add("word/styles.xml", self.to_styles_xml())?;
        archive.add("word/numbering.xml", writer.numbering.to_xml())?;
        archive.add(
            "word/_rels/document.xml.rels",
            document_relationships(&self.images),
        )?;
        archive.add("docProps/core.xml", self.properties.to_core_xml())?;
        for (index, image) in self.images.iter().enumerate() {
            let name = format!("word/media/{}", image.file_name(index));
            archive.add(&name, &image.data)?;
        }
        archive.finish()
    }
}

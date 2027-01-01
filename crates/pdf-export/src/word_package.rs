//! Writing of Word files.

use crate::{
    document_block::DocumentBlocks,
    error::ExportError,
    word_parts::{content_types, document_relationships, package_relationships},
    word_writer::WordWriter,
    zip_archive::{Storage, ZipArchive},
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
        let parts = [
            ("[Content_Types].xml", content_types()),
            ("_rels/.rels", package_relationships()),
            ("word/document.xml", writer.finish()),
            ("word/styles.xml", self.properties.to_styles_xml()),
            ("word/numbering.xml", writer.numbering.to_xml()),
            (
                "word/_rels/document.xml.rels",
                document_relationships(&self.images),
            ),
            ("docProps/core.xml", self.properties.to_core_xml()),
        ];
        let mut archive = ZipArchive::default();
        for (name, part) in parts {
            archive.add(name, part.as_bytes(), Storage::Deflated)?;
        }
        for (index, image) in self.images.iter().enumerate() {
            let name = format!("word/media/{}", image.file_name(index));
            archive.add(&name, &image.data, Storage::Plain)?;
        }
        archive.finish()
    }
}

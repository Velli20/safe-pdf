//! Reduction of the size of documents.

use crate::{
    content_usage::ContentUsage, document_editor::DocumentEditor, error::WriteResult,
    image_replacer::ImageReplacer, unused_resources::ResourcePruner,
};

/// How to make a document smaller.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SizeReduction {
    /// Whether images are changed.
    pub changes_images: bool,
    /// The pixels per inch that images keep at least, at the largest size they are drawn at. Those
    /// with twice as many or more are reduced by a whole factor.
    pub resolution: f32,
    /// The quality of images that are encoded as JPEG, from 1 to 100.
    pub quality: u8,
    /// Whether images that are stored without loss become JPEG images. Those that are JPEG or
    /// JPEG 2000 images already become JPEG images when their resolution is reduced.
    pub allows_loss: bool,
}

/// What was made smaller.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SizeReport {
    /// The images that were replaced by smaller ones.
    pub images: usize,
    /// The bytes their data took.
    pub image_bytes_before: usize,
    /// The bytes their data takes now.
    pub image_bytes_after: usize,
    /// The unused resources that were removed from pages and forms.
    pub resources: usize,
    /// Whether nothing was changed because it is not certain what the pages use. Something cannot
    /// be read, draws with resources that it does not have, or is nested too deeply.
    pub is_usage_unknown: bool,
}

impl Default for SizeReduction {
    fn default() -> Self {
        Self {
            changes_images: true,
            resolution: 150.0,
            quality: 80,
            allows_loss: false,
        }
    }
}

impl DocumentEditor {
    /// Replaces images by smaller ones and removes resources that no page uses.
    ///
    /// Content streams and fonts that are used stay as they are, and so do text and vector
    /// graphics. Only images that pages draw themselves or in form XObjects are replaced, and not
    /// those of patterns, annotations or inline images. Images in inks or palettes, or with other
    /// than 8 bits for each sample, are kept.
    ///
    /// Only [`Self::save_rewritten`] writes a file without what was replaced and without objects
    /// that nothing refers to. With [`CompressionLevel::Smallest`](crate::CompressionLevel) it
    /// takes the least space.
    ///
    /// # Errors
    /// Fails without changing anything when the pages cannot be read or an image cannot be written.
    pub fn reduce_size(&mut self, reduction: &SizeReduction) -> WriteResult<SizeReport> {
        let mut edited = self.clone();
        let mut report = SizeReport::default();
        let pages = edited.pages()?;
        let Some(usage) = ContentUsage::read(&pages)? else {
            report.is_usage_unknown = true;
            return Ok(report);
        };
        if reduction.changes_images {
            ImageReplacer::new(pages.document, reduction).run(&usage, &mut report)?;
        }
        report.resources = ResourcePruner::new(&usage).run(edited.pages()?)?;
        *self = edited;
        Ok(report)
    }
}

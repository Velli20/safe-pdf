//! Creating documents from images.

use std::io;

use pdf_writer::{DocumentBuilder, ImagePage, ImageXObject, SaveOptions, WriteError};

use crate::{Error, editor::SystemEntropy};

/// A new document with an image on each page.
#[derive(Default)]
pub struct ImageDocument {
    builder: DocumentBuilder,
}

impl ImageDocument {
    /// Adds a page that shows the JPEG, JPEG 2000 or PNG file `file`. JPEG and JPEG 2000 files are
    /// not compressed again.
    ///
    /// The resolution and orientation stated in the file are not considered.
    pub fn add_page(&mut self, file: Vec<u8>, page: &ImagePage) -> Result<(), Error> {
        let image = ImageXObject::from_file(file.into()).map_err(WriteError::from)?;
        let image = self.builder.assets().objects.add(&image);
        self.builder
            .draw_image_page(image.map_err(WriteError::from)?, page)?;
        Ok(())
    }

    /// Writes the document to `output`.
    pub fn save(self, output: impl io::Write) -> Result<(), Error> {
        let options = SaveOptions::default();
        Ok(self.builder.save(&options, &mut SystemEntropy, output)?)
    }
}

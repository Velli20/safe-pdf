//! The command that creates a document from images.

use std::{
    io::Write,
    path::{Path, PathBuf},
    str::FromStr,
};

use pdf_graphics::Size;
use pdf_writer::ImagePage;
use safe_pdf::ImageDocument;

use crate::{
    cli_error::{CliError, read_file, write_file},
    invocation::Arguments,
};

/// The pixels per inch of an image on a page of its size.
const DEFAULT_RESOLUTION: f32 = 150.0;

/// Creates a document with an image on each page.
pub(crate) struct ImagesCommand {
    /// The image files.
    images: Vec<PathBuf>,
    /// The size of the pages.
    page: ImagePage,
}

impl ImagesCommand {
    /// Takes the arguments of the command.
    pub(crate) fn parse(arguments: &mut Arguments) -> Result<Self, CliError> {
        let images: Vec<PathBuf> = arguments.remaining().map(PathBuf::from).collect();
        if images.is_empty() {
            return Err(CliError::Usage("missing image".into()));
        }
        let resolution = arguments.option("--dpi")?;
        let size: Option<PaperSize> = arguments.option("--page-size")?;
        let margin = arguments.option("--margin")?;
        let page = match size {
            Some(_) if resolution.is_some() => {
                let message = "--dpi and --page-size exclude each other";
                return Err(CliError::Usage(message.into()));
            }
            Some(PaperSize(size)) => ImagePage::Fixed {
                size,
                margin: margin.unwrap_or_default(),
            },
            None if margin.is_some() => {
                return Err(CliError::Usage("--margin needs --page-size".into()));
            }
            None => ImagePage::Resolution(resolution.unwrap_or(DEFAULT_RESOLUTION)),
        };
        Ok(Self { images, page })
    }

    /// Writes the document to the file `output`.
    pub(crate) fn run(&self, output: &Path, out: &mut impl Write) -> Result<(), CliError> {
        let mut document = ImageDocument::default();
        for image in &self.images {
            document
                .add_page(read_file(image)?, &self.page)
                .map_err(|source| CliError::Image {
                    path: image.clone(),
                    source,
                })?;
        }
        let mut file = Vec::new();
        document.save(&mut file)?;
        write_file(output, &file)?;
        writeln!(
            out,
            "wrote {} pages to {}",
            self.images.len(),
            output.display()
        )?;
        Ok(())
    }
}

/// The size of a page, by name or as `WIDTHxHEIGHT`.
struct PaperSize(Size);

impl FromStr for PaperSize {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let size = match text {
            "a4" => Some(Size::A4),
            "letter" => Some(Size::LETTER),
            _ => text.split_once('x').and_then(|(width, height)| {
                Some(Size::new(width.parse().ok()?, height.parse().ok()?))
            }),
        };
        size.filter(Size::validate)
            .map(Self)
            .ok_or_else(|| format!("{text} is not a page size"))
    }
}

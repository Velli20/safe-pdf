//! The command that exports a document to other formats.

use std::{
    io::Write,
    path::{Path, PathBuf},
    str::FromStr,
};

use safe_pdf::{Document, export::DocumentBlocks};

use crate::{
    cli_error::{CliError, write_file},
    invocation::Arguments,
    page_list::PageList,
};

/// Exports pages of a document.
pub(crate) struct ExportCommand {
    /// The file to write.
    output: PathBuf,
    /// Its format.
    format: ExportFormat,
    /// The pages, or all of them.
    pages: Option<PageList>,
}

/// A format to export to.
#[derive(Debug, Clone, Copy)]
enum ExportFormat {
    /// Markdown, with the images in a folder next to it.
    Markdown,
    /// A Word file.
    Word,
}

/// The text names no format.
struct UnknownFormat;

impl FromStr for ExportFormat {
    type Err = UnknownFormat;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name.to_ascii_lowercase().as_str() {
            "md" | "markdown" => Ok(Self::Markdown),
            "docx" => Ok(Self::Word),
            _ => Err(UnknownFormat),
        }
    }
}

impl ExportFormat {
    /// The format that the extension of `file` stands for.
    fn of_file(file: &Path) -> Option<Self> {
        file.extension()?.to_str()?.parse().ok()
    }
}

impl ExportCommand {
    /// Takes the arguments of the command.
    pub(crate) fn parse(arguments: &mut Arguments) -> Result<Self, CliError> {
        let output: PathBuf = arguments.positional("output file")?.into();
        let format = arguments.option("--format")?;
        let format = format.or_else(|| ExportFormat::of_file(&output));
        Ok(Self {
            format: format.ok_or_else(|| CliError::Usage("missing --format md|docx".into()))?,
            pages: arguments.option("--pages")?,
            output,
        })
    }

    /// Exports the pages of `document`.
    pub(crate) fn run(&self, document: &Document, out: &mut impl Write) -> Result<(), CliError> {
        let count = document.page_count();
        let pages = match &self.pages {
            Some(pages) => pages.within(count)?,
            None => (0..count).collect(),
        };
        let blocks = document.blocks(pages)?;
        match self.format {
            ExportFormat::Markdown => self.write_markdown(&blocks)?,
            ExportFormat::Word => write_file(&self.output, &blocks.to_word()?)?,
        }
        let (parts, images) = (blocks.blocks.len(), blocks.images.len());
        let output = self.output.display();
        writeln!(out, "wrote {parts} blocks and {images} images to {output}")?;
        if blocks.unreadable_images > 0 {
            let unreadable = blocks.unreadable_images;
            writeln!(out, "note: {unreadable} images could not be read")?;
        }
        Ok(())
    }

    /// Writes the text, and the images to a folder that is named like the file.
    fn write_markdown(&self, blocks: &DocumentBlocks) -> Result<(), CliError> {
        let name = self.output.file_stem().unwrap_or_default();
        let folder = format!("{}_images", name.to_string_lossy());
        write_file(&self.output, blocks.to_markdown(&folder).as_bytes())?;
        if blocks.images.is_empty() {
            return Ok(());
        }
        let folder = self.output.with_file_name(folder);
        std::fs::create_dir_all(&folder).map_err(|source| CliError::Io {
            path: folder.clone(),
            source,
        })?;
        for (index, image) in blocks.images.iter().enumerate() {
            write_file(&folder.join(image.file_name(index)), &image.data)?;
        }
        Ok(())
    }
}

//! Running commands.

use std::{io::Write, path::Path};

use pdf_page_content::PageObjectKind;
use safe_pdf::{Document, Page};

use crate::{
    cli_error::{CliError, read_file, write_file},
    invocation::{Command, Invocation, USAGE},
};

impl Invocation {
    /// Opens the input document.
    fn open(&self) -> Result<Document, CliError> {
        let bytes = read_file(&self.input)?;
        let document = match &self.password {
            Some(password) => Document::open_with_password(bytes, password.as_bytes())?,
            None => Document::open(bytes)?,
        };
        Ok(document)
    }

    /// Fails when the selected page does not exist.
    fn check_page(&self, document: &Document) -> Result<(), CliError> {
        let count = document.page_count();
        match self.page {
            Some(index) if index >= count => Err(CliError::Usage(format!(
                "page {} does not exist; the document has {count} pages",
                index.saturating_add(1),
            ))),
            _ => Ok(()),
        }
    }

    /// Returns the selected pages: the `--page` page, or every page.
    fn pages<'a>(
        &self,
        document: &'a Document,
    ) -> Result<Vec<Result<Page<'a>, safe_pdf::Error>>, CliError> {
        self.check_page(document)?;
        match self.page {
            Some(index) => Ok(vec![document.page(index)]),
            None => Ok(document.pages().collect()),
        }
    }

    /// Runs the command, writing its report to `out`.
    pub(crate) fn run(&self, out: &mut impl Write) -> Result<(), CliError> {
        if let Command::Help = self.command {
            writeln!(out, "{USAGE}")?;
            return Ok(());
        }
        let document = self.open()?;
        match &self.command {
            Command::Help => Ok(()),
            Command::Info => self.info(&document, out),
            Command::Text => self.text(&document, out),
            Command::Render { output, scale } => self.render(&document, output, *scale, out),
            Command::Objects => self.objects(document, out),
            Command::Edit(command) => {
                self.check_page(&document)?;
                let page_count = document.page_count();
                command.run(document.edit(), self.page, page_count, out)
            }
        }
    }

    /// Prints the page count and each page's size.
    fn info(&self, document: &Document, out: &mut impl Write) -> Result<(), CliError> {
        let pages = self.pages(document)?;
        writeln!(out, "pages: {}", document.page_count())?;
        for page in pages {
            let page = page?;
            let size = page.size();
            writeln!(
                out,
                "page {}: {:.2} x {:.2} pt",
                page.index().saturating_add(1),
                size.width,
                size.height
            )?;
        }
        Ok(())
    }

    /// Prints the text of each selected page, separated by form feeds.
    fn text(&self, document: &Document, out: &mut impl Write) -> Result<(), CliError> {
        for (position, page) in self.pages(document)?.into_iter().enumerate() {
            if position > 0 {
                write!(out, "\x0c")?;
            }
            writeln!(out, "{}", page?.text()?)?;
        }
        Ok(())
    }

    /// Lists the objects of each selected page with their extent and text.
    fn objects(&self, document: Document, out: &mut impl Write) -> Result<(), CliError> {
        self.check_page(&document)?;
        let pages = match self.page {
            Some(index) => index..index.saturating_add(1),
            None => 0..document.page_count(),
        };
        let mut editor = document.edit();
        for index in pages {
            writeln!(out, "page {}:", index.saturating_add(1))?;
            for object in editor.page_content(index)?.objects {
                write!(out, "{:>6} {:<7}", object.id.0, object.kind.name())?;
                match object.bounds {
                    Some(bounds) => write!(
                        out,
                        " {:.1},{:.1} to {:.1},{:.1}",
                        bounds.left, bounds.top, bounds.right, bounds.bottom
                    )?,
                    None => write!(out, " (extent unknown or not visible)")?,
                }
                if let PageObjectKind::Text(text) = &object.kind {
                    write!(out, " {:?}", text.text())?;
                }
                writeln!(out)?;
            }
        }
        Ok(())
    }

    /// Renders one page to a PNG file.
    fn render(
        &self,
        document: &Document,
        output: &Path,
        scale: f32,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        let page = self
            .pages(document)?
            .into_iter()
            .next()
            .ok_or_else(|| CliError::Usage("the document has no pages".into()))??;
        let raster = page.rasterize(scale)?;
        write_file(output, &raster.png()?)?;
        writeln!(
            out,
            "wrote {} ({} x {} px)",
            output.display(),
            raster.width(),
            raster.height()
        )?;
        Ok(())
    }
}

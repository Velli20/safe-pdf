//! `safe-pdf`: inspect, extract text from, and render PDF files.

use safe_pdf::{Document, Page};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};
use thiserror::Error;

const USAGE: &str = "\
usage:
  safe-pdf info   <file.pdf> [--page N] [--password P]
  safe-pdf text   <file.pdf> [--page N] [--password P]
  safe-pdf render <file.pdf> <out.png> [--page N] [--scale S] [--password P]

Pages are numbered from 1. `text` separates pages with a form feed.
`render` draws one page (the first unless --page is given) at S pixels
per point (default 2, i.e. 144 DPI).";

/// Why the command failed.
#[derive(Debug, Error)]
enum CliError {
    #[error("{0}\n\n{USAGE}")]
    Usage(String),
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("cannot write output: {0}")]
    Output(#[from] std::io::Error),
    #[error(transparent)]
    Pdf(#[from] safe_pdf::Error),
}

/// The subcommand and its own arguments.
enum Command {
    Help,
    Info,
    Text,
    Render { output: PathBuf, scale: f32 },
}

/// A parsed command line.
struct Invocation {
    command: Command,
    input: PathBuf,
    /// Zero-based page index, when the command is limited to one page.
    page: Option<usize>,
    password: Option<String>,
}

impl Invocation {
    /// Parses the arguments after the program name.
    fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, CliError> {
        let name = args
            .next()
            .ok_or_else(|| CliError::Usage("missing command".into()))?;
        if matches!(name.as_str(), "-h" | "--help" | "help") {
            return Ok(Self {
                command: Command::Help,
                input: PathBuf::new(),
                page: None,
                password: None,
            });
        }
        let mut positional = Vec::new();
        let mut page = None;
        let mut scale = None;
        let mut password = None;
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--page" => {
                    let number: usize = parse_value(&arg, args.next())?;
                    let index = number
                        .checked_sub(1)
                        .ok_or_else(|| CliError::Usage("pages are numbered from 1".into()))?;
                    page = Some(index);
                }
                "--scale" => scale = Some(parse_value(&arg, args.next())?),
                "--password" => password = Some(parse_value(&arg, args.next())?),
                flag if flag.starts_with("--") => {
                    return Err(CliError::Usage(format!("unknown option {flag}")));
                }
                _ => positional.push(PathBuf::from(arg)),
            }
        }
        let mut positional = positional.into_iter();
        let input = positional
            .next()
            .ok_or_else(|| CliError::Usage("missing input file".into()))?;
        let command = match name.as_str() {
            "info" => Command::Info,
            "text" => Command::Text,
            "render" => Command::Render {
                output: positional
                    .next()
                    .ok_or_else(|| CliError::Usage("missing output file".into()))?,
                scale: scale.unwrap_or(2.0),
            },
            other => return Err(CliError::Usage(format!("unknown command {other}"))),
        };
        if let Some(extra) = positional.next() {
            return Err(CliError::Usage(format!(
                "unexpected argument {}",
                extra.display()
            )));
        }
        Ok(Self {
            command,
            input,
            page,
            password,
        })
    }

    /// Opens the input document.
    fn open(&self) -> Result<Document, CliError> {
        let bytes = std::fs::read(&self.input).map_err(|source| CliError::Io {
            path: self.input.clone(),
            source,
        })?;
        let document = match &self.password {
            Some(password) => Document::open_with_password(bytes, password.as_bytes())?,
            None => Document::open(bytes)?,
        };
        Ok(document)
    }

    /// Returns the selected pages: the `--page` page, or every page.
    fn pages<'a>(
        &self,
        document: &'a Document,
    ) -> Result<Vec<Result<Page<'a>, safe_pdf::Error>>, CliError> {
        match self.page {
            Some(index) if index >= document.page_count() => Err(CliError::Usage(format!(
                "page {} does not exist; the document has {} pages",
                index.saturating_add(1),
                document.page_count()
            ))),
            Some(index) => Ok(vec![document.page(index)]),
            None => Ok(document.pages().collect()),
        }
    }

    /// Runs the command, writing its report to `out`.
    fn run(&self, out: &mut impl Write) -> Result<(), CliError> {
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
        std::fs::write(output, raster.png()?).map_err(|source| CliError::Io {
            path: output.to_path_buf(),
            source,
        })?;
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

/// Parses the value that follows `flag`.
fn parse_value<T: std::str::FromStr>(flag: &str, value: Option<String>) -> Result<T, CliError> {
    value
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| CliError::Usage(format!("{flag} needs a valid value")))
}

fn main() -> ExitCode {
    let result = Invocation::parse(std::env::args().skip(1))
        .and_then(|invocation| invocation.run(&mut std::io::stdout().lock()));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("safe-pdf: {error}");
            ExitCode::FAILURE
        }
    }
}

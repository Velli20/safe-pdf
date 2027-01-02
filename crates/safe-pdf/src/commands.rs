//! Running commands.

use std::{fmt, io::Write, ops::Range, path::Path};

use pdf_graphics::rect::Rect;
use pdf_page_content::{PageContent, PageObjectKind, ParagraphMatch, TextLine, TextParagraph};
use safe_pdf::{
    BookmarkTarget, Document, Page, TextMatch, TextQuery, annotation::pdf_data::AnnotationAction,
};

use crate::{
    cli_error::{CliError, file_length, open_document, write_file},
    form_path::FormPath,
    invocation::{Command, Invocation, RenderScale, USAGE},
    stamp_command::list_stamps,
};

/// Prints two opposite corners of a rectangle.
pub(crate) struct Extent(pub(crate) Rect);

impl fmt::Display for Extent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(area) = self;
        write!(f, "{:.1},{:.1} to ", area.left, area.top)?;
        write!(f, "{:.1},{:.1}", area.right, area.bottom)
    }
}

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// It did what it was asked to.
    Done,
    /// It compared documents that differ.
    Different,
    /// It checked a document that has problems.
    Flawed,
}

impl Invocation {
    /// Fails when the selected page does not exist.
    fn check_page(&self, document: &Document) -> Result<(), CliError> {
        let count = document.page_count();
        match self.page {
            Some(index) if index >= count => Err(CliError::NoSuchPage { index, count }),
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
    pub(crate) fn run(&self, out: &mut impl Write) -> Result<Outcome, CliError> {
        if let Command::Help = self.command {
            writeln!(out, "{USAGE}")?;
            return Ok(Outcome::Done);
        }
        if let Command::CreateFromImages(command) = &self.command {
            command.run(&self.input, out)?;
            return Ok(Outcome::Done);
        }
        let document = open_document(&self.input, self.password.as_deref())?;
        match &self.command {
            Command::Help | Command::CreateFromImages(_) => Ok(()),
            Command::Info => self.info(&document, out),
            Command::Text => self.text(&document, out),
            Command::Render { output, scale } => self.render(&document, output, *scale, out),
            Command::Scan(command) => {
                self.check_page(&document)?;
                command.run(document, self.page, out)
            }
            Command::Objects(form) => self.objects(document, form, out),
            Command::Paragraphs(form) => self.paragraphs(document, form, out),
            Command::Stamps => {
                self.check_page(&document)?;
                let pages = (0..document.page_count())
                    .filter(|index| self.page.is_none_or(|page| page == *index));
                list_stamps(document.edit(), pages, out)
            }
            Command::Outline => Self::outline(&document, out),
            Command::Find {
                query,
                crosses_lines: false,
            } => self.find(&document, query, out),
            Command::Find { query, .. } => self.find_in_paragraphs(document, query, out),
            Command::Redact(command) => command.run(document, out),
            Command::Compress(command) => {
                let length = file_length(&self.input)?;
                command.run(document, length, out)
            }
            Command::Export(command) => command.run(&document, out),
            Command::ExportForm(export) => export.run(document.edit(), out),
            Command::Compare(command) => return command.run(&document, out),
            Command::Check(command) => return command.run(document.edit(), out),
            Command::Edit(command) => {
                if !command.selects_other_document() {
                    self.check_page(&document)?;
                }
                let page_count = document.page_count();
                command.run(document.edit(), self.page, page_count, out)
            }
        }?;
        Ok(Outcome::Done)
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

    /// Lists where `query` occurs on the selected pages, with the text around it.
    fn find(
        &self,
        document: &Document,
        query: &TextQuery,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        for page in self.pages(document)? {
            let page = page?;
            let number = page.index().saturating_add(1);
            for found in page.find(query)? {
                writeln!(
                    out,
                    "{}",
                    ListedMatch {
                        found: &found,
                        number
                    }
                )?;
            }
        }
        Ok(())
    }

    /// Lists where `query` occurs in the paragraphs of the selected pages, as [`Self::find`] does.
    fn find_in_paragraphs(
        &self,
        document: Document,
        query: &TextQuery,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        let pages = self.content_pages(&document, &FormPath::default())?;
        let mut editor = document.edit();
        for index in pages {
            let number = index.saturating_add(1);
            for ParagraphMatch { found, .. } in
                editor.page_content(index)?.find_in_paragraphs(query)
            {
                writeln!(
                    out,
                    "{}",
                    ListedMatch {
                        found: &found,
                        number
                    }
                )?;
            }
        }
        Ok(())
    }

    /// Lists the bookmarks, indented by their level, with where they lead.
    fn outline(document: &Document, out: &mut impl Write) -> Result<(), CliError> {
        /// Bookmarks of damaged files can be nested without limit.
        const DEEPEST_INDENT: usize = 32;

        let mut levels: Vec<usize> = Vec::new();
        for bookmark in document.outline()?.items {
            let above = bookmark.parent.and_then(|parent| levels.get(parent));
            let level = above.map_or(0, |above| above.saturating_add(1));
            levels.push(level);

            let indent = "  ".repeat(level.min(DEEPEST_INDENT));
            let title = bookmark.title.replace(char::is_control, " ");
            write!(out, "{indent}{title}")?;
            match bookmark.target {
                BookmarkTarget::Destination(place) => {
                    write!(out, " (page {})", place.page.saturating_add(1))?;
                }
                BookmarkTarget::Action(AnnotationAction::Uri(action)) => {
                    write!(out, " ({})", action.uri.escape_ascii())?;
                }
                BookmarkTarget::Action(_) | BookmarkTarget::Missing => {}
            }
            writeln!(out)?;
        }
        Ok(())
    }

    /// The indices of the selected pages, for a command about what is on them or in `form`.
    fn content_pages(
        &self,
        document: &Document,
        form: &FormPath,
    ) -> Result<Range<usize>, CliError> {
        self.check_page(document)?;
        Ok(match self.page {
            Some(index) => index..index.saturating_add(1),
            // The identities of forms are those on one page.
            None if !form.forms.is_empty() => 0..1,
            None => 0..document.page_count(),
        })
    }

    /// Lists the columns of text on each selected page, or in `form` on it, with their paragraphs.
    fn paragraphs(
        &self,
        document: Document,
        form: &FormPath,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        let pages = self.content_pages(&document, form)?;
        let mut editor = document.edit();
        for index in pages {
            writeln!(out, "page {}:", index.saturating_add(1))?;
            let content = editor.form_content(index, &form.forms)?;
            for (column_index, column) in content.text_columns().into_iter().enumerate() {
                writeln!(out, "  column {}", Extent(column.bounds))?;
                for (index, paragraph) in column.paragraphs.iter().enumerate() {
                    write!(out, "    paragraph {column_index},{index}, ")?;
                    Self::paragraph(paragraph, &content, out)?;
                }
            }
        }
        Ok(())
    }

    /// Prints how `paragraph` of `content` is set, and its rows.
    fn paragraph(
        paragraph: &TextParagraph,
        content: &PageContent,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        let alignment = paragraph.alignment.map_or_else(
            || "unknown alignment".to_owned(),
            |alignment| format!("{alignment:?}").to_lowercase(),
        );
        let indent = paragraph.first_line_indent;
        let marker = paragraph.marker.as_ref();
        let properties = [
            Some(alignment),
            paragraph
                .is_right_to_left
                .then(|| "right to left".to_owned()),
            paragraph
                .line_spacing
                .map(|spacing| format!("line spacing {spacing:.1}")),
            (indent.abs() >= 0.05).then(|| format!("first line indent {indent:.1}")),
            marker.map(|marker| format!("{:?}", marker.kind).to_lowercase()),
        ];
        let properties: Vec<_> = properties.into_iter().flatten().collect();
        writeln!(out, "{}", properties.join(", "))?;
        for row in &paragraph.rows {
            let lines = row.iter().filter_map(|line| content.lines.get(*line));
            let text: Vec<_> = lines.map(TextLine::text).collect();
            writeln!(out, "      {:?}", text.join(" "))?;
        }
        Ok(())
    }

    /// Lists the objects of each selected page, or of `form` on it, with their extent and text.
    fn objects(
        &self,
        document: Document,
        form: &FormPath,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        let pages = self.content_pages(&document, form)?;
        let mut editor = document.edit();
        for index in pages {
            writeln!(out, "page {}:", index.saturating_add(1))?;
            for object in editor.form_content(index, &form.forms)?.objects {
                write!(out, "{:>6} {:<7}", object.id.0, object.kind.name())?;
                match object.bounds {
                    Some(bounds) => write!(out, " {}", Extent(bounds))?,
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
        scale: RenderScale,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        let page = self
            .pages(document)?
            .into_iter()
            .next()
            .ok_or_else(|| CliError::Usage("the document has no pages".into()))??;
        let raster = match scale {
            RenderScale::Fixed(scale) => page.rasterize(scale)?,
            RenderScale::ForRecognition => page.rasterize_for_recognition()?,
        };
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

/// A match as `find` lists it, with the text around it.
struct ListedMatch<'a> {
    /// The match.
    found: &'a TextMatch,
    /// The number of its page.
    number: usize,
}

impl fmt::Display for ListedMatch<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let TextMatch {
            text,
            before,
            after,
            ..
        } = self.found;
        let line = format!("{before}[{text}]{after}").replace(char::is_control, " ");
        write!(formatter, "page {}: {line}", self.number)
    }
}

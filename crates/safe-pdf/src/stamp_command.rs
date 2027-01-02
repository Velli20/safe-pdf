//! Commands for page headers, footers and watermarks.

use std::{collections::BTreeSet, io::Write, path::PathBuf};

use pdf_graphics::{AlphaConstant, TextAlignment, rect::Rect};
use pdf_writer::{
    Block, ColorSpec, EmbeddedFont, NewText, ObjectRef, PageBands, ParagraphStyle, Stamp,
    StampKind, Watermark, WatermarkContent, WriteResult,
};
use safe_pdf::Editor;

use crate::{
    cli_error::{CliError, read_file},
    invocation::{Arguments, HexColor},
    page_list::PageList,
    paragraph_command::AlignmentName,
};

/// The name of stamps that are given none.
const DEFAULT_NAME: &str = "safe-pdf";

/// The font of new text.
struct StampFont {
    /// The font file, unless the standard font and fallback fonts are used.
    file: Option<PathBuf>,
}

/// What a watermark shows.
enum WatermarkSource {
    /// This text.
    Text {
        /// The text.
        text: String,
        /// The font.
        font: StampFont,
        /// The color.
        color: ColorSpec,
    },
    /// The image in this file.
    Image(PathBuf),
}

/// Adds a watermark.
pub(crate) struct WatermarkCommand {
    /// What it shows.
    source: WatermarkSource,
    /// The pages that get it; all when `None`.
    pages: Option<PageList>,
    /// The name to find it by.
    name: String,
    /// Its opacity.
    opacity: AlphaConstant,
    /// The clockwise angle it is turned by, in degrees.
    angle: f32,
    /// The part of the page it covers.
    scale: f32,
    /// Whether it is drawn behind the page.
    is_behind: bool,
}

/// Adds a header, a footer or both.
pub(crate) struct PageBandsCommand {
    /// The text of the header.
    header: Option<String>,
    /// The text of the footer.
    footer: Option<String>,
    /// The pages that get them; all when `None`.
    pages: Option<PageList>,
    /// The name to find them by.
    name: String,
    /// The font.
    font: StampFont,
    /// The font size in points.
    size: f32,
    /// The color.
    color: ColorSpec,
    /// Where the text is between the side margins.
    alignment: TextAlignment,
    /// The space between the text and the top or bottom edge.
    distance: f32,
    /// The width of the margins.
    margin: f32,
    /// The number of the first of the pages; their own numbers are used when `None`.
    first_number: Option<usize>,
}

/// Removes headers, footers and watermarks.
pub(crate) struct StampRemoval {
    /// Which are removed.
    selection: StampSelection,
    /// The pages to remove them from; all when `None`.
    pages: Option<PageList>,
}

/// Which stamps to remove.
enum StampSelection {
    /// Those with this name.
    Named(String),
    /// All, also those of other software.
    All,
}

impl WatermarkCommand {
    /// Takes the arguments of the command.
    pub(crate) fn parse(arguments: &mut Arguments) -> Result<Self, CliError> {
        let source = match arguments.option("--image")? {
            Some(file) => WatermarkSource::Image(file),
            None => WatermarkSource::Text {
                text: arguments.positional("text or --image")?,
                font: StampFont {
                    file: arguments.option("--font")?,
                },
                color: arguments
                    .option("--fill")?
                    .map_or(ColorSpec::Gray(0.5), HexColor::into_spec),
            },
        };
        let opacity: f32 = arguments.option("--opacity")?.unwrap_or(0.3);
        if !(0.0..=1.0).contains(&opacity) {
            return Err(CliError::Usage(
                "--opacity needs a value from 0 to 1".into(),
            ));
        }
        let default_angle = match source {
            WatermarkSource::Text { .. } => -45.0,
            WatermarkSource::Image(_) => 0.0,
        };
        Ok(Self {
            source,
            pages: arguments.option("--pages")?,
            name: arguments.stamp_name()?,
            opacity: AlphaConstant::new(opacity),
            angle: arguments.option("--rotate")?.unwrap_or(default_angle),
            scale: arguments.option("--size")?.unwrap_or(0.8),
            is_behind: arguments.switch("--behind"),
        })
    }

    /// Adds the watermark to the document of `editor`, which has `page_count` pages.
    pub(crate) fn run(&self, editor: &mut Editor, page_count: usize) -> Result<(), CliError> {
        let content = match &self.source {
            WatermarkSource::Text { text, font, color } => WatermarkContent::Text {
                text: text.clone(),
                fonts: font.embed(editor, text)?,
                color: color.clone(),
            },
            WatermarkSource::Image(file) => {
                WatermarkContent::Image(editor.add_image(read_file(file)?)?)
            }
        };
        let watermark = Watermark {
            name: self.name.clone(),
            content,
            opacity: self.opacity,
            angle: self.angle,
            scale: self.scale,
            is_behind: self.is_behind,
        };
        let pages = PageList::selected(self.pages.as_ref(), page_count)?;
        editor.add_watermark(&pages, &watermark)?;
        Ok(())
    }
}

impl PageBandsCommand {
    /// Takes the arguments of the command.
    pub(crate) fn parse(arguments: &mut Arguments) -> Result<Self, CliError> {
        let header = arguments.option("--header")?;
        let footer = arguments.option("--footer")?;
        if header.is_none() && footer.is_none() {
            return Err(CliError::Usage("missing --header or --footer".into()));
        }
        let alignment: Option<AlignmentName> = arguments.option("--align")?;
        Ok(Self {
            header,
            footer,
            pages: arguments.option("--pages")?,
            name: arguments.stamp_name()?,
            font: StampFont {
                file: arguments.option("--font")?,
            },
            size: arguments.option("--font-size")?.unwrap_or(10.0),
            color: arguments
                .option("--fill")?
                .map_or(ColorSpec::Gray(0.0), HexColor::into_spec),
            alignment: alignment.map_or(TextAlignment::Center, |alignment| alignment.0),
            distance: arguments.option("--distance")?.unwrap_or(24.0),
            margin: arguments.option("--margin")?.unwrap_or(54.0),
            first_number: arguments.option("--first-number")?,
        })
    }

    /// Adds the header and footer to the document of `editor`, which has `page_count` pages.
    pub(crate) fn run(&self, editor: &mut Editor, page_count: usize) -> Result<(), CliError> {
        let pages = PageList::selected(self.pages.as_ref(), page_count)?;
        // The digits are those of the page numbers.
        let mut characters = String::from("0123456789");
        characters.extend(self.header.iter().chain(&self.footer).map(String::as_str));
        let fonts = self.font.embed(editor, &characters)?;
        let embedded = editor.document_editor().assets().fonts.clone();
        let mut next_number = self.first_number;
        editor.add_page_bands(&pages, &self.name, &Rect::from([self.margin; 4]), |page| {
            let number = next_number.unwrap_or(page.number);
            next_number = next_number.map(|number| number.saturating_add(1));
            let blocks = |template: &Option<String>| -> WriteResult<Vec<Block>> {
                let Some(template) = template else {
                    return Ok(Vec::new());
                };
                let text = template
                    .replace("{page}", &number.to_string())
                    .replace("{pages}", &page.count.to_string());
                let paragraph = self.text(text, &fonts).to_paragraph(&embedded)?;
                Ok(vec![Block::Paragraph(paragraph)])
            };
            Ok(PageBands {
                header: blocks(&self.header)?,
                footer: blocks(&self.footer)?,
                distance: self.distance,
            })
        })?;
        Ok(())
    }

    /// The look of `text` in `fonts`.
    fn text(&self, text: String, fonts: &[ObjectRef<EmbeddedFont>]) -> NewText {
        NewText {
            text,
            fonts: fonts.to_vec(),
            size: self.size,
            color: self.color.clone(),
            style: ParagraphStyle {
                alignment: self.alignment,
                ..ParagraphStyle::default()
            },
        }
    }
}

impl StampRemoval {
    /// Takes the arguments of the command.
    pub(crate) fn parse(arguments: &mut Arguments) -> Result<Self, CliError> {
        let name = arguments.option("--name")?;
        let selection = match name {
            Some(_) if arguments.switch("--all") => {
                let message = "--name and --all exclude each other";
                return Err(CliError::Usage(message.into()));
            }
            Some(name) => StampSelection::Named(name),
            None if arguments.switch("--all") => StampSelection::All,
            None => StampSelection::Named(DEFAULT_NAME.to_owned()),
        };
        Ok(Self {
            selection,
            pages: arguments.option("--pages")?,
        })
    }

    /// Removes the stamps from the document of `editor`, which has `page_count` pages.
    pub(crate) fn run(
        &self,
        editor: &mut Editor,
        page_count: usize,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        let mut removed = 0_usize;
        for page in PageList::selected(self.pages.as_ref(), page_count)? {
            let count = editor.remove_stamps(page, |stamp| self.selection.includes(stamp))?;
            removed = removed.saturating_add(count);
        }
        if removed == 0 {
            return Err(CliError::NoStamps);
        }
        writeln!(out, "removed {removed} headers, footers and watermarks")?;
        Ok(())
    }
}

impl StampSelection {
    /// Whether `stamp` is removed.
    fn includes(&self, stamp: &Stamp) -> bool {
        match self {
            Self::Named(name) => stamp.name.as_ref() == Some(name),
            Self::All => true,
        }
    }
}

impl Arguments {
    /// Takes the name of new stamps.
    fn stamp_name(&mut self) -> Result<String, CliError> {
        let name: Option<String> = self.option("--name")?;
        Ok(name.unwrap_or_else(|| DEFAULT_NAME.to_owned()))
    }
}

impl PageList {
    /// The pages of `list`, or all when it is `None`, of a document with `count` pages.
    fn selected(list: Option<&Self>, count: usize) -> Result<BTreeSet<usize>, CliError> {
        match list {
            Some(list) => Ok(list.within(count)?.into_iter().collect()),
            None => Ok((0..count).collect()),
        }
    }
}

impl StampFont {
    /// Embeds the fonts for `text` in the document of `editor`.
    fn embed(
        &self,
        editor: &mut Editor,
        text: &str,
    ) -> Result<Vec<ObjectRef<EmbeddedFont>>, CliError> {
        match &self.file {
            Some(file) => Ok(vec![editor.embed_font(read_file(file)?)?]),
            None => Ok(editor.embed_fonts_for(text)?),
        }
    }
}

/// Lists the stamps on the pages at the indices `pages` of the document of `editor`.
pub(crate) fn list_stamps(
    mut editor: Editor,
    pages: impl Iterator<Item = usize>,
    out: &mut impl Write,
) -> Result<(), CliError> {
    for page in pages {
        for Stamp { kind, name } in editor.stamps(page)? {
            let kind = match kind {
                StampKind::Header => "header",
                StampKind::Footer => "footer",
                StampKind::Watermark => "watermark",
            };
            write!(out, "page {}: {kind}", page.saturating_add(1))?;
            match name {
                Some(name) => writeln!(out, " {name:?}")?,
                None => writeln!(out, " without a name")?,
            }
        }
    }
    Ok(())
}

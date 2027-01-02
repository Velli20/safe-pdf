//! The command line.

use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    str::FromStr,
};

use pdf_graphics::{QuarterTurn, rect::Rect, transform::Transform};
use pdf_page_content::PageObjectId;
use pdf_writer::{ColorSpec, DrawingOrder, FormUses, Retention};
use safe_pdf::TextQuery;

use crate::{
    check_command::CheckCommand,
    cli_error::CliError,
    compare_command::CompareCommand,
    compress_command::CompressCommand,
    edit_command::{EditCommand, ObjectChange, ObjectTarget, OtherDocument, PageEdit},
    export_command::ExportCommand,
    form_command::{FormExport, FormImport},
    form_path::FormPath,
    images_command::ImagesCommand,
    paragraph_command::{
        AlignmentName, ParagraphCommand, ParagraphNumber, ParagraphStyling, TextLook, WeightName,
    },
    redact_command::RedactCommand,
    scan_command::ScanCommand,
    stamp_command::{PageBandsCommand, StampRemoval, WatermarkCommand},
};

pub(crate) const USAGE: &str = "\
usage:
  safe-pdf info    <file.pdf> [--page N]
  safe-pdf text    <file.pdf> [--page N]
  safe-pdf render  <file.pdf> <out.png> [--page N] [--scale S | --for-recognition]
  safe-pdf objects <file.pdf> [--page N] [--in-form ID[,ID...]]
  safe-pdf paragraphs <file.pdf> [--page N] [--in-form ID[,ID...]]
  safe-pdf outline <file.pdf>
  safe-pdf stamps  <file.pdf> [--page N]
  safe-pdf find    <file.pdf> <text> [--page N] [--ignore-case] [--whole-words]
                   [--across-lines]
  safe-pdf compare <before.pdf> <after.pdf> [--appearance [--scale S]]
                   [--other-password P]
  safe-pdf check   <file.pdf> [--standard ua-1|ua-2]
  safe-pdf export  <file.pdf> <out.md|out.docx> [--pages LIST] [--format md|docx]

  safe-pdf scans   <file.pdf> [--page N]
  safe-pdf add-recognized-text <file.pdf> <out.pdf> <words.tsv> [--page N]
  safe-pdf straighten-page <file.pdf> <out.pdf> [--page N] [--degrees D]

  safe-pdf replace-text  <file.pdf> <out.pdf> <old> <new> [--page N] [--font FILE]
                         [--ignore-case] [--whole-words] [--reflow]
  safe-pdf style-text    <file.pdf> <out.pdf> <text> [--page N] [--ignore-case]
                         [--whole-words] [LOOK]
  safe-pdf style-paragraph <file.pdf> <out.pdf> --paragraph C,I [--page N] [LOOK]
                         [--align start|center|end|left|right|justify] [--line-spacing S]
                         [--join C,I] [--end-row N]
  LOOK is [--font FILE | --weight regular|bold] [--font-size S] [--fill RRGGBB]
  safe-pdf delete-object <file.pdf> <out.pdf> --object ID [--page N]
  safe-pdf move-object   <file.pdf> <out.pdf> --object ID [--page N] [--by X,Y] [--scale S]
                         [--rotate D]
  safe-pdf duplicate-object <file.pdf> <out.pdf> --object ID [--page N] [--by X,Y]
  safe-pdf copy-object <file.pdf> <out.pdf> --object ID --to-page M [--page N] [--by X,Y]
                       [--in-form ID[,ID...]] [--from <other.pdf> [--other-password P]]
  safe-pdf arrange-object <file.pdf> <out.pdf> --object ID [--page N]
                         --to front|back|forward|backward
  safe-pdf style-object  <file.pdf> <out.pdf> --object ID [--page N]
                         [--fill RRGGBB] [--stroke RRGGBB] [--font-size S]
  safe-pdf replace-image <file.pdf> <out.pdf> <image> --object ID [--page N] [--stretch]
  safe-pdf crop-image    <file.pdf> <out.pdf> --object ID --box LEFT,BOTTOM,RIGHT,TOP [--page N]
  The other commands with --object also take [--in-form ID[,ID...] [--all-uses]]

  safe-pdf move-page   <file.pdf> <out.pdf> --to N [--page N]
  safe-pdf rotate-page <file.pdf> <out.pdf> --degrees D [--page N]
  safe-pdf crop-page   <file.pdf> <out.pdf> --box LEFT,BOTTOM,RIGHT,TOP [--page N]
  safe-pdf remove-page <file.pdf> <out.pdf> [--page N]
  safe-pdf duplicate-page <file.pdf> <out.pdf> [--page N]
  safe-pdf extract-pages <file.pdf> <out.pdf> --pages LIST
  safe-pdf redact <file.pdf> <out.pdf> [<text>...] [--areas PAGE:LEFT,BOTTOM,RIGHT,TOP[;...]]
                  [--match-case] [--whole-words] [--mark RRGGBB|none]
                  [--repeated-text keep|remove] [--attachments keep|remove] [--keep-shared]
                  [--keep-unreadable] [--keep-names NAME[,NAME...]]
                  [--output-password P | --decrypt]
  safe-pdf compress <file.pdf> <out.pdf> [--dpi D] [--quality Q] [--lossy] [--keep-images]
                    [--output-password P | --decrypt]
  safe-pdf merge <file.pdf> <out.pdf> <other.pdf> [--pages LIST] [--at N]
                 [--other-password P]

  safe-pdf add-watermark <file.pdf> <out.pdf> <text>|--image FILE [--pages LIST]
                         [--name NAME] [--font FILE] [--fill RRGGBB] [--opacity O]
                         [--rotate D] [--size S] [--behind]
  safe-pdf add-header-footer <file.pdf> <out.pdf> [--header TEXT] [--footer TEXT]
                         [--pages LIST] [--name NAME] [--font FILE] [--font-size S]
                         [--fill RRGGBB] [--align start|center|end|left|right]
                         [--distance D] [--margin M] [--first-number N]
  safe-pdf remove-stamps <file.pdf> <out.pdf> [--name NAME | --all] [--pages LIST]

  safe-pdf create-from-images <out.pdf> <image>... [--dpi D]
                              [--page-size a4|letter|WIDTHxHEIGHT [--margin M]]

  safe-pdf export-form <file.pdf> <out.fdf|out.xfdf> [--format fdf|xfdf]
  safe-pdf import-form <file.pdf> <out.pdf> <data.fdf|data.xfdf> [--font FILE]

Every command takes --password P. Pages are numbered from 1. `text` separates
pages with a form feed. `render` draws at S pixels per point (default 2, i.e.
144 DPI).

`scans` lists which pages consist of a scan, and whether those have text. With
--for-recognition, `render` keeps the pixels of a scan, between 300 and 600 DPI.
`add-recognized-text` adds the words found on such an image as invisible text. They
come from a table as `tesseract page.png words tsv` writes it, whose page numbers
count unless --page is given. `straighten-page` turns the page back whose lines are
turned clockwise by D degrees, or by an angle that it measures.

`outline` lists the bookmarks with the pages they lead to.

`find` lists where the text occurs within a line, between the text around it.
With --across-lines, it also finds text of a paragraph that continues on the next
line, but not text in forms.

`compare` lists what differs between the texts of two documents, with places in
points. Text that is only on another line or page is the same. Lines that repeat
at the top or bottom of pages are listed once. With --appearance, pages that
belong together are also drawn, at S pixels per point (default 2), and the areas
that look different are listed. Pages that only one document has are listed too,
but are no difference when just the same text takes more pages. The exit status is 0 when nothing differs, 1 when
something does, and 2 when the documents could not be compared.

`check` lists what keeps people from reading the document, by the rules of PDF/UA-1
or --standard, with places in points, and what only a person can judge. No problems
do not prove that it meets the standard. The exit status is 0 without problems, 1
with some, and 2 when the document could not be checked.

`export` writes headings, paragraphs, lists, tables and images as Markdown or a Word
file. What is which is a guess from how it looks. Page headers, page numbers and
drawings are left out. The images of out.md are written to the folder out_images.

`paragraphs` lists the columns of text with the paragraphs found in them, and how
those are set. Distances are in points. Each has the number of its column and its
own, as --paragraph takes them.

`style-text` and `style-paragraph` break the lines of paragraphs again. Where the
paragraphs are found wrongly, --join adds another one to the end of --paragraph,
and --end-row leaves out its rows from the one with this number on, counted from 0.

`objects` lists the identities that --object takes; they can change with every
edit. Commands for one page use the first unless --page is given. `--by` moves
right and up, in points. Objects turn clockwise by D degrees around their center.
Copies are drawn above everything. `forward` and `backward` pass the next object
that overlaps, with what is drawn together with it. `crop-image` takes fractions
of the image, so 0,0,1,0.5 shows its lower half; the rest is hidden, not removed.
New images are JPEG, JPEG 2000 or PNG files and keep their proportions unless
--stretch is given. Font sizes are in points on the page.
Text that the font of the page cannot show uses the TrueType or OpenType file
--font, or else a standard font. With --reflow, `replace-text` also replaces text
that continues on the next line, and breaks the lines of the paragraph again.

`copy-object` draws a copy on page M, where the object is on page N. With --from,
the object and page N are those of <other.pdf>.

--in-form is about the objects that a form draws instead of those of the page. It
takes the ID of a form on the page, followed by that of a form in it and so on.
Only that use of the form changes, unless --all-uses is given. What is outside
the bounds of the form stays hidden.

`move-page` makes the page number N of the result. Pages turn clockwise by D, a
multiple of 90. Crop boxes are in points in the coordinates of the unrotated
page, and what is outside is hidden, not removed.

`extract-pages` keeps only the pages in LIST, such as 1-3,7, in the order they
have. Metadata and attachments stay in the file.

`duplicate-page` inserts a copy after the page. `merge` inserts pages of
<other.pdf>, all or those in LIST such as 1-3,7, before page N or at the end.
Form fields on copied pages keep their values, but are renamed when the name is
taken.

`redact` removes each text wherever the document has it, and all that is in the
areas, which are in points in the coordinates of the unrotated page. The new file
is searched before it is written, and nothing is written when something cannot be
removed. That includes what needs a decision: --repeated-text for text of an area
that bookmarks, metadata, tags or fields repeat, --attachments for files that are
not searched, --keep-shared for content that is also drawn where no area covers
it, --keep-unreadable for text with unknown characters, and --keep-names for names
of layers or colors with one of the texts. Text that images show is not found.

`compress` leaves out unused objects and resources, and reduces images that have at least
twice as many as D pixels per inch (default 150) where they are drawn largest. They keep
at least D. Reduced JPEG and JPEG 2000 images become JPEG images of quality Q, from 1 to
100 (default 80), and with --lossy so do those stored without loss. --keep-images changes
no images. Text and vector graphics stay the same.

`add-watermark` draws text or an image in the center of pages, all or those in LIST.
It is turned clockwise by D degrees (default -45 for text) and then covers the
fraction S of the page (default 0.8). O is its opacity (default 0.3). With --behind,
it is drawn below the content of the page.

`add-header-footer` writes {page} in the texts as the number of the page and {pages} as
that of all pages. With --first-number, the first of the pages in LIST gets number N
and the others follow. The texts are D points (default 24) from the top and bottom
edges, M points (default 54) from the sides, and have to fit within M points.

`stamps` lists headers, footers and watermarks that are marked as such, also by other
software. `remove-stamps` removes those with NAME (default safe-pdf, which those added
without a name get), or with --all all of them. Those within forms are not found.

`create-from-images` makes a page of each JPEG, JPEG 2000 or PNG file. It is as large
as the image at D pixels per inch (default 150), or has the size given, in points,
turned to fit the image, with at least M points around it. The orientation that a
camera states in the file is not applied.

`export-form` writes the values of the form fields, without passwords. `import-form`
fills such values in, and lists those that the form does not accept. Then sums and
the like are calculated from them, but no scripts run.

Edited files are written anew, without what was removed. Encrypted ones are
updated instead, which keeps them encrypted, but what was removed can be
recovered from them. --incremental always does that.";

/// The flags that no value follows.
const SWITCHES: [&str; 17] = [
    "--across-lines",
    "--all",
    "--all-uses",
    "--appearance",
    "--behind",
    "--decrypt",
    "--for-recognition",
    "--ignore-case",
    "--incremental",
    "--keep-images",
    "--keep-shared",
    "--keep-unreadable",
    "--lossy",
    "--match-case",
    "--reflow",
    "--stretch",
    "--whole-words",
];

/// The subcommand and its own arguments.
pub(crate) enum Command {
    Help,
    Info,
    Text,
    Render {
        output: PathBuf,
        scale: RenderScale,
    },
    Scan(ScanCommand),
    Objects(FormPath),
    Paragraphs(FormPath),
    Outline,
    Stamps,
    Export(ExportCommand),
    Find {
        /// What to find.
        query: TextQuery,
        /// Whether it can continue on the next line.
        crosses_lines: bool,
    },
    ExportForm(FormExport),
    Compare(CompareCommand),
    Check(CheckCommand),
    Edit(EditCommand),
    Redact(RedactCommand),
    Compress(CompressCommand),
    /// The input is the file to write.
    CreateFromImages(ImagesCommand),
}

/// How many pixels a page is drawn with.
#[derive(Clone, Copy)]
pub(crate) enum RenderScale {
    /// This many for each point.
    Fixed(f32),
    /// Those of its scan, as far as recognizing text needs them.
    ForRecognition,
}

impl Command {
    /// Whether the command is not about one page or all of them.
    fn takes_no_page(&self) -> bool {
        match self {
            Self::Outline
            | Self::Export(_)
            | Self::ExportForm(_)
            | Self::Redact(_)
            | Self::Compress(_)
            | Self::Compare(_)
            | Self::Check(_)
            | Self::CreateFromImages(_) => true,
            Self::Edit(command) => {
                matches!(
                    command.edit,
                    PageEdit::Extract(_)
                        | PageEdit::Merge { .. }
                        | PageEdit::ImportForm(_)
                        | PageEdit::AddWatermark(_)
                        | PageEdit::AddPageBands(_)
                        | PageEdit::RemoveStamps(_)
                )
            }
            _ => false,
        }
    }
}

/// A parsed command line.
pub(crate) struct Invocation {
    pub(crate) command: Command,
    pub(crate) input: PathBuf,
    /// Zero-based page index, when the command is limited to one page.
    pub(crate) page: Option<usize>,
    pub(crate) password: Option<String>,
}

impl Invocation {
    /// Parses the arguments after the program name.
    pub(crate) fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, CliError> {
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
        let mut arguments = Arguments::collect(args)?;
        let input = arguments.positional("input file")?.into();
        let page = arguments.page()?;
        let password = arguments.option("--password")?;
        let command = arguments.command(&name)?;
        if page.is_some() && command.takes_no_page() {
            return Err(CliError::Usage(format!("{name} does not take --page")));
        }
        if password.is_some() && matches!(command, Command::CreateFromImages(_)) {
            return Err(CliError::Usage(format!("{name} does not take --password")));
        }
        arguments.finish()?;
        Ok(Self {
            command,
            input,
            page,
            password,
        })
    }
}

/// The arguments that are not interpreted yet.
#[derive(Default)]
pub(crate) struct Arguments {
    /// Those without a flag.
    positional: VecDeque<String>,
    /// The values by the flag they follow. Those of switches are empty.
    options: BTreeMap<String, String>,
}

impl Arguments {
    /// Divides `args` into options and others. All after `--` are others.
    fn collect(mut args: impl Iterator<Item = String>) -> Result<Self, CliError> {
        let mut arguments = Self::default();
        while let Some(arg) = args.next() {
            if arg == "--" {
                arguments.positional.extend(args);
                break;
            }
            if !arg.starts_with("--") {
                arguments.positional.push_back(arg);
                continue;
            }
            let value = if SWITCHES.contains(&arg.as_str()) {
                String::new()
            } else {
                args.next()
                    .ok_or_else(|| CliError::Usage(format!("{arg} needs a value")))?
            };
            if arguments.options.contains_key(&arg) {
                return Err(CliError::Usage(format!("{arg} is given twice")));
            }
            arguments.options.insert(arg, value);
        }
        Ok(arguments)
    }

    /// Takes the next argument without a flag, which is the `meaning`.
    pub(crate) fn positional(&mut self, meaning: &str) -> Result<String, CliError> {
        self.positional
            .pop_front()
            .ok_or_else(|| CliError::Usage(format!("missing {meaning}")))
    }

    /// Takes all other arguments without a flag.
    pub(crate) fn remaining(&mut self) -> impl Iterator<Item = String> + use<> {
        std::mem::take(&mut self.positional).into_iter()
    }

    /// Takes what to do with something, which follows `flag`, if it is given.
    pub(crate) fn retention(&mut self, flag: &str) -> Result<Option<Retention>, CliError> {
        match self.option::<String>(flag)?.as_deref() {
            None => Ok(None),
            Some("keep") => Ok(Some(Retention::Keep)),
            Some("remove") => Ok(Some(Retention::Remove)),
            Some(_) => Err(CliError::Usage(format!("{flag} needs keep or remove"))),
        }
    }

    /// Takes the value of `flag`, if it is given.
    pub(crate) fn option<T: FromStr>(&mut self, flag: &str) -> Result<Option<T>, CliError> {
        let Some(value) = self.options.remove(flag) else {
            return Ok(None);
        };
        match value.parse() {
            Ok(value) => Ok(Some(value)),
            Err(_) => Err(CliError::Usage(format!("{flag} needs a valid value"))),
        }
    }

    /// Takes the value of `flag`, which has to be given.
    fn required<T: FromStr>(&mut self, flag: &str) -> Result<T, CliError> {
        self.option(flag)?
            .ok_or_else(|| CliError::Usage(format!("missing {flag}")))
    }

    /// Takes the switch `flag`, and tells whether it is given.
    pub(crate) fn switch(&mut self, flag: &str) -> bool {
        self.options.remove(flag).is_some()
    }

    /// Takes the zero-based index of the page.
    fn page(&mut self) -> Result<Option<usize>, CliError> {
        self.page_index("--page")
    }

    /// Takes the page number that follows `flag`, as a zero-based index.
    fn page_index(&mut self, flag: &str) -> Result<Option<usize>, CliError> {
        let Some(number) = self.option::<usize>(flag)? else {
            return Ok(None);
        };
        match number.checked_sub(1) {
            Some(index) => Ok(Some(index)),
            None => Err(CliError::Usage("pages are numbered from 1".into())),
        }
    }

    /// Takes the text to find, and how it is compared.
    fn query(&mut self) -> Result<TextQuery, CliError> {
        let text = self.positional("text to find")?;
        if text.is_empty() {
            return Err(CliError::Usage("the text to find is empty".into()));
        }
        Ok(TextQuery {
            text,
            matches_case: !self.switch("--ignore-case"),
            whole_words: self.switch("--whole-words"),
        })
    }

    /// Takes the new look of text.
    fn look(&mut self) -> Result<TextLook, CliError> {
        let weight: Option<WeightName> = self.option("--weight")?;
        let look = TextLook {
            font: self.option("--font")?,
            weight: weight.map(|weight| weight.0),
            size: self.option("--font-size")?,
            color: self.option("--fill")?.map(HexColor::into_spec),
        };
        if look.font.is_some() && look.weight.is_some() {
            return Err(CliError::Usage(
                "--font and --weight exclude each other".into(),
            ));
        }
        Ok(look)
    }

    /// Takes the arguments of the command `name`.
    fn command(&mut self, name: &str) -> Result<Command, CliError> {
        Ok(match name {
            "info" => Command::Info,
            "text" => Command::Text,
            "objects" => Command::Objects(self.option("--in-form")?.unwrap_or_default()),
            "paragraphs" => Command::Paragraphs(self.option("--in-form")?.unwrap_or_default()),
            "outline" => Command::Outline,
            "stamps" => Command::Stamps,
            "create-from-images" => Command::CreateFromImages(ImagesCommand::parse(self)?),
            "compress" => Command::Compress(CompressCommand::parse(self)?),
            "export" => Command::Export(ExportCommand::parse(self)?),
            "redact" => Command::Redact(RedactCommand::parse(self)?),
            "find" => Command::Find {
                query: self.query()?,
                crosses_lines: self.switch("--across-lines"),
            },
            "export-form" => Command::ExportForm(FormExport {
                output: self.positional("output file")?.into(),
                format: self.option("--format")?,
            }),
            "compare" => {
                let draws_pages = self.switch("--appearance");
                let scale = draws_pages.then(|| self.option("--scale")).transpose()?;
                Command::Compare(CompareCommand {
                    other: self.positional("other document")?.into(),
                    other_password: self.option("--other-password")?,
                    appearance_scale: scale.map(|scale| scale.unwrap_or(2.0)),
                })
            }
            "check" => Command::Check(CheckCommand {
                standard: self.option("--standard")?.unwrap_or_default(),
            }),
            "render" => Command::Render {
                output: self.positional("output file")?.into(),
                scale: if self.switch("--for-recognition") {
                    RenderScale::ForRecognition
                } else {
                    RenderScale::Fixed(self.option("--scale")?.unwrap_or(2.0))
                },
            },
            _ => {
                if let Some(command) = ScanCommand::parse(name, self)? {
                    return Ok(Command::Scan(command));
                }
                let Some(kind) = EditKind::named(name) else {
                    return Err(CliError::Usage(format!("unknown command {name}")));
                };
                Command::Edit(EditCommand {
                    output: self.positional("output file")?.into(),
                    is_incremental: self.switch("--incremental"),
                    edit: self.page_edit(kind)?,
                })
            }
        })
    }

    /// Takes the arguments of an editing command.
    fn page_edit(&mut self, kind: EditKind) -> Result<PageEdit, CliError> {
        let change = match kind {
            EditKind::ReplaceText => {
                return Ok(PageEdit::ReplaceText {
                    query: self.query()?,
                    new: self.positional("new text")?,
                    font: self.option("--font")?,
                    is_reflowed: self.switch("--reflow"),
                });
            }
            EditKind::StyleText => {
                let query = self.query()?;
                let look = self.look()?;
                if look.is_empty() {
                    let message = "missing --font, --weight, --font-size or --fill";
                    return Err(CliError::Usage(message.into()));
                }
                let command = ParagraphCommand::StyleText { query, look };
                return Ok(PageEdit::StyleParagraphs(command));
            }
            EditKind::StyleParagraph => {
                let ParagraphNumber(paragraph) = self.required("--paragraph")?;
                let next: Option<ParagraphNumber> = self.option("--join")?;
                let alignment: Option<AlignmentName> = self.option("--align")?;
                let styling = ParagraphStyling {
                    paragraph,
                    next: next.map(|next| next.0),
                    end_row: self.option("--end-row")?,
                    look: self.look()?,
                    alignment: alignment.map(|alignment| alignment.0),
                    line_spacing: self.option("--line-spacing")?,
                };
                let command = ParagraphCommand::StyleParagraph(styling);
                return Ok(PageEdit::StyleParagraphs(command));
            }
            EditKind::CopyObject => {
                let to = self.page_index("--to-page")?;
                let Offset { x, y } = self.option("--by")?.unwrap_or_default();
                let source = match self.option("--from")? {
                    Some(file) => Some(OtherDocument {
                        file,
                        password: self.option("--other-password")?,
                    }),
                    None => None,
                };
                return Ok(PageEdit::CopyObject {
                    object: PageObjectId(self.required("--object")?),
                    form: self.option("--in-form")?.unwrap_or_default(),
                    source,
                    to: to.ok_or_else(|| CliError::Usage("missing --to-page".into()))?,
                    offset: Transform::from_translate(x, y),
                });
            }
            EditKind::MovePage => {
                let to = self.page_index("--to")?;
                return to
                    .map(PageEdit::Move)
                    .ok_or_else(|| CliError::Usage("missing --to".into()));
            }
            EditKind::RotatePage => {
                let degrees = self.required("--degrees")?;
                let turn = QuarterTurn::from_degrees(degrees)
                    .ok_or_else(|| CliError::Usage("--degrees needs a multiple of 90".into()))?;
                return Ok(PageEdit::Rotate(turn));
            }
            EditKind::CropPage => {
                let PageBox(bounds) = self.required("--box")?;
                return Ok(PageEdit::Crop(bounds));
            }
            EditKind::RemovePage => return Ok(PageEdit::Remove),
            EditKind::ExtractPages => return Ok(PageEdit::Extract(self.required("--pages")?)),
            EditKind::DuplicatePage => return Ok(PageEdit::Duplicate),
            EditKind::Merge => {
                return Ok(PageEdit::Merge {
                    file: self.positional("other document")?.into(),
                    password: self.option("--other-password")?,
                    pages: self.option("--pages")?,
                    before: self.page_index("--at")?,
                });
            }
            EditKind::ImportForm => {
                return Ok(PageEdit::ImportForm(FormImport {
                    data: self.positional("form data")?.into(),
                    font: self.option("--font")?,
                }));
            }
            EditKind::AddWatermark => {
                return Ok(PageEdit::AddWatermark(WatermarkCommand::parse(self)?));
            }
            EditKind::AddPageBands => {
                return Ok(PageEdit::AddPageBands(PageBandsCommand::parse(self)?));
            }
            EditKind::RemoveStamps => {
                return Ok(PageEdit::RemoveStamps(StampRemoval::parse(self)?));
            }
            EditKind::DeleteObject => ObjectChange::Delete,
            EditKind::MoveObject => {
                let by: Option<Offset> = self.option("--by")?;
                let scale = self.option("--scale")?;
                let rotation = self.option("--rotate")?;
                if by.is_none() && scale.is_none() && rotation.is_none() {
                    let message = "missing --by, --scale or --rotate";
                    return Err(CliError::Usage(message.into()));
                }
                let Offset { x, y } = by.unwrap_or_default();
                ObjectChange::Move {
                    x,
                    y,
                    scale,
                    rotation,
                }
            }
            EditKind::DuplicateObject => {
                let Offset { x, y } = self.option("--by")?.unwrap_or_default();
                ObjectChange::Duplicate { x, y }
            }
            EditKind::ArrangeObject => {
                let Order(order) = self.required("--to")?;
                ObjectChange::Arrange(order)
            }
            EditKind::StyleObject => {
                let style = pdf_writer::ObjectStyle {
                    fill: self.option("--fill")?.map(HexColor::into_spec),
                    stroke: self.option("--stroke")?.map(HexColor::into_spec),
                    font_size: self.option("--font-size")?,
                };
                if style == pdf_writer::ObjectStyle::default() {
                    let message = "missing --fill, --stroke or --font-size";
                    return Err(CliError::Usage(message.into()));
                }
                ObjectChange::Style(style)
            }
            EditKind::ReplaceImage => ObjectChange::ReplaceImage {
                file: self.positional("new image")?.into(),
                is_stretched: self.switch("--stretch"),
            },
            EditKind::CropImage => {
                let PageBox(visible) = self.required("--box")?;
                ObjectChange::Crop(visible)
            }
        };
        let form: Option<FormPath> = self.option("--in-form")?;
        let uses = if self.switch("--all-uses") {
            FormUses::All
        } else {
            FormUses::This
        };
        if form.is_none() && uses == FormUses::All {
            return Err(CliError::Usage("--all-uses needs --in-form".into()));
        }
        let target = ObjectTarget {
            object: self.required("--object")?,
            form: form.unwrap_or_default(),
            uses,
        };
        Ok(PageEdit::ChangeObject { target, change })
    }

    /// Fails when an argument was not taken.
    fn finish(self) -> Result<(), CliError> {
        if let Some(extra) = self.positional.front() {
            return Err(CliError::Usage(format!("unexpected argument {extra}")));
        }
        if let Some(flag) = self.options.keys().next() {
            return Err(CliError::Usage(format!("unexpected option {flag}")));
        }
        Ok(())
    }
}

/// The editing commands.
#[derive(Clone, Copy)]
enum EditKind {
    ReplaceText,
    StyleText,
    StyleParagraph,
    DeleteObject,
    MoveObject,
    DuplicateObject,
    CopyObject,
    ArrangeObject,
    StyleObject,
    ReplaceImage,
    CropImage,
    MovePage,
    RotatePage,
    CropPage,
    RemovePage,
    ExtractPages,
    DuplicatePage,
    Merge,
    ImportForm,
    AddWatermark,
    AddPageBands,
    RemoveStamps,
}

impl EditKind {
    /// The command called `name`.
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "replace-text" => Self::ReplaceText,
            "style-text" => Self::StyleText,
            "style-paragraph" => Self::StyleParagraph,
            "delete-object" => Self::DeleteObject,
            "move-object" => Self::MoveObject,
            "duplicate-object" => Self::DuplicateObject,
            "copy-object" => Self::CopyObject,
            "arrange-object" => Self::ArrangeObject,
            "style-object" => Self::StyleObject,
            "replace-image" => Self::ReplaceImage,
            "crop-image" => Self::CropImage,
            "move-page" => Self::MovePage,
            "rotate-page" => Self::RotatePage,
            "crop-page" => Self::CropPage,
            "remove-page" => Self::RemovePage,
            "extract-pages" => Self::ExtractPages,
            "duplicate-page" => Self::DuplicatePage,
            "merge" => Self::Merge,
            "import-form" => Self::ImportForm,
            "add-watermark" => Self::AddWatermark,
            "add-header-footer" => Self::AddPageBands,
            "remove-stamps" => Self::RemoveStamps,
            _ => return None,
        })
    }
}

/// A place in the drawing order, written as a word.
struct Order(DrawingOrder);

impl FromStr for Order {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Ok(Self(match text {
            "front" => DrawingOrder::Front,
            "back" => DrawingOrder::Back,
            "forward" => DrawingOrder::Forward,
            "backward" => DrawingOrder::Backward,
            _ => return Err(format!("{text} is not a place in the drawing order")),
        }))
    }
}

/// A distance written as `X,Y`.
#[derive(Default)]
struct Offset {
    x: f32,
    y: f32,
}

impl FromStr for Offset {
    type Err = std::num::ParseFloatError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (x, y) = text.split_once(',').unwrap_or((text, "0"));
        Ok(Self {
            x: x.trim().parse()?,
            y: y.trim().parse()?,
        })
    }
}

/// A rectangle written as `LEFT,BOTTOM,RIGHT,TOP`.
pub(crate) struct PageBox(pub(crate) Rect);

impl FromStr for PageBox {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let edges = text
            .split(',')
            .map(|edge| edge.trim().parse::<f32>())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| error.to_string())?;
        let edges: [f32; 4] = edges
            .try_into()
            .map_err(|_| format!("{text} is not a rectangle"))?;
        Ok(Self(Rect::from(edges)))
    }
}

/// A color written as six hexadecimal digits, with or without `#`.
pub(crate) struct HexColor(u32);

impl FromStr for HexColor {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let digits = text.strip_prefix('#').unwrap_or(text);
        let is_color = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
        if !is_color {
            return Err(format!("{text} is not a color"));
        }
        u32::from_str_radix(digits, 16)
            .map(Self)
            .map_err(|error| error.to_string())
    }
}

impl HexColor {
    /// The color as it is written to a page.
    pub(crate) fn into_spec(self) -> ColorSpec {
        let [_, red, green, blue] = self.0.to_be_bytes();
        ColorSpec::Rgb([red, green, blue].map(|component| f32::from(component) / 255.0))
    }
}

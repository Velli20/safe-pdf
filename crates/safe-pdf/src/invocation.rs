//! The command line.

use std::{
    collections::{BTreeMap, VecDeque},
    path::PathBuf,
    str::FromStr,
};

use pdf_writer::ColorSpec;

use crate::{
    cli_error::CliError,
    edit_command::{EditCommand, ObjectChange, PageEdit},
};

pub(crate) const USAGE: &str = "\
usage:
  safe-pdf info    <file.pdf> [--page N]
  safe-pdf text    <file.pdf> [--page N]
  safe-pdf render  <file.pdf> <out.png> [--page N] [--scale S]
  safe-pdf objects <file.pdf> [--page N]

  safe-pdf replace-text  <file.pdf> <out.pdf> <old> <new> [--page N] [--font FILE]
  safe-pdf delete-object <file.pdf> <out.pdf> --object ID [--page N]
  safe-pdf move-object   <file.pdf> <out.pdf> --object ID [--page N] [--by X,Y] [--scale S]
  safe-pdf style-object  <file.pdf> <out.pdf> --object ID [--page N]
                         [--fill RRGGBB] [--stroke RRGGBB] [--font-size S]
  safe-pdf replace-image <file.pdf> <out.pdf> <image> --object ID [--page N] [--stretch]

Every command takes --password P. Pages are numbered from 1. `text` separates
pages with a form feed. `render` draws at S pixels per point (default 2, i.e.
144 DPI).

`objects` lists the identities that --object takes; they can change with every
edit. Commands for one page use the first unless --page is given. `--by` moves
right and up, in points. New images are JPEG or JPEG 2000 files and keep their
proportions unless --stretch is given. Font sizes are in points on the page.
Text that the font of the page cannot show uses the TrueType or OpenType file
--font, or else a standard font.

Edited files are written anew, without what was removed. Encrypted ones are
updated instead, which keeps them encrypted, but what was removed can be
recovered from them. --incremental always does that.";

/// The flags that no value follows.
const SWITCHES: [&str; 2] = ["--incremental", "--stretch"];

/// The subcommand and its own arguments.
pub(crate) enum Command {
    Help,
    Info,
    Text,
    Render { output: PathBuf, scale: f32 },
    Objects,
    Edit(EditCommand),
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
struct Arguments {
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
            arguments.options.insert(arg, value);
        }
        Ok(arguments)
    }

    /// Takes the next argument without a flag, which is the `meaning`.
    fn positional(&mut self, meaning: &str) -> Result<String, CliError> {
        self.positional
            .pop_front()
            .ok_or_else(|| CliError::Usage(format!("missing {meaning}")))
    }

    /// Takes the value of `flag`, if it is given.
    fn option<T: FromStr>(&mut self, flag: &str) -> Result<Option<T>, CliError> {
        let Some(value) = self.options.remove(flag) else {
            return Ok(None);
        };
        match value.parse() {
            Ok(value) => Ok(Some(value)),
            Err(_) => Err(CliError::Usage(format!("{flag} needs a valid value"))),
        }
    }

    /// Takes the switch `flag`, and tells whether it is given.
    fn switch(&mut self, flag: &str) -> bool {
        self.options.remove(flag).is_some()
    }

    /// Takes the zero-based index of the page.
    fn page(&mut self) -> Result<Option<usize>, CliError> {
        let Some(number) = self.option::<usize>("--page")? else {
            return Ok(None);
        };
        match number.checked_sub(1) {
            Some(index) => Ok(Some(index)),
            None => Err(CliError::Usage("pages are numbered from 1".into())),
        }
    }

    /// Takes the arguments of the command `name`.
    fn command(&mut self, name: &str) -> Result<Command, CliError> {
        Ok(match name {
            "info" => Command::Info,
            "text" => Command::Text,
            "objects" => Command::Objects,
            "render" => Command::Render {
                output: self.positional("output file")?.into(),
                scale: self.option("--scale")?.unwrap_or(2.0),
            },
            _ => {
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
                    old: self.positional("text to replace")?,
                    new: self.positional("new text")?,
                    font: self.option("--font")?,
                });
            }
            EditKind::DeleteObject => ObjectChange::Delete,
            EditKind::MoveObject => {
                let by: Option<Offset> = self.option("--by")?;
                let scale = self.option("--scale")?;
                if by.is_none() && scale.is_none() {
                    return Err(CliError::Usage("missing --by or --scale".into()));
                }
                let Offset { x, y } = by.unwrap_or_default();
                ObjectChange::Move { x, y, scale }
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
        };
        let object = self
            .option("--object")?
            .ok_or_else(|| CliError::Usage("missing --object".into()))?;
        Ok(PageEdit::ChangeObject { object, change })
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
    DeleteObject,
    MoveObject,
    StyleObject,
    ReplaceImage,
}

impl EditKind {
    /// The command called `name`.
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "replace-text" => Self::ReplaceText,
            "delete-object" => Self::DeleteObject,
            "move-object" => Self::MoveObject,
            "style-object" => Self::StyleObject,
            "replace-image" => Self::ReplaceImage,
            _ => return None,
        })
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

/// A color written as six hexadecimal digits, with or without `#`.
struct HexColor(u32);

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
    fn into_spec(self) -> ColorSpec {
        let [_, red, green, blue] = self.0.to_be_bytes();
        ColorSpec::Rgb([red, green, blue].map(|component| f32::from(component) / 255.0))
    }
}

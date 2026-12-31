//! The command that removes content for good.

use std::{io::Write, path::PathBuf, str::FromStr};

use pdf_graphics::quad::Quad;
use pdf_writer::{
    AttachedFiles, EncryptionSettings, Permissions, Redaction, RedactionArea, RedactionReport,
    RepeatedText, SaveOptions, SharedContent, UnreadableText,
};
use safe_pdf::{Document, TextQuery};

use crate::{
    cli_error::{CliError, write_file},
    invocation::{Arguments, HexColor, PageBox},
};

/// Writes a document without some of its content.
pub(crate) struct RedactCommand {
    /// The file to write.
    output: PathBuf,
    /// What to remove.
    redaction: Redaction,
    /// The password of the new file.
    password: Option<String>,
    /// Whether the new file of an encrypted document can do without a password.
    is_decrypted: bool,
}

impl RedactCommand {
    /// Takes the arguments of the command.
    pub(crate) fn parse(arguments: &mut Arguments) -> Result<Self, CliError> {
        let output = arguments.positional("output file")?.into();
        let matches_case = arguments.switch("--match-case");
        let whole_words = arguments.switch("--whole-words");
        let texts = arguments.remaining().map(|text| TextQuery {
            text,
            matches_case,
            whole_words,
        });
        let texts: Vec<TextQuery> = texts.collect();
        let areas = arguments.option::<AreaList>("--areas")?;
        if texts.is_empty() && areas.is_none() {
            let message = "missing text to remove or --areas";
            return Err(CliError::Usage(message.into()));
        }
        let mut redaction = Redaction {
            areas: areas.map(|AreaList(areas)| areas).unwrap_or_default(),
            texts,
            ..Redaction::default()
        };
        if let Some(Mark(mark)) = arguments.option("--mark")? {
            redaction.mark = mark.map(HexColor::into_spec);
        }
        match arguments.decision("--repeated-text")? {
            Some(Decision::Keep) => redaction.repeated_text = RepeatedText::Keep,
            Some(Decision::Remove) => redaction.repeated_text = RepeatedText::Remove,
            None => {}
        }
        match arguments.decision("--attachments")? {
            Some(Decision::Keep) => redaction.attachments = AttachedFiles::Keep,
            Some(Decision::Remove) => redaction.attachments = AttachedFiles::Remove,
            None => {}
        }
        if arguments.switch("--keep-shared") {
            redaction.shared_content = SharedContent::Keep;
        }
        if arguments.switch("--keep-unreadable") {
            redaction.unreadable_text = UnreadableText::Keep;
        }
        if let Some(names) = arguments.option::<String>("--keep-names")? {
            redaction.kept_names = names.split(',').map(str::to_owned).collect();
        }
        Ok(Self {
            output,
            redaction,
            password: arguments.option("--output-password")?,
            is_decrypted: arguments.switch("--decrypt"),
        })
    }

    /// Writes the redacted `document` and prints what was removed.
    pub(crate) fn run(&self, document: Document, out: &mut impl Write) -> Result<(), CliError> {
        let count = document.page_count();
        let missing = self.redaction.areas.iter().find(|area| area.page >= count);
        if let Some(RedactionArea { page: index, .. }) = missing {
            return Err(CliError::NoSuchPage {
                index: *index,
                count,
            });
        }
        let mut editor = document.edit();
        let is_unprotected = self.password.is_none() && !self.is_decrypted;
        if is_unprotected && editor.document_editor().is_encrypted() {
            return Err(CliError::UnprotectedOutput);
        }
        let options = SaveOptions {
            encryption: self.password.as_ref().map(|password| EncryptionSettings {
                user_password: password.clone(),
                owner_password: password.clone(),
                permissions: Permissions::all(),
                encrypt_metadata: true,
            }),
            ..SaveOptions::default()
        };
        let mut bytes = Vec::new();
        let report = editor.save_redacted(&self.redaction, &options, &mut bytes)?;
        if self.redaction.areas.is_empty() && is_untouched(&report) {
            return Err(CliError::NothingToRedact);
        }
        write_file(&self.output, &bytes)?;
        print_report(&report, out)
    }
}

/// Whether nothing was removed.
fn is_untouched(report: &RedactionReport) -> bool {
    *report
        == RedactionReport {
            unreadable_glyphs: report.unreadable_glyphs,
            unsearched_images: report.unsearched_images,
            checked_objects: report.checked_objects,
            kept_attachments: report.kept_attachments,
            ..RedactionReport::default()
        }
}

/// Prints what `report` counted, without what there was none of.
fn print_report(report: &RedactionReport, out: &mut impl Write) -> Result<(), CliError> {
    let removed = [
        ("glyphs", report.glyphs),
        ("images", report.removed_images),
        ("paths, in whole or part", report.paths),
        ("annotations", report.annotations),
        ("form fields", report.fields),
        ("tag descriptions", report.tags),
        ("metadata streams", report.metadata),
        ("attached files", report.removed_attachments),
    ];
    let removed = removed.map(|(name, count)| (count, format!("removed: {name}")));
    let others = [
        (report.overwritten_images, "overwritten in part: images"),
        (
            report.strings,
            "shortened: strings of tags, bookmarks, metadata and fields",
        ),
        (
            report.kept_attachments,
            "NOT searched, kept: attached files",
        ),
        (
            report.unreadable_glyphs,
            "NOT searched, kept: glyphs of unknown meaning",
        ),
        (
            report.unsearched_images,
            "NOT searched for text that they show: images",
        ),
        (report.checked_objects, "checked: objects of the new file"),
    ];
    let others = others.map(|(count, line)| (count, line.to_owned()));
    for (count, line) in removed.into_iter().chain(others) {
        if count > 0 {
            writeln!(out, "{count} {line}")?;
        }
    }
    Ok(())
}

/// What to do with something that needs a decision.
#[derive(Clone, Copy)]
pub(crate) enum Decision {
    Keep,
    Remove,
}

impl FromStr for Decision {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            "keep" => Ok(Self::Keep),
            "remove" => Ok(Self::Remove),
            _ => Err(format!("{text} is neither keep nor remove")),
        }
    }
}

/// The color of the boxes for removed content, or `none`.
struct Mark(Option<HexColor>);

impl FromStr for Mark {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == "none" {
            return Ok(Self(None));
        }
        text.parse().map(|color| Self(Some(color)))
    }
}

/// Areas written as `PAGE:LEFT,BOTTOM,RIGHT,TOP`, divided by semicolons.
struct AreaList(Vec<RedactionArea>);

impl FromStr for AreaList {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let areas = text.split(';').map(|part| {
            let (page, area) = part
                .split_once(':')
                .ok_or_else(|| format!("{part} has no page"))?;
            let page = page.trim().parse::<usize>().ok();
            let page = page.and_then(|number| number.checked_sub(1));
            let PageBox(area) = area.parse()?;
            Ok(RedactionArea {
                page: page.ok_or_else(|| format!("{part} has no page number"))?,
                quad: Quad::from(area.normalized()),
            })
        });
        areas.collect::<Result<_, String>>().map(Self)
    }
}

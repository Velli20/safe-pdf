//! The command that makes files smaller.

use std::{io::Write, path::PathBuf};

use pdf_writer::{CompressionLevel, EncryptionSettings, SaveOptions, SizeReduction, SizeReport};
use safe_pdf::Document;

use crate::{
    cli_error::{CliError, write_file},
    invocation::Arguments,
};

/// Writes a document in less space.
pub(crate) struct CompressCommand {
    /// The file to write.
    output: PathBuf,
    /// What is made smaller.
    reduction: SizeReduction,
    /// The password of the new file.
    password: Option<String>,
    /// Whether an encrypted document is written without encryption.
    decrypts: bool,
}

impl CompressCommand {
    /// Takes the arguments of the command.
    pub(crate) fn parse(arguments: &mut Arguments) -> Result<Self, CliError> {
        let defaults = SizeReduction::default();
        let reduction = SizeReduction {
            changes_images: !arguments.switch("--keep-images"),
            resolution: arguments.option("--dpi")?.unwrap_or(defaults.resolution),
            quality: arguments.option("--quality")?.unwrap_or(defaults.quality),
            allows_loss: arguments.switch("--lossy"),
        };
        if !reduction.resolution.is_finite() || reduction.resolution <= 0.0 {
            return Err(CliError::Usage("--dpi needs a positive number".into()));
        }
        if !(1..=100).contains(&reduction.quality) {
            return Err(CliError::Usage(
                "--quality needs a number from 1 to 100".into(),
            ));
        }
        Ok(Self {
            output: arguments.positional("output file")?.into(),
            reduction,
            password: arguments.option("--output-password")?,
            decrypts: arguments.switch("--decrypt"),
        })
    }

    /// Writes `document`, whose file is `length` bytes long, and prints what was made smaller.
    pub(crate) fn run(
        &self,
        document: Document,
        length: u64,
        out: &mut impl Write,
    ) -> Result<(), CliError> {
        let mut editor = document.edit();
        if editor.is_encrypted() && self.password.is_none() && !self.decrypts {
            return Err(CliError::UnprotectedOutput);
        }
        let report = editor.reduce_size(&self.reduction)?;
        let password = self.password.as_deref();
        let options = SaveOptions {
            compression: CompressionLevel::Smallest,
            encryption: password.map(EncryptionSettings::with_password),
            ..SaveOptions::default()
        };
        let mut file = Vec::new();
        editor.save_with_options(&options, &mut file)?;
        write_file(&self.output, &file)?;
        print_report(&report, out)?;
        let written = file.len();
        writeln!(
            out,
            "wrote {}: {written} bytes instead of {length}",
            self.output.display()
        )?;
        Ok(())
    }
}

/// Prints what `report` counted.
fn print_report(report: &SizeReport, out: &mut impl Write) -> Result<(), CliError> {
    if report.is_usage_unknown {
        writeln!(
            out,
            "note: images and resources were kept, since it is not certain what the pages use"
        )?;
        return Ok(());
    }
    writeln!(
        out,
        "{} images take {} bytes instead of {}",
        report.images, report.image_bytes_after, report.image_bytes_before
    )?;
    writeln!(out, "{} unused resources were removed", report.resources)?;
    Ok(())
}

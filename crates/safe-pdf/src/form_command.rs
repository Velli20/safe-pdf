//! Commands that take values out of forms and fill them in.

use std::{
    io::Write,
    path::{Path, PathBuf},
    str::FromStr,
};

use safe_pdf::{Editor, FormData, FormDataFormat};

use crate::cli_error::{CliError, read_file, write_file};

/// The values of the fields of a form, written to a file of their own.
pub(crate) struct FormExport {
    /// The file to write.
    pub(crate) output: PathBuf,
    /// Its format; that of its extension when `None`.
    pub(crate) format: Option<DataFormat>,
}

/// A file with values to fill into a form.
pub(crate) struct FormImport {
    /// The file.
    pub(crate) data: PathBuf,
    /// The font file for the values, unless a standard font is used.
    pub(crate) font: Option<PathBuf>,
}

/// A format as it is given in the command line.
pub(crate) struct DataFormat(FormDataFormat);

/// The text names no format.
#[derive(Debug)]
pub(crate) struct UnknownDataFormat;

impl FromStr for DataFormat {
    type Err = UnknownDataFormat;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name.to_ascii_lowercase().as_str() {
            "fdf" => Ok(Self(FormDataFormat::Fdf)),
            "xfdf" => Ok(Self(FormDataFormat::Xfdf)),
            _ => Err(UnknownDataFormat),
        }
    }
}

impl DataFormat {
    /// The format that the extension of `file` stands for.
    fn of_file(file: &Path) -> Option<Self> {
        file.extension()?.to_str()?.parse().ok()
    }
}

impl FormExport {
    /// Writes the values in the form of `editor`.
    pub(crate) fn run(&self, mut editor: Editor, out: &mut impl Write) -> Result<(), CliError> {
        let by_name = DataFormat::of_file(&self.output);
        let DataFormat(format) = self
            .format
            .as_ref()
            .or(by_name.as_ref())
            .ok_or_else(|| CliError::Usage("missing --format fdf|xfdf".into()))?;
        let data = editor.form_data()?;
        write_file(&self.output, &data.write(*format)?)?;
        let count = data.fields.len();
        writeln!(out, "wrote {count} fields to {}", self.output.display())?;
        Ok(())
    }
}

impl FormImport {
    /// Fills the values into the form of `editor`, and tells which were not accepted.
    pub(crate) fn run(&self, editor: &mut Editor, out: &mut impl Write) -> Result<(), CliError> {
        let data = FormData::read(&read_file(&self.data)?)?;
        let font = match &self.font {
            Some(path) => Some(editor.embed_font(read_file(path)?)?),
            None => None,
        };
        let report = editor.fill_form(&data, font)?;
        writeln!(out, "changed {} fields", report.changed.len())?;
        for rejected in &report.rejected {
            writeln!(
                out,
                "note: {:?} was not filled in: {}",
                rejected.name, rejected.reason
            )?;
        }
        Ok(())
    }
}

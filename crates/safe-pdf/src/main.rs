//! `safe-pdf`: inspect, extract text from, render, and edit PDF files.

mod check_command;
mod cli_error;
mod commands;
mod compare_command;
mod compress_command;
mod edit_command;
mod export_command;
mod form_command;
mod form_path;
mod images_command;
mod invocation;
mod page_list;
mod paragraph_command;
mod redact_command;
mod scan_command;
mod stamp_command;
mod word_table;

use std::process::ExitCode;

use commands::Outcome;
use invocation::Invocation;

/// The exit status when documents that are compared differ, or one that is checked has problems.
const DIFFERENT: u8 = 1;
/// The exit status when documents could not be compared or checked.
const NOT_COMPARED: u8 = 2;

fn main() -> ExitCode {
    let command = std::env::args().nth(1);
    let has_verdict = matches!(command.as_deref(), Some("compare" | "check"));
    let result = Invocation::parse(std::env::args().skip(1))
        .and_then(|invocation| invocation.run(&mut std::io::stdout().lock()));
    match result {
        Ok(Outcome::Done) => ExitCode::SUCCESS,
        Ok(Outcome::Different | Outcome::Flawed) => ExitCode::from(DIFFERENT),
        Err(error) => {
            eprintln!("safe-pdf: {error}");
            if has_verdict {
                ExitCode::from(NOT_COMPARED)
            } else {
                ExitCode::FAILURE
            }
        }
    }
}

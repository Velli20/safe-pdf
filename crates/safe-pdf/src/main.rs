//! `safe-pdf`: inspect, extract text from, render, and edit PDF files.

mod cli_error;
mod commands;
mod edit_command;
mod form_path;
mod invocation;
mod page_list;
mod paragraph_command;
mod redact_command;

use std::process::ExitCode;

use invocation::Invocation;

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

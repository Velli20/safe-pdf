//! Reproducible annotation declarations. Export is explicit, never a generated test.
use anyhow::{Context, Result, bail};
use pdf_annotation_core::{ActionReceipt, AnnotationCommandRequest, AnnotationReceipt};
use pdf_web::WebAnnotationEntry;
use std::path::Path;
use ts_rs::TS;

/// The file that the Rust types name as the place they are exported to.
const CONTRACT_FILE: &str = "annotation_contract.ts";
/// The checked-in contract. A declaration file can be used from the package as it is.
const CONTRACT_DECLARATIONS: &str = "crates/pdf-web/js/annotation_contract.d.ts";

/// Generates into a scratch directory first so removed Rust types cannot survive
/// ts-rs's incremental file merging. Check mode leaves the checked-in file untouched.
pub(crate) fn generate(check: bool) -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("workspace root")?;
    let output = root.join("target/annotation-types");
    std::fs::create_dir_all(&output)?;
    let generated = output.join(CONTRACT_FILE);
    if generated.exists() {
        std::fs::remove_file(&generated)?;
    }
    let config = ts_rs::Config::new().with_out_dir(&output);
    WebAnnotationEntry::export_all(&config)?;
    AnnotationCommandRequest::export_all(&config)?;
    AnnotationReceipt::export_all(&config)?;
    ActionReceipt::export_all(&config)?;
    // ts-rs emits spaces before newlines; normalize deterministically for review.
    let generated_text = std::fs::read_to_string(&generated)?;
    let contents = (generated_text
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        + "\n")
        .into_bytes();
    let destination = root.join(CONTRACT_DECLARATIONS);
    if check {
        if std::fs::read(&destination).context("generate annotation types first")? != contents {
            bail!("annotation contract is stale; run cargo xtask annotation-types");
        }
    } else {
        std::fs::write(destination, contents)?;
    }
    Ok(())
}

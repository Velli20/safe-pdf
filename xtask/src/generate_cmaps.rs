//! `cargo xtask generate-cmaps`: encodes Adobe CMap resources into the predefined CMap table.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use pdf_cmap::{PredefinedCMapResource, PredefinedTableCMaps};

/// Encodes every CMap resource under `source_dir` into the table at `output`.
///
/// Relative paths are resolved from the workspace `root`.
pub(crate) fn generate_cmaps(root: &Path, source_dir: &Path, output: &Path) -> Result<()> {
    let source_dir = root.join(source_dir);
    let output = root.join(output);

    let mut files = Vec::new();
    collect_files(&source_dir, &mut files)?;

    let mut cmaps = Vec::new();
    for file in files {
        let data = fs::read(&file)
            .with_context(|| format!("Failed to read CMap source {}", file.display()))?;
        if let Some(cmap) = PredefinedCMapResource::parse(&data)
            .with_context(|| format!("Failed to parse CMap source {}", file.display()))?
        {
            cmaps.push(cmap);
        }
    }
    let cmaps: PredefinedTableCMaps = cmaps.into_iter().collect();

    let table = cmaps.encode().context("Failed to encode the CMap table")?;
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("Failed to create output directory {}", parent.display()))?;
    }
    fs::write(&output, table)
        .with_context(|| format!("Failed to write generated CMaps to {}", output.display()))?;

    println!("Generated {} CMaps at {}", cmaps.count(), output.display());
    Ok(())
}

/// Recursively collects regular files under `dir`.
fn collect_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir).with_context(|| format!("Failed to read {}", dir.display()))? {
        let entry = entry.with_context(|| format!("Failed to read entry in {}", dir.display()))?;
        let path = entry.path();
        let metadata = entry
            .metadata()
            .with_context(|| format!("Failed to read metadata for {}", path.display()))?;
        if metadata.is_dir() {
            collect_files(&path, files)?;
        } else if metadata.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

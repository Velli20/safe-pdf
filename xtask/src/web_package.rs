//! The package of `pdf-web`: its WebAssembly module, JavaScript modules, CSS and types.

use crate::BuildProfile;
use anyhow::{Context, Result, bail};
use clap::Args;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// The version of `wasm-bindgen-cli` that the workspace pins.
const WASM_BINDGEN_VERSION: &str = "0.2.100";

/// Directories of `crates/pdf-web` whose files are all part of the package.
const MODULE_DIRECTORIES: [&str; 2] = ["js", "types"];

/// Files that are part of the package, besides its modules.
const PACKAGE_FILES: [&str; 4] = [
    "crates/pdf-web/package.json",
    "crates/pdf-web/README.md",
    "crates/pdf-web/CHANGELOG.md",
    "LICENSE",
];

/// The name the WebAssembly bindings had in the example before they were a package. The
/// conformance viewers import them by it.
const EXAMPLE_BINDINGS: &str = "web_canvas_example.js";

/// How the package is built.
#[derive(Args)]
pub(crate) struct PackageBuild {
    /// Build profile.
    #[arg(long, value_enum, default_value_t = BuildProfile::Release)]
    profile: BuildProfile,
    /// Leave out the bundled CJK and Hebrew fonts, so that the host adds its own.
    #[arg(long)]
    no_script_fallback: bool,
}

impl PackageBuild {
    /// Builds the package of the workspace at `root` into `out_dir`. Other files there stay.
    pub(crate) fn build(&self, root: &Path, out_dir: &Path) -> Result<()> {
        check_wasm_bindgen()?;
        let module = self.compile(root)?;
        fs::create_dir_all(out_dir).with_context(|| format!("creating {}", out_dir.display()))?;
        let status = Command::new("wasm-bindgen")
            .arg(module)
            .args(["--target", "web", "--out-dir"])
            .arg(out_dir)
            .status()
            .context("generating browser bindings")?;
        if !status.success() {
            bail!("wasm-bindgen failed: {status}");
        }
        for directory in MODULE_DIRECTORIES {
            copy_files(&root.join("crates/pdf-web").join(directory), out_dir)?;
        }
        for file in PACKAGE_FILES {
            copy_into(&root.join(file), out_dir)?;
        }
        Ok(())
    }

    /// Builds the package into the directory that `examples/web-canvas` imports it from.
    pub(crate) fn build_for_example(&self, root: &Path) -> Result<()> {
        let out_dir = root.join("examples/web-canvas/pkg");
        self.build(root, &out_dir)?;
        fs::write(
            out_dir.join(EXAMPLE_BINDINGS),
            "export * from './pdf_web.js';\nexport { default } from './pdf_web.js';\n",
        )
        .context("writing the former name of the bindings")?;
        println!(
            "Built examples/web-canvas. Run cargo xtask web-canvas --serve to open a local server."
        );
        Ok(())
    }

    /// Compiles `pdf-web` and returns the path of the WebAssembly module.
    fn compile(&self, root: &Path) -> Result<PathBuf> {
        let target_dir = root.join("target");
        let mut build = Command::new("cargo");
        // Only the package needs a module to link, so the crate does not ask for one itself.
        build
            .current_dir(root)
            .args(["rustc", "-p", "pdf-web", "--lib", "--crate-type", "cdylib"])
            .args(["--target", "wasm32-unknown-unknown", "--target-dir"])
            .arg(&target_dir);
        if self.profile.is_release() {
            build.arg("--release");
        }
        if self.no_script_fallback {
            build.arg("--no-default-features");
        }
        let status = build.status().context("building pdf-web")?;
        if !status.success() {
            bail!("building pdf-web failed: {status}");
        }
        Ok(target_dir
            .join("wasm32-unknown-unknown")
            .join(self.profile.as_target_dir_name())
            .join("pdf_web.wasm"))
    }
}

/// Fails unless the installed `wasm-bindgen` is the version that the workspace pins.
fn check_wasm_bindgen() -> Result<()> {
    let install = format!(
        "pdf-web requires wasm-bindgen-cli {WASM_BINDGEN_VERSION}; run cargo install wasm-bindgen-cli --version {WASM_BINDGEN_VERSION} --locked"
    );
    let version = Command::new("wasm-bindgen")
        .arg("--version")
        .output()
        .with_context(|| install.clone())?;
    let installed = String::from_utf8_lossy(&version.stdout);
    if installed.trim() != format!("wasm-bindgen {WASM_BINDGEN_VERSION}") {
        bail!(install);
    }
    Ok(())
}

/// Copies the files directly within `from` into the directory `to`.
fn copy_files(from: &Path, to: &Path) -> Result<()> {
    let entries = fs::read_dir(from).with_context(|| format!("reading {}", from.display()))?;
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_file() {
            copy_into(&entry.path(), to)?;
        }
    }
    Ok(())
}

/// Copies `file` into the directory `to` under the name it has.
fn copy_into(file: &Path, to: &Path) -> Result<()> {
    let name = file.file_name().context("a file to copy has no name")?;
    fs::copy(file, to.join(name)).with_context(|| format!("copying {}", file.display()))?;
    Ok(())
}

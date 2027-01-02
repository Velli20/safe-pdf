## Project Overview

Safe-PDF is a PDF reader and renderer. It's a modular monorepo organized as Cargo workspace crates under `crates/`.

## Common Commands

```sh
cargo test                                  # Run all tests
cargo test -p pdf-parser                    # Run tests for a single crate
cargo test -p pdf-parser -- test_name       # Run a single test
cargo check                                 # Type-check crates/ and examples/ (not xtask)
cargo clippy --workspace --all-targets      # Run lints (CI adds --all-features -D warnings)
cargo fmt                                   # Format code
cargo build --example skia --features skia  # Build Skia example
cargo run --example skia --features skia -- file.pdf  # Run viewer
cargo run -p safe-pdf --features skia -- render file.pdf out.png --page 1  # Render a page to PNG
SAFE_PDF_BENCH_PDF=path/to/document.pdf cargo bench -p pdf-document --bench document_open
cargo bench -p pdf-writer --bench page_edit  # Edits, undo and the cost of page count and history
cargo run --release -p safe-pdf --example paragraph_quality -- documents/  # Measure edits of paragraphs
cargo xtask emscripten --features skia-wasm # Build WASM target
cargo xtask web-canvas --profile debug      # Fast build for the Canvas 2D web example
cargo xtask web-canvas --profile debug --serve --port 8080 # Build and serve at http://127.0.0.1:8080
cargo xtask web-canvas --no-script-fallback # Without the bundled CJK and Hebrew fonts, about 16 MB
cargo xtask web-package                     # Build the pdf-web package into target/pdf-web
cargo fuzz run parse_object                 # Fuzz the parser
```

## Web Canvas Development

`pdf-graphics-web` runs in the browser through the package of `pdf-web`, which the application in
`examples/web-canvas` uses; it is not a native executable. The fast development loop is:

```sh
cargo xtask web-canvas --profile debug
cargo xtask web-canvas --profile debug --serve --port 8080
```

The build compiles for `wasm32-unknown-unknown` and writes the package to
`examples/web-canvas/pkg/`. The server serves `examples/web-canvas/` at
`http://127.0.0.1:8080`; rerun the command after Rust changes to rebuild. It requires
the `wasm-bindgen-cli` version pinned by the workspace (`wasm-bindgen --version`).

`index.html` is the viewer with editing, on the main thread. `worker.html` opens, renders and saves
documents in a Web Worker (`render_worker.js`) with an `OffscreenCanvas` for each page.

The package has the browser bindings and every file of `crates/pdf-web/js/` and
`crates/pdf-web/types/`. The types are generated: after changing a JavaScript file, run
`npx --package=typescript@5.9.3 tsc --project crates/pdf-web/tsconfig.types.json`.
`crates/pdf-web/README.md` lists the stable parts of the API and describes its versions. A breaking
change to one of them needs an entry in `crates/pdf-web/CHANGELOG.md` and a new version in
`crates/pdf-web/package.json`. `crates/pdf-web/package-check/` uses all stable parts.

## Workspace Lint Rules (Critical)

These are enforced workspace-wide via `Cargo.toml` and will fail CI:

- **`unwrap`/`expect` are denied** in non-test code. Use `Result<T, E>` with `?` propagation. (`clippy.toml` allows them in `#[cfg(test)]` only.)
- **`unsafe_code` is forbidden.** No exceptions without narrow justification.
- **`indexing_slicing` is denied.** Use `.get()` or iterators.
- **`panic` is denied.** Never panic in library code.
- **`as_conversions` is warned.** Prefer `From`/`Into`/`TryFrom`.
- **`arithmetic_side_effects` is warned.**

Use `thiserror::Error` for custom error types. Propagate errors with `?`.

## Architecture

The crates form a pipeline from bytes to pixels:

```
PDF bytes → pdf-tokenizer → pdf-parser → pdf-xref → pdf-object-reader → pdf-document
  → pdf-content-stream → pdf-canvas → pdf-renderer → pdf-graphics-{skia,femtovg,web} → display
```

Key architectural traits:
- **`CanvasBackend`** (in `pdf-canvas`): Abstracts rendering. Implemented by the Skia, FemtoVG and web (Canvas 2D) backends, and by `RecordingCanvas` in `pdf-canvas`.
- **`PdfOperatorVariant`** (in `pdf-content-stream-operators`): A closed enum of parsed content stream operators. Consumers (the canvas, analyzers, exporters) match on it directly; `PdfCanvas::apply_operator` dispatches it for rendering. `pdf-content-stream` reads them from a content stream (`ContentStream`) and writes them back (`OperatorEncoder`).

The `safe-pdf` crate is the public entry point: a small facade (`Document`, `Page`, `Editor`,
`Raster`) over these crates, plus the `safe-pdf` command-line tool (`info`, `text`, `render`,
`objects`, `compare`, `check`, `export`, and commands that edit pages).

`pdf-writer` goes the other way, from new or edited documents to PDF bytes. Documents can be
created, edited (including the content of pages) and saved, with annotations, forms, tags,
encryption and signatures. Pages of new and existing documents can be laid out from paragraphs,
lists, tables and images with links, page headers and footers (`layout_*`). New documents can have
bookmarks and attachments, and be saved as PDF/A and PDF/UA. Pages can be made from images.
Headers, footers and watermarks of existing pages are marked content (`stamp.rs`), which finds them
again to remove them, and `reduce_size` shrinks images and drops unused resources. Its crate documentation describes the
structure.

Supporting crates:
- `pdf-object-writer`: Encoding of values as PDF objects (`ToPdfObject`, `ObjectStore`, `ObjectRef`) and of objects as PDF syntax (`ObjectSerializer`), the counterpart of `pdf-object-reader`; each crate encodes the types it owns
- `pdf-document-edit`: Changes to the object trees of an existing document (pages, form fields, bookmarks, named destinations) and copies of its objects, for `pdf-writer`; it knows nothing of fonts, content or files, and its types keep `/Parent` and `/Kids` in step
- `pdf-form-data`: Values of form fields as FDF and XFDF files (`FormData`), and filling them into the annotations and fields of `pdf-annotation-core`; input is untrusted and has limits
- `pdf-structure`: Model of the logical structure of tagged PDF (`StructureTree`, `StructureRole`), which `pdf-writer` fills and writes and `pdf-standards` checks, reading it from existing documents (`DocumentStructure`), and moving and adding elements; it knows pages and annotations only by their objects
- `pdf-standards`: Checks of finished objects against PDF/A and PDF/UA (`ConformanceSubject`), and what a check of an existing document finds (`AccessibilityFinding`), for `pdf-writer`; it only reads, and `pdf-writer` writes what a standard requires
- `pdf-signature`: Validation of signatures (what they cover, CMS containers, certificates against those the caller trusts, changes since) and containers for new ones around signatures the host makes; used by `pdf-writer` and `pdf-web`. It never sees private keys or the network
- `pdf-encryption`: Standard security handler (key derivation, ciphers), shared by `pdf-document` and `pdf-writer`
- `pdf-font`: Font decoding (Type1/TrueType/Type3), isolated from rendering
- `pdf-font-script-fallback`: Bundled Noto CJK/Hebrew fallback faces, behind the default `script-fallback` feature
- `pdf-page-content`: Read-only model of what a page draws (objects, text lines, paragraphs, tables), which `pdf-writer` and `pdf-web` edit through, and search of its text. `PageReading` is what a page says in reading order, by its tags or else the paragraphs found, for assistive technology
- `pdf-compare`: Differences between the text of two documents and between the pixels of rendered pages, as data; it only reads page text and pixels from the caller, and knows no files or graphics backends
- `pdf-export`: Headings, paragraphs, lists, tables and images of a document as blocks (`DocumentReader`, `DocumentBlocks`), found from `pdf-page-content`, and their Markdown and Word files; it returns strings and bytes, and knows no files
- `pdf-scan`: What the pixels of a scanned page tell, such as how far its lines are turned; it reads pixels from the caller and recognizes no text, which is up to the host
- `pdf-font-embedding`: Embedded fonts and text shaped with them, for `pdf-writer`
- `pdf-font-subset`: Reduction of TrueType and CFF programs to the glyphs used, for `pdf-font-embedding`
- `pdf-graphics`: Common graphics types (color, transforms)
- `pdf-postscript`: PostScript calculator for Type 4 functions, used by `pdf-function`; not a full PostScript engine
- `pdf-object-collection`: Utility collections for PDF objects
- `pdf-xref`: Cross-reference tables, xref streams and trailers: discovery, parsing, recovery of damaged tables, and writing; `pdf-parser` parses only objects and the header

## Code Style

- Do not create subdirectories beneath any `src/` directory; keep Rust modules in flat sibling `.rs` files
- Idiomatic Rust: iterators, ownership, lifetimes over cloning
- Small, composable functions over monolithic ones
- Do not add trivial helper functions whose only purpose is to construct and return a single error variant; inline the error construction at the call site
- Avoid unnecessary heap allocations; prefer references and slices
- Document public functions, structs, and enums with `///` comments
- Unit tests go in `mod tests {}` within the same file
- State is threaded explicitly through contexts (no global state)

## CI

CI runs on push/PR to main (`.github/workflows/ci.yml`):
1. `cargo check` + `cargo xtask annotation-types --check` + TypeScript check of `crates/pdf-web` and of its generated types + `cargo test` + `cargo clippy` + `cargo fmt --check`
2. Default-feature build of the whole workspace (`cargo build --workspace`)
3. Build of the `pdf-web` package with a check of its types, and of `examples/web-canvas` with it, deployed to GitHub Pages on push to `main`

Conformance runs in a separate repository, [pdf-conformance](https://github.com/Velli20/pdf-conformance),
which builds Safe-PDF's crates from a checkout and compares Safe-PDF with PDFium, showing pdf.js
and WebKit next to failing pages for context. `.github/workflows/conformance-dispatch.yml` sends
it each pull request and each push to `main`. On a pull request it reads both corpora (open each
document and compare page counts with PDFium, no rendering), compares the reads with the base
commit's, comments on the pull request when a document reads worse or better, and sets the
`conformance/reads` status. On `main` it also renders the PDFium corpus with the Skia renderer
(against PDFium's annotation-free render) and with the browser stack (`pdf-web` with its
annotation layer, against PDFium's render with annotations and form fields), keeps one issue
here per failure cause, closes issues whose failure is gone, and publishes the viewers to
<https://velli20.github.io/pdf-conformance/>. To fix a conformance issue, follow
`.claude/skills/fix-conformance-issue/SKILL.md`.

# safe-pdf

[![CI](https://github.com/Velli20/safe-pdf/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/Velli20/safe-pdf/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Safe-PDF is a PDF reader and renderer written entirely in safe Rust: `unsafe` is forbidden, and
`unwrap`, `expect`, `panic!` and unchecked indexing are denied workspace-wide. A malformed or hostile
document produces an error, not a crash. That makes it a fit for processing untrusted PDFs, on
native targets and in the browser through WebAssembly.

The project is pre-alpha: APIs change quickly and rendering coverage is still growing. Rendering is
compared against PDFium on the PDFium and pdf.js test corpora on every push to `main`; the results
are published at <https://velli20.github.io/pdf-conformance/>.

## Quick Start

### Command line

```sh
cargo install --path crates/safe-pdf --features skia

safe-pdf info   file.pdf                         # page count and page sizes
safe-pdf text   file.pdf --page 3                # text of one page (or all pages)
safe-pdf render file.pdf page.png --scale 2      # page 1 at 144 DPI, CPU raster
safe-pdf export file.pdf file.docx               # headings, lists and tables as Word or Markdown
safe-pdf compare before.pdf after.pdf --appearance  # what differs; exit status 1 if anything does
safe-pdf check file.pdf                             # accessibility problems; exit status 1 if any

safe-pdf replace-text  file.pdf out.pdf "Draft" "Final"          # on all pages
safe-pdf replace-text  file.pdf out.pdf "Draft" "Final version" --reflow  # break lines again
safe-pdf find          file.pdf "draft version" --ignore-case --across-lines
safe-pdf objects       file.pdf --page 1                         # what can be edited
safe-pdf paragraphs    file.pdf --page 1                         # detected paragraphs
safe-pdf move-object   file.pdf out.pdf --object 12 --by 10,-5 --rotate 15
safe-pdf duplicate-object file.pdf out.pdf --object 12 --by 10,-5
safe-pdf copy-object   file.pdf out.pdf --object 12 --to-page 3    # or --from other.pdf
safe-pdf arrange-object file.pdf out.pdf --object 12 --to front
safe-pdf style-object  file.pdf out.pdf --object 12 --fill 0050a0
safe-pdf replace-image file.pdf out.pdf new.jpg --object 7
safe-pdf crop-image    file.pdf out.pdf --object 7 --box 0,0,1,0.5
safe-pdf delete-object file.pdf out.pdf --object 12
safe-pdf delete-object file.pdf out.pdf --object 0 --in-form 12  # inside a form XObject

safe-pdf style-text    file.pdf out.pdf "Draft" --weight bold --fill cc0000
safe-pdf redact        file.pdf out.pdf "Jane Doe" --areas 1:72,600,300,640   # removes for good

safe-pdf add-watermark file.pdf out.pdf "DRAFT" --pages 1-3
safe-pdf add-header-footer file.pdf out.pdf --footer "Page {page} of {pages}"
safe-pdf remove-stamps file.pdf out.pdf                          # takes them off again
safe-pdf compress      file.pdf out.pdf --dpi 150                # smaller images, nothing unused
safe-pdf create-from-images out.pdf scan1.jpg scan2.png --page-size a4

safe-pdf scans         file.pdf                                  # which pages need text recognition
safe-pdf render        file.pdf page.png --for-recognition
safe-pdf add-recognized-text file.pdf out.pdf words.tsv          # invisible, as `tesseract ... tsv` found it
safe-pdf straighten-page file.pdf out.pdf --page 1

safe-pdf move-page     file.pdf out.pdf --page 5 --to 1
safe-pdf rotate-page   file.pdf out.pdf --page 2 --degrees 90
```

### Library

The [`safe-pdf`](crates/safe-pdf) crate is the entry point; it wraps the crates below behind a
small API.

```rust
let document = safe_pdf::Document::open(std::fs::read("file.pdf")?)?;
for page in document.pages() {
    let page = page?;
    println!("{}", page.text()?);
}

// With the `skia` feature: rasterize on the CPU.
let raster = document.page(0)?.rasterize(2.0)?;
std::fs::write("page.png", raster.png()?)?;
```

Pages can be edited and saved. Text is replaced in place, without laying the page out again.
`replace_text_reflowed` also finds text that continues on the next line and breaks the lines of the
paragraph again, but does not move other paragraphs. `restyle_text_reflowed` changes the font, size or
color of text the same way, and `PageContentEditor::change_paragraph` also the alignment and line
spacing of a paragraph:

```rust
let mut editor = document.edit();
editor.replace_text(0, &TextQuery::exact("Draft"), "Final", None)?;
let mode = editor.default_save_mode();
editor.save(mode, std::fs::File::create("edited.pdf")?)?;
```

Edited files can still have what was removed. `Editor::save_redacted` removes areas and texts for
good, searches the new file, and fails when something is left. The documentation of `pdf-writer`
describes its limits.

`Page::render` draws onto any `CanvasBackend`, and `Document::renderer` exposes the lower-level
crates when you need more control.

## Architecture

PDF bytes flow through a pipeline of small crates:

```text
PDF bytes
  -> pdf-tokenizer / pdf-parser        syntax: objects and streams
  -> pdf-xref                          cross-reference sections and their repair
  -> pdf-object-reader                 typed, scoped decoding of objects
  -> pdf-document                      document loading, decryption, page tree
  -> pdf-content-stream                content stream -> PdfOperatorVariant
  -> pdf-canvas                        graphics state machine over a CanvasBackend
  -> pdf-renderer                      page rendering, recording and replay, text layout
  -> pdf-graphics-{skia,femtovg,web}   concrete drawing backends
```

Two design points matter most if you are evaluating the repo:

- `CanvasBackend` in `pdf-canvas` keeps PDF interpretation separate from the graphics engine. A
  backend supplies drawing primitives; the PDF pipeline stays backend-agnostic.
- `PdfOperatorVariant` in `pdf-content-stream-operators` is a closed enum of parsed operators, so the
  same operator stream can drive a renderer, recorder, analyzer, or extraction tool.

### Crates

**Entry point**

- `safe-pdf`: the facade crate and the `safe-pdf` command-line tool.

**Document and objects**

- `pdf-tokenizer`, `pdf-parser`: lexical analysis and syntax-level parsing of objects, streams
  and headers.
- `pdf-xref`: reading, repair and writing of cross-reference tables, streams and trailers.
- `pdf-object-reader`: PDF object parsing, scoped decoding, and reader-owned typed resources.
- `pdf-object-collection`: object storage collections.
- `pdf-signature`: validation of signatures and of the changes made since, and CMS containers for
  new signatures. Revocation is not checked.
- `pdf-encryption`: password authentication, key derivation, decryption (RC4/AES) and encryption.
- `pdf-document`: document loading, object streams, page tree, interactive
  forms.
- `pdf-resources`: page resource dictionaries (fonts, XObjects, patterns, graphics states).
- `pdf-optional-content`: optional content groups and their visibility state.
- `pdf-annotation-core`: annotation decoding, semantic editing and sidecar persistence, and the
  backend-neutral annotation layer.

**Writing**

- `pdf-object-writer`: encoding of values as PDF objects, and the store that numbers them.
- `pdf-document-edit`: changes to the pages, form fields, bookmarks and named destinations of an
  existing document, as trees of objects.
- `pdf-structure`: the logical structure of tagged documents.
- `pdf-standards`: checks of documents against PDF/A and PDF/UA before they are written.
- `pdf-form-data`: the values of form fields as FDF and XFDF files, and filling them in.
- `pdf-page-content`: the text, paths and images a page draws, for finding and editing them.
- `pdf-export`: documents as headings, paragraphs, lists, tables and images, written as Markdown or
  Word files.
- `pdf-compare`: the differences between the text of two documents, and between rendered pages.
- `pdf-writer`: creation and editing of documents and of what their pages draw, with layout of
  text, lists and tables, annotations, forms, tagging, encryption, signatures, PDF/A and PDF/UA.

**Content and rendering**

- `pdf-content-stream`, `pdf-content-stream-operators`: content stream parsing into operators.
- `pdf-canvas`: the stateful drawing engine, plus a `RecordingCanvas` for resolution-independent
  page caching and replay.
- `pdf-renderer`: page rendering orchestration, recording caches, text layout and selection.
- `pdf-graphics`: shared geometry, color, path, and transform types.
- `pdf-color-space`: Indexed, ICCBased, Separation, DeviceN, Lab, CalGray, CalRGB.
- `pdf-function`, `pdf-postscript`: sampled, exponential, stitching and PostScript calculator
  functions.
- `pdf-shading`: axial, radial, function-based and mesh shadings.

**Text and fonts**

- `pdf-font`: Type 0, Type 1, TrueType, Type 3 and CFF fonts, encodings, widths.
- `pdf-font-script-fallback`: the Noto CJK and Hebrew fallback faces (about 16 MB), behind the
  default `script-fallback` feature. Build without default features to leave them out.
- `pdf-cmap`: CMap parsing, predefined CJK CMaps, ToUnicode.
- `pdf-font-embedding`, `pdf-font-subset`: fonts embedded in written documents, text shaped with
  them, and their reduction to the glyphs used.
- `pdf-text-engine`: backend-neutral font loading, text positioning and glyph rendering.

**Images and codecs** (pure safe Rust, bounded resource use)

- `pdf-filter`: Flate, LZW, ASCII85, ASCIIHex, RunLength and predictors.
- `pdf-image`: image XObjects and inline images.
- `pdf-ccitt`: CCITT Group 3/4 fax and MMR decoding.
- `pdf-jbig2`: JBIG2 (ITU-T T.88) decoding.
- `pdf-jpeg2000`: JPEG 2000 Part 1 decoding.
- `pdf-mq-coder`: the MQ arithmetic decoder shared by JBIG2 and JPEG 2000.
- `pdf-decode`, `pdf-utils`: sample decoding and shared codec utilities.

**Backends and hosts**

- `pdf-graphics-skia`: Skia backend (CPU raster or GPU).
- `pdf-graphics-femtovg`: FemtoVG backend (prototype).
- `pdf-graphics-web`: browser Canvas 2D backend.
- `pdf-web`: browser page orchestration, annotation overlays, content editing and interaction.

## Workspace Layout

```text
safe-pdf/
├── crates/      # Core workspace crates
├── examples/    # Native and web-facing demos
├── fuzz/        # Fuzz targets for parser-oriented testing
├── xtask/       # Build automation, including emscripten packaging
├── Cargo.toml
└── README.md
```

The workspace members are `crates/*`, `examples` and `xtask`.

## Examples And Features

The `examples` workspace member contains the currently supported demos.

- `cargo run --example skia --features skia -- file.pdf`
  Opens the native Skia viewer.
- `cargo xtask web-canvas --profile debug --serve --port 8080`
  Builds the browser Canvas 2D viewer and serves it at <http://127.0.0.1:8080>. Its edit mode
  changes page content, also inside form XObjects, selected text can be highlighted, underlined
  or struck out, and Download saves that along with annotations and form fields.
- `cargo xtask web-package`
  Builds `pdf-web` as a package for applications in other repositories.
  [Its README](crates/pdf-web/README.md) describes how to depend on it and which parts are stable.
- `cargo run --example femtovg --features femtovg -- file.pdf`
  Runs the FemtoVG prototype renderer.
- `cargo xtask emscripten --features skia-wasm`
- `cargo xtask emscripten --features skia-wasm --serve --port 8080`
  Builds and serves the web example locally.

Feature flags in `examples/Cargo.toml`:

- `skia`: native Skia viewer with `winit` and `glutin`.
- `skia-wasm`: emscripten/web build without the native windowing stack.
- `femtovg`: FemtoVG renderer with `wgpu`.

The native viewers take a PDF path as their final argument. To run the document-open benchmark,
set `SAFE_PDF_BENCH_PDF` to a PDF file before running
`cargo bench -p pdf-document --bench document_open`.

## Development

Common commands:

```sh
cargo test
cargo test -p pdf-parser
cargo test -p pdf-parser -- test_name
cargo check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt
cargo build --example skia --features skia
cargo run --example skia --features skia -- file.pdf
SAFE_PDF_BENCH_PDF=path/to/document.pdf cargo bench -p pdf-document --bench document_open
cargo xtask emscripten --features skia-wasm
cargo fuzz run parse_object
```

Important workspace constraints:

- `unsafe_code` is forbidden workspace-wide.
- `unwrap` and `expect` are denied in non-test code.
- indexing and slicing are denied by Clippy policy.
- errors are expected to propagate through `Result` rather than panic paths.

These constraints are not cosmetic. They shape the implementation style across the entire repo.

## License

Safe-PDF is licensed under the MIT License. See [LICENSE](LICENSE).

The repository also embeds font assets under their own licenses.

Non-embedded Standard 14 fonts are drawn with the Foxit fonts from PDFium
(`crates/pdf-font/assets/Foxit*.cff`), under PDFium's BSD 3-Clause License.
See `crates/pdf-font/assets/LICENSE_FOXIT`.

With the default `script-fallback` feature, glyphs those fonts lack fall back to
Noto Sans CJK Japanese Regular, under the SIL Open Font License 1.1. See `crates/pdf-font-script-fallback/assets/NotoSansCJK-OFL.txt` and
`crates/pdf-font-script-fallback/assets/NotoSansCJK-NOTICE.txt`.

Hebrew glyphs fall back to Noto Sans Hebrew Regular, also under the SIL Open
Font License 1.1. See `crates/pdf-font-script-fallback/assets/NotoSansHebrew-OFL.txt` and
`crates/pdf-font-script-fallback/assets/NotoSansHebrew-NOTICE.txt`.

Applications can add other fallback fonts at run time with `Document::add_fallback_font`, also
without this feature. The font closest to the one the document asks for is used, in whatever order
they are added. `Page::missing_characters` tells which characters still have no font,
`Page::substituted_fonts` which fonts are drawn instead of others, and `Editor::preview_fonts` which
fonts a change would use.

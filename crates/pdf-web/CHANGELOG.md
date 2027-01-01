# Changelog of the `pdf-web` package

Changes that applications using the package notice. The README describes which parts are stable and
how versions are chosen. Entries under "Breaking" say what to change in an application.

## Unreleased

### Breaking

- The WebAssembly bindings are in `pdf_web.js` and `pdf_web_bg.wasm`. Before, only the example had
  them, as `web_canvas_example.js`. `cargo xtask web-canvas` still writes a module of that name,
  which exports the same.

### Added

- `cargo xtask web-package` builds the package.
- Types for the annotation layer and the content editor.

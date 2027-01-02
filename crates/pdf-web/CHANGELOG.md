# Changelog of the `pdf-web` package

Changes that applications using the package notice. The README describes which parts are stable and
how versions are chosen. Entries under "Breaking" say what to change in an application.

## Unreleased

### Breaking

- The WebAssembly bindings are in `pdf_web.js` and `pdf_web_bg.wasm`. Before, only the example had
  them, as `web_canvas_example.js`. `cargo xtask web-canvas` still writes a module of that name,
  which exports the same.
- `WebDocument.add_fallback_font` no longer tries the font added last first. Of all fonts added, the
  one closest to the font of the text is used, also for fonts that a document does not embed. An
  application that relied on the order has to add only the fonts it wants to be used.

### Added

- `cargo xtask web-package` builds the package.
- Types for the annotation layer and the content editor.
- `WebDocument.substituted_fonts` tells which fonts a page is drawn with instead of its own, and
  `preview_content_fonts` and `preview_replacement_fonts` which fonts a change would use.

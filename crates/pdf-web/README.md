# `pdf-web`

Opens, renders, edits and saves PDF documents in the browser. The package has a WebAssembly module
with its JavaScript bindings, an annotation layer, a content editor, their CSS, and types for all of
it. It makes no network requests, apart from loading its own WebAssembly module.

## Building the package

The package is not in a registry. Build it from a commit of the Safe-PDF repository:

```sh
git clone https://github.com/Velli20/safe-pdf.git
cd safe-pdf
git checkout <commit>
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.100 --locked
cargo xtask web-package --out-dir ../my-app/vendor/pdf-web
```

A Git submodule pins the commit in the repository of the application. Without `--out-dir`, the
package is in `target/pdf-web`. Options:

- `--no-script-fallback` leaves out the bundled fonts for Chinese, Japanese, Korean and Hebrew, about
  16 MB. `WebDocument.missing_characters` tells which characters have no font, and
  `add_fallback_font` adds one.
- `--profile debug` compiles faster, for larger and slower code.

Then depend on the directory, or on the archive that `npm pack` makes of it:

```json
{ "dependencies": { "pdf-web": "file:./vendor/pdf-web" } }
```

No bundler is needed: the files can also be served as they are and imported by their paths. They
have to stay in one directory. Bundlers have to support `new URL(…, import.meta.url)` for the
WebAssembly module, or the application passes its address to `init`.

## Using it

```js
import init, { WebDocument } from 'pdf-web';
import { NativeAnnotationLayer } from 'pdf-web/annotation_layer.js';
import 'pdf-web/annotation_layer.css'; // Or a <link>, without a bundler.

await init();
const pdf = new WebDocument(new Uint8Array(await file.arrayBuffer()));

// Draw the first page. The canvas gets its size in pixels; CSS sizes it on the page.
const [page] = pdf.page_order();
const [width, height] = pdf.page_size(page);
Object.assign(canvas.style, { width: `${width}px`, height: `${height}px` });
const snapshot = pdf.render(page, canvas, 1, devicePixelRatio, 0);

// Show its annotations and form fields over the canvas, in an element of the same size.
const layer = new NativeAnnotationLayer(container, {
  toPageDelta: (entry, dx, dy) => {
    const [x, y] = pdf.page_delta(entry.page, dx, dy);
    return [x, y];
  },
  renderArtwork: (entry, artwork) => pdf.render_artwork(entry.page, entry.id, artwork),
  onCommand: (entry, operation, revision, viewportRevision) => {
    pdf.dispatch_command(JSON.stringify({
      target: { page: entry.page, annotation_id: entry.id, viewport_revision: viewportRevision },
      expected_revision: revision,
      operation,
    }));
    show(pdf.annotations(entry.page));
  },
});
function show(snapshot) {
  layer.reconcile({
    entries: JSON.parse(snapshot.entries_json()),
    annotationRevision: snapshot.content_revision(),
    viewportRevision: snapshot.viewport_revision(),
  });
  snapshot.free();
}
show(snapshot);

// Change the document, and save it.
pdf.change_pages(JSON.stringify({ rotate: { pages: [page], degrees: 90 } }));
const saved = pdf.save();
const bytes = saved.take_file();
saved.free();
```

- **Errors:** methods throw when they fail, and a failed change has no effect.
- **Memory:** objects of the WebAssembly module, such as `WebDocument` and the snapshots, keep memory
  until `free` is called.
- **Workers:** a document can be used in a worker, with an `OffscreenCanvas` for each page.
- **JSON:** the comments in `pdf_web.d.ts` name the types of values that are passed as JSON. Those of
  annotations are in `annotation_contract.d.ts`. The others are Rust types, which
  `cargo doc -p pdf-web --open` describes.

`examples/web-canvas` uses more of the package: selecting text, editing content, signing, and
rendering in a worker.

## Which parts are stable

Only what this section lists is stable. Everything else in the package can change in any version,
also when it has types and comments. New methods start that way and are listed here once they have
settled. `package-check/stable_api.ts` in the sources uses every entry, and CI compiles it against
the package.

**`pdf-web`**

- `init`, the default export.
- `WebDocument`:
  - Open: the constructor, `free`.
  - Pages: `page_count`, `page_order`, `page_size`.
  - Render: `render`, `repaint`, `render_artwork`, `evict_page`, `page_delta`.
  - Annotations and fields: `annotations`, `annotation_revision`, `dispatch_command`.
  - Changes: `change_pages`, `undo`, `redo`, `can_undo`, `can_redo`, `begin_change_group`,
    `end_change_group`.
  - Search: `find_text`.
  - Fonts: `add_fallback_font`, `missing_characters`.
  - Save: `save`.
- `WebAnnotationSnapshot`: `page`, `content_revision`, `viewport_revision`, `entries_json`,
  `device_to_css`, `free`.
- `WebSavedDocument`: `take_file`, `keeps_removed_content`, `free`.

**`pdf-web/annotation_layer.js`** and **`pdf-web/annotation_layer.css`**

- `NativeAnnotationLayer`: the constructor with its callbacks, `reconcile`, `advanceRevision`,
  `dispose`.

The JSON that the listed methods take is stable too, as are the entries of what they return, to which
new ones can be added. The exceptions are the annotation entries and operations: pass them between
`WebDocument` and the annotation layer of the same package, since their details can change.
Messages of errors, class names and the structure of the elements that the annotation layer creates
are not stable.

## Versions

`package.json` has the version of the package, which is independent of the versions of the crates.

- Before 1.0, a breaking change to a stable part raises the minor version (0.1.0 to 0.2.0). Other
  changes raise the patch version. From 1.0 on, semantic versioning applies.
- `CHANGELOG.md` announces each breaking change under "Breaking", with what an application has to
  change. The pull request that makes the change adds the entry and raises the version.
- Where the old form can be kept, it is marked `@deprecated` in its comment for at least one minor
  version before it is removed.
- Changes to parts that are not stable are listed when applications are likely to notice them, but
  do not raise the minor version.

Commits between two versions can have the same version number, so pin a commit, and read the
changelog between the old and the new one when updating.

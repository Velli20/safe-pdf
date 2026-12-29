// Opens, renders and saves a document away from the main thread. Each request carries an `id`,
// which the answer to it repeats, with a `result` or an `error`.
import init, { WebDocument } from './pkg/web_canvas_example.js';

const ready = init();
/** The document, once one was opened. */
let pdf;
/** The canvas of each page, which the main thread sends once. */
const canvases = new Map();

const requests = {
  open({ bytes }) {
    const next = new WebDocument(new Uint8Array(bytes));
    pdf?.free();
    pdf = next;
    canvases.clear();
    return { pages: Array.from(pdf.page_order()) };
  },

  render({ page, canvas, zoom, dpr }) {
    if (canvas) canvases.set(page, canvas);
    const size = Array.from(pdf.page_size(page));
    const snapshot = pdf.render(page, canvases.get(page), zoom, dpr, 0);
    try {
      return {
        size,
        deviceToCss: snapshot.device_to_css(),
        // What the annotation layer shows. Snapshots themselves cannot leave the worker.
        annotations: {
          entries: JSON.parse(snapshot.entries_json()),
          annotationRevision: snapshot.content_revision(),
          viewportRevision: snapshot.viewport_revision(),
        },
      };
    } finally {
      snapshot.free();
    }
  },

  artwork({ page, annotation, canvas }) {
    pdf.render_artwork(page, annotation, canvas);
  },

  save() {
    const saved = pdf.save();
    try {
      return saved.take_file();
    } finally {
      saved.free();
    }
  },
};

self.addEventListener('message', async ({ data: { id, type, ...request } }) => {
  try {
    await ready;
    self.postMessage({ id, result: requests[type](request) });
  } catch (error) {
    self.postMessage({ id, error: error instanceof Error ? error.message : String(error) });
  }
});

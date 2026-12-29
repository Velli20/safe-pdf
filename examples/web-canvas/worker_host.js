// Shows a document that a worker renders. The main thread only places canvases and annotations.
import { NativeAnnotationLayer } from './pkg/annotation_layer.js';

const elements = Object.fromEntries(
  ['file', 'zoom', 'download', 'status', 'error', 'pages'].map(id => [id, document.getElementById(id)]),
);

/** Sends requests to the worker and matches its answers with them. */
class RenderWorker {
  constructor() {
    this.worker = new Worker(new URL('./render_worker.js', import.meta.url), { type: 'module' });
    this.pending = new Map();
    this.lastId = 0;
    this.worker.addEventListener('message', ({ data: { id, result, error } }) => {
      const { resolve, reject } = this.pending.get(id);
      this.pending.delete(id);
      if (error === undefined) resolve(result);
      else reject(new Error(error));
    });
    // The worker itself could not be loaded, so it answers nothing.
    this.worker.addEventListener('error', event => {
      for (const { reject } of this.pending.values()) reject(new Error(event.message || 'The worker failed'));
      this.pending.clear();
    });
  }

  request(type, content = {}, transfer = []) {
    const id = ++this.lastId;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.worker.postMessage({ id, type, ...content }, transfer);
    });
  }
}

const worker = new RenderWorker();
let pages = new Map();
let fileName = 'document.pdf';
// Counts what was asked to be shown, so that pages of an earlier request are not rendered.
let showRequest = 0;

function showError(error) {
  elements.error.textContent = error instanceof Error ? error.message : String(error);
}

const handle = callback => async event => {
  try {
    elements.error.textContent = '';
    await callback(event);
  } catch (error) {
    showError(error);
  }
};

function createPage(index, position) {
  const element = document.createElement('section');
  element.className = 'page';
  element.setAttribute('aria-label', `Page ${position + 1}`);
  const canvas = document.createElement('canvas');
  canvas.className = 'layer';
  const annotations = document.createElement('div');
  annotations.className = 'layer';
  // This page shows annotations without editing them.
  annotations.inert = true;
  element.append(canvas, annotations);
  const layer = new NativeAnnotationLayer(annotations, {
    onCommand: () => {},
    toPageDelta: (_, dx, dy) => [dx, dy],
    renderArtwork: (entry, target) => {
      const offscreen = target.transferControlToOffscreen();
      worker.request('artwork', { page: index, annotation: entry.id, canvas: offscreen }, [offscreen]).catch(showError);
    },
    onError: showError,
  });
  // The worker keeps this canvas, since control over it can be given away only once.
  return { element, canvas, layer, offscreen: canvas.transferControlToOffscreen() };
}

function placePage(page, { size: [width, height], deviceToCss, annotations }, zoom) {
  Object.assign(page.element.style, { width: `${width * zoom}px`, height: `${height * zoom}px` });
  Object.assign(page.canvas.style, {
    width: `${width}px`, height: `${height}px`, transform: `matrix(${deviceToCss.join(',')})`,
  });
  page.layer.reconcile(annotations);
}

async function renderPages() {
  const request = ++showRequest;
  const zoom = Number(elements.zoom.value);
  let count = 0;
  for (const [index, page] of pages) {
    const { offscreen } = page;
    page.offscreen = undefined;
    const rendered = await worker.request(
      'render', { page: index, canvas: offscreen, zoom, dpr: window.devicePixelRatio }, offscreen ? [offscreen] : [],
    );
    if (request !== showRequest) return;
    placePage(page, rendered, zoom);
    count += 1;
    elements.status.textContent = `Rendered ${count} of ${pages.size} pages in a worker`;
  }
}

elements.file.addEventListener('change', handle(async () => {
  const selected = elements.file.files.item(0);
  if (!selected) return;
  const request = ++showRequest;
  const bytes = await selected.arrayBuffer();
  // Another file may have been chosen while this one was read.
  if (request !== showRequest) return;
  const opened = await worker.request('open', { bytes }, [bytes]);
  if (request !== showRequest) return;
  for (const page of pages.values()) page.layer.dispose();
  pages = new Map(opened.pages.map((index, position) => [index, createPage(index, position)]));
  elements.pages.replaceChildren(...Array.from(pages.values(), page => page.element));
  fileName = selected.name;
  elements.zoom.disabled = false;
  elements.download.disabled = false;
  await renderPages();
}));

elements.zoom.addEventListener('change', handle(renderPages));

elements.download.addEventListener('click', handle(async () => {
  const file = await worker.request('save');
  const url = URL.createObjectURL(new Blob([file], { type: 'application/pdf' }));
  const link = document.createElement('a');
  link.href = url;
  link.download = fileName;
  link.click();
  URL.revokeObjectURL(url);
}));

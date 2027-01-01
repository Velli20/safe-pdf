// Uses every stable part of the package, as the README lists them. It is compiled against the built
// package and never runs. A change that breaks it is a breaking change: see "Versions" there.
import init, { WebDocument, type WebAnnotationSnapshot, type WebSavedDocument } from 'pdf-web';
import { NativeAnnotationLayer } from 'pdf-web/annotation_layer.js';
import type { AnnotationCommandRequest, WebAnnotationEntry } from 'pdf-web/annotation_contract.js';
import type { AnnotationLayerCallbacks, AnnotationLayerSnapshot } from 'pdf-web/annotation_host.js';

export async function open(file: Uint8Array, password?: string): Promise<WebDocument> {
  await init();
  await init({ module_or_path: new URL('https://example.com/pdf_web_bg.wasm') });
  return password === undefined ? new WebDocument(file) : new WebDocument(file, password);
}

export function readSnapshot(snapshot: WebAnnotationSnapshot): AnnotationLayerSnapshot {
  const page: number = snapshot.page();
  const deviceToCss: Float64Array = snapshot.device_to_css();
  const entries: WebAnnotationEntry[] = JSON.parse(snapshot.entries_json());
  const annotationRevision: number = snapshot.content_revision();
  const viewportRevision: number = snapshot.viewport_revision();
  snapshot.free();
  void [page, deviceToCss];
  return { entries, annotationRevision, viewportRevision };
}

export function render(pdf: WebDocument, canvas: HTMLCanvasElement | OffscreenCanvas): void {
  const count: number = pdf.page_count();
  const order: Uint32Array = pdf.page_order();
  const page = order[count - 1] ?? 0;
  const [width, height]: Float32Array = pdf.page_size(page);
  const zoom = 1;
  const pixelRatio = 2;
  const rotation = 90;
  readSnapshot(pdf.render(page, canvas, zoom, pixelRatio, rotation));
  readSnapshot(pdf.repaint(page, canvas));
  pdf.evict_page(page);
  void [width, height];
}

export function showAnnotations(pdf: WebDocument, page: number, root: HTMLElement): void {
  const callbacks: AnnotationLayerCallbacks = {
    onCommand(entry, operation, revision, viewportRevision) {
      const request: AnnotationCommandRequest = {
        target: { page: entry.page, annotation_id: entry.id, viewport_revision: viewportRevision },
        expected_revision: revision,
        operation,
      };
      const receipt: string = pdf.dispatch_command(JSON.stringify(request));
      void receipt;
    },
    toPageDelta(entry, dx, dy) {
      const [x = 0, y = 0]: Float64Array = pdf.page_delta(entry.page, dx, dy);
      return [x, y];
    },
    onAction(entry, trigger) { void [entry, trigger]; },
    onPress(entry, pressed) { void [entry, pressed]; },
    onEdit(entry, editing) { void [entry, editing]; },
    loadFont: () => undefined,
    renderArtwork(entry, canvas) { pdf.render_artwork(entry.page, entry.id, canvas); },
    onError(error) { void error; },
  };
  const layer = new NativeAnnotationLayer(root, callbacks);
  layer.reconcile(readSnapshot(pdf.annotations(page)));
  layer.advanceRevision(pdf.annotation_revision());
  layer.dispose();
}

export function change(pdf: WebDocument, page: number, font: Uint8Array): void {
  pdf.begin_change_group();
  const changed: Uint32Array = pdf.change_pages(JSON.stringify({ rotate: { pages: [page], degrees: 90 } }));
  pdf.end_change_group();
  const undone: Uint32Array | false = pdf.can_undo() && pdf.undo();
  const redone: Uint32Array | false = pdf.can_redo() && pdf.redo();
  const found: string = pdf.find_text(page, JSON.stringify({ text: 'word', whole_words: true }));
  const missing: string = pdf.missing_characters(page);
  pdf.add_fallback_font(font);
  pdf.add_fallback_font(font, 1);
  void [changed, undone, redone, found, missing];
}

export function save(pdf: WebDocument): Uint8Array {
  const saved: WebSavedDocument = pdf.save();
  const keepsRemovedContent: boolean = saved.keeps_removed_content;
  const file: Uint8Array = saved.take_file();
  saved.free();
  pdf.free();
  void keepsRemovedContent;
  return file;
}

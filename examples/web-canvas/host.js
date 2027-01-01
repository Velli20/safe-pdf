import { NativeAnnotationLayer } from './pkg/annotation_layer.js';
import { COPY_OFFSET, ContentEditor } from './pkg/content_editor.js';
import { FallbackFonts } from './fallback_fonts.js';
import { PageReadings } from './page_reading.js';
import { describeSignatures, saveDocument, signDocument } from './signing.js';
import { TextSearch } from './text_search.js';
import init, {
  WebAnnotationEvent,
  WebDocument,
} from './pkg/web_canvas_example.js';

function position(element, [left, top, right, bottom]) {
  Object.assign(element.style, {
    left: `${left}px`,
    top: `${top}px`,
    width: `${right - left}px`,
    height: `${bottom - top}px`,
  });
}

function releaseCanvas(canvas) {
  canvas.width = 0;
  canvas.height = 0;
}

function removeUnused(elements, retainedKeys, dispose = () => {}) {
  for (const [key, element] of elements) {
    if (retainedKeys.has(key)) continue;
    dispose(element);
    element.remove();
    elements.delete(key);
  }
}

function createPage(index) {
  const element = document.createElement('section');
  element.className = 'page';
  element.dataset.page = String(index);

  const canvas = document.createElement('canvas');
  canvas.className = 'layer content';
  // `reading` has the same content in words.
  canvas.setAttribute('aria-hidden', 'true');
  const reading = document.createElement('div');
  reading.className = 'reading';
  const annotations = document.createElement('div');
  annotations.className = 'layer annotations';
  const selection = document.createElement('div');
  selection.className = 'layer selection';
  selection.setAttribute('aria-hidden', 'true');
  const found = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  found.classList.add('layer', 'found');
  found.setAttribute('aria-hidden', 'true');
  const tools = document.createElement('div');
  tools.className = 'page-tools';
  tools.setAttribute('role', 'group');
  tools.hidden = true;
  element.append(canvas, reading, annotations, found, selection, tools);

  return {
    element, canvas, reading, annotations, found, selection, tools,
    nativeLayer: undefined,
    editor: undefined,
    highlights: new Map(),
    snapshot: undefined,
  };
}

/** Decodes PDF text string bytes for display: UTF-16BE with a BOM, else Latin-1. */
const pdfText = bytes => bytes[0] === 0xfe && bytes[1] === 0xff
  ? new TextDecoder('utf-16be').decode(new Uint8Array(bytes.slice(2)))
  : String.fromCharCode(...bytes);

/** The steps of an annotation action, in the order they run. */
const actionSteps = action => action.Sequence?.flatMap(actionSteps) ?? [action];

// Describes an annotation action for the status bar without executing it.
function describeAction(action) {
  if (typeof action === 'string') return `Annotation action: ${action}`;
  if (action.Sequence) return action.Sequence.map(describeAction).join('; ');
  const remote = action.GoToRemote;
  if (!remote) return `Annotation action: ${Object.keys(action)[0]}`;
  const spec = remote.file_specification;
  const file = spec.Path ?? spec.Dictionary?.unicode_file_name ?? spec.Dictionary?.file_name;
  let text = `Go to remote file "${file ? pdfText(file) : 'unknown'}"`;
  const destination = remote.destination;
  const page = destination?.Explicit && Object.values(destination.Explicit)[0]?.page;
  if (page?.PageIndex) text += `, page ${Number(page.PageIndex.index) + 1}`;
  else if (destination?.Named) text += `, destination "${pdfText(destination.Named.name)}"`;
  if (remote.new_window) text += ' (new window)';
  return text;
}

class PdfViewer {
  constructor() {
    this.elements = Object.fromEntries(
      [
        'pages', 'status', 'error', 'file', 'zoom', 'rotate', 'copy', 'mark', 'edit', 'undo', 'redo',
        'download', 'tools', 'color', 'size', 'image', 'turn', 'crop', 'duplicate', 'forward', 'backward',
        'copy-object', 'paste-object', 'form-tools', 'all-uses', 'close-form', 'remove', 'insert', 'insert-tool', 'add-tools', 'new-image', 'outline', 'bookmarks',
        'search', 'find', 'match-case', 'whole-words', 'find-previous', 'find-next', 'found-count',
        'font', 'sign', 'missing-scripts',
      ].map(id => {
        const element = document.getElementById(id);
        if (!element) throw new Error(`Missing viewer element: ${id}`);
        return [id, element];
      }),
    );
    this.pdf = undefined;
    this.pages = new Map();
    this.visiblePages = new Set();
    this.rotation = 0;
    this.selectionRevision = undefined;
    this.selectionFrame = undefined;
    this.fullSelection = true;
    this.drag = undefined;
    this.loadRequest = 0;
    this.isEditing = false;
    // The page and the item that the editing tools change.
    this.editTarget = undefined;
    // What the user is about to place on a page: its kind, and the bytes of an image.
    this.addition = undefined;
    // The content that was copied, which stays when another file is opened, with the item it was
    // and the number of copies at its place on each page.
    this.copied = undefined;
    // The number of the page that was used last.
    this.activePage = undefined;
    this.fileName = 'document.pdf';
    this.observer = new IntersectionObserver(entries => {
      for (const entry of entries) {
        const index = Number(entry.target.dataset.page);
        if (entry.isIntersecting) this.visiblePages.add(index);
        else this.visiblePages.delete(index);
      }
      this.scheduleSelection(true);
    }, { rootMargin: '200px' });
    this.search = new TextSearch(this);
    this.fallbackFonts = new FallbackFonts(this);
    this.readings = new PageReadings(this);
    this.bindEvents();
  }

  showError(error) {
    this.elements.error.textContent = error instanceof Error ? error.message : String(error);
  }

  handle(callback, { clearError = true } = {}) {
    return async event => {
      try {
        if (clearError) this.elements.error.textContent = '';
        await callback(event);
      } catch (error) {
        this.showError(error);
      }
    };
  }

  setDocumentControlsEnabled(enabled) {
    for (const name of ['zoom', 'rotate', 'copy', 'edit', 'download', 'find', 'font', 'sign']) this.elements[name].disabled = !enabled;
    this.elements.mark.hidden = !enabled;
  }

  bindEvents() {
    const { pages, file, zoom, rotate, copy, mark } = this.elements;
    file.addEventListener('change', this.handle(async () => {
      const selected = file.files.item(0);
      if (!selected) return;
      await this.loadBytes(() => selected.arrayBuffer());
      this.fileName = selected.name;
    }));
    zoom.addEventListener('change', this.handle(() => this.renderPages()));
    rotate.addEventListener('click', this.handle(() => {
      this.rotation = (this.rotation + 90) % 360;
      this.renderPages();
    }));
    copy.addEventListener('click', this.handle(async () => {
      if (!this.pdf) return;
      const text = this.pdf.selected_text();
      await navigator.clipboard.writeText(text);
      this.elements.status.textContent = `Copied ${text.length} characters`;
    }));
    mark.addEventListener('click', this.handle(event => {
      const { kind, color } = event.target.dataset;
      if (kind && this.pdf) this.markSelection(kind, color.split(',').map(Number));
    }));
    this.bindEditingEvents();
    pages.addEventListener('pointerdown', this.handle(event => this.startSelection(event)));
    window.addEventListener('pointermove', this.handle(event => this.extendSelection(event), { clearError: false }));
    const endSelection = event => {
      if (this.drag?.pointerId === event.pointerId) this.drag = undefined;
    };
    window.addEventListener('pointerup', endSelection);
    window.addEventListener('pointercancel', endSelection);
    window.addEventListener('blur', () => { this.drag = undefined; });
    window.addEventListener('copy', this.handle(event => {
      if (event.target instanceof Element && event.target.closest('input, select, textarea, [contenteditable]')) return;
      const text = this.pdf?.selected_text();
      if (!text || !event.clipboardData) return;
      event.clipboardData.setData('text/plain', text);
      event.preventDefault();
    }, { clearError: false }));
  }

  bindEditingEvents() {
    const { edit, undo, redo, download, color, size, image, turn, crop, remove, insert } = this.elements;
    edit.addEventListener('click', this.handle(() => this.setEditing(!this.isEditing)));
    undo.addEventListener('click', this.handle(() => this.travel(this.pdf.undo())));
    redo.addEventListener('click', this.handle(() => this.travel(this.pdf.redo())));
    download.addEventListener('click', this.handle(() => this.download()));
    this.elements.sign.addEventListener('change', this.handle(() => this.sign()));
    color.addEventListener('change', this.handle(() => {
      this.editTarget?.page.editor?.restyle({ color: this.chosenColor() });
    }));
    size.addEventListener('change', this.handle(() => {
      if (size.value) this.editTarget?.page.editor?.restyle({ font_size: Number(size.value) });
    }));
    image.addEventListener('change', this.handle(async () => {
      const selected = image.files.item(0);
      const target = this.editTarget;
      if (!selected || !target) return;
      const bytes = new Uint8Array(await selected.arrayBuffer());
      image.value = '';
      // The page may have changed while the file was read.
      if (target !== this.editTarget) return;
      const { index, page, item } = target;
      this.showEditedPages(this.pdf.replace_image(index, item.objects[0], bytes, this.contentTarget(page)));
    }));
    const { 'add-tools': addTools, 'new-image': newImage } = this.elements;
    addTools.addEventListener('click', this.handle(event => {
      const kind = event.target.dataset.add;
      if (kind) this.startAdding(this.addition?.kind === kind ? undefined : { kind });
    }));
    newImage.addEventListener('change', this.handle(async () => {
      const selected = newImage.files.item(0);
      const pdf = this.pdf;
      if (!selected || !pdf) return;
      const file = new Uint8Array(await selected.arrayBuffer());
      newImage.value = '';
      // Another document may have been opened while the file was read.
      if (pdf === this.pdf && this.isEditing) this.startAdding({ kind: 'image', file });
    }));
    window.addEventListener('keydown', event => {
      if (event.key !== 'Escape' || !this.isEditing) return;
      if (this.addition) this.startAdding(undefined);
      else for (const page of this.pages.values()) page.editor?.cancelArea();
    });
    turn.addEventListener('click', this.handle(() => this.editTarget?.page.editor?.rotate(15)));
    crop.addEventListener('click', this.handle(() => {
      const { editTarget } = this;
      this.cancelCrop();
      editTarget?.page.editor?.crop();
    }));
    const { duplicate, forward, backward } = this.elements;
    duplicate.addEventListener('click', this.handle(() => this.editTarget?.page.editor?.duplicate()));
    this.elements['copy-object'].addEventListener('click', this.handle(() => this.copyObject()));
    this.elements['paste-object'].addEventListener('click', this.handle(() => this.pasteObject()));
    this.elements.pages.addEventListener('pointerdown', event => this.activatePage(event), { capture: true });
    this.elements.pages.addEventListener('focusin', event => this.activatePage(event));
    window.addEventListener('keydown', this.handle(event => {
      if (!this.isEditing || event.altKey || event.shiftKey || !(event.ctrlKey || event.metaKey)) return;
      if (event.target instanceof Element && event.target.closest('input, select, textarea, [contenteditable]')) return;
      if (event.key === 'c' && this.editTarget) this.copyObject();
      else if (event.key === 'v' && this.copied) this.pasteObject();
      else return;
      event.preventDefault();
    }, { clearError: false }));
    forward.addEventListener('click', this.handle(() => this.editTarget?.page.editor?.arrange('forward')));
    backward.addEventListener('click', this.handle(() => this.editTarget?.page.editor?.arrange('backward')));
    remove.addEventListener('click', this.handle(() => this.editTarget?.page.editor?.remove()));
    this.elements['close-form'].addEventListener('click', this.handle(() => this.openFormEditor()?.closeForm()));
    insert.addEventListener('change', this.handle(async () => {
      const selected = insert.files.item(0);
      const pdf = this.pdf;
      if (!selected || !pdf) return;
      const bytes = new Uint8Array(await selected.arrayBuffer());
      insert.value = '';
      // Another document may have been opened while the file was read.
      if (pdf !== this.pdf) return;
      this.showCopies(pdf.import_pages(bytes, undefined, pdf.page_count()));
    }));
  }

  activatePage(event) {
    const page = event.target.closest('.page');
    if (page) this.activePage = Number(page.dataset.page);
  }

  // Keeps the selected object for pasting.
  copyObject() {
    if (!this.editTarget) return;
    const { index, page, item } = this.editTarget;
    const content = this.pdf.copy_content(index, new Uint32Array(item.objects), this.contentTarget(page));
    this.copied?.content.free();
    this.copied = { content, item, counts: new Map([[index, 1]]) };
    this.elements.status.textContent = `Copied ${item.text ?? item.kind}`;
    this.updateEditingControls();
  }

  // Draws what was copied on the page that was used last, or in the form that is open there.
  pasteObject() {
    const index = this.pages.has(this.activePage) ? this.activePage : this.pdf?.page_order()[0];
    const page = this.pages.get(index);
    if (!page?.editor || !this.copied) return;
    const { content, item, counts } = this.copied;
    const count = counts.get(index) ?? 0;
    // Copies on the same page do not hide each other.
    const offset = count * COPY_OFFSET;
    page.editor.select(undefined);
    this.changeContent(index, () => {
      const changed = this.pdf.paste_content(index, content, offset, offset, this.contentTarget(page));
      counts.set(index, count + 1);
      page.editor.expectCopy(item, offset);
      return changed;
    });
  }

  // Stops waiting for the part of an image to keep.
  cancelCrop() {
    for (const page of this.pages.values()) page.editor?.cancelCrop();
  }

  chosenColor() {
    const { value } = this.elements.color;
    return [1, 3, 5].map(start => parseInt(value.slice(start, start + 2), 16) / 255);
  }

  // Lets the user drag out the place of `addition` on any page, or stops that without one.
  startAdding(addition) {
    this.addition = addition;
    for (const button of this.elements['add-tools'].querySelectorAll('button')) {
      button.setAttribute('aria-pressed', String(button.dataset.add === addition?.kind));
    }
    for (const [index, page] of this.pages) this.requestArea(index, page);
    // Last, since a crop that this ends clears it.
    this.elements.status.textContent = addition ? `Drag on a page to place the ${addition.kind}` : '';
  }

  // Makes the editor of a page wait for the place of what the user is about to add, if anything.
  requestArea(index, page) {
    if (!this.addition) {
      page.editor?.cancelArea();
      return;
    }
    const { kind, file } = this.addition;
    const shape = kind === 'ellipse' || kind === 'line' ? kind : 'box';
    page.editor?.requestArea(shape, area => {
      this.startAdding(undefined);
      if (kind === 'text') this.addText(index, page, area);
      else if (kind === 'image') this.changeContent(index, () => this.pdf.add_image(
        index, file, new Float32Array(area), this.contentTarget(page),
      ));
      else this.sendCommand(index, { add_shape: { shape: { [kind]: area }, stroke: this.chosenColor(), line_width: 2 } });
    });
  }

  addText(index, page, bounds) {
    const fontSize = Number(this.elements.size.value) || 12;
    page.editor.enterText(bounds, fontSize, text => this.sendCommand(index, {
      add_text: {
        text, bounds, font: { bundled: { family: 'sans_serif' } }, font_size: fontSize, color: this.chosenColor(),
      },
    }));
  }

  // The editor that shows the content of a form, if one does.
  openFormEditor() {
    return [...this.pages.values()].map(page => page.editor).find(editor => editor?.form.length);
  }

  // What commands for a page change: its content, or that of the form that is open on it.
  contentTarget(page) {
    return JSON.stringify({ form: page.editor?.form ?? [], all_uses: this.elements['all-uses'].checked });
  }

  sendCommand(index, command) {
    this.changeContent(index, () => {
      const target = this.contentTarget(this.pages.get(index));
      return this.pdf.change_content(index, JSON.stringify(command), target);
    });
  }

  // Makes a change to a page and shows the pages it returns, or that page when it failed.
  changeContent(index, change) {
    let changed = [index];
    try {
      this.elements.error.textContent = '';
      changed = change();
    } catch (error) {
      this.showError(error);
    }
    this.showEditedPages(changed);
  }

  // Editing content replaces selecting text and using annotations.
  setEditing(isEditing) {
    this.isEditing = isEditing;
    this.elements.edit.setAttribute('aria-pressed', String(isEditing));
    this.elements.tools.hidden = !isEditing;
    this.elements['insert-tool'].hidden = !isEditing;
    this.elements['add-tools'].hidden = !isEditing;
    if (!isEditing && this.addition) this.startAdding(undefined);
    if (isEditing && this.pdf) {
      this.pdf.select([]);
      this.scheduleSelection();
    }
    for (const index of this.pages.keys()) this.updateEditor(index);
    this.updateEditingControls();
  }

  // Shows or removes the outlines of what can be changed on a page.
  updateEditor(index) {
    const page = this.pages.get(index);
    page.annotations.inert = this.isEditing;
    page.tools.hidden = !this.isEditing;
    if (!this.isEditing) {
      page.editor?.dispose();
      page.editor = undefined;
      return;
    }
    page.editor ??= new ContentEditor(page.element, {
      readParagraphs: () => JSON.parse(this.pdf.paragraphs(index, this.contentTarget(page))),
      findCaret: ({ id }, x, y) => {
        const text = this.pdf.paragraph_text(index, id.column, id.index, this.contentTarget(page));
        try {
          return text.caret_at(x, y)?.[1];
        } finally {
          text.free();
        }
      },
      onSelect: item => {
        if (!item && this.editTarget?.page !== page) return;
        this.editTarget = item && { index, page, item };
        this.updateEditingControls();
      },
      onCommand: command => this.sendCommand(index, command),
      onForm: this.handle(() => this.showForm(index, page)),
      onCropping: isCropping => {
        this.elements.status.textContent = isCropping ? 'Drag over the part of the image to keep' : '';
      },
    });
    page.editor.show(
      form => JSON.parse(this.pdf.content_items(index, JSON.stringify({ form }))),
      this.pdf.page_size(index), page.snapshot.device_to_css(),
    );
    // Pages can be mounted while the place of an addition is awaited.
    if (this.addition) this.requestArea(index, page);
  }

  // Shows the content of the form that was opened on a page, or around the one that was closed.
  showForm(index, page) {
    if (page.editor.form.length) {
      for (const other of this.pages.values()) if (other !== page) other.editor?.closeForms();
    }
    this.updateEditor(index);
    this.updateEditingControls();
  }

  updateEditingControls() {
    const { undo, redo, color, size, image, turn, crop, remove } = this.elements;
    undo.disabled = !this.pdf?.can_undo();
    redo.disabled = !this.pdf?.can_redo();
    const item = this.editTarget?.item;
    // Without a selected item they are for what is added next.
    color.disabled = Boolean(item) && item.kind !== 'text' && item.kind !== 'path';
    size.disabled = Boolean(item) && item.kind !== 'text';
    if (item) size.value = item.font_size ? String(Math.round(item.font_size * 10) / 10) : '';
    image.disabled = item?.kind !== 'image';
    crop.disabled = item?.kind !== 'image';
    turn.disabled = !item;
    this.elements['paste-object'].disabled = !this.copied;
    for (const name of ['copy-object', 'duplicate', 'forward', 'backward']) this.elements[name].disabled = !item;
    remove.disabled = !item;
    this.elements['form-tools'].hidden = !this.openFormEditor();
  }

  showEditedPages(indices) {
    // Its text layout is replaced, which ends a selection in it.
    this.pdf.select([]);
    this.search.repeat();
    this.refreshAnnotations(indices);
    for (const index of indices) this.updateEditor(index);
    this.updateEditingControls();
    this.scheduleSelection(true);
  }

  // Shows the pages that changing pages, undoing or redoing changed.
  travel(indices) {
    this.cancelCrop();
    this.arrangePages();
    this.pdf.select([]);
    for (const index of indices) {
      const page = this.pages.get(index);
      if (!page) continue;
      page.editor?.select(undefined);
      this.renderPage(index);
    }
    this.refreshAnnotations([]);
    this.fallbackFonts.check(indices);
    this.readings.update(indices);
    this.search.repeat();
    this.scheduleSelection(true);
  }

  // Shows pages that were added as copies, given by the JSON that describes them.
  showCopies(json) {
    const copies = JSON.parse(json);
    this.travel(copies.pages);
    const notes = copies.renamed_fields.map(({ from, to }) => `field "${from}" is now "${to}"`);
    if (copies.unsigned_fields.length) notes.push(`${copies.unsigned_fields.length} signatures left out`);
    if (copies.lost_links) notes.push(`${copies.lost_links} links lead nowhere`);
    if (copies.lost_tags) notes.push('tags left out');
    if (notes.length) this.elements.status.textContent = `Copied pages: ${notes.join(', ')}`;
  }

  // Creates, removes and orders the page elements as the document lists its pages. A page keeps
  // its number and element when it moves.
  arrangePages() {
    const order = Array.from(this.pdf.page_order());
    const listed = new Set(order);
    for (const [index, page] of this.pages) {
      if (listed.has(index)) continue;
      this.observer.unobserve(page.element);
      this.visiblePages.delete(index);
      if (this.editTarget?.page === page) this.editTarget = undefined;
      this.disposePage(page);
      page.element.remove();
      this.pages.delete(index);
    }
    let previous;
    order.forEach((index, position) => {
      let page = this.pages.get(index);
      if (!page) {
        page = createPage(index);
        this.addPageTools(index, page);
        this.pages.set(index, page);
        this.observer.observe(page.element);
      }
      // Elements that are in place are not touched, so they keep the focus.
      const next = previous ? previous.nextSibling : this.elements.pages.firstChild;
      if (next !== page.element) this.elements.pages.insertBefore(page.element, next);
      previous = page.element;
      page.element.setAttribute('aria-label', `Page ${position + 1}`);
      page.tools.setAttribute('aria-label', `Page ${position + 1}`);
      const [up, down, , remove] = page.tools.children;
      up.disabled = position === 0;
      down.disabled = position === order.length - 1;
      remove.disabled = order.length === 1;
    });
    this.elements.status.textContent = `${order.length} pages · Canvas 2D`;
    this.showOutline();
  }

  // Lists the bookmarks. Changes to pages can change them.
  showOutline() {
    const { outline, bookmarks } = this.elements;
    const levels = [];
    const rows = JSON.parse(this.pdf.outline()).map(({ parent, title, style, destination, action }) => {
      const level = parent === null ? 0 : levels[parent] + 1;
      levels.push(level);
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = title || 'Untitled';
      // Damaged files can nest bookmarks without limit.
      button.style.paddingLeft = `${8 + Math.min(level, 16) * 14}px`;
      button.style.fontWeight = style.is_bold ? 'bold' : 'normal';
      button.style.fontStyle = style.is_italic ? 'italic' : 'normal';
      button.style.color = `rgb(${style.color.map(part => part * 255).join(' ')})`;
      button.disabled = !destination && !action;
      button.addEventListener('click', this.handle(() => {
        if (!destination) {
          this.elements.status.textContent = describeAction(action);
          return;
        }
        outline.open = false;
        this.goTo(destination);
      }));
      return button;
    });
    bookmarks.replaceChildren(...rows);
    outline.hidden = !rows.length;
  }

  // Scrolls to a place in the document: its point, or else the start of its page.
  goTo({ page: index, point }) {
    const page = this.pages.get(index);
    if (!page?.snapshot) return;
    const bounds = page.element.getBoundingClientRect();
    let { left, top } = bounds;
    if (point) {
      const [x, y] = this.pdf.page_to_device(index, new Float32Array([point.x, point.y]));
      const [a, b, c, d, e, f] = page.snapshot.device_to_css();
      // Places outside the page show its nearest edge.
      left += Math.min(Math.max(a * x + c * y + e, 0), bounds.width);
      top += Math.min(Math.max(b * x + d * y + f, 0), bounds.height);
    }
    const toolbar = document.querySelector('.toolbar').getBoundingClientRect();
    this.elements.pages.scrollLeft += left - this.elements.pages.getBoundingClientRect().left;
    window.scrollBy({ top: top - toolbar.height - 8 });
  }

  // Follows a link within the document. Returns whether the action is one that leads somewhere.
  follow(action) {
    if (!action.GoTo) return false;
    const place = this.pdf.resolve_destination(JSON.stringify(action.GoTo.destination));
    if (place) this.goTo(JSON.parse(place));
    return Boolean(place);
  }

  addPageTools(index, page) {
    const move = offset => () => {
      const position = this.pdf.page_order().indexOf(index);
      return { move: { page: index, to: position + offset } };
    };
    const change = command => () => {
      this.travel(this.pdf.change_pages(JSON.stringify(command())));
    };
    const tools = [
      ['Move up', change(move(-1))],
      ['Move down', change(move(1))],
      ['Rotate page', change(() => ({ rotate: { pages: [index], degrees: 90 } }))],
      ['Remove page', change(() => ({ remove: { pages: [index] } }))],
      ['Duplicate page', () => this.showCopies(this.pdf.duplicate_page(index))],
    ];
    for (const [label, act] of tools) {
      const button = document.createElement('button');
      button.type = 'button';
      button.textContent = label;
      button.addEventListener('click', this.handle(act));
      page.tools.append(button);
    }
  }

  download() {
    const { saved, broken } = saveDocument(this.pdf);
    const keepsRemovedContent = saved.keeps_removed_content;
    this.downloadSaved(saved);
    const notes = ['Saved.'];
    if (keepsRemovedContent) notes.push('Removed content can be recovered from the file.');
    if (broken.length) notes.push(`The changes break these signatures: ${broken.join(', ')}.`);
    this.elements.status.textContent = notes.join(' ');
  }

  async sign() {
    const { sign, status } = this.elements;
    const [file] = sign.files;
    if (!file) return;
    const pdf = this.pdf;
    const pem = await file.text();
    sign.value = '';
    this.downloadSaved(await signDocument(pdf, pem, `Signature ${Date.now()}`));
    status.textContent = 'Saved a signed copy.';
  }

  downloadSaved(saved) {
    const url = URL.createObjectURL(new Blob([saved.take_file()], { type: 'application/pdf' }));
    saved.free();
    const link = document.createElement('a');
    link.href = url;
    link.download = this.fileName;
    link.click();
    URL.revokeObjectURL(url);
  }

  disposePage(page) {
    page.snapshot?.free();
    releaseCanvas(page.canvas);
    page.nativeLayer?.dispose();
    page.editor?.dispose();
  }

  disposeDocument() {
    this.search.clear();
    this.observer.disconnect();
    this.visiblePages.clear();
    if (this.selectionFrame !== undefined) cancelAnimationFrame(this.selectionFrame);
    this.selectionFrame = undefined;
    this.selectionRevision = undefined;
    this.fullSelection = true;
    this.drag = undefined;
    for (const page of this.pages.values()) this.disposePage(page);
    this.editTarget = undefined;
    this.activePage = undefined;
    // The pages of the next document have none of the copies.
    this.copied?.counts.clear();
    this.startAdding(undefined);
    this.pages.clear();
    this.elements.pages.replaceChildren();
    this.elements.bookmarks.replaceChildren();
    this.elements.outline.hidden = true;
    this.pdf?.free();
    this.pdf = undefined;
  }

  async loadBytes(readBytes) {
    const request = ++this.loadRequest;
    try {
      const bytes = await readBytes();
      // A slower fetch or file read must not replace a more recent choice.
      if (request !== this.loadRequest) return;
      const next = new WebDocument(new Uint8Array(bytes));
      this.fallbackFonts.attach(next);
      this.disposeDocument();
      this.pdf = next;
      this.setDocumentControlsEnabled(true);
      this.arrangePages();
      this.renderPages();
      this.search.repeat();
      this.fallbackFonts.check();
      this.readings.clear();
      this.readings.update();
      const signatures = describeSignatures(next);
      if (signatures) this.elements.status.textContent = `Signatures: ${signatures}`;
      const diagnostics = JSON.parse(next.annotation_diagnostics());
      if (diagnostics.length) this.showError(diagnostics.map(d => `Page ${d.page + 1}${d.object ? `, object ${d.object.number}` : ''}: ${d.message}`).join('\n'));
    } catch (error) {
      if (request === this.loadRequest) throw error;
    }
  }

  renderPages() {
    if (!this.pdf) return;
    for (const index of this.pages.keys()) this.renderPage(index);
    this.updateEditingControls();
    this.scheduleSelection(true);
  }

  // Renders a page in its current size, and shows its annotations and what can be changed on it.
  renderPage(index) {
    const page = this.pages.get(index);
    const zoom = Number(this.elements.zoom.value);
    const [width, height] = this.pdf.page_size(index);
    const snapshot = this.pdf.render(index, page.canvas, zoom, window.devicePixelRatio, this.rotation);
    // The page owns the snapshot even if a subsequent DOM update fails.
    page.snapshot?.free();
    page.snapshot = snapshot;
    const sideways = this.rotation % 180 !== 0;
    page.element.style.width = `${(sideways ? height : width) * zoom}px`;
    page.element.style.height = `${(sideways ? width : height) * zoom}px`;
    const transform = `matrix(${snapshot.device_to_css().join(',')})`;
    for (const layer of [page.canvas, page.found, page.selection]) {
      Object.assign(layer.style, { width: `${width}px`, height: `${height}px`, transform });
    }
    this.updateAnnotations(page);
    this.updateEditor(index);
    this.search.draw(index);
  }

  updateAnnotations(page) {
    if (!page.nativeLayer) {
      page.nativeLayer = new NativeAnnotationLayer(page.annotations, {
        onCommand: (entry, command, revision, viewportRevision) => this.sendAnnotationEvent(entry, command, revision, viewportRevision),
        toPageDelta: (entry, dx, dy) => Array.from(this.pdf.page_delta(entry.page, dx, dy)),
        onAction: (entry, trigger) => this.handleAnnotationAction(entry, trigger),
        onPress: (entry, pressed) => this.pressAnnotation(entry, pressed),
        onEdit: (entry, editing) => this.editAnnotation(entry, editing),
        loadFont: entry => {
          const font = this.pdf.field_font(entry.page, entry.id);
          if (!font) return undefined;
          const result = { family: font.family, data: font.data, lineHeight: font.line_height };
          font.free();
          return result;
        },
        renderArtwork: (entry, canvas) => this.pdf.render_artwork(entry.page, entry.id, canvas),
        onError: error => this.showError(error),
      });
    }
    const snapshot = page.snapshot;
    page.nativeLayer.reconcile({
      entries: JSON.parse(snapshot.entries_json()),
      annotationRevision: snapshot.content_revision(),
      viewportRevision: snapshot.viewport_revision(),
    });
  }

  sendAnnotationEvent(entry, command, revision, viewportRevision) {
    const event = new WebAnnotationEvent(JSON.stringify({
      target: { page: entry.page, annotation_id: entry.id, viewport_revision: viewportRevision },
      expected_revision: revision, operation: command,
    }));
    let receipt;
    try {
      receipt = JSON.parse(this.pdf.accept_event(event));
    } catch (error) {
      this.refreshAnnotations([entry.page]);
      throw error;
    }
    // Projection is retryable after commitment; never report the accepted edit as rejected.
    try { this.refreshAnnotations(receipt.pages); }
    catch (error) { this.showError(`Edit committed; presentation refresh failed: ${error}`); }
  }

  dispatchAnnotationCommand(command) {
    if (!this.pdf) throw new Error('No document is open');
    const receipt = JSON.parse(this.pdf.dispatch_command(JSON.stringify(command)));
    try { this.refreshAnnotations(receipt.pages); }
    catch (error) { this.showError(`Edit committed; presentation refresh failed: ${error}`); }
    return receipt;
  }

  // Runs the action the trigger selects. Hide and optional content steps run in the
  // document, so the pages the receipt names are re-requested. Links within the document
  // are followed, and the remaining steps are only reported. Clicks without an action show the text.
  handleAnnotationAction(entry, trigger) {
    let receipt;
    try {
      receipt = JSON.parse(this.pdf.perform_action(entry.id, JSON.stringify(trigger)));
    } catch (error) { this.showError(error); return; }
    try { this.refreshAnnotations(receipt.pages); }
    catch (error) { this.showError(`Action committed; presentation refresh failed: ${error}`); }
    let reported;
    try { reported = receipt.host_actions.flatMap(actionSteps).filter(action => !this.follow(action)); }
    catch (error) { this.showError(error); return; }
    if (receipt.host_actions.length) this.elements.status.textContent = reported.map(describeAction).join('; ');
    else if (trigger === 'activate' && !entry.triggers.includes('activate')) this.elements.status.textContent = entry.text || '';
  }

  // Repaints the page with the widget's down appearance while it is held.
  pressAnnotation(entry, pressed) {
    const page = this.pages.get(entry.page);
    if (!page?.snapshot) return;
    try {
      const snapshot = this.pdf.press(entry.page, page.canvas, pressed ? entry.id : undefined);
      page.snapshot.free();
      page.snapshot = snapshot;
      this.updateAnnotations(page);
    } catch (error) { this.showError(error); }
  }

  // Repaints the page with the edited text entry's value left to its control.
  editAnnotation(entry, editing) {
    const page = this.pages.get(entry.page);
    if (!page?.snapshot) return;
    try {
      const snapshot = this.pdf.edit(entry.page, page.canvas, editing ? entry.id : undefined);
      page.snapshot.free();
      page.snapshot = snapshot;
      this.updateAnnotations(page);
    } catch (error) { this.showError(error); }
  }

  refreshAnnotations(changed) {
    this.updateEditingControls();
    if (changed.length) {
      this.fallbackFonts.check(changed);
      this.readings.update(changed);
    }
    const revision = this.pdf.annotation_revision();
    for (const page of this.pages.values()) page.nativeLayer?.advanceRevision(revision);
    for (const index of changed) {
      const page = this.pages.get(index);
      if (!page) continue;
      if (!page.snapshot) continue;
      // Widget appearances are painted on the canvas, so committed state repaints it.
      const snapshot = this.pdf.repaint(index, page.canvas);
      page.snapshot.free();
      page.snapshot = snapshot;
      this.updateAnnotations(page);
    }
  }

  hitTest(event) {
    if (!this.pdf) return undefined;
    const element = document.elementFromPoint(event.clientX, event.clientY)?.closest('.page');
    if (!element || !this.elements.pages.contains(element)) return undefined;
    const bounds = element.getBoundingClientRect();
    const point = this.pdf.hit_test(Number(element.dataset.page), event.clientX - bounds.left, event.clientY - bounds.top);
    return point.length ? Array.from(point) : undefined;
  }

  startSelection(event) {
    if (this.isEditing) return;
    if (event.button !== 0 || !event.isPrimary || event.target.closest('.annotation')) return;
    const anchor = this.hitTest(event);
    if (!anchor) return;
    this.pdf.select([...anchor, ...anchor]);
    this.drag = { anchor, pointerId: event.pointerId };
    this.scheduleSelection();
    event.preventDefault();
  }

  extendSelection(event) {
    if (this.drag?.pointerId !== event.pointerId) return;
    const focus = this.hitTest(event);
    if (!focus) return;
    this.pdf.select([...this.drag.anchor, ...focus]);
    this.scheduleSelection();
  }

  // Adds annotations of the given kind to the selected text, and ends the selection.
  markSelection(kind, color) {
    const created = JSON.parse(this.pdf.mark_selection(JSON.stringify({ kind, color })));
    if (!created.length) {
      this.elements.status.textContent = 'Select text to mark first';
      return;
    }
    this.pdf.select([]);
    this.scheduleSelection();
    this.refreshAnnotations(created.map(({ page }) => page));
  }

  scheduleSelection(full = false) {
    this.fullSelection ||= full;
    if (this.selectionFrame !== undefined || !this.pdf) return;
    this.selectionFrame = requestAnimationFrame(() => {
      this.selectionFrame = undefined;
      try {
        this.updateSelection();
      } catch (error) {
        this.showError(error);
      }
    });
  }

  updateSelection() {
    const batches = this.pdf.selection_updates(
      [...this.visiblePages], this.fullSelection ? undefined : this.selectionRevision,
    );
    try {
      for (const batch of batches) {
        const page = this.pages.get(batch.page());
        if (!page) continue;
        const keys = batch.keys();
        const bounds = batch.bounds();
        removeUnused(page.highlights, new Set(keys));
        keys.forEach((key, index) => {
          let highlight = page.highlights.get(key);
          if (!highlight) {
            highlight = document.createElement('div');
            highlight.className = 'highlight';
            page.selection.append(highlight);
            page.highlights.set(key, highlight);
          }
          position(highlight, bounds.subarray(index * 4, index * 4 + 4));
        });
      }
      const latest = batches.at(-1);
      if (latest) this.selectionRevision = latest.selection_revision();
      this.fullSelection = false;
    } finally {
      for (const batch of batches) batch.free();
    }
  }

  async start() {
    await init();
    this.elements.file.disabled = false;
  }
}

const viewer = new PdfViewer();
// Keep the example's inspection hooks current across document replacements.
window.safePdf = {
  get document() { return viewer.pdf; },
  pages: viewer.pages,
  renderPages: () => viewer.renderPages(),
  dispatchAnnotationCommand: command => viewer.dispatchAnnotationCommand(command),
  refreshAnnotations: pages => viewer.refreshAnnotations(pages),
};
await viewer.handle(() => viewer.start())();

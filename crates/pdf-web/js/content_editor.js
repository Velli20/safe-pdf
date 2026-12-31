// Selecting, moving, scaling and retyping the content of one page, and placing more on it.

/**
 * An entry of `WebDocument.content_items`.
 * @typedef {{
 *   objects: number[], kind: string, bounds: number[], line: number | null,
 *   text: string | null, font_size: number | null,
 * }} ContentItem
 */

/**
 * An entry of `WebDocument.paragraphs`.
 * @typedef {{
 *   id: { column: number, index: number }, lines: number[], bounds: number[], text: string,
 *   text_start: number, font_size: number, line_spacing: number | null,
 *   alignment: string | null, is_right_to_left: boolean,
 * }} Paragraph
 */

/**
 * `readParagraphs` returns the paragraphs of the content that is shown, and `findCaret` the index
 * of the character of one of them that a caret nearest to a point in device units is before.
 * Without them, text is edited line by line.
 *
 * `onForm` is called when a form was opened or closed. The host then calls `show` again, and gives
 * `ContentEditor.form` to `WebDocument` with every command until the next call.
 * @typedef {{
 *   readParagraphs?: () => Paragraph[],
 *   findCaret?: (paragraph: Paragraph, x: number, y: number) => number | undefined,
 *   onForm?: () => void,
 *   onSelect: (item: ContentItem | undefined) => void,
 *   onCommand: (command: object) => void,
 *   onCropping?: (isCropping: boolean) => void,
 * }} ContentEditorHost
 */

/**
 * What the area for new content looks like while it is dragged out.
 * @typedef {'box' | 'ellipse' | 'line'} AreaShape
 */

/** The shortest pointer movement, in device units, that moves an item. */
const DRAG_THRESHOLD = 2;
/** The smallest factor an item can be scaled by at once. */
const SMALLEST_SCALE = 0.05;
/** How far an arrow key moves an item, in device units. */
const KEY_STEP = 1;
/** How far to the right and down a copy is from its original, in device units. */
export const COPY_OFFSET = 10;
/** @type {Record<string, [number, number]>} */
const ARROWS = {
  ArrowLeft: [-KEY_STEP, 0], ArrowRight: [KEY_STEP, 0], ArrowUp: [0, -KEY_STEP], ArrowDown: [0, KEY_STEP],
};

/** @param {HTMLElement} element @param {number[]} bounds */
function place(element, [left, top, right, bottom]) {
  Object.assign(element.style, {
    left: `${left}px`, top: `${top}px`, width: `${right - left}px`, height: `${bottom - top}px`,
  });
}

/** @param {number[]} bounds */
const area = ([left, top, right, bottom]) => (right - left) * (bottom - top);

/** @param {ContentItem} item @param {ContentItem} other */
const isSameItem = (item, other) => item.kind === other.kind && item.text === other.text
  && item.objects.join() === other.objects.join();

/** Whether two items look the same in the same place. @param {ContentItem} item @param {ContentItem} other */
const isInPlace = (item, other) => item.kind === other.kind && item.text === other.text
  && item.bounds.every((edge, index) => Math.abs(edge - other.bounds[index]) < 0.5);

/**
 * The edges of the rectangle between two corners.
 * @param {DOMPoint} start @param {DOMPoint} end
 */
const edges = (start, end) => [
  Math.min(start.x, end.x), Math.min(start.y, end.y), Math.max(start.x, end.x), Math.max(start.y, end.y),
];

/** Creates the outline of an area that is dragged out. @param {AreaShape} shape */
function createPreview(shape) {
  const element = document.createElement('div');
  element.className = `content-area ${shape}`;
  return {
    element,
    /** @param {DOMPoint} start @param {DOMPoint} end */
    show(start, end) {
      if (shape !== 'line') {
        place(element, edges(start, end));
        return;
      }
      const [dx, dy] = [end.x - start.x, end.y - start.y];
      Object.assign(element.style, {
        left: `${start.x}px`, top: `${start.y}px`, width: `${Math.hypot(dx, dy)}px`,
        transform: `rotate(${Math.atan2(dy, dx)}rad)`,
      });
    },
  };
}

/** Shows the items of a page and turns pointer and keyboard input into content commands. */
export class ContentEditor {
  /** @param {HTMLElement} container @param {ContentEditorHost} host */
  constructor(container, host) {
    this.host = host;
    this.layer = document.createElement('div');
    this.layer.className = 'content-editor';
    container.append(this.layer);
    /** @type {{ item: ContentItem, element: HTMLElement } | undefined} */
    this.selected = undefined;
    /** What to select after a change that gives items other identities. @type {ContentItem | undefined} */
    this.expected = undefined;
    /** The open forms, from the one on the page to the one whose content is shown. @type {ContentItem[]} */
    this.openForms = [];
    this.frame = document.createElement('div');
    this.frame.className = 'content-form';
    this.toDevice = new DOMMatrix();
    this.cssToDevice = new DOMMatrix();
    /** Ends waiting for an area. @type {AbortController | undefined} */
    this.placing = undefined;
    /** The image that the awaited area is for. @type {ContentItem | undefined} */
    this.cropped = undefined;
    this.events = new AbortController();
    this.layer.addEventListener('pointerdown', event => {
      if (event.target === this.layer) this.select(undefined);
    }, { signal: this.events.signal });
  }

  /** The way to the form whose content is shown, as `WebContentTarget.form` has it. Empty for the page. */
  get form() {
    return this.openForms.map(form => form.objects[0]);
  }

  /**
   * Shows the items of a page of `size` device units, which `deviceToCss` places in the container.
   * `readItems` returns those of the form that its argument leads to, or of the page when that is
   * empty. Forms that are not where they were are closed. The selected item stays selected if it is
   * still there.
   * @param {(form: number[]) => ContentItem[]} readItems @param {number[]} size
   * @param {Iterable<number>} deviceToCss
   */
  show(readItems, [width, height], deviceToCss) {
    const items = this.readOpenForm(readItems);
    const matrix = Array.from(deviceToCss);
    this.toDevice = new DOMMatrix([...matrix.slice(0, 4), 0, 0]).inverse();
    this.cssToDevice = new DOMMatrix(matrix).inverse();
    Object.assign(this.layer.style, {
      width: `${width}px`, height: `${height}px`, transform: `matrix(${matrix.join(',')})`,
    });
    const { cropped, expected } = this;
    // Its identity can have passed to another object.
    if (cropped && !items.some(item => isSameItem(item, cropped) && isInPlace(item, cropped))) this.cancelCrop();
    this.expected = undefined;
    const previous = this.selected?.item ?? expected;
    this.select(undefined);
    // Smaller items stay reachable above larger ones.
    const ordered = [...items].sort((a, b) => area(b.bounds) - area(a.bounds));
    const elements = ordered.map(item => this.createItem(item));
    const form = this.openForms.at(-1);
    if (form) place(this.frame, form.bounds);
    this.layer.replaceChildren(...(form ? [this.frame] : []), ...elements);
    let index = ordered.findIndex(item => expected && isInPlace(item, expected));
    if (index < 0) index = ordered.findIndex(item => previous && isSameItem(item, previous));
    elements[index]?.focus({ preventScroll: true });
  }

  /**
   * Reads the items of the innermost open form that is still there, and closes those that are not.
   * @param {(form: number[]) => ContentItem[]} readItems
   */
  readOpenForm(readItems) {
    const expected = this.openForms;
    this.openForms = [];
    let items = readItems([]);
    for (const form of expected) {
      // Its identity can have passed to another object.
      const found = items.find(item => isSameItem(item, form) && isInPlace(item, form));
      if (!found) break;
      items = readItems([...this.form, found.objects[0]]);
      this.openForms.push(found);
    }
    return items;
  }

  /** Shows what the form `item` draws instead of the content it is in. @param {ContentItem} item */
  openForm(item) {
    if (item.kind !== 'form') return;
    this.cancelArea();
    this.select(undefined);
    this.openForms.push(item);
    this.host.onForm?.();
  }

  /** Shows the content around the open form again, and selects the form. */
  closeForm() {
    const form = this.openForms.pop();
    if (!form) return;
    this.cancelArea();
    this.select(undefined);
    this.expected = form;
    this.host.onForm?.();
  }

  /** Shows the content of the page again. */
  closeForms() {
    this.openForms.splice(1);
    this.closeForm();
  }

  /**
   * Lets the user drag out an area for new content, until `cancelArea` is called or this is
   * called again. `onArea` gets the left, top, right and bottom edges in device units, or for a
   * line the coordinates of its start and end.
   * @param {AreaShape} shape @param {(area: number[]) => void} onArea
   */
  requestArea(shape, onArea) {
    this.cancelArea();
    this.select(undefined);
    this.layer.classList.add('placing');
    this.placing = new AbortController();
    this.layer.addEventListener('pointerdown', event => {
      if (event.button !== 0 || !event.isPrimary) return;
      event.preventDefault();
      this.dragArea(event, shape, onArea);
    }, { signal: this.placing.signal });
  }

  /** Stops waiting for an area. */
  cancelArea() {
    this.placing?.abort();
    this.placing = undefined;
    this.layer.classList.remove('placing');
    if (!this.cropped) return;
    this.cropped = undefined;
    this.host.onCropping?.(false);
  }

  /** Stops waiting for the part of an image to keep, but not for an area for new content. */
  cancelCrop() {
    if (this.cropped) this.cancelArea();
  }

  /** @param {PointerEvent} event @param {AreaShape} shape @param {(area: number[]) => void} onArea */
  dragArea(event, shape, onArea) {
    if (!this.placing) return;
    const preview = createPreview(shape);
    this.layer.append(preview.element);
    this.layer.setPointerCapture(event.pointerId);
    const gesture = new AbortController();
    const signal = AbortSignal.any([gesture.signal, this.placing.signal]);
    signal.addEventListener('abort', () => preview.element.remove());
    const start = this.devicePoint(event);
    let end = start;
    this.layer.addEventListener('pointermove', moved => {
      end = this.devicePoint(moved);
      preview.show(start, end);
    }, { signal });
    this.layer.addEventListener('pointercancel', () => gesture.abort(), { signal });
    this.layer.addEventListener('pointerup', () => {
      gesture.abort();
      if (Math.hypot(end.x - start.x, end.y - start.y) < DRAG_THRESHOLD) return;
      onArea(shape === 'line' ? [start.x, start.y, end.x, end.y] : edges(start, end));
    }, { signal });
  }

  /** The place of the pointer in device units. @param {PointerEvent} event */
  devicePoint(event) {
    const container = this.layer.offsetParent ?? this.layer;
    const origin = container.getBoundingClientRect();
    return this.cssToDevice.transformPoint(
      new DOMPoint(event.clientX - origin.left, event.clientY - origin.top),
    );
  }

  /**
   * Shows an empty text box within `bounds`, in device units. `onText` gets what was typed when
   * the box loses the focus, unless that is nothing or Escape is pressed.
   * @param {number[]} bounds @param {number} fontSize @param {(text: string) => void} onText
   */
  enterText(bounds, fontSize, onText) {
    const input = document.createElement('textarea');
    input.className = 'content-text';
    input.setAttribute('aria-label', 'New text');
    input.style.fontSize = `${fontSize}px`;
    this.openInput(input, bounds, () => {
      if (input.value.trim()) onText(input.value);
    });
  }

  dispose() {
    this.cancelArea();
    this.events.abort();
    this.select(undefined);
    this.layer.remove();
  }

  /** @param {ContentItem} item */
  createItem(item) {
    const element = document.createElement('div');
    element.className = 'content-item';
    element.tabIndex = 0;
    element.setAttribute('role', 'button');
    element.setAttribute('aria-label', item.text ?? item.kind);
    place(element, item.bounds);
    element.addEventListener('focus', () => this.select(item, element));
    element.addEventListener('pointerdown', event => this.startMove(event, item, element));
    element.addEventListener('dblclick', event => {
      this.open(item, event.shiftKey, this.devicePoint(event));
    });
    element.addEventListener('keydown', event => this.handleKey(event, item));
    return element;
  }

  /**
   * Opens a form, or edits the paragraph that a line is in, with the caret at `point` in device
   * units. `onlyLine` edits just the line, whose neighbors then stay as they are.
   * @param {ContentItem} item @param {boolean} onlyLine @param {DOMPoint} [point]
   */
  open(item, onlyLine, point) {
    if (item.kind === 'form') {
      this.openForm(item);
      return;
    }
    const { line } = item;
    if (line === null) return;
    const paragraph = onlyLine ? undefined
      : this.host.readParagraphs?.().find(({ lines }) => lines.includes(line));
    // The lines of a paragraph that is read from right to left cannot be broken again.
    if (paragraph && !paragraph.is_right_to_left) this.editParagraph(paragraph, point);
    else this.editText(item);
  }

  /** @param {ContentItem | undefined} item @param {HTMLElement} [element] */
  select(item, element) {
    if (this.selected?.item === item) return;
    this.selected?.element.classList.remove('selected');
    this.selected?.element.replaceChildren();
    this.selected = item && element ? { item, element } : undefined;
    if (item && element) {
      element.classList.add('selected');
      element.append(...[0, 1, 2, 3].map(corner => this.createHandle(item, element, corner)));
    }
    this.host.onSelect(item);
  }

  /**
   * The handle of a corner: 0 is top left, 1 top right, 2 bottom left and 3 bottom right.
   * @param {ContentItem} item @param {HTMLElement} element @param {number} corner
   */
  createHandle(item, element, corner) {
    const handle = document.createElement('div');
    handle.className = 'content-handle';
    handle.dataset.corner = String(corner);
    const isRight = corner % 2 === 1;
    const isBottom = corner >= 2;
    handle.style.left = isRight ? '100%' : '0';
    handle.style.top = isBottom ? '100%' : '0';
    handle.addEventListener('pointerdown', event => {
      const [left, top, right, bottom] = item.bounds;
      const [width, height] = [right - left, bottom - top];
      this.drag(event, item, element, (dx, dy) => {
        // The opposite corner stays, and so do the proportions.
        const along = ((isRight ? dx : -dx) * width + (isBottom ? dy : -dy) * height)
          / (width * width + height * height);
        const scale = Math.max(1 + along, SMALLEST_SCALE);
        return [
          isRight ? left : right - width * scale,
          isBottom ? top : bottom - height * scale,
          isRight ? left + width * scale : right,
          isBottom ? top + height * scale : bottom,
        ];
      });
    });
    return handle;
  }

  /** @param {PointerEvent} event @param {ContentItem} item @param {HTMLElement} element */
  startMove(event, item, element) {
    const [left, top, right, bottom] = item.bounds;
    this.drag(event, item, element, (dx, dy) => [left + dx, top + dy, right + dx, bottom + dy]);
  }

  /**
   * Follows the pointer until it is released, showing the bounds that `boundsAfter` gives for
   * its movement in device units.
   * @param {PointerEvent} event @param {ContentItem} item @param {HTMLElement} element
   * @param {(dx: number, dy: number) => number[]} boundsAfter
   */
  drag(event, item, element, boundsAfter) {
    if (event.button !== 0 || !event.isPrimary) return;
    event.preventDefault();
    event.stopPropagation();
    element.focus({ preventScroll: true });
    element.setPointerCapture(event.pointerId);
    const gesture = new AbortController();
    const { signal } = gesture;
    let bounds = item.bounds;
    element.addEventListener('pointermove', moved => {
      const delta = this.toDevice.transformPoint(
        new DOMPoint(moved.clientX - event.clientX, moved.clientY - event.clientY),
      );
      const isMoved = bounds !== item.bounds || Math.hypot(delta.x, delta.y) >= DRAG_THRESHOLD;
      if (isMoved) bounds = boundsAfter(delta.x, delta.y);
      place(element, bounds);
    }, { signal });
    element.addEventListener('pointerup', () => {
      gesture.abort();
      if (bounds !== item.bounds) this.placeItem(item, bounds);
    }, { signal });
    element.addEventListener('pointercancel', () => {
      gesture.abort();
      place(element, item.bounds);
    }, { signal });
  }

  /** @param {ContentItem} item @param {number[]} bounds */
  placeItem(item, bounds) {
    this.host.onCommand({ place: { objects: item.objects, from: item.bounds, to: bounds } });
  }

  /** @param {KeyboardEvent} event @param {ContentItem} item */
  handleKey(event, item) {
    const arrow = ARROWS[event.key];
    if (event.key === 'Delete' || event.key === 'Backspace') this.remove();
    else if (event.key === 'Enter' && (item.line !== null || item.kind === 'form')) this.open(item, event.shiftKey);
    // While an area is awaited, the host ends that instead.
    else if (event.key === 'Escape' && this.openForms.length && !this.placing) this.closeForm();
    else if (event.key === 'Escape') this.select(undefined);
    else if (arrow) {
      const [dx, dy] = arrow;
      const [left, top, right, bottom] = item.bounds;
      this.placeItem(item, [left + dx, top + dy, right + dx, bottom + dy]);
    } else return;
    event.preventDefault();
  }

  /** Removes the selected item from the page. */
  remove() {
    if (!this.selected) return;
    const { objects } = this.selected.item;
    // Its identities pass to the items after it.
    this.select(undefined);
    this.host.onCommand({ delete: { objects } });
  }

  /**
   * Gives the selected item another color or font size.
   * @param {{ color?: number[], font_size?: number }} style
   */
  restyle(style) {
    if (this.selected) this.host.onCommand({ restyle: { objects: this.selected.item.objects, ...style } });
  }

  /** Turns the selected item clockwise around its center. @param {number} degrees */
  rotate(degrees) {
    if (!this.selected) return;
    const { objects, bounds: [left, top, right, bottom] } = this.selected.item;
    const center = [(left + right) / 2, (top + bottom) / 2];
    this.host.onCommand({ rotate: { objects, degrees, center } });
  }

  /**
   * Selects the copy of `item`, which can be from another page, once `show` finds it `offset`
   * device units further to the right and down.
   * @param {ContentItem} item @param {number} offset
   */
  expectCopy(item, offset) {
    this.expected = { ...item, bounds: item.bounds.map(edge => edge + offset) };
  }

  /** Copies the selected item and selects the copy. */
  duplicate() {
    if (!this.selected) return;
    const { item } = this.selected;
    this.expectCopy(item, COPY_OFFSET);
    this.host.onCommand({ duplicate: { objects: item.objects, offset: [COPY_OFFSET, COPY_OFFSET] } });
  }

  /**
   * Moves the selected item in the drawing order.
   * @param {'front' | 'back' | 'forward' | 'backward'} to
   */
  arrange(to) {
    if (!this.selected) return;
    const { item } = this.selected;
    this.expected = item;
    this.host.onCommand({ arrange: { objects: item.objects, to } });
  }

  /** Lets the user drag out the part of the selected image that stays visible. */
  crop() {
    if (this.selected?.item.kind !== 'image') return;
    const { item } = this.selected;
    this.requestArea('box', bounds => {
      this.cancelArea();
      this.expected = item;
      this.host.onCommand({ crop: { object: item.objects[0], bounds } });
    });
    this.cropped = item;
    this.host.onCropping?.(true);
  }

  /**
   * Shows a text box over a paragraph, without its list marker. The caret is at `point` in device
   * units, or all text is selected without one.
   * @param {Paragraph} paragraph @param {DOMPoint} [point]
   */
  editParagraph(paragraph, point) {
    // The library counts Unicode characters, and strings count UTF-16 units.
    const characters = Array.from(paragraph.text);
    const start = paragraph.text_start;
    const text = characters.slice(start).join('');
    const input = document.createElement('textarea');
    input.className = 'content-text';
    input.setAttribute('aria-label', 'Text of the paragraph');
    input.value = text;
    input.style.fontSize = `${paragraph.font_size}px`;
    if (paragraph.line_spacing) input.style.lineHeight = `${paragraph.line_spacing}px`;
    const [left, top, right, bottom] = paragraph.bounds;
    // Leaves room for another line.
    const room = (paragraph.line_spacing ?? paragraph.font_size) * 1.5;
    const caret = point && this.host.findCaret?.(paragraph, point.x, point.y);
    this.openInput(input, [left, top, right + paragraph.font_size, bottom + room], () => {
      if (input.value === text) return;
      const replacements = [{ start, end: characters.length, text: input.value }];
      this.host.onCommand({ replace_in_paragraph: { paragraph: paragraph.id, replacements } });
    }, true);
    if (caret === undefined) input.select();
    else {
      const offset = characters.slice(start, caret).join('').length;
      input.setSelectionRange(offset, offset);
    }
  }

  /** Shows an input over a line of text. @param {ContentItem} item */
  editText(item) {
    if (item.line === null) return;
    const input = document.createElement('input');
    input.className = 'content-text';
    input.setAttribute('aria-label', 'Text of the line');
    input.value = item.text ?? '';
    const [left, top, right, bottom] = item.bounds;
    input.style.fontSize = `${Math.max((bottom - top) * 0.8, 6)}px`;
    this.openInput(input, [left - 4, top - 3, right + 40, bottom + 3], () => {
      const text = input.value;
      if (text !== item.text) this.host.onCommand({ replace_line: { line: item.line, text } });
    });
    input.select();
  }

  /**
   * Shows `input` within `bounds` and focuses it. `commit` runs once it is closed, unless that is
   * with Escape. Enter closes it if `closesOnEnter`.
   * @param {HTMLElement} input @param {number[]} bounds
   * @param {() => void} commit @param {boolean} [closesOnEnter]
   */
  openInput(input, bounds, commit, closesOnEnter = input instanceof HTMLInputElement) {
    place(input, bounds);
    let isOpen = true;
    /** @param {boolean} commits */
    const close = commits => {
      // Removing the focused input blurs it, which closes it as well.
      if (!isOpen) return;
      isOpen = false;
      input.remove();
      if (commits) commit();
    };
    input.addEventListener('keydown', event => {
      event.stopPropagation();
      if (event.key === 'Enter' && closesOnEnter && !event.isComposing) close(true);
      else if (event.key === 'Escape') close(false);
    });
    input.addEventListener('blur', () => close(true));
    this.layer.append(input);
    input.focus({ preventScroll: true });
  }
}

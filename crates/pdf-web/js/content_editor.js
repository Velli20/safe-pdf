// Selecting, moving, scaling and retyping the content of one page.

/**
 * An entry of `WebDocument.content_items`.
 * @typedef {{
 *   objects: number[], kind: string, bounds: number[], line: number | null,
 *   text: string | null, font_size: number | null,
 * }} ContentItem
 */

/**
 * @typedef {{
 *   onSelect: (item: ContentItem | undefined) => void,
 *   onCommand: (command: object) => void,
 * }} ContentEditorHost
 */

/** The shortest pointer movement, in device units, that moves an item. */
const DRAG_THRESHOLD = 2;
/** The smallest factor an item can be scaled by at once. */
const SMALLEST_SCALE = 0.05;
/** How far an arrow key moves an item, in device units. */
const KEY_STEP = 1;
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
    this.toDevice = new DOMMatrix();
    this.events = new AbortController();
    this.layer.addEventListener('pointerdown', event => {
      if (event.target === this.layer) this.select(undefined);
    }, { signal: this.events.signal });
  }

  /**
   * Shows `items` of a page of `size` device units, which `deviceToCss` places in the container.
   * The selected item stays selected if it is still there.
   * @param {ContentItem[]} items @param {number[]} size @param {Iterable<number>} deviceToCss
   */
  show(items, [width, height], deviceToCss) {
    const matrix = Array.from(deviceToCss);
    this.toDevice = new DOMMatrix([...matrix.slice(0, 4), 0, 0]).inverse();
    Object.assign(this.layer.style, {
      width: `${width}px`, height: `${height}px`, transform: `matrix(${matrix.join(',')})`,
    });
    const previous = this.selected?.item;
    this.select(undefined);
    // Smaller items stay reachable above larger ones.
    const ordered = [...items].sort((a, b) => area(b.bounds) - area(a.bounds));
    const elements = ordered.map(item => this.createItem(item));
    this.layer.replaceChildren(...elements);
    const index = ordered.findIndex(item => previous && isSameItem(item, previous));
    elements[index]?.focus({ preventScroll: true });
  }

  dispose() {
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
    element.addEventListener('dblclick', () => this.editText(item));
    element.addEventListener('keydown', event => this.handleKey(event, item));
    return element;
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
    else if (event.key === 'Enter' && item.line !== null) this.editText(item);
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

  /** Shows an input over a line of text. @param {ContentItem} item */
  editText(item) {
    if (item.line === null) return;
    const input = document.createElement('input');
    input.className = 'content-text';
    input.setAttribute('aria-label', 'Text of the line');
    input.value = item.text ?? '';
    const [left, top, right, bottom] = item.bounds;
    place(input, [left - 4, top - 3, right + 40, bottom + 3]);
    input.style.fontSize = `${Math.max((bottom - top) * 0.8, 6)}px`;
    let isOpen = true;
    /** @param {boolean} commit */
    const close = commit => {
      // Removing the focused input blurs it, which closes it as well.
      if (!isOpen) return;
      isOpen = false;
      const text = input.value;
      input.remove();
      if (commit && text !== item.text) this.host.onCommand({ replace_line: { line: item.line, text } });
    };
    input.addEventListener('keydown', event => {
      event.stopPropagation();
      if (event.key === 'Enter') close(true);
      else if (event.key === 'Escape') close(false);
    });
    input.addEventListener('blur', () => close(true));
    this.layer.append(input);
    input.focus({ preventScroll: true });
    input.select();
  }
}

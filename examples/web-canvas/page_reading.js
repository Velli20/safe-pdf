/** The HTML elements for the structure types that have one. Others only group what is in them. */
const TAGS = {
  P: 'p', BlockQuote: 'blockquote', Quote: 'q', Code: 'code', Em: 'em', Strong: 'strong',
  L: 'ul', LI: 'li', Table: 'table', THead: 'thead', TBody: 'tbody', TFoot: 'tfoot', TR: 'tr', TH: 'th', TD: 'td',
  Span: 'span', Link: 'span', Reference: 'span', Lbl: 'span', Form: 'span', Annot: 'span', Sub: 'span',
  Ruby: 'ruby', RB: 'span', RT: 'rt', RP: 'rp', Title: 'p',
};

/** The deepest heading HTML has. */
const DEEPEST_HEADING = 6;

/** The element for a part of a page, without its content. */
function createElement({ role, is_numbered: isNumbered, columns, rows, scope }) {
  const level = Number(/^H([1-9]\d*)$/.exec(role)?.[1]);
  if (level > DEEPEST_HEADING) {
    const heading = document.createElement('div');
    heading.setAttribute('role', 'heading');
    heading.setAttribute('aria-level', String(level));
    return heading;
  }
  if (level) return document.createElement(`h${level}`);
  if (role === 'H') return document.createElement('h2');
  const element = document.createElement(role === 'L' && isNumbered ? 'ol' : TAGS[role] ?? 'div');
  if (role === 'L') {
    // The labels are part of the text. Some browsers only call it a list without markers if told.
    element.style.listStyle = 'none';
    element.setAttribute('role', 'list');
  }
  if (role === 'TH' || role === 'TD') {
    element.colSpan = columns;
    element.rowSpan = rows;
  }
  if (role === 'TH' && scope) element.scope = scope === 'column' ? 'col' : 'row';
  return element;
}

/** What a browser reads for an image with the description `text`. */
function createImage(text) {
  const image = document.createElement('span');
  image.setAttribute('role', 'img');
  image.setAttribute('aria-label', text || 'Image without a description');
  return image;
}

/** The element for text, with its language and what it is short for. */
function createText({ text, language, expansion }) {
  if (!language && !expansion) return document.createTextNode(text);
  const element = document.createElement(expansion ? 'abbr' : 'span');
  element.textContent = text;
  if (language) element.lang = language;
  if (expansion) element.title = expansion;
  return element;
}

function createContent(content) {
  switch (content.kind) {
    case 'text': return createText(content);
    case 'image': return createImage(content.alternative_text);
    case 'node': return createNode(content);
    // The annotation layer has elements for these that can be used.
    case 'annotation':
    default: return undefined;
  }
}

/** The element for a part of a page. */
function createNode(node) {
  const element = createElement(node);
  if (node.language) element.lang = node.language;
  if (node.expansion) element.title = node.expansion;
  const replacement = node.actual_text ?? node.alternative_text;
  if (replacement === null) {
    const isGroup = node.role === 'Figure' || node.role === 'Formula';
    const content = node.content.map(createContent).filter(Boolean);
    if (isGroup && !content.length) content.push(createImage());
    element.append(...content);
  } else if (!node.is_continued) {
    const isText = node.actual_text !== null;
    element.append(isText ? document.createTextNode(replacement) : createImage(replacement));
  }
  return element;
}

/** Shows `json`, what `WebDocument.page_reading` returned for a page, in `container`. */
function showReading(container, json) {
  const { language, nodes } = JSON.parse(json);
  if (language) container.lang = language;
  else container.removeAttribute('lang');
  container.replaceChildren(...nodes.map(createNode));
}

const nextTask = () => new Promise(resolve => { setTimeout(resolve); });

/** Keeps what the pages say in elements that only assistive technology finds. */
export class PageReadings {
  /** `viewer` has the document in `pdf` and the pages by their numbers. */
  constructor(viewer) {
    this.viewer = viewer;
    // The numbers of the pages whose elements are up to date.
    this.shown = new Set();
    // Tells a running update that it is out of date.
    this.request = 0;
  }

  /** Forgets the pages of the document before. */
  clear() {
    this.request += 1;
    this.shown.clear();
  }

  /** Reads the pages `changed` and those not read yet, one by one and visible ones first. */
  update(changed = []) {
    for (const page of changed) this.shown.delete(page);
    this.request += 1;
    this.run(this.request).catch(error => this.viewer.showError(error));
  }

  /** Does the update `request` until there is a newer one. */
  async run(request) {
    const { pdf, pages, visiblePages } = this.viewer;
    const unread = new Set(Array.from(pdf.page_order()).filter(page => !this.shown.has(page)));
    while (unread.size) {
      await nextTask();
      if (request !== this.request || pdf !== this.viewer.pdf) return;
      // The user can scroll during the update.
      const page = [...visiblePages].find(visible => unread.has(visible)) ?? [...unread][0];
      showReading(pages.get(page).reading, pdf.page_reading(page));
      this.shown.add(page);
      unread.delete(page);
    }
  }
}

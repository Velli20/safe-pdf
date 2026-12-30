const nextTask = () => new Promise(resolve => { setTimeout(resolve); });

/** Tells which scripts of the open document no font can draw, and lets the user add fonts. */
export class FallbackFonts {
  /** `viewer` has the document in `pdf` and the controls. */
  constructor(viewer) {
    this.viewer = viewer;
    // The font files the user added, which later documents use too.
    this.files = [];
    // The codes of the scripts without a font on each page that was looked at.
    this.scripts = new Map();
    // Tells a running check that it is out of date.
    this.request = 0;
    const { font } = viewer.elements;
    font.addEventListener('change', viewer.handle(async () => {
      const selected = font.files.item(0);
      if (!selected) return;
      const file = new Uint8Array(await selected.arrayBuffer());
      font.value = '';
      this.add(file);
    }));
  }

  /** Draws the open document with the font `file` too. */
  add(file) {
    this.viewer.pdf.add_fallback_font(file);
    this.files.push(file);
    this.scripts.clear();
    this.viewer.renderPages();
    this.check();
  }

  /** Gives `pdf`, which is opened next, the fonts added before. */
  attach(pdf) {
    for (const file of this.files) pdf.add_fallback_font(file);
    this.scripts.clear();
  }

  /**
   * Shows the scripts of characters without a font. Only the pages `changed` and those not looked
   * at yet are read, one by one and visible ones first. This replaces a check that is still
   * running.
   */
  check(changed = []) {
    for (const page of changed) this.scripts.delete(page);
    this.request += 1;
    this.run(this.request).catch(error => this.viewer.showError(error));
  }

  /** Does the check `request` until there is a newer one. */
  async run(request) {
    const { pdf, visiblePages } = this.viewer;
    const pages = Array.from(pdf.page_order());
    const unread = new Set(pages.filter(page => !this.scripts.has(page)));
    while (unread.size) {
      await nextTask();
      if (request !== this.request || pdf !== this.viewer.pdf) return;
      // The user can scroll during the check.
      const page = [...visiblePages].find(visible => unread.has(visible)) ?? [...unread][0];
      this.scripts.set(page, Object.keys(JSON.parse(pdf.missing_characters(page))));
      unread.delete(page);
    }
    this.show(new Set(pages.flatMap(page => this.scripts.get(page))));
  }

  /** Names the scripts with the codes `scripts`. */
  show(scripts) {
    // Characters that several scripts share are only named when there are no others.
    if (scripts.size > 1) scripts.delete('Zyyy');
    const names = new Intl.DisplayNames(undefined, { type: 'script' });
    const listed = [...scripts].map(code => names.of(code)).join(', ');
    this.viewer.elements['missing-scripts'].textContent = listed && `No font for: ${listed}`;
  }
}

const nextTask = () => new Promise(resolve => { setTimeout(resolve); });

/** Tells which scripts of the open document no font can draw, and lets the user add fonts. */
export class FallbackFonts {
  /** `viewer` has the document in `pdf` and the controls. */
  constructor(viewer) {
    this.viewer = viewer;
    // The font files the user added, which later documents use too.
    this.files = [];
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
    this.viewer.pdf?.add_fallback_font(file);
    this.files.push(file);
    this.viewer.renderPages();
    this.check().catch(error => this.viewer.showError(error));
  }

  /** Gives `pdf`, which was just opened, the fonts added before. */
  attach(pdf) {
    for (const file of this.files) pdf.add_fallback_font(file);
  }

  /** Looks for characters without a font page by page, and shows their scripts. */
  async check() {
    this.request += 1;
    const { request } = this;
    const { pdf, elements } = this.viewer;
    const names = new Intl.DisplayNames(undefined, { type: 'script' });
    const scripts = new Set();
    elements['missing-scripts'].textContent = '';
    for (const page of pdf?.page_order() ?? []) {
      await nextTask();
      if (request !== this.request) return;
      for (const code of Object.keys(JSON.parse(pdf.missing_characters(page)))) scripts.add(code);
    }
    if (!scripts.size) return;
    // Characters that several scripts share are only named when there are no others.
    if (scripts.size > 1) scripts.delete('Zyyy');
    const listed = [...scripts].map(code => names.of(code)).join(', ');
    elements['missing-scripts'].textContent = `No font for: ${listed}`;
  }
}

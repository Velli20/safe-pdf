const nextTask = () => new Promise(resolve => { setTimeout(resolve); });

/** Searches the open document page by page, and shows the matches on the pages. */
export class TextSearch {
  /** `viewer` has the document in `pdf`, the pages by their numbers, and the controls. */
  constructor(viewer) {
    this.viewer = viewer;
    // The matches found so far in the order of the pages, each with the number of its page.
    this.matches = [];
    this.current = undefined;
    // Tells a running search that it is out of date.
    this.request = 0;
    const {
      search, find, 'match-case': matchCase, 'whole-words': wholeWords, 'find-previous': previous,
    } = viewer.elements;
    for (const input of [find, matchCase, wholeWords]) {
      input.addEventListener('input', viewer.handle(() => this.start()));
    }
    search.addEventListener('submit', viewer.handle(event => {
      event.preventDefault();
      this.move(1);
    }));
    previous.addEventListener('click', viewer.handle(() => this.move(-1)));
  }

  /** Forgets the matches and stops searching. */
  clear() {
    this.request += 1;
    this.matches = [];
    this.current = undefined;
    for (const page of this.viewer.pages.values()) page.found.replaceChildren();
    this.showCount(false);
  }

  /** Searches for what the user entered, and goes to the first match. */
  async start() {
    this.clear();
    await this.run(0, true);
  }

  /** Searches again after the document changed, and stays at the same match if it can. */
  repeat() {
    const current = this.current ?? 0;
    this.clear();
    this.run(current, false).catch(error => this.viewer.showError(error));
  }

  /** Searches one page per task, so that the browser stays responsive. */
  async run(current, scrolls) {
    const { pdf, elements } = this.viewer;
    const text = elements.find.value;
    if (!pdf || !text) return;
    const query = JSON.stringify({
      text,
      matches_case: elements['match-case'].checked,
      whole_words: elements['whole-words'].checked,
    });
    const { request } = this;
    const failures = [];
    for (const page of pdf.page_order()) {
      await nextTask();
      if (request !== this.request) return;
      try {
        const found = JSON.parse(pdf.find_text(page, query));
        this.matches.push(...found.map(match => ({ ...match, page })));
      } catch (error) {
        // The other pages can still be searched.
        failures.push(error);
      }
      const isReached = this.current === undefined && this.matches.length > current;
      if (isReached) this.current = current;
      this.draw(page);
      this.showCount(true);
      if (isReached && scrolls) this.scroll();
    }
    if (this.current === undefined && this.matches.length) {
      this.current = this.matches.length - 1;
      this.draw(this.matches[this.current].page);
    }
    this.showCount(false);
    if (failures.length) this.viewer.showError(`${failures.length} pages could not be searched: ${failures[0]}`);
  }

  /** Goes `offset` matches further, and from the last one to the first. */
  move(offset) {
    const count = this.matches.length;
    if (this.current === undefined) return;
    const { page: left } = this.matches[this.current];
    this.current = (this.current + offset + count) % count;
    const { page } = this.matches[this.current];
    for (const index of new Set([left, page])) this.draw(index);
    this.showCount(this.isSearching);
    this.scroll();
  }

  /** Shows the matches on the page `index` in its current size. */
  draw(index) {
    const page = this.viewer.pages.get(index);
    if (!page?.snapshot) return;
    const areas = this.matches.flatMap((match, position) => {
      if (match.page !== index) return [];
      return match.quads.map(quad => {
        const area = document.createElementNS('http://www.w3.org/2000/svg', 'polygon');
        area.setAttribute('points', this.viewer.pdf.page_to_device(index, new Float32Array(quad)).join(' '));
        area.classList.toggle('current', position === this.current);
        return area;
      });
    });
    page.found.replaceChildren(...areas);
  }

  /** Brings the current match into view. */
  scroll() {
    const { page } = this.matches[this.current];
    const area = this.viewer.pages.get(page)?.found.querySelector('.current');
    area?.scrollIntoView({ block: 'center', inline: 'nearest' });
  }

  /** Shows how many matches there are, so far if it `isSearching`. */
  showCount(isSearching) {
    this.isSearching = isSearching;
    const { find, 'find-previous': previous, 'find-next': next, 'found-count': label } = this.viewer.elements;
    const count = this.matches.length;
    previous.disabled = !count;
    next.disabled = !count;
    if (count) label.textContent = `${(this.current ?? 0) + 1} of ${count}${isSearching ? '…' : ''}`;
    else if (isSearching) label.textContent = 'Searching…';
    else label.textContent = find.value && this.viewer.pdf ? 'Not found' : '';
  }
}

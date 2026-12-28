const nextTask = () => new Promise(resolve => { setTimeout(resolve); });

/** How long pages are searched before the browser can do something else, in milliseconds. */
const TASK_LENGTH = 10;
/** How long to wait for more typing before searching, in milliseconds. */
const TYPING_PAUSE = 150;

/** Searches the open document page by page, and shows the matches on the pages. */
export class TextSearch {
  /** `viewer` has the document in `pdf`, the pages by their numbers, and the controls. */
  constructor(viewer) {
    this.viewer = viewer;
    // The matches found so far in the order of the pages, each with the number of its page.
    this.matches = [];
    // The position in `matches` of the first match on each page that has some.
    this.firstOnPage = new Map();
    this.current = undefined;
    // The position of the match to go to once it is found, which outlasts a repeated search.
    this.wanted = 0;
    // Tells a running search that it is out of date.
    this.request = 0;
    const {
      search, find, 'match-case': matchCase, 'whole-words': wholeWords, 'find-previous': previous,
    } = viewer.elements;
    find.addEventListener('input', viewer.handle(() => this.start(TYPING_PAUSE)));
    for (const input of [matchCase, wholeWords]) {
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
    this.stop();
    this.wanted = 0;
    this.showCount(false);
  }

  /** Stops searching and removes the matches, but not which one is wanted. */
  stop() {
    this.request += 1;
    for (const index of this.firstOnPage.keys()) this.viewer.pages.get(index)?.found.replaceChildren();
    this.matches = [];
    this.firstOnPage.clear();
    this.current = undefined;
  }

  /** Searches for what the user entered after `pause` milliseconds, and goes to the first match. */
  async start(pause = 0) {
    this.stop();
    this.wanted = 0;
    await this.run(true, pause);
  }

  /** Searches again after the document changed, and stays at the same match if it can. */
  repeat() {
    this.stop();
    this.run(false).catch(error => this.viewer.showError(error));
  }

  /** Searches in short tasks, so that the browser stays responsive. */
  async run(scrolls, pause = 0) {
    const { pdf, elements } = this.viewer;
    const text = elements.find.value;
    if (!pdf || !text) {
      this.showCount(false);
      return;
    }
    const query = JSON.stringify({
      text,
      matches_case: elements['match-case'].checked,
      whole_words: elements['whole-words'].checked,
    });
    const { request } = this;
    const failures = [];
    this.showCount(true);
    if (pause) await new Promise(resolve => { setTimeout(resolve, pause); });
    else await nextTask();
    if (request !== this.request) return;
    let taskEnd = performance.now() + TASK_LENGTH;
    for (const page of pdf.page_order()) {
      if (performance.now() >= taskEnd) {
        this.showCount(true);
        await nextTask();
        if (request !== this.request) return;
        taskEnd = performance.now() + TASK_LENGTH;
      }
      try {
        const found = JSON.parse(pdf.find_text(page, query));
        if (found.length) this.firstOnPage.set(page, this.matches.length);
        for (const match of found) this.matches.push({ ...match, page });
      } catch (error) {
        // The other pages can still be searched.
        failures.push(error);
      }
      const isReached = this.current === undefined && this.matches.length > this.wanted;
      if (isReached) this.current = this.wanted;
      this.draw(page);
      if (isReached && scrolls) this.scroll();
    }
    if (this.current === undefined && this.matches.length) {
      this.current = this.matches.length - 1;
      this.wanted = this.current;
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
    this.wanted = this.current;
    const { page } = this.matches[this.current];
    for (const index of new Set([left, page])) this.draw(index);
    this.showCount(this.isSearching);
    this.scroll();
  }

  /** Shows the matches on the page `index` in its current size. */
  draw(index) {
    const page = this.viewer.pages.get(index);
    const first = this.firstOnPage.get(index);
    if (!page?.snapshot || first === undefined) return;
    const areas = [];
    for (let position = first; this.matches[position]?.page === index; position += 1) {
      for (const quad of this.matches[position].quads) {
        const area = document.createElementNS('http://www.w3.org/2000/svg', 'polygon');
        area.setAttribute('points', this.viewer.pdf.page_to_device(index, new Float32Array(quad)).join(' '));
        area.classList.toggle('current', position === this.current);
        areas.push(area);
      }
    }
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

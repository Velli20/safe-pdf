import { ControlKind } from './annotation_models.js';
import { AnnotationComponent, element, LINE_SPACING } from './annotation_dom.js';
import { EditPhase } from './annotation_sessions.js';

/** DOM events that run a widget's pointer and focus trigger actions.
 * @type {Array<[keyof HTMLElementEventMap, import('./annotation_contract.js').ActionTrigger]>} */
const TRIGGER_EVENTS = [
  ['pointerenter', 'cursor_enter'], ['pointerleave', 'cursor_exit'], ['pointerdown', 'mouse_down'],
  ['pointerup', 'mouse_up'], ['focus', 'focus'], ['blur', 'blur'],
];

/** Owns form drafts, composition, option nodes, and control listeners for a Core-derived control. */
export class FormControl extends AnnotationComponent {
  /** @param {import('./annotation_contract.js').WebAnnotationEntry} entry
   * @param {import('./annotation_layer.js').NativeAnnotationLayer} layer */
  constructor(entry, layer) {
    const model = entry.control;
    if (!model) throw new Error('Expected a resolved widget field');
    const { tag, type } = FormControl.presentation(model);
    super(entry, tag);
    this.layer = layer;
    /** @type {import('./annotation_sessions.js').EditState} */
    this.phase = EditPhase.Clean;
    /** @type {number | undefined} */
    this.revision = undefined;
    /** @type {number | undefined} */
    this.viewportRevision = undefined;
    /** @type {HTMLDataListElement | undefined} */
    this.datalist = undefined;
    /** @type {number | undefined} */
    this.optionsRevision = undefined;
    this.initialScroll = false;
    this.commitAfterComposition = false;
    const node = this.node;
    if (node instanceof HTMLInputElement && type) node.type = type;
    if (node instanceof HTMLButtonElement) node.type = 'button';
    this.bindDraftEvents();
    this.bindPressEvents();
    this.bindEditEvents();
    this.bindTriggerEvents();
    this.listen(node, 'click', event => {
      if (this.control().content.kind === ControlKind.Button) { event.preventDefault(); layer.onAction(this.entry, 'activate'); }
    });
  }

  /** Reports the pointer and focus triggers the entry has an action for. */
  bindTriggerEvents() {
    for (const [name, trigger] of TRIGGER_EVENTS) {
      this.listen(this.node, name, () => { if (this.entry.triggers.includes(trigger)) this.layer.onAction(this.entry, trigger); });
    }
  }

  /** Reports pointer presses on a canvas-painted widget so the host paints its down appearance. */
  bindPressEvents() {
    let pressed = false;
    const release = () => {
      if (!pressed) return;
      pressed = false;
      this.layer.onPress(this.entry, false);
    };
    this.listen(this.node, 'pointerdown', event => {
      const control = this.control(), kind = control.content.kind;
      // Text entries and choice lists have no down appearance; only buttons are pressed.
      if (event.button !== 0 || !control.painted || FormControl.isTextEntry(control) || kind === ControlKind.ListBox || kind === ControlKind.ComboBox || !this.entry.editable && kind !== ControlKind.Button) return;
      pressed = true;
      this.layer.onPress(this.entry, true);
    });
    for (const name of /** @type {const} */ (['pointerup', 'pointercancel', 'pointerleave'])) this.listen(this.node, name, release);
  }

  /** Reports focus on a canvas-painted text entry so the host paints it without its value
   * while the control shows the value being edited. `change` commits before `blur`. */
  bindEditEvents() {
    const edits = () => FormControl.isPaintedTextEntry(this.control());
    this.listen(this.node, 'focus', () => { if (edits()) this.layer.onEdit(this.entry, true); });
    this.listen(this.node, 'blur', () => { if (edits()) this.layer.onEdit(this.entry, false); });
  }

  /** The element, and for inputs its type, that presents `control`.
   * @param {import('./annotation_contract.js').WidgetControl} control
   * @returns {{ tag: keyof HTMLElementTagNameMap, type?: string }} */
  static presentation({ content }) {
    switch (content.kind) {
      case ControlKind.Text: {
        const { mode } = content.data.field;
        return mode === 'multiline' ? { tag: 'textarea' } : { tag: 'input', type: mode === 'password' ? 'password' : 'text' };
      }
      case ControlKind.Checkbox:
      case ControlKind.CheckboxGroup: return { tag: 'input', type: 'checkbox' };
      case ControlKind.Radio: return { tag: 'input', type: 'radio' };
      case ControlKind.ListBox: return { tag: 'select' };
      case ControlKind.ComboBox: return content.data.field.editable ? { tag: 'input', type: 'text' } : { tag: 'select' };
      case ControlKind.Button: return { tag: 'button' };
    }
  }

  /** Identifies the element presenting `control`; a control whose element changes is recreated.
   * @param {import('./annotation_contract.js').WidgetControl} control */
  static componentType(control) {
    const { tag, type } = FormControl.presentation(control);
    return `control:${tag}:${type ?? ''}`;
  }

  /** Whether `control` takes typed text: a text field or an editable combo box. A combo box
   * that only picks an option is a select, as a list box is.
   * @param {import('./annotation_contract.js').WidgetControl} control */
  static isTextEntry({ content }) { return content.kind === ControlKind.Text || content.kind === ControlKind.ComboBox && content.data.field.editable; }

  /** Whether the canvas paints `control`'s value, which the control shows only while edited.
   * @param {import('./annotation_contract.js').WidgetControl | null | undefined} control */
  static isPaintedTextEntry(control) { return !!control?.painted && FormControl.isTextEntry(control); }

  /** @returns {import('./annotation_contract.js').WidgetControl} */
  control() {
    if (!this.entry.control) throw new Error('Widget lost its resolved field');
    return this.entry.control;
  }

  /** Captures revisions at draft creation; composition defers change submission. */
  bindDraftEvents() {
    const node = this.node;
    this.listen(node, 'focus', () => {
      if (this.phase === EditPhase.Clean) {
        this.revision = this.layer.snapshot?.annotationRevision;
        this.viewportRevision = this.layer.snapshot?.viewportRevision;
      }
    });
    this.listen(node, 'input', () => {
      this.revision ??= this.layer.snapshot?.annotationRevision;
      this.viewportRevision ??= this.layer.snapshot?.viewportRevision;
      if (this.phase !== EditPhase.Composing) this.phase = EditPhase.Draft;
      this.updateCombStart(this.control());
    });
    this.listen(node, 'compositionstart', () => { this.phase = EditPhase.Composing; });
    this.listen(node, 'compositionend', () => {
      this.phase = EditPhase.Draft;
      if (this.commitAfterComposition) { this.commitAfterComposition = false; void this.commit(); }
    });
    this.listen(node, 'change', () => {
      if (this.phase === EditPhase.Composing) this.commitAfterComposition = true;
      else void this.commit();
    });
    this.listen(node, 'keydown', event => {
      if (event.key === 'Escape' && this.phase !== EditPhase.Committing && this.phase !== EditPhase.Composing) {
        this.revision = undefined;
        this.phase = EditPhase.Clean;
        this.update();
      }
    });
  }

  /** @returns {import('./annotation_contract.js').Operation | undefined} */
  command() {
    const node = this.node, { field, content } = this.control();
    switch (content.kind) {
      case ControlKind.Text:
        if (node instanceof HTMLInputElement || node instanceof HTMLTextAreaElement) return { operation: 'set_text', field, value: node.value };
        return;
      case ControlKind.Checkbox:
        if (node instanceof HTMLInputElement) return { operation: 'set_checkbox', field, checked: node.checked };
        return;
      case ControlKind.CheckboxGroup:
      case ControlKind.Radio: {
        const { option } = content.data;
        if (!(node instanceof HTMLInputElement) || option == null) return;
        return { operation: content.kind === ControlKind.Radio ? 'set_radio_selection' : 'set_checkbox_group_selection', field, selected: node.checked ? option : null };
      }
      case ControlKind.ListBox: {
        if (!(node instanceof HTMLSelectElement)) return;
        const { options, selection } = content.data.field;
        const selected = Array.from(node.selectedOptions, option => options[option.index].id);
        return { operation: 'set_list_selection', field, selection: selection.mode === 'multiple' ? { mode: 'multiple', selected } : { mode: 'single', selected: selected[0] ?? null } };
      }
      case ControlKind.ComboBox: {
        const { options } = content.data.field;
        if (node instanceof HTMLSelectElement) {
          const selected = options[node.selectedIndex];
          return { operation: 'set_combo_value', field, value: selected ? { kind: 'option', value: selected.id } : { kind: 'empty' } };
        }
        if (!(node instanceof HTMLInputElement)) return;
        const matches = options.filter(option => option.export_value === node.value);
        return { operation: 'set_combo_value', field, value: matches.length === 1 ? { kind: 'option', value: matches[0].id } : { kind: 'text', value: node.value } };
      }
    }
  }

  /** Owns the command promise; rejected text remains a draft, other controls restore model state. */
  async commit() {
    if (this.phase === EditPhase.Committing) return;
    const command = this.command();
    if (!command) return;
    this.phase = EditPhase.Committing;
    this.setPending(true);
    const accepted = await this.layer.submit(this, command, this.revision, this.viewportRevision);
    if (this.abort.signal.aborted) return;
    // A committed value activates the widget, running its action as a button click does.
    if (accepted && this.entry.triggers.includes('activate')) this.layer.onAction(this.entry, 'activate');
    this.phase = accepted || !['set_text', 'set_combo_value'].includes(command.operation) ? EditPhase.Clean : EditPhase.Rejected;
    this.revision = this.layer.snapshot?.annotationRevision;
    this.viewportRevision = this.layer.snapshot?.viewportRevision;
    this.update();
  }

  /** Locks the native control while a submitted value is awaiting the host. */
  setPending(pending) {
    const node = this.node, readOnly = !this.entry.editable;
    if (node instanceof HTMLInputElement || node instanceof HTMLTextAreaElement) node.readOnly = readOnly || pending;
    if (node instanceof HTMLButtonElement || node instanceof HTMLSelectElement || (node instanceof HTMLInputElement && (node.type === 'checkbox' || node.type === 'radio'))) node.disabled = readOnly || pending;
  }

  update() {
    const p = this.control();
    this.node.classList.toggle('native-painted', p.painted);
    this.setPending(this.phase === EditPhase.Committing);
    this.updateContent(p);
    if (this.node instanceof HTMLInputElement || this.node instanceof HTMLTextAreaElement || this.node instanceof HTMLSelectElement) this.node.required = p.required;
    this.updateSpacing(p);
    this.updateRotation(p);
  }

  /** Shows the control's current value.
   * @param {import('./annotation_contract.js').WidgetControl} p */
  updateContent(p) {
    const { content } = p;
    switch (content.kind) {
      case ControlKind.Text: this.updateText(content.data.field.value, content.data.field.max_length); break;
      case ControlKind.Checkbox:
      case ControlKind.CheckboxGroup:
      case ControlKind.Radio: this.updateToggle(content.data.checked); break;
      case ControlKind.ListBox: this.updateListBox(content.data); break;
      case ControlKind.ComboBox: this.updateComboBox(content.data.field); break;
      case ControlKind.Button: this.updateButton(p, content.data.caption); break;
    }
  }

  /** Spaces a canvas-painted text entry's text as the canvas paints its value, so it stays
   * in place while edited: inset by the control's `text_inset`, with lines the field font's
   * line height apart. Other controls keep the default spacing.
   * @param {import('./annotation_contract.js').WidgetControl} p */
  updateSpacing(p) {
    const style = this.node.style, { data } = p.content;
    if (!FormControl.isPaintedTextEntry(p) || !('text_inset' in data)) {
      style.lineHeight = String(LINE_SPACING);
      style.padding = '';
      return;
    }
    style.lineHeight = String(this.layer.fieldFont(this.entry)?.lineHeight ?? LINE_SPACING);
    style.padding = `${data.text_inset}px`;
    style.fontKerning = 'comb' in data && data.comb != null ? 'normal' : '';
    this.updateCombStart(p);
  }

  /** Starts a comb field's characters in the cell the canvas paints the first one in: the
   * first cell, the cell that leaves the remaining cells after the value, or the middle of
   * those, by the field's alignment. The field font spaces the characters one per cell.
   * @param {import('./annotation_contract.js').WidgetControl} p */
  updateCombStart({ content }) {
    if (content.kind !== ControlKind.Text) return;
    const node = this.node, { comb: cells, text_inset: inset } = content.data;
    if (cells == null || !(node instanceof HTMLInputElement)) return;
    const cell = (this.entry.size.width - 2 * inset) / cells;
    const free = Math.max(cells - [...node.value].length, 0);
    const start = { left: 0, center: Math.floor(free / 2), right: free }[this.entry.style.alignment];
    node.style.textAlign = 'left';
    node.style.paddingLeft = `${inset + start * cell}px`;
  }

  /** Rotates the control by its `/MK /R` angle; quarter turns swap its sides so the rotated box still covers the widget rectangle.
   * @param {import('./annotation_contract.js').WidgetControl} p */
  updateRotation(p) {
    const angle = ((p.rotation % 360) + 360) % 360, style = this.node.style;
    const { width, height } = this.entry.size, quarter = angle === 90 || angle === 270;
    style.width = quarter ? `${height}px` : '';
    style.height = quarter ? `${width}px` : '';
    style.transformOrigin = 'center';
    const shift = quarter ? `translate(${(width - height) / 2}px, ${(height - width) / 2}px) ` : '';
    style.transform = angle ? `${shift}rotate(${-angle}deg)` : '';
  }

  /** @param {string} value
   * @param {number | null} maxLength */
  updateText(value, maxLength) {
    const node = this.node;
    if (!(node instanceof HTMLInputElement || node instanceof HTMLTextAreaElement)) return;
    if (this.phase === EditPhase.Clean && node.value !== value) node.value = value;
    if (maxLength != null) node.maxLength = maxLength;
    else node.removeAttribute('maxlength');
  }

  /** @param {boolean} checked */
  updateToggle(checked) {
    const node = this.node;
    if (!(node instanceof HTMLInputElement)) return;
    node.checked = checked;
    // PDF radios in unison may have several checked members; HTML grouping must not override /AS.
    node.name = `pdf-${this.entry.page}-${this.entry.id}`;
  }

  /** @param {import('./annotation_contract.js').WidgetControl} p
   * @param {string} caption */
  updateButton(p, caption) {
    const title = caption || p.label;
    this.node.textContent = p.painted ? '' : title || 'Button';
    this.node.title = title;
  }

  /** @param {Extract<import('./annotation_contract.js').ControlContent, { kind: 'list_box' }>['data']} list */
  updateListBox({ field: { options, selection }, top_index }) {
    const node = this.node;
    if (!(node instanceof HTMLSelectElement)) return;
    const rowHeight = this.entry.style.font_size * LINE_SPACING;
    this.updateOptions(node, options);
    node.multiple = selection.mode === 'multiple';
    node.size = Math.max(2, Math.floor(this.entry.size.height / rowHeight));
    this.updateSelection(node, options, selection.mode === 'multiple' ? selection.selected : [selection.selected]);
    if (!this.initialScroll) { node.scrollTop = top_index * rowHeight; this.initialScroll = true; }
  }

  /** Shows a combo box as a select, or an editable one as an input suggesting its options.
   * @param {import('./annotation_contract.js').ComboBoxField} combo */
  updateComboBox({ options, value }) {
    const node = this.node, selected = value.kind === 'option' ? value.value : null;
    if (node instanceof HTMLSelectElement) {
      this.updateOptions(node, options);
      node.size = 1;
      this.updateSelection(node, options, [selected]);
    } else if (node instanceof HTMLInputElement) {
      this.updateText(value.kind === 'text' ? value.value : options.find(option => option.id === selected)?.export_value ?? '', null);
      if (!this.datalist) {
        this.datalist = element('datalist', { id: `pdf-options-${this.entry.page}-${this.entry.id}` });
        this.container.append(this.datalist); node.setAttribute('list', this.datalist.id);
      }
      this.updateOptions(this.datalist, options);
    }
  }

  /** Rebuilds the option nodes when the entry has changed.
   * @param {HTMLElement} parent
   * @param {Array<import('./annotation_contract.js').ChoiceOption>} options */
  updateOptions(parent, options) {
    if (this.optionsRevision === this.entry.modified_revision) return;
    parent.replaceChildren(...options.map(option => element('option', { value: option.export_value, textContent: option.label })));
    this.optionsRevision = this.entry.modified_revision;
  }

  /** Selects the options whose identities appear in `selected`.
   * @param {HTMLSelectElement} node
   * @param {Array<import('./annotation_contract.js').ChoiceOption>} options
   * @param {Array<import('./annotation_contract.js').OptionId | null>} selected */
  updateSelection(node, options, selected) {
    for (const option of node.options) option.selected = selected.includes(options[option.index].id);
    if (!options.some(option => selected.includes(option.id))) node.selectedIndex = -1;
  }
}

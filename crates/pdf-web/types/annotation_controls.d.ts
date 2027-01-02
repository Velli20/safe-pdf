/** Owns form drafts, composition, option nodes, and control listeners for a Core-derived control. */
export class FormControl extends AnnotationComponent {
    /** The element, and for inputs its type, that presents `control`.
     * @param {import('./annotation_contract.js').WidgetControl} control
     * @returns {{ tag: keyof HTMLElementTagNameMap, type?: string }} */
    static presentation({ content }: import("./annotation_contract.js").WidgetControl): {
        tag: keyof HTMLElementTagNameMap;
        type?: string;
    };
    /** Identifies the element presenting `control`; a control whose element changes is recreated.
     * @param {import('./annotation_contract.js').WidgetControl} control */
    static componentType(control: import("./annotation_contract.js").WidgetControl): string;
    /** Whether `control` takes typed text: a text field or an editable combo box. A combo box
     * that only picks an option is a select, as a list box is.
     * @param {import('./annotation_contract.js').WidgetControl} control */
    static isTextEntry({ content }: import("./annotation_contract.js").WidgetControl): boolean;
    /** Whether the canvas paints `control`'s value, which the control shows only while edited.
     * @param {import('./annotation_contract.js').WidgetControl | null | undefined} control */
    static isPaintedTextEntry(control: import("./annotation_contract.js").WidgetControl | null | undefined): boolean;
    /** @param {import('./annotation_contract.js').WebAnnotationEntry} entry
     * @param {import('./annotation_layer.js').NativeAnnotationLayer} layer */
    constructor(entry: import("./annotation_contract.js").WebAnnotationEntry, layer: import("./annotation_layer.js").NativeAnnotationLayer);
    layer: import("./annotation_layer.js").NativeAnnotationLayer;
    /** @type {import('./annotation_sessions.js').EditState} */
    phase: import("./annotation_sessions.js").EditState;
    /** @type {number | undefined} */
    revision: number | undefined;
    /** @type {number | undefined} */
    viewportRevision: number | undefined;
    /** @type {HTMLDataListElement | undefined} */
    datalist: HTMLDataListElement | undefined;
    /** @type {number | undefined} */
    optionsRevision: number | undefined;
    initialScroll: boolean;
    commitAfterComposition: boolean;
    /** Reports the pointer and focus triggers the entry has an action for. */
    bindTriggerEvents(): void;
    /** Reports pointer presses on a canvas-painted widget so the host paints its down appearance. */
    bindPressEvents(): void;
    /** Reports focus on a canvas-painted text entry so the host paints it without its value
     * while the control shows the value being edited. `change` commits before `blur`. */
    bindEditEvents(): void;
    /** @returns {import('./annotation_contract.js').WidgetControl} */
    control(): import("./annotation_contract.js").WidgetControl;
    /** Captures revisions at draft creation; composition defers change submission. */
    bindDraftEvents(): void;
    /** @returns {import('./annotation_contract.js').Operation | undefined} */
    command(): import("./annotation_contract.js").Operation | undefined;
    /** Owns the command promise; rejected text remains a draft, other controls restore model state. */
    commit(): Promise<void>;
    /** Locks the native control while a submitted value is awaiting the host. */
    setPending(pending: any): void;
    /** Shows the control's current value.
     * @param {import('./annotation_contract.js').WidgetControl} p */
    updateContent(p: import("./annotation_contract.js").WidgetControl): void;
    /** Spaces a canvas-painted text entry's text as the canvas paints its value, so it stays
     * in place while edited: inset by the control's `text_inset`, with lines the field font's
     * line height apart. Other controls keep the default spacing.
     * @param {import('./annotation_contract.js').WidgetControl} p */
    updateSpacing(p: import("./annotation_contract.js").WidgetControl): void;
    /** Starts a comb field's characters in the cell the canvas paints the first one in: the
     * first cell, the cell that leaves the remaining cells after the value, or the middle of
     * those, by the field's alignment. The field font spaces the characters one per cell.
     * @param {import('./annotation_contract.js').WidgetControl} p */
    updateCombStart({ content }: import("./annotation_contract.js").WidgetControl): void;
    /** Rotates the control by its `/MK /R` angle; quarter turns swap its sides so the rotated box still covers the widget rectangle.
     * @param {import('./annotation_contract.js').WidgetControl} p */
    updateRotation(p: import("./annotation_contract.js").WidgetControl): void;
    /** @param {string} value
     * @param {number | null} maxLength */
    updateText(value: string, maxLength: number | null): void;
    /** @param {boolean} checked */
    updateToggle(checked: boolean): void;
    /** @param {import('./annotation_contract.js').WidgetControl} p
     * @param {string} caption */
    updateButton(p: import("./annotation_contract.js").WidgetControl, caption: string): void;
    /** @param {Extract<import('./annotation_contract.js').ControlContent, { kind: 'list_box' }>['data']} list */
    updateListBox({ field: { options, selection }, top_index }: Extract<import("./annotation_contract.js").ControlContent, {
        kind: "list_box";
    }>["data"]): void;
    /** Shows a combo box as a select, or an editable one as an input suggesting its options.
     * @param {import('./annotation_contract.js').ComboBoxField} combo */
    updateComboBox({ options, value }: import("./annotation_contract.js").ComboBoxField): void;
    /** Rebuilds the option nodes when the entry has changed.
     * @param {HTMLElement} parent
     * @param {Array<import('./annotation_contract.js').ChoiceOption>} options */
    updateOptions(parent: HTMLElement, options: Array<import("./annotation_contract.js").ChoiceOption>): void;
    /** Selects the options whose identities appear in `selected`.
     * @param {HTMLSelectElement} node
     * @param {Array<import('./annotation_contract.js').ChoiceOption>} options
     * @param {Array<import('./annotation_contract.js').OptionId | null>} selected */
    updateSelection(node: HTMLSelectElement, options: Array<import("./annotation_contract.js").ChoiceOption>, selected: Array<import("./annotation_contract.js").OptionId | null>): void;
}
import { AnnotationComponent } from './annotation_dom.js';

export const LINE_SPACING: 1.2;
export function rgb(color: import("./annotation_contract.js").Color | null): string;
export function element<K extends keyof HTMLElementTagNameMap>(tag: K, attributes?: Partial<HTMLElementTagNameMap[K]>): HTMLElementTagNameMap[K];
/** Owns a component's DOM nodes and listeners until dispose. */
export class AnnotationComponent {
    /** @param {import('./annotation_contract.js').WebAnnotationEntry} entry
     * @param {keyof HTMLElementTagNameMap} [tag] */
    constructor(entry: import("./annotation_contract.js").WebAnnotationEntry, tag?: keyof HTMLElementTagNameMap);
    entry: import("./annotation_contract.js").WebAnnotationEntry;
    abort: AbortController;
    container: HTMLDivElement;
    node: HTMLElement | HTMLCanvasElement | HTMLImageElement | HTMLVideoElement | HTMLAnchorElement | HTMLScriptElement | HTMLEmbedElement | HTMLFormElement | HTMLHeadElement | HTMLAreaElement | HTMLObjectElement | HTMLLinkElement | HTMLMapElement | HTMLInputElement | HTMLBaseElement | HTMLDataElement | HTMLTimeElement | HTMLProgressElement | HTMLTrackElement | HTMLSourceElement | HTMLButtonElement | HTMLAudioElement | HTMLQuoteElement | HTMLBodyElement | HTMLBRElement | HTMLTableCaptionElement | HTMLTableColElement | HTMLDataListElement | HTMLModElement | HTMLDetailsElement | HTMLDialogElement | HTMLDivElement | HTMLDListElement | HTMLFieldSetElement | HTMLHeadingElement | HTMLHRElement | HTMLHtmlElement | HTMLIFrameElement | HTMLLabelElement | HTMLLegendElement | HTMLLIElement | HTMLMenuElement | HTMLMetaElement | HTMLMeterElement | HTMLOListElement | HTMLOptGroupElement | HTMLOptionElement | HTMLOutputElement | HTMLParagraphElement | HTMLPictureElement | HTMLPreElement | HTMLSelectElement | HTMLSlotElement | HTMLSpanElement | HTMLStyleElement | HTMLTableElement | HTMLTableSectionElement | HTMLTableCellElement | HTMLTemplateElement | HTMLTextAreaElement | HTMLTitleElement | HTMLTableRowElement | HTMLUListElement;
    /** @type {HTMLTextAreaElement | undefined} */
    editor: HTMLTextAreaElement | undefined;
    /** CSS transform placing the container; drags prepend a translation. */
    baseTransform: string;
    suppressClick: boolean;
    type: string;
    /** Identifies the drawn content, so unchanged content is not redrawn. */
    signature: string;
    /** @type {import('./annotation_layer.js').NativeAnnotationLayer | undefined} */
    layer: import("./annotation_layer.js").NativeAnnotationLayer | undefined;
    /** @template {keyof HTMLElementEventMap} K
     * @param {HTMLElement} node
     * @param {K} name
     * @param {(event: HTMLElementEventMap[K]) => void} callback */
    listen<K extends keyof HTMLElementEventMap>(node: HTMLElement, name: K, callback: (event: HTMLElementEventMap[K]) => void): void;
    /** Draws the source artwork into a canvas that moves with the node. Moves keep the
     * drawing; a new size or viewport draws a fresh canvas before swapping it in. */
    drawArtwork(): void;
    /** Subclasses reconcile their native control or visual from the current entry. */
    update(): void;
    dispose(): void;
}

/** Owns note visibility; linked popups resolve parent identities through the layer. */
export class NoteComponent extends AnnotationComponent {
    /** @param {import('./annotation_contract.js').WebAnnotationEntry} entry
     * @param {import('./annotation_layer.js').NativeAnnotationLayer} layer */
    constructor(entry: import("./annotation_contract.js").WebAnnotationEntry, layer: import("./annotation_layer.js").NativeAnnotationLayer);
    layer: import("./annotation_layer.js").NativeAnnotationLayer;
    open: boolean;
    /** Whether a popup has propagated its initial open state to its parent note. */
    parentInitialized: boolean;
    /** @type {HTMLDivElement | undefined} */
    popup: HTMLDivElement | undefined;
    /** Parent note component for popups, when mounted on this layer. */
    parent(): NoteComponent | undefined;
    /** Lets a popup that opens in the source open its parent note once. */
    inheritOpen(): void;
}
import { AnnotationComponent } from './annotation_dom.js';

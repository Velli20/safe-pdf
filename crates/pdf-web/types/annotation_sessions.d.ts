export const EditPhase: Readonly<{
    Clean: "clean";
    Draft: "draft";
    Composing: "composing";
    Committing: "committing";
    Rejected: "rejected";
}>;
/** @typedef {typeof EditPhase[keyof typeof EditPhase]} EditState */
/** Owns a free-text draft and its listeners. The host owns persisted text. */
export class FreeTextComponent extends AnnotationComponent {
    /** @param {import('./annotation_contract.js').WebAnnotationEntry} entry
     * @param {import('./annotation_layer.js').NativeAnnotationLayer} layer */
    constructor(entry: import("./annotation_contract.js").WebAnnotationEntry, layer: import("./annotation_layer.js").NativeAnnotationLayer);
    layer: import("./annotation_layer.js").NativeAnnotationLayer;
    /** @type {EditState} */
    phase: EditState;
    begin(): void;
    revision: number | undefined;
    viewportRevision: number | undefined;
    sessionAbort: AbortController | undefined;
    commitAfterComposition: boolean | undefined;
    commit(): Promise<void>;
    cancel(): void;
    close(): void;
}
export type EditState = (typeof EditPhase)[keyof typeof EditPhase];
import { AnnotationComponent } from './annotation_dom.js';

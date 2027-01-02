/**
 * Owns mounted components and document-order reconciliation.
 * Snapshots carry placed entries with ready-to-assign CSS; commands carry PDF values
 * and captured revisions. onCommand may return a promise and must reject failed edits.
 * submit consumes that promise and reports each failure once through onError,
 * returning acceptance to its owner.
 */
/** A registered field font and the distance between its baselines, in ems.
 * @typedef {{ family: string, lineHeight: number }} FieldFont */
export class NativeAnnotationLayer {
    /** @param {HTMLElement} root
     * @param {import('./annotation_host.js').AnnotationLayerCallbacks} callbacks */
    constructor(root: HTMLElement, { onCommand, toPageDelta, onAction, onPress, onEdit, loadFont, renderArtwork, onError }: import("./annotation_host.js").AnnotationLayerCallbacks);
    root: HTMLElement;
    onCommand: (entry: import("./annotation_contract.js").WebAnnotationEntry, command: import("./annotation_contract.js").Operation, revision: number, viewportRevision: number) => void | Promise<void>;
    toPageDelta: (entry: import("./annotation_contract.js").WebAnnotationEntry, dx: number, dy: number) => [number, number];
    onAction: (entry: import("./annotation_contract.js").WebAnnotationEntry, trigger: import("./annotation_contract.js").ActionTrigger) => void;
    onPress: (entry: import("./annotation_contract.js").WebAnnotationEntry, pressed: boolean) => void;
    onEdit: (entry: import("./annotation_contract.js").WebAnnotationEntry, editing: boolean) => void;
    loadFont: (entry: import("./annotation_contract.js").WebAnnotationEntry) => {
        family: string;
        data: Uint8Array<ArrayBuffer>;
        lineHeight: number;
    } | undefined;
    renderArtwork: (entry: import("./annotation_contract.js").WebAnnotationEntry, canvas: HTMLCanvasElement) => void;
    onError: (error: unknown) => void;
    /** @type {Map<number, import('./annotation_dom.js').AnnotationComponent>} */
    nodes: Map<number, import("./annotation_dom.js").AnnotationComponent>;
    /** The field font of each text entry, or `null` when it has none.
     * @type {Map<number, FieldFont | null>} */
    fieldFonts: Map<number, FieldFont | null>;
    /** Field fonts registered with `document.fonts`, one per family.
     * @type {Map<string, FontFace>} */
    faces: Map<string, FontFace>;
    /** @type {import('./annotation_host.js').AnnotationLayerSnapshot | undefined} */
    snapshot: import("./annotation_host.js").AnnotationLayerSnapshot | undefined;
    drag: AnnotationDrag;
    /** Advances document revision without projecting entries or reconciling DOM. @param {number} revision */
    advanceRevision(revision: number): void;
    /** @param {import('./annotation_host.js').AnnotationLayerSnapshot} snapshot */
    reconcile(snapshot: import("./annotation_host.js").AnnotationLayerSnapshot): void;
    /** @param {import('./annotation_contract.js').WebAnnotationEntry} entry */
    create(entry: import("./annotation_contract.js").WebAnnotationEntry): FreeTextComponent | NoteComponent | VisualComponent | FormControl;
    /** @param {import('./annotation_dom.js').AnnotationComponent} component */
    update(component: import("./annotation_dom.js").AnnotationComponent): void;
    /** Notes inherit a linked popup's initial open state once, then every note reconciles. */
    updateNotes(): void;
    /** @param {import('./annotation_dom.js').AnnotationComponent} component
     * @param {import('./annotation_contract.js').Operation} command */
    submit(component: import("./annotation_dom.js").AnnotationComponent, command: import("./annotation_contract.js").Operation, revision?: number | undefined, viewportRevision?: number | undefined): Promise<boolean>;
    /** The font a canvas-painted text entry paints its value in, registered once per family,
     * or `null` for other entries and when no browser font can be built.
     * @param {import('./annotation_contract.js').WebAnnotationEntry} entry
     * @returns {FieldFont | null} */
    fieldFont(entry: import("./annotation_contract.js").WebAnnotationEntry): FieldFont | null;
    remove(component: any): void;
    /** Releases pointer capture, draft sessions, all component listeners, and nodes. */
    dispose(): void;
}
/**
 * A registered field font and the distance between its baselines, in ems.
 */
export type FieldFont = {
    family: string;
    lineHeight: number;
};
import { AnnotationDrag } from './annotation_drag.js';
import { FreeTextComponent } from './annotation_sessions.js';
import { NoteComponent } from './annotation_notes.js';
import { VisualComponent } from './annotation_visuals.js';
import { FormControl } from './annotation_controls.js';

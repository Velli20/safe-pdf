/** Owns one layer's pointer capture and transient CSS translation. */
export class AnnotationDrag {
    /** @param {import('./annotation_layer.js').NativeAnnotationLayer} layer */
    constructor(layer: import("./annotation_layer.js").NativeAnnotationLayer);
    layer: import("./annotation_layer.js").NativeAnnotationLayer;
    abort: AbortController;
    attach(component: any): void;
    start(component: any, event: any): void;
    session: {
        component: any;
        id: any;
        x: any;
        y: any;
        active: boolean;
        delta: number[];
        revision: number;
        viewportRevision: number;
    } | undefined;
    move(event: any): void;
    finish(event: any): Promise<void>;
    cancel(): void;
    remove(component: any): void;
    dispose(): void;
}

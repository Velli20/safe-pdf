/** Draws Core-provided local-unit shapes; no PDF geometry is interpreted here.
 * @param {import('./annotation_contract.js').WebAnnotationEntry} entry */
export function drawSvg(entry: import("./annotation_contract.js").WebAnnotationEntry): SVGElement;
export class VisualComponent extends AnnotationComponent {
    /** @param {import('./annotation_contract.js').WebAnnotationEntry} entry
     * @param {import('./annotation_layer.js').NativeAnnotationLayer} layer */
    constructor(entry: import("./annotation_contract.js").WebAnnotationEntry, layer: import("./annotation_layer.js").NativeAnnotationLayer);
    layer: import("./annotation_layer.js").NativeAnnotationLayer;
}
import { AnnotationComponent } from './annotation_dom.js';

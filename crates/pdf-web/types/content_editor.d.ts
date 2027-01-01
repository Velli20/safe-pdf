/** How far to the right and down a copy is from its original, in device units. */
export const COPY_OFFSET: 10;
/** Shows the items of a page and turns pointer and keyboard input into content commands. */
export class ContentEditor {
    /** @param {HTMLElement} container @param {ContentEditorHost} host */
    constructor(container: HTMLElement, host: ContentEditorHost);
    host: ContentEditorHost;
    layer: HTMLDivElement;
    /** @type {{ item: ContentItem, element: HTMLElement } | undefined} */
    selected: {
        item: ContentItem;
        element: HTMLElement;
    } | undefined;
    /** What to select after a change that gives items other identities. @type {ContentItem | undefined} */
    expected: ContentItem | undefined;
    /** The open forms, from the one on the page to the one whose content is shown. @type {ContentItem[]} */
    openForms: ContentItem[];
    frame: HTMLDivElement;
    toDevice: DOMMatrix;
    cssToDevice: DOMMatrix;
    /** Ends waiting for an area. @type {AbortController | undefined} */
    placing: AbortController | undefined;
    /** The image that the awaited area is for. @type {ContentItem | undefined} */
    cropped: ContentItem | undefined;
    events: AbortController;
    /** The way to the form whose content is shown, as `WebContentTarget.form` has it. Empty for the page. */
    get form(): number[];
    /**
     * Shows the items of a page of `size` device units, which `deviceToCss` places in the container.
     * `readItems` returns those of the form that its argument leads to, or of the page when that is
     * empty. Forms that are not where they were are closed. The selected item stays selected if it is
     * still there.
     * @param {(form: number[]) => ContentItem[]} readItems @param {number[]} size
     * @param {Iterable<number>} deviceToCss
     */
    show(readItems: (form: number[]) => ContentItem[], [width, height]: number[], deviceToCss: Iterable<number>): void;
    /**
     * Reads the items of the innermost open form that is still there, and closes those that are not.
     * @param {(form: number[]) => ContentItem[]} readItems
     */
    readOpenForm(readItems: (form: number[]) => ContentItem[]): ContentItem[];
    /** Shows what the form `item` draws instead of the content it is in. @param {ContentItem} item */
    openForm(item: ContentItem): void;
    /** Shows the content around the open form again, and selects the form. */
    closeForm(): void;
    /** Shows the content of the page again. */
    closeForms(): void;
    /**
     * Lets the user drag out an area for new content, until `cancelArea` is called or this is
     * called again. `onArea` gets the left, top, right and bottom edges in device units, or for a
     * line the coordinates of its start and end.
     * @param {AreaShape} shape @param {(area: number[]) => void} onArea
     */
    requestArea(shape: AreaShape, onArea: (area: number[]) => void): void;
    /** Stops waiting for an area. */
    cancelArea(): void;
    /** Stops waiting for the part of an image to keep, but not for an area for new content. */
    cancelCrop(): void;
    /** @param {PointerEvent} event @param {AreaShape} shape @param {(area: number[]) => void} onArea */
    dragArea(event: PointerEvent, shape: AreaShape, onArea: (area: number[]) => void): void;
    /** The place of the pointer in device units. @param {MouseEvent} event */
    devicePoint(event: MouseEvent): DOMPoint;
    /**
     * Shows an empty text box within `bounds`, in device units. `onText` gets what was typed when
     * the box loses the focus, unless that is nothing or Escape is pressed.
     * @param {number[]} bounds @param {number} fontSize @param {(text: string) => void} onText
     */
    enterText(bounds: number[], fontSize: number, onText: (text: string) => void): void;
    dispose(): void;
    /** @param {ContentItem} item */
    createItem(item: ContentItem): HTMLDivElement;
    /**
     * Opens a form, or edits the paragraph that a line is in, with the caret at `point` in device
     * units. `onlyLine` edits just the line, whose neighbors then stay as they are.
     * @param {ContentItem} item @param {boolean} onlyLine @param {DOMPoint} [point]
     */
    open(item: ContentItem, onlyLine: boolean, point?: DOMPoint): void;
    /** @param {ContentItem | undefined} item @param {HTMLElement} [element] */
    select(item: ContentItem | undefined, element?: HTMLElement): void;
    /**
     * The handle of a corner: 0 is top left, 1 top right, 2 bottom left and 3 bottom right.
     * @param {ContentItem} item @param {HTMLElement} element @param {number} corner
     */
    createHandle(item: ContentItem, element: HTMLElement, corner: number): HTMLDivElement;
    /** @param {PointerEvent} event @param {ContentItem} item @param {HTMLElement} element */
    startMove(event: PointerEvent, item: ContentItem, element: HTMLElement): void;
    /**
     * Follows the pointer until it is released, showing the bounds that `boundsAfter` gives for
     * its movement in device units.
     * @param {PointerEvent} event @param {ContentItem} item @param {HTMLElement} element
     * @param {(dx: number, dy: number) => number[]} boundsAfter
     */
    drag(event: PointerEvent, item: ContentItem, element: HTMLElement, boundsAfter: (dx: number, dy: number) => number[]): void;
    /** @param {ContentItem} item @param {number[]} bounds */
    placeItem(item: ContentItem, bounds: number[]): void;
    /** @param {KeyboardEvent} event @param {ContentItem} item */
    handleKey(event: KeyboardEvent, item: ContentItem): void;
    /** Removes the selected item from the page. */
    remove(): void;
    /**
     * Gives the selected item another color or font size.
     * @param {{ color?: number[], font_size?: number }} style
     */
    restyle(style: {
        color?: number[];
        font_size?: number;
    }): void;
    /** Turns the selected item clockwise around its center. @param {number} degrees */
    rotate(degrees: number): void;
    /**
     * Selects the copy of `item`, which can be from another page, once `show` finds it `offset`
     * device units further to the right and down.
     * @param {ContentItem} item @param {number} offset
     */
    expectCopy(item: ContentItem, offset: number): void;
    /** Copies the selected item and selects the copy. */
    duplicate(): void;
    /**
     * Moves the selected item in the drawing order.
     * @param {'front' | 'back' | 'forward' | 'backward'} to
     */
    arrange(to: "front" | "back" | "forward" | "backward"): void;
    /** Lets the user drag out the part of the selected image that stays visible. */
    crop(): void;
    /**
     * Shows a text box over a paragraph, without its list marker. The caret is at `point` in device
     * units, or all text is selected without one.
     * @param {Paragraph} paragraph @param {DOMPoint} [point]
     */
    editParagraph(paragraph: Paragraph, point?: DOMPoint): void;
    /** Shows an input over a line of text. @param {ContentItem} item */
    editText(item: ContentItem): void;
    /**
     * Shows `input` within `bounds` and focuses it. `commit` runs once it is closed, unless that is
     * with Escape. Enter closes it if `closesOnEnter`.
     * @param {HTMLElement} input @param {number[]} bounds
     * @param {() => void} commit @param {boolean} [closesOnEnter]
     */
    openInput(input: HTMLElement, bounds: number[], commit: () => void, closesOnEnter?: boolean): void;
}
/**
 * An entry of `WebDocument.content_items`.
 */
export type ContentItem = {
    objects: number[];
    kind: string;
    bounds: number[];
    line: number | null;
    text: string | null;
    font_size: number | null;
};
/**
 * An entry of `WebDocument.paragraphs`.
 */
export type Paragraph = {
    id: {
        column: number;
        index: number;
    };
    lines: number[];
    bounds: number[];
    text: string;
    text_start: number;
    font_size: number;
    line_spacing: number | null;
    alignment: string | null;
    is_right_to_left: boolean;
};
/**
 * `readParagraphs` returns the paragraphs of the content that is shown, and `findCaret` the index
 * of the character of one of them that a caret nearest to a point in device units is before.
 * Without them, text is edited line by line.
 *
 * `onForm` is called when a form was opened or closed. The host then calls `show` again, and gives
 * `ContentEditor.form` to `WebDocument` with every command until the next call.
 */
export type ContentEditorHost = {
    readParagraphs?: () => Paragraph[];
    findCaret?: (paragraph: Paragraph, x: number, y: number) => number | undefined;
    onForm?: () => void;
    onSelect: (item: ContentItem | undefined) => void;
    onCommand: (command: object) => void;
    onCropping?: (isCropping: boolean) => void;
};
/**
 * What the area for new content looks like while it is dragged out.
 */
export type AreaShape = "box" | "ellipse" | "line";

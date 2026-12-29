//! Project borrowed Core values into viewport entries without touching PDF objects.
use crate::{
    appearance_paint::PaintedAppearance,
    engine::DocumentView,
    entry::AnnotationEntry,
    layer_error::AnnotationLayerResult,
    models::{Annotation, Revision},
    pdf_data::AnnotationAction,
};
use pdf_graphics::{point::Point, viewport::PageViewport};
use pdf_optional_content::OptionalContentState;

pub(crate) fn project(
    annotation: &Annotation,
    view: &DocumentView<'_>,
    optional_content: &OptionalContentState,
    viewport: &PageViewport,
    modified_revision: Revision,
    has_popup: bool,
) -> AnnotationLayerResult<AnnotationEntry> {
    let content = &annotation.content;
    let bounds = content.bounds()?;
    let field = annotation.widget_field(view)?;
    let action = annotation.action();
    // A popup with no text to show stays hidden whatever its open state.
    let visible = annotation.is_displayed(optional_content) && !annotation.is_blank_popup(view);
    let artwork = PaintedAppearance::artwork(annotation, optional_content).is_some();
    let painted = annotation.paints_source_appearance();
    Ok(AnnotationEntry {
        id: annotation.id,
        page: annotation.page.0,
        content: content.payload.clone(),
        href: action.as_ref().and_then(AnnotationAction::href),
        action,
        triggers: annotation.triggers(),
        text: content.text.clone(),
        subtype: content.payload.subtype_name().into_owned(),
        // Source artwork or an appearance painted on the page canvas shows the annotation
        // as authored, so no placeholder is needed.
        unsupported: content
            .payload
            .unsupported_reason()
            .filter(|_| !artwork && !painted)
            .map(String::from),
        origin: bounds.origin(),
        size: bounds.size(),
        transform: viewport.local_frame(Point::new(bounds.left, bounds.bottom))?,
        no_zoom: annotation.metadata.no_zoom(),
        no_rotate: annotation.metadata.no_rotate(),
        draggable: annotation.can_translate(),
        editable: annotation.editable(field),
        visible,
        interactive: visible,
        modified_revision,
        label: content.payload.label(),
        has_popup,
        control: field.and_then(|field| annotation.widget_control(field)),
        artwork,
        painted: visible && painted,
        // Shapes are kept for canvas-painted entries too: the host shows them while the
        // annotation is dragged away from its painted appearance.
        shapes: content.shapes(&bounds),
        style: content.style.clone(),
    })
}

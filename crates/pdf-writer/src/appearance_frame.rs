//! Appearance streams and the area they fill.

use pdf_annotation_core::pdf_data::{AppearanceDictionary, AppearanceStreams};
use pdf_document_edit::entry_changes::EntryChanges;
use pdf_graphics::{AlphaConstant, rect::Rect, transform::Transform};
use pdf_object_reader::{object_variant::ObjectVariant, pdf_name::PdfName};
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, ToPdfEntries, ToPdfObject,
};
use pdf_resources::form::{FormXObject, TransparencyGroup};

use crate::{
    content_canvas::ContentCanvas, document_assets::DocumentAssets, error::WriteResult,
    graphics_state::GraphicsState,
};

/// The appearance drawn for an annotation, and the state it is in.
#[derive(Debug, Clone)]
pub(crate) struct DrawnAppearance {
    /// The streams.
    pub(crate) streams: AppearanceDictionary<ObjectRef<FormXObject>>,
    /// The name of the current state, if there are several.
    pub(crate) state: Option<PdfName>,
}

impl DrawnAppearance {
    /// The changes that give an existing annotation this appearance.
    ///
    /// # Errors
    /// Fails when the appearance cannot be encoded.
    pub(crate) fn changes(&self, objects: &mut ObjectStore) -> ObjectWriteResult<EntryChanges> {
        let state = self.state.as_ref();
        let state = state.map(|state| ObjectVariant::name_from_bytes(state.as_bytes()));
        let mut changes = EntryChanges::default();
        changes.put(b"AP", Some(self.streams.to_pdf_object(objects)?));
        changes.put(b"AS", state);
        Ok(changes)
    }
}

/// An appearance without states.
impl From<ObjectRef<FormXObject>> for DrawnAppearance {
    fn from(form: ObjectRef<FormXObject>) -> Self {
        Self {
            streams: AppearanceDictionary {
                normal: Some(AppearanceStreams::Stream(form)),
                down: None,
            },
            state: None,
        }
    }
}

impl ToPdfEntries for DrawnAppearance {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.entry(b"AP", &self.streams)?;
        dictionary.optional(b"AS", self.state.as_ref())
    }
}

/// The area an appearance is drawn in, in page coordinates, and its opacity.
#[derive(Debug, Clone, Copy)]
pub(crate) struct AppearanceFrame {
    /// The area, which is the annotation's rectangle.
    pub(crate) bounds: Rect,
    /// The opacity of the annotation.
    pub(crate) opacity: AlphaConstant,
}

impl AppearanceFrame {
    /// Creates an appearance from what `draw` draws. Viewers leave the opacity to the
    /// appearance. It applies to the drawing as a whole, so that parts drawn over each other
    /// do not show through.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
    pub(crate) fn draw(
        self,
        assets: &mut DocumentAssets,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<ObjectRef<FormXObject>> {
        if self.opacity == AlphaConstant::OPAQUE {
            return assets.draw_form(self.bounds, None, draw);
        }
        let group = TransparencyGroup {
            isolated: true,
            knockout: false,
        };
        let drawing = assets.draw_form(self.bounds, Some(group), draw)?;
        let state = assets.objects.add(&GraphicsState {
            fill_alpha: self.opacity,
            stroke_alpha: self.opacity,
            ..GraphicsState::default()
        })?;
        assets.draw_form(self.bounds, None, |canvas| {
            canvas.set_graphics_state(state);
            canvas.draw_form(drawing, &Transform::identity());
            Ok(())
        })
    }
}

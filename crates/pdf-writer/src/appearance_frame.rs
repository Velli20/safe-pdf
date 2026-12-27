//! Appearance streams and the area they fill.

use pdf_graphics::{AlphaConstant, rect::Rect, transform::Transform};
use pdf_object_reader::{object_variant::ObjectVariant, pdf_name::PdfName};
use pdf_resources::form::TransparencyGroup;

use crate::{
    content_canvas::ContentCanvas, dictionary_encoder::DictionaryEncoder,
    document_assets::DocumentAssets, error::WriteResult, form_xobject::FormXObject,
    graphics_state::GraphicsState, object_ref::ObjectRef, object_store::ObjectStore,
    object_write_error::ObjectWriteResult, to_pdf_object::ToPdfObject,
};

/// The state every checkbox and radio button has besides the one that is its own.
pub(crate) const OFF_STATE: &[u8] = b"Off";

/// The normal appearance of an annotation.
#[derive(Debug, Clone)]
pub(crate) enum AppearanceStreams {
    /// One appearance.
    Single(ObjectRef<FormXObject>),
    /// The appearances of a checkbox or radio button.
    Button {
        /// The name of the state in which the button is on.
        on_state: PdfName,
        /// The appearance in that state.
        on: ObjectRef<FormXObject>,
        /// The appearance when the button is off.
        off: ObjectRef<FormXObject>,
        /// The name of the current state.
        current: PdfName,
    },
}

impl AppearanceStreams {
    /// The name of the current state, if there are several.
    pub(crate) fn state(&self) -> Option<&PdfName> {
        match self {
            Self::Single(_) => None,
            Self::Button { current, .. } => Some(current),
        }
    }
}

impl ToPdfObject for AppearanceStreams {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let normal = match self {
            Self::Single(form) => form.to_pdf_object(objects)?,
            Self::Button {
                on_state, on, off, ..
            } => {
                let mut states = DictionaryEncoder::new(objects);
                states.entry(on_state.as_bytes(), on)?;
                states.entry(OFF_STATE, off)?;
                states.finish()
            }
        };
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.object(b"N", normal);
        Ok(dictionary.finish())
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

use pdf_color_space::color_space::ColorSpace;
use pdf_graphics::{Image, PixelFormat};
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};

/// A soft mask's `/Matte` color (ISO 32000 §11.6.5.3).
///
/// It states that the image the mask belongs to was preblended with this color: each
/// color component holds `m + α · (c − m)` for the mask's opacity `α`. Its components
/// are in the color space of that image, not of the mask.
#[derive(Debug, Clone)]
pub struct Matte {
    components: Vec<f32>,
}

impl FromPdfObject for Matte {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self {
            components: context.decode()?,
        })
    }
}

impl Matte {
    /// Undoes the preblending of a decoded RGBA image whose alpha is the mask's opacity,
    /// recovering each color component as `m + (c − m) / α`.
    ///
    /// The matte is converted through `color_space`, the image's own. An image without
    /// a color space, a matte that does not form a color in it, or an image that is not
    /// RGBA is returned unchanged, as are fully transparent pixels.
    pub(crate) fn remove_from(&self, image: Image, color_space: Option<&ColorSpace>) -> Image {
        let Some(matte) = self.rgb(color_space) else {
            return image;
        };
        if image.pixel_format != PixelFormat::RGBA8888 {
            return image;
        }
        // Freshly decoded pixels are not shared, so this takes over their buffer without a copy.
        let mut data = Vec::from(image.data);
        for [r, g, b, alpha] in data.as_chunks_mut::<4>().0 {
            if *alpha == 0 {
                continue;
            }
            for (component, matte) in [r, g, b].into_iter().zip(matte) {
                *component = unblend(*component, matte, *alpha);
            }
        }
        Image {
            data: data.into(),
            ..image
        }
    }

    /// Returns the matte as an 8-bit RGB color in `color_space`, or `None` when it does
    /// not form a color there.
    ///
    /// The matte is converted as the image's samples are drawn, so it is unblended from
    /// colors converted the same way.
    fn rgb(&self, color_space: Option<&ColorSpace>) -> Option<[u8; 3]> {
        let declared = color_space?;
        let drawn = declared.image_device_equivalent();
        let space = drawn.as_ref().unwrap_or(declared);
        if self.components.len() != space.num_color_components() {
            return None;
        }
        let [r, g, b, _] = space.apply(&self.components).ok()?.to_rgba8();
        Some([r, g, b])
    }
}

/// Recovers one color component preblended against `matte` at opacity `alpha`, which
/// must not be zero, clamped to the 8-bit range.
fn unblend(component: u8, matte: u8, alpha: u8) -> u8 {
    let difference = i32::from(component).saturating_sub(i32::from(matte));
    let scaled = difference
        .saturating_mul(255)
        .checked_div(i32::from(alpha))
        .unwrap_or(difference);
    u8::try_from(scaled.saturating_add(i32::from(matte)).clamp(0, 255)).unwrap_or(u8::MAX)
}

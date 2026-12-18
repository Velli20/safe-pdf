use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectHandle, ReadResult,
    object_variant::ObjectVariant,
};

use crate::{
    error::PdfPagesError, resource::Resource, soft_mask::SoftMask, transfer_function::ColorTransfer,
};
use pdf_graphics::{AlphaConstant, BlendMode, DashPattern, LineCap, LineJoin};
use std::sync::Arc;

/// A graphics state parameter dictionary (`ExtGState`), selected with the `gs` operator to
/// set several graphics state parameters at once.
///
/// Only the entries the renderer applies have a field. A field is `None` when its entry is
/// absent, null, or a reference to a missing object, and the parameter keeps its value.
#[derive(Default)]
pub struct ExternalGraphicsState {
    /// Line width (`LW`) for stroked paths, in user space units.
    pub line_width: Option<f32>,
    /// Line cap style (`LC`) applied to the ends of open stroked subpaths.
    pub line_cap: Option<LineCap>,
    /// Line join style (`LJ`) applied to the corners of stroked paths.
    pub line_join: Option<LineJoin>,
    /// Miter limit (`ML`): the largest ratio of miter length to line width before a miter
    /// join is drawn as a bevel.
    pub miter_limit: Option<f32>,
    /// Dash pattern (`D`) to select, or a solid line.
    pub dash_pattern: Option<DashSelection>,
    /// Text font and size (`Font`), read from a `[font size]` array.
    pub font: Option<ExternalGraphicsStateFont>,
    /// Blend mode (`BM`) used when compositing.
    ///
    /// For an array of names this is the first one recognized, or [`BlendMode::Normal`]
    /// when none is.
    pub blend_mode: Option<BlendMode>,
    /// Soft mask (`SMask`) to select, or to remove.
    pub soft_mask: Option<SoftMaskSelection>,
    /// Stroking alpha constant (`CA`): the opacity of stroking operations.
    pub stroking_alpha: Option<AlphaConstant>,
    /// Non-stroking alpha constant (`ca`): the opacity of all other painting operations.
    pub non_stroking_alpha: Option<AlphaConstant>,
    /// Transfer function (`TR2`, or `TR` when `TR2` is absent) applied to device color
    /// components. A malformed entry is ignored.
    pub transfer: Option<ColorTransfer>,
}

impl FromPdfObject for ExternalGraphicsState {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        Ok(Self {
            line_width: context.optional(b"LW")?,
            line_cap: context.optional(b"LC")?,
            line_join: context.optional(b"LJ")?,
            miter_limit: context.optional(b"ML")?,
            dash_pattern: context.optional(b"D")?,
            font: context.optional(b"Font")?,
            blend_mode: context
                .optional::<BlendModeEntry>(b"BM")?
                .map(|BlendModeEntry(mode)| mode),
            soft_mask: context.optional(b"SMask")?,
            stroking_alpha: context.optional(b"CA")?,
            non_stroking_alpha: context.optional(b"ca")?,
            transfer: context.lenient(b"TR2").or_else(|| context.lenient(b"TR")),
        })
    }
}

/// A `/D` entry, `[dash_array dash_phase]`.
pub struct DashSelection {
    /// The dash pattern, or `None` when the empty dash array selects a solid line.
    pub pattern: Option<Arc<DashPattern>>,
}

impl FromPdfObject for DashSelection {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut array = context.array()?;
        let found = array.array().len();
        if found != 2 {
            return Err(PdfPagesError::InvalidExtGStateArrayLength { entry: "D", found }.into());
        }
        let intervals: Vec<f32> = array.at(0)?;
        let phase: f32 = array.at(1)?;
        Ok(Self {
            pattern: DashPattern::new(intervals, phase)
                .map_err(PdfPagesError::from)?
                .map(Arc::new),
        })
    }
}

/// A `/Font` entry, `[font size]`.
pub struct ExternalGraphicsStateFont {
    /// The shared font resource.
    pub font: ObjectHandle<Resource>,
    /// The font size, in text space units.
    pub size: f32,
}

impl FromPdfObject for ExternalGraphicsStateFont {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut array = context.array()?;
        let found = array.array().len();
        if found != 2 {
            return Err(PdfPagesError::InvalidExtGStateArrayLength {
                entry: "Font",
                found,
            }
            .into());
        }
        Ok(Self {
            font: array.at(0)?,
            size: array.at(1)?,
        })
    }
}

/// An `/SMask` entry: a soft mask dictionary, or the name `/None`, which removes the
/// current soft mask.
pub enum SoftMaskSelection {
    /// Selects this soft mask.
    Mask(ObjectHandle<SoftMask>),
    /// Removes the current soft mask.
    Remove,
}

impl FromPdfObject for SoftMaskSelection {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match context.object() {
            ObjectVariant::Dictionary(_) => Ok(Self::Mask(context.shared()?)),
            ObjectVariant::String(name) if name.as_bytes() == b"None" => Ok(Self::Remove),
            _ => Err(PdfPagesError::InvalidExtGStateSoftMask.into()),
        }
    }
}

/// A `/BM` entry: a blend mode name, or an array listing blend modes in order of
/// preference, where the first recognized one applies and `Normal` is used when none is.
struct BlendModeEntry(BlendMode);

impl FromPdfObject for BlendModeEntry {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        if !context.object().is_array() {
            return Ok(Self(BlendMode::from(&*context.decode::<Arc<[u8]>>()?)));
        }
        let mut names = context.array()?;
        for index in 0..names.array().len() {
            let mode = BlendMode::from(&*names.at::<Arc<[u8]>>(index)?);
            if mode != BlendMode::Unknown {
                return Ok(Self(mode));
            }
        }
        Ok(Self(BlendMode::Normal))
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use std::collections::BTreeMap;

    use pdf_object_reader::{EmptySource, dictionary::Dictionary, object_variant::ObjectVariant};

    use crate::error::PdfPagesError;

    use super::{ExternalGraphicsState, SoftMaskSelection};

    fn dash_dict(dash_array: Vec<ObjectVariant>, dash_phase: f32) -> Dictionary {
        Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"D"),
            ObjectVariant::Array(
                vec![
                    ObjectVariant::Array(dash_array.into()),
                    ObjectVariant::Real(f64::from(dash_phase)),
                ]
                .into(),
            ),
        )]))
    }

    fn parse_ext_gstate(
        dictionary: &Dictionary,
    ) -> pdf_object_reader::ReadResult<Option<ExternalGraphicsState>> {
        let reader = pdf_object_reader::ObjectReader::new(EmptySource);

        reader.read::<Option<ExternalGraphicsState>>(
            &pdf_object_reader::object_variant::ObjectVariant::Dictionary((dictionary).clone()),
        )
    }

    #[test]
    fn extgstate_dash_entry_is_typed() {
        let dictionary = dash_dict(
            vec![ObjectVariant::Real(3.0), ObjectVariant::Real(1.0)],
            2.0,
        );

        let reader = pdf_object_reader::ObjectReader::new(EmptySource);

        let ext_gstate = reader
            .read::<Option<ExternalGraphicsState>>(
                &pdf_object_reader::object_variant::ObjectVariant::Dictionary(dictionary.clone()),
            )
            .expect("extgstate should parse")
            .expect("extgstate should be present");

        let pattern = ext_gstate
            .dash_pattern
            .expect("the dash entry should be read")
            .pattern
            .expect("the dash pattern should be present");
        assert_eq!(pattern.intervals, vec![3.0, 1.0]);
        assert_eq!(pattern.phase, 2.0);
    }

    #[test]
    fn invalid_dash_entry_surfaces_as_value_error() {
        let dictionary = dash_dict(
            vec![ObjectVariant::Real(0.0), ObjectVariant::Real(0.0)],
            0.0,
        );

        let reader = pdf_object_reader::ObjectReader::new(EmptySource);

        let error = match reader.read::<Option<ExternalGraphicsState>>(
            &pdf_object_reader::object_variant::ObjectVariant::Dictionary(dictionary.clone()),
        ) {
            Err(error) => error,
            Ok(_) => panic!("invalid dash pattern should fail"),
        };

        let pdf_object_reader::ObjectReadError::At { source, .. } = error else {
            panic!("the error should name the /D entry, got {error:?}");
        };
        assert!(matches!(
            *source,
            pdf_object_reader::ObjectReadError::Decode { source, .. } if matches!(source.downcast_ref::<PdfPagesError>(), Some(PdfPagesError::InvalidExtGStateDashPattern(_)))
        ));
    }

    #[test]
    fn empty_dash_array_selects_a_solid_line() {
        let dictionary = dash_dict(Vec::new(), 0.0);

        let reader = pdf_object_reader::ObjectReader::new(EmptySource);

        let ext_gstate = reader
            .read::<Option<ExternalGraphicsState>>(
                &pdf_object_reader::object_variant::ObjectVariant::Dictionary(dictionary.clone()),
            )
            .expect("extgstate should parse")
            .expect("extgstate should be present");

        let dash = ext_gstate
            .dash_pattern
            .expect("the dash entry should be read");
        assert!(dash.pattern.is_none());
    }

    #[test]
    fn soft_mask_none_is_preserved() {
        let dictionary = Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"SMask"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"None",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        )]));

        let ext_gstate = parse_ext_gstate(&dictionary)
            .expect("extgstate should parse")
            .expect("extgstate should be present");

        assert!(matches!(
            ext_gstate.soft_mask,
            Some(SoftMaskSelection::Remove)
        ));
    }

    #[test]
    fn transfer_function_entry_is_sampled_per_component() {
        use pdf_object_reader::stream::StreamObject;

        let unit = || {
            ObjectVariant::Array(vec![ObjectVariant::Integer(0), ObjectVariant::Integer(1)].into())
        };
        let invert = ObjectVariant::Stream(StreamObject::new(
            8,
            0,
            Dictionary::from_entries([
                (b"FunctionType".as_slice(), ObjectVariant::Integer(4)),
                (b"Domain".as_slice(), unit()),
                (b"Range".as_slice(), unit()),
            ]),
            b"{1 exch sub}".to_vec(),
        ));
        let identity = || ObjectVariant::name_from_bytes(b"Identity");
        let transfer = |value: ObjectVariant| {
            let dictionary = Dictionary::from_iter(BTreeMap::from([(Vec::from(b"TR"), value)]));
            parse_ext_gstate(&dictionary)
                .expect("extgstate should parse")
                .expect("extgstate should be present")
                .transfer
                .expect("expected a transfer entry")
                .tables
        };

        let Some(tables) = transfer(ObjectVariant::Array(
            vec![invert.clone(), identity(), invert, identity()].into(),
        )) else {
            panic!("an inverting transfer should produce tables");
        };
        for (input, ((red, green), blue)) in
            (0_u8..=255).zip(tables[0].iter().zip(&tables[1]).zip(&tables[2]))
        {
            assert_eq!((*red, *green, *blue), (255 - input, input, 255 - input));
        }
        assert!(transfer(identity()).is_none());
    }

    #[test]
    fn invalid_soft_mask_name_is_rejected() {
        let dictionary = Dictionary::from_iter(BTreeMap::from([(
            Vec::from(b"SMask"),
            pdf_object_reader::pdf_string::PdfString::from(
                b"Invalid",
                pdf_object_reader::string_kind::StringKind::Name,
            ),
        )]));

        let error = match parse_ext_gstate(&dictionary) {
            Err(error) => error,
            Ok(_) => panic!("invalid soft mask should fail"),
        };

        let pdf_object_reader::ObjectReadError::At { source, .. } = error else {
            panic!("the error should name the /SMask entry, got {error:?}");
        };
        assert!(matches!(
            *source,
            pdf_object_reader::ObjectReadError::Decode { source, .. } if matches!(source.downcast_ref::<PdfPagesError>(), Some(PdfPagesError::InvalidExtGStateSoftMask))
        ));
    }
}

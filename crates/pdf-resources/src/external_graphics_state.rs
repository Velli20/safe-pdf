use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectHandle, ReadResult,
    object_variant::ObjectVariant,
};

use crate::{
    error::PdfPagesError,
    resource::Resource,
    soft_mask::SoftMask,
    transfer_function::{ColorTransfer, ColorTransferTables},
};
use pdf_graphics::{AlphaConstant, BlendMode, DashPattern, LineCap, LineJoin, OverprintMode};
use std::sync::Arc;

/// One parsed entry of a graphics state parameter dictionary (`ExtGState`).
///
/// An `ExtGState` dictionary, selected with the `gs` operator, sets several graphics state
/// parameters at once. Only the entries the renderer applies have a variant; other keys,
/// and entries whose value is null or a missing object, are skipped while reading.
pub enum ExternalGraphicsStateKey {
    /// Line width (`LW`) for stroked paths, in user space units.
    LineWidth(f32),
    /// Line cap style (`LC`) applied to the ends of open stroked subpaths.
    LineCap(LineCap),
    /// Line join style (`LJ`) applied to the corners of stroked paths.
    LineJoin(LineJoin),
    /// Miter limit (`ML`): the largest ratio of miter length to line width before a miter
    /// join is drawn as a bevel.
    MiterLimit(f32),
    /// Dash pattern (`D`), read from a `[dash_array dash_phase]` array.
    ///
    /// An empty dash array means a solid line and produces no entry.
    DashPattern(Arc<DashPattern>),
    /// Text font (`Font`), read from a `[font size]` array: the shared font resource and
    /// the font size.
    Font(pdf_object_reader::ObjectHandle<Resource>, f32),
    /// Blend mode (`BM`) used when compositing.
    ///
    /// For an array of names this is the first one recognized, or [`BlendMode::Normal`]
    /// when none is.
    BlendMode(BlendMode),
    /// Soft mask (`SMask`): `Some` for a soft mask dictionary, `None` for the name `/None`,
    /// which removes the current soft mask.
    SoftMask(Option<pdf_object_reader::ObjectHandle<SoftMask>>),
    /// Stroking alpha constant (`CA`): the opacity of stroking operations.
    StrokingAlpha(AlphaConstant),
    /// Non-stroking alpha constant (`ca`): the opacity of all other painting operations.
    NonStrokingAlpha(AlphaConstant),
    /// Transfer function (`TR2`, or `TR` when `TR2` is absent) applied to device color
    /// components; `None` leaves them unchanged. A malformed entry is ignored.
    Transfer(Option<Arc<ColorTransferTables>>),
    /// Stroking overprint (`OP`): whether strokes leave the colorants they do not paint
    /// unchanged instead of erasing them.
    StrokingOverprint(bool),
    /// Non-stroking overprint (`op`, or `OP` when `op` is absent): whether all other
    /// painting leaves the colorants it does not paint unchanged.
    NonStrokingOverprint(bool),
    /// Overprint mode (`OPM`): whether a DeviceCMYK component of zero leaves that ink
    /// unchanged while overprint is on.
    OverprintMode(OverprintMode),
}

pub struct ExternalGraphicsState {
    pub params: Vec<ExternalGraphicsStateKey>,
}

/// Reads the parameters the renderer applies, in key order. Null entries and references
/// to missing objects are absent, as are other keys.
impl FromPdfObject for ExternalGraphicsState {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        let params = [
            context
                .optional::<BlendModeEntry>(b"BM")?
                .map(|BlendModeEntry(mode)| ExternalGraphicsStateKey::BlendMode(mode)),
            context
                .optional(b"CA")?
                .map(ExternalGraphicsStateKey::StrokingAlpha),
            context
                .optional::<DashEntry>(b"D")?
                .and_then(|DashEntry(pattern)| pattern)
                .map(|pattern| ExternalGraphicsStateKey::DashPattern(Arc::new(pattern))),
            context
                .optional::<FontEntry>(b"Font")?
                .map(|FontEntry(font, size)| ExternalGraphicsStateKey::Font(font, size)),
            context
                .optional(b"LC")?
                .map(ExternalGraphicsStateKey::LineCap),
            context
                .optional(b"LJ")?
                .map(ExternalGraphicsStateKey::LineJoin),
            context
                .optional(b"LW")?
                .map(ExternalGraphicsStateKey::LineWidth),
            context
                .optional(b"ML")?
                .map(ExternalGraphicsStateKey::MiterLimit),
            context
                .optional::<SoftMaskEntry>(b"SMask")?
                .map(|SoftMaskEntry(mask)| ExternalGraphicsStateKey::SoftMask(mask)),
            context
                .optional(b"ca")?
                .map(ExternalGraphicsStateKey::NonStrokingAlpha),
            context
                .lenient::<ColorTransfer>(b"TR2")
                .or_else(|| context.lenient(b"TR"))
                .map(|ColorTransfer(tables)| ExternalGraphicsStateKey::Transfer(tables)),
            context
                .lenient(b"OP")
                .map(ExternalGraphicsStateKey::StrokingOverprint),
            context
                .lenient(b"op")
                .or_else(|| context.lenient(b"OP"))
                .map(ExternalGraphicsStateKey::NonStrokingOverprint),
            context
                .lenient(b"OPM")
                .map(ExternalGraphicsStateKey::OverprintMode),
        ];
        Ok(Self {
            params: params.into_iter().flatten().collect(),
        })
    }
}

/// A `/D` entry, `[dash_array dash_phase]`; `None` when the empty dash array draws a
/// solid line.
struct DashEntry(Option<DashPattern>);

impl FromPdfObject for DashEntry {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut array = context.array()?;
        let found = array.array().len();
        if found != 2 {
            return Err(PdfPagesError::InvalidExtGStateArrayLength { entry: "D", found }.into());
        }
        let intervals: Vec<f32> = array.at(0)?;
        let phase: f32 = array.at(1)?;
        Ok(Self(
            DashPattern::new(intervals, phase).map_err(PdfPagesError::from)?,
        ))
    }
}

/// A `/Font` entry, `[font size]`: the shared font resource and the font size.
struct FontEntry(ObjectHandle<Resource>, f32);

impl FromPdfObject for FontEntry {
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
        Ok(Self(array.at(0)?, array.at(1)?))
    }
}

/// An `/SMask` entry: a soft mask dictionary, or the name `/None`, which removes the
/// current soft mask.
struct SoftMaskEntry(Option<ObjectHandle<SoftMask>>);

impl FromPdfObject for SoftMaskEntry {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match context.object() {
            ObjectVariant::Dictionary(_) => Ok(Self(Some(context.shared()?))),
            ObjectVariant::String(name) if name.as_bytes() == b"None" => Ok(Self(None)),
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

    use super::{ExternalGraphicsState, ExternalGraphicsStateKey};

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

        assert_eq!(ext_gstate.params.len(), 1);
        match &ext_gstate.params[0] {
            ExternalGraphicsStateKey::DashPattern(pattern) => {
                assert_eq!(pattern.intervals, vec![3.0, 1.0]);
                assert_eq!(pattern.phase, 2.0);
            }
            _ => panic!("unexpected extgstate entry"),
        }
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
    fn empty_dash_array_is_ignored() {
        let dictionary = dash_dict(Vec::new(), 0.0);

        let reader = pdf_object_reader::ObjectReader::new(EmptySource);

        let ext_gstate = reader
            .read::<Option<ExternalGraphicsState>>(
                &pdf_object_reader::object_variant::ObjectVariant::Dictionary(dictionary.clone()),
            )
            .expect("extgstate should parse")
            .expect("extgstate should be present");

        assert!(ext_gstate.params.is_empty());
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
            ext_gstate.params.as_slice(),
            [ExternalGraphicsStateKey::SoftMask(None)]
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
            let mut state = parse_ext_gstate(&dictionary)
                .expect("extgstate should parse")
                .expect("extgstate should be present");
            match state.params.pop() {
                Some(ExternalGraphicsStateKey::Transfer(transfer)) => transfer,
                _ => panic!("expected a transfer entry"),
            }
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

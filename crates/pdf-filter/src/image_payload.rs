//! The result of applying an image stream's filter chain.
//!
//! Most PDF filters turn bytes into bytes. `DCTDecode` also chooses the colour
//! it delivers its samples in, gray, RGB or CMYK, so its samples carry that
//! colour on. `JPXDecode` does not produce samples at all: a JPEG 2000
//! codestream carries its own component count, precision, colour description,
//! and opacity, none of which survives a flat byte buffer. This module therefore
//! stops the chain at `JPXDecode` and hands the codestream on, so the image path
//! can decode it with that metadata intact.

use bytes::Bytes;
use pdf_ccitt::CCITTFaxParams;
use pdf_jbig2::document::DecodeLimits;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReadError, ReadResult,
    object_kind::ObjectKind, object_variant::ObjectVariant, pdf_array::PdfArray,
    stream::StreamObject,
};

use crate::{
    error::FilterError,
    filter::{Filter, Filters},
    lzw::LzwParams,
    predictor::PredictorParams,
};

/// What is left of a stream once its byte filters have been applied.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ImagePayload {
    /// Component samples a caller can interpret directly.
    Samples(Bytes),
    /// Samples a `DCTDecode` filter delivered, whose colour the JPEG decoder chose.
    Dct {
        /// Interleaved 8-bit samples of `color`.
        samples: Bytes,
        /// The colour the samples are in.
        color: DctColor,
    },
    /// A JPEG 2000 codestream that only the structured image path can decode.
    Jpx(Bytes),
}

/// The colour a `DCTDecode` filter delivers its samples in.
///
/// CMYK and YCCK frames are delivered as CMYK ink amounts, a one-component frame as
/// gray, and every other frame as RGB.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DctColor {
    /// One gray sample per pixel.
    Gray,
    /// Red, green and blue samples.
    Rgb,
    /// Cyan, magenta, yellow and black ink amounts.
    Cmyk,
}

impl DctColor {
    /// Returns the samples in one pixel.
    pub fn components(self) -> usize {
        match self {
            Self::Gray => 1,
            Self::Rgb => 3,
            Self::Cmyk => 4,
        }
    }
}

/// Reads an image stream's payload by applying its filter chain.
impl FromPdfObject for ImagePayload {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(context.decode::<EncodedPayload>()?.decode()?)
    }
}

impl ImagePayload {
    /// Returns the payload's bytes: samples, or a JPEG 2000 codestream.
    pub fn data(&self) -> &Bytes {
        match self {
            Self::Samples(data) | Self::Dct { samples: data, .. } | Self::Jpx(data) => data,
        }
    }

    /// Returns the decoded samples, rejecting a JPEG 2000 codestream.
    ///
    /// Callers that want plain bytes cannot interpret a codestream, and
    /// returning it unchanged would pass compressed data off as samples.
    ///
    /// # Errors
    ///
    /// Returns [`FilterError::UnsupportedFilter`] for a [`Self::Jpx`] payload.
    pub fn into_samples(self) -> Result<Bytes, FilterError> {
        match self {
            Self::Samples(samples) | Self::Dct { samples, .. } => Ok(samples),
            Self::Jpx(_) => Err(FilterError::UnsupportedFilter("JPXDecode".to_string())),
        }
    }
}

/// A stream's payload, with its filter chain read but not necessarily applied.
///
/// Reading resolves every entry the chain decodes with, including indirect
/// `/DecodeParms` and `/JBIG2Globals`, so [`Self::decode`] needs no object
/// source and can run long after the document was read.
#[derive(Clone, Debug)]
pub struct EncodedPayload(PayloadSource);

/// Where an [`EncodedPayload`]'s payload comes from.
#[derive(Clone, Debug)]
enum PayloadSource {
    /// Bytes the stream's filter chain still applies to.
    Encoded {
        /// The chain, read from the stream dictionary.
        pipeline: FilterPipeline,
        /// The stream's bytes.
        data: Bytes,
    },
    /// A payload whose filters were already applied.
    Decoded(ImagePayload),
}

/// Holds an already applied payload, which decodes to itself.
impl From<ImagePayload> for EncodedPayload {
    fn from(payload: ImagePayload) -> Self {
        Self(PayloadSource::Decoded(payload))
    }
}

/// Reads an image stream's filter chain without applying it.
///
/// A stream whose filter chain was already applied holds samples, or a JPEG 2000
/// codestream when its chain includes `JPXDecode`: such a stream is deliberately
/// left encoded, because only the structured image path can read a codestream.
impl FromPdfObject for EncodedPayload {
    fn from_pdf_object(
        mut context: ObjectContext<'_, impl ObjectAccess + ?Sized>,
    ) -> ReadResult<Self> {
        let stream = context.reborrow().stream()?.stream();
        let data = stream.shared_data();
        if !stream.filters_applied() {
            // An unreadable chain is a filter failure, like a filter that fails to run.
            let pipeline = context.decode().map_err(FilterError::from)?;
            return Ok(Self(PayloadSource::Encoded { pipeline, data }));
        }
        let jpx = context
            .entries()?
            .optional::<Filters>(Filters::KEY)?
            .is_some_and(|filters| filters.has_jpx_filter());
        Ok(Self::from(match jpx {
            true => ImagePayload::Jpx(data),
            false => ImagePayload::Samples(data),
        }))
    }
}

impl EncodedPayload {
    /// Applies the filter chain, as reading an [`ImagePayload`] would have.
    ///
    /// # Errors
    ///
    /// Returns [`FilterError`] if a filter fails, is unsupported, or follows
    /// `JPXDecode`, except when an adjacent duplicate filter fails after its
    /// first pass succeeded.
    pub fn decode(&self) -> Result<ImagePayload, FilterError> {
        match &self.0 {
            PayloadSource::Encoded { pipeline, data } => pipeline.apply(data.clone()),
            PayloadSource::Decoded(payload) => Ok(payload.clone()),
        }
    }

    /// Returns shared ownership of the bytes the chain applies to, or of the payload
    /// when it is already applied.
    pub fn shared_data(&self) -> Bytes {
        match &self.0 {
            PayloadSource::Encoded { data, .. } => data.clone(),
            PayloadSource::Decoded(payload) => payload.data().clone(),
        }
    }
}

/// A stream dictionary's `/Filter` chain, each filter paired with its parameters.
///
/// Parameters are read with the chain, but a filter whose parameters cannot be read
/// reports that failure only when it is reached, as if it had been read then.
#[derive(Clone, Debug)]
pub(crate) struct FilterPipeline(Vec<(Filter, Result<FilterParams, FilterError>)>);

/// Reads `/Filter`, `/DecodeParms`, and the image entries some filters need.
impl FromPdfObject for FilterPipeline {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut context = context.dictionary()?;
        let Some(filters) = context.optional::<Filters>(Filters::KEY)? else {
            return Ok(Self(Vec::new()));
        };
        let decode_parms = context
            .optional::<DecodeParms>(b"DecodeParms")?
            .unwrap_or_default();
        let listed = filters.is_listed();
        let stages = filters
            .into_iter()
            .enumerate()
            .map(|(index, filter)| {
                let entry = decode_parms.entry(index, listed);
                let params = match filter {
                    Filter::FlateDecode => entry
                        .map(|entry| context.read::<Option<PredictorParams>>(entry))
                        .transpose()
                        .map(|params| FilterParams::Predictor(params.flatten().unwrap_or_default()))
                        .map_err(FilterError::from),
                    Filter::LZWDecode => entry
                        .map(|entry| context.read::<Option<LzwParams>>(entry))
                        .transpose()
                        .map(|params| FilterParams::Lzw(params.flatten().unwrap_or_default()))
                        .map_err(FilterError::from),
                    Filter::CCITTFaxDecode => entry
                        .map(|entry| context.read::<Option<CCITTFaxParams>>(entry))
                        .transpose()
                        .map(|params| FilterParams::Ccitt(params.flatten().unwrap_or_default()))
                        .map_err(FilterError::from),
                    Filter::DCTDecode => context
                        .optional::<u16>(b"Height")
                        .map(|height| FilterParams::Dct { height })
                        .map_err(FilterError::from),
                    Filter::JBIG2Decode => {
                        let missing_dimensions_error = || {
                            FilterError::Decompression(
                                "JBIG2Decode requires positive Width and Height".into(),
                            )
                        };
                        (|| {
                            let width = context
                                .optional::<u32>(b"Width")?
                                .filter(|width| *width != 0)
                                .ok_or_else(missing_dimensions_error)?;
                            let height = context
                                .optional::<u32>(b"Height")?
                                .filter(|height| *height != 0)
                                .ok_or_else(missing_dimensions_error)?;
                            let globals = entry
                                .map(|entry| context.read::<Option<Jbig2Params>>(entry))
                                .transpose()?
                                .flatten()
                                .unwrap_or_default()
                                .globals;
                            Ok(FilterParams::Jbig2 {
                                width,
                                height,
                                globals,
                            })
                        })()
                    }
                    _ => Ok(FilterParams::None),
                };
                (filter.clone(), params)
            })
            .collect();
        Ok(Self(stages))
    }
}

impl FilterPipeline {
    /// Applies the chain to `stream_data`.
    ///
    /// Filters are applied in order until the chain ends or `JPXDecode` is
    /// reached. PDF requires `JPXDecode` to be the last filter of an image
    /// stream, so a filter following it is rejected rather than applied to
    /// compressed data. Unfiltered input retains its shared allocation.
    ///
    /// # Errors
    ///
    /// Returns [`FilterError`] if a filter fails, is unsupported, or follows
    /// `JPXDecode`, except when an adjacent duplicate filter fails after its
    /// first pass succeeded.
    pub(crate) fn apply(&self, stream_data: Bytes) -> Result<ImagePayload, FilterError> {
        let mut payload = ImagePayload::Samples(stream_data);
        let mut previous = None;
        for (filter, params) in &self.0 {
            if let ImagePayload::Jpx(_) = payload {
                return Err(FilterError::UnsupportedFilter(format!(
                    "{filter} after JPXDecode"
                )));
            }

            let decoded = match filter {
                Filter::JPXDecode => Ok(ImagePayload::Jpx(payload.data().clone())),
                _ => params
                    .as_ref()
                    .map_err(Clone::clone)
                    .and_then(|params| filter.apply(payload.data(), params)),
            };
            match decoded {
                Ok(decoded) => payload = decoded,
                // A repeated filter can be spurious when its first pass
                // already produced the binary data expected by the next filter.
                Err(_) if previous == Some(filter) => {}
                Err(error) => return Err(error),
            }
            previous = Some(filter);
        }
        Ok(payload)
    }
}

/// The parameters one filter of a chain decodes with.
#[derive(Clone, Debug)]
pub(crate) enum FilterParams {
    /// The filter takes no parameters.
    None,
    /// FlateDecode's predictor.
    Predictor(PredictorParams),
    /// LZWDecode's code-width rule and predictor.
    Lzw(LzwParams),
    /// CCITTFaxDecode's `/DecodeParms`.
    Ccitt(CCITTFaxParams),
    /// DCTDecode's replacement for a placeholder frame height: the image's `/Height`.
    Dct { height: Option<u16> },
    /// JBIG2Decode's page size, the image's dimensions, and its shared segments.
    Jbig2 {
        width: u32,
        height: u32,
        globals: Option<StreamObject>,
    },
}

/// The `/DecodeParms` entry of a stream dictionary.
#[derive(Default)]
enum DecodeParms {
    /// No parameters; every filter uses its defaults.
    #[default]
    Absent,
    /// One parameter dictionary, for a chain written as a single filter name.
    Dictionary(ObjectVariant),
    /// One entry per filter of a chain written as an array, matched by
    /// position; null entries keep the defaults.
    Array(PdfArray),
}

impl FromPdfObject for DecodeParms {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        match context.object() {
            dictionary @ ObjectVariant::Dictionary(_) => Ok(Self::Dictionary(dictionary.clone())),
            ObjectVariant::Array(array) => Ok(Self::Array(array.clone())),
            _ => Err(ObjectReadError::TypeMismatch {
                expected: ObjectKind::Dictionary,
                actual: context.object().kind(),
            }),
        }
    }
}

impl DecodeParms {
    /// Returns the parameter entry of the filter at `index`, if it has one.
    ///
    /// `listed` is whether `/Filter` was written as an array. A `/DecodeParms`
    /// whose form does not match `/Filter`'s gives no parameters, so each filter
    /// keeps its defaults.
    fn entry(&self, index: usize, listed: bool) -> Option<&ObjectVariant> {
        match (self, listed) {
            (Self::Dictionary(dictionary), false) => Some(dictionary),
            (Self::Array(array), true) => array.get(index),
            _ => None,
        }
    }
}

/// `/DecodeParms` of the JBIG2Decode filter (PDF spec §7.4.7, Table 12).
#[derive(Default)]
struct Jbig2Params {
    /// The stream of segments shared by several JBIG2 images.
    globals: Option<StreamObject>,
}

impl FromPdfObject for Jbig2Params {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self {
            globals: context.dictionary()?.optional(b"JBIG2Globals")?,
        })
    }
}

impl Filter {
    /// Applies this filter to `data` with the parameters read for it.
    ///
    /// `DCTDecode` delivers samples together with the colour it decoded them to; every
    /// other filter delivers plain samples. `JPXDecode` is not a byte filter;
    /// [`FilterPipeline::apply`] handles it before reaching this method, and it is
    /// rejected here.
    fn apply(&self, data: &[u8], params: &FilterParams) -> Result<ImagePayload, FilterError> {
        let decoded = match (self, params) {
            (Self::FlateDecode, FilterParams::Predictor(predictor)) => {
                let decoded = Self::decode_flate(data)?;
                if predictor.is_none() {
                    decoded
                } else {
                    crate::predictor::apply_predictor(&decoded, predictor)?
                }
            }
            (Self::LZWDecode, FilterParams::Lzw(params)) => {
                let decoded = crate::lzw::decode(data, params.early_change)?;
                if params.predictor.is_none() {
                    decoded
                } else {
                    crate::predictor::apply_predictor(&decoded, &params.predictor)?
                }
            }
            (Self::DCTDecode, FilterParams::Dct { height }) => {
                return Self::decode_jpeg_baseline(data, *height);
            }
            (Self::ASCII85Decode, _) => crate::ascii85::decode_ascii85(data)?,
            (Self::ASCIIHexDecode, _) => crate::asciihex::decode_ascii_hex(data),
            (Self::RunLengthDecode, _) => crate::runlength::decode_run_length(data)?,
            (
                Self::JBIG2Decode,
                FilterParams::Jbig2 {
                    width,
                    height,
                    globals,
                },
            ) => {
                let globals = globals.as_ref().map(StreamObject::raw_data);
                let encoded = data.len().saturating_add(globals.map_or(0, <[u8]>::len));
                let limits = DecodeLimits::for_pdf_image(*width, *height, encoded);
                pdf_jbig2::decode_pdf(data, *width, *height, globals, limits)?
            }
            (Self::CCITTFaxDecode, FilterParams::Ccitt(params)) => pdf_ccitt::decode(data, params)?,
            (Self::Unsupported(name), _) => {
                return Err(FilterError::UnsupportedFilter(
                    String::from_utf8_lossy(name).into_owned(),
                ));
            }
            (filter, _) => {
                return Err(FilterError::UnsupportedFilter(filter.to_string()));
            }
        };
        Ok(ImagePayload::Samples(decoded.into()))
    }
}

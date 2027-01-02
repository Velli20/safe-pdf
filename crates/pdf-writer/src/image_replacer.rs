//! Images of an existing document replaced by smaller ones.

use std::collections::BTreeMap;

use num_traits::ToPrimitive;
use pdf_filter::{encode::CompressionLevel, filter::Filter};
use pdf_graphics::Size;
use pdf_image::{CompactImage, CompactSamples, ImageCompaction, PdfImage};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};
use pdf_object_writer::DictionaryEncoder;

use crate::{
    content_usage::ContentUsage,
    edited_document::EditedDocument,
    error::WriteResult,
    size_reduction::{SizeReduction, SizeReport},
};

/// The points of an inch.
const POINTS_PER_INCH: f32 = 72.0;

/// The entries that describe how the data of an image was stored.
const STORAGE_ENTRIES: [&[u8]; 4] = [b"Filter", b"DecodeParms", b"Length", b"SMaskInData"];

/// Replaces the images of a document.
pub(crate) struct ImageReplacer<'a> {
    /// The document.
    document: &'a mut EditedDocument,
    /// How they are replaced.
    reduction: &'a SizeReduction,
}

/// An image that can be replaced.
struct ReplacedImage {
    /// The stream it is in.
    stream: StreamObject,
    /// The image.
    image: PdfImage,
}

impl<'a> ImageReplacer<'a> {
    /// Prepares to replace images of `document` as `reduction` says.
    pub(crate) fn new(document: &'a mut EditedDocument, reduction: &'a SizeReduction) -> Self {
        Self {
            document,
            reduction,
        }
    }

    /// Replaces the images in `usage` that get smaller, and adds them to `report`.
    ///
    /// # Errors
    /// Fails halfway when an image cannot be written.
    pub(crate) fn run(mut self, usage: &ContentUsage, report: &mut SizeReport) -> WriteResult<()> {
        for (id, size) in self.with_masks(usage) {
            self.replace(id, size, report)?;
        }
        Ok(())
    }

    /// The images in `usage` and their soft masks, which are drawn at the same size. Left out are
    /// those with a mask that has to keep the size of the image.
    fn with_masks(&self, usage: &ContentUsage) -> BTreeMap<ObjectId, Size> {
        let reader = self.document.reader();
        let mut images = BTreeMap::new();
        for (id, size) in &usage.images {
            let Ok(image) = reader.read_indirect::<StreamObject>(*id) else {
                continue;
            };
            let mask: Option<StreamObject> = reader.lenient(&image.dictionary, b"SMask");
            if mask.is_some_and(|mask| mask.dictionary.get(b"Matte").is_some()) {
                continue;
            }
            let mask = image.dictionary.reference(b"SMask");
            let mask = mask.filter(|mask| !usage.is_used_elsewhere(*mask));
            for id in [Some(*id), mask].into_iter().flatten() {
                let largest: &mut Size = images.entry(id).or_insert(*size);
                *largest = Size::new(
                    largest.width.max(size.width),
                    largest.height.max(size.height),
                );
            }
        }
        images
    }

    /// Replaces the image `id`, which is drawn at most as large as `drawn`, if that makes it
    /// smaller.
    fn replace(&mut self, id: ObjectId, drawn: Size, report: &mut SizeReport) -> WriteResult<()> {
        let reader = self.document.reader();
        let (Ok(stream), Ok(image)) = (reader.read_indirect(id), reader.read_indirect(id)) else {
            return Ok(());
        };
        drop(reader);
        let original = ReplacedImage { stream, image };
        let compaction = ImageCompaction {
            factor: original.reduction_factor(drawn, self.reduction.resolution),
            quality: self.reduction.quality,
            allows_loss: self.reduction.allows_loss,
        };
        // Images that are damaged or of an unknown kind stay as they are.
        let Ok(Some(compact)) = original.image.compact(&compaction) else {
            return Ok(());
        };
        let before = original.stored_length()?;
        let after = compact.samples.data().len();
        // Images that are hardly smaller would only lose quality.
        if after > before.saturating_sub(before / 10) {
            return Ok(());
        }
        let replaced = original.replaced_by(compact, self.document);
        self.document.assets.objects.replace(id, replaced);
        report.images = report.images.saturating_add(1);
        report.image_bytes_before = report.image_bytes_before.saturating_add(before);
        report.image_bytes_after = report.image_bytes_after.saturating_add(after);
        Ok(())
    }
}

impl ReplacedImage {
    /// The side of the blocks of pixels that can become one, so that the image still has
    /// `resolution` pixels per inch when it is drawn as large as `drawn`.
    fn reduction_factor(&self, drawn: Size, resolution: f32) -> usize {
        let size = self.image.size();
        let (Some(width), Some(height)) = (size.width().to_f32(), size.height().to_f32()) else {
            return 1;
        };
        let needed = |length: f32| length / POINTS_PER_INCH * resolution;
        let factor = (width / needed(drawn.width)).min(height / needed(drawn.height));
        if !factor.is_finite() {
            return 1;
        }
        factor.to_usize().unwrap_or(1).max(1)
    }

    /// The bytes that the data takes in a file.
    ///
    /// # Errors
    /// Fails when it cannot be compressed.
    fn stored_length(&self) -> WriteResult<usize> {
        let data = self.stream.raw_data();
        if !self.stream.filters_applied() {
            return Ok(data.len());
        }
        let compressed = Filter::FlateDecode.encode(data, CompressionLevel::Smallest)?;
        Ok(compressed.len().min(data.len()))
    }

    /// The image with the samples of `compact` instead.
    fn replaced_by(self, compact: CompactImage, document: &mut EditedDocument) -> ObjectVariant {
        let mut entries = self.stream.dictionary;
        for key in STORAGE_ENTRIES {
            entries.take(key);
        }
        if compact.converted.is_some() {
            entries.take(b"Decode");
        }
        let mut entries = DictionaryEncoder::extending(entries, &mut document.assets.objects);
        for (key, side) in [
            (b"Width".as_slice(), compact.size.width()),
            (b"Height", compact.size.height()),
        ] {
            entries.object(key, integer(side));
        }
        entries.object(b"BitsPerComponent", ObjectVariant::Integer(8));
        if let Some(color) = compact.converted {
            entries.name(b"ColorSpace", color.name());
        }
        match compact.samples {
            CompactSamples::Jpeg(data) => entries.finish_encoded_stream(b"DCTDecode", data),
            CompactSamples::Png { data, components } => {
                let parameters = Dictionary::from_entries([
                    (b"Predictor", ObjectVariant::Integer(15)),
                    (b"Colors", integer(components)),
                    (b"BitsPerComponent", ObjectVariant::Integer(8)),
                    (b"Columns", integer(compact.size.width())),
                ]);
                entries.object(b"DecodeParms", ObjectVariant::Dictionary(parameters));
                entries.finish_encoded_stream(b"FlateDecode", data)
            }
        }
    }
}

/// A count or length of pixels as an object.
fn integer(count: usize) -> ObjectVariant {
    ObjectVariant::Integer(i64::try_from(count).unwrap_or(i64::MAX))
}

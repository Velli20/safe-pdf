//! Images with overwritten pixels.

use bytes::Bytes;
use num_traits::ToPrimitive;
use pdf_graphics::{ConvexArea, quad::Quad, rect::Rect, transform::Transform};
use pdf_image::{OverwrittenImage, PdfImage};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    stream::StreamObject,
};

use crate::{
    edited_document::EditedDocument, redaction_findings::RedactionFindings,
    redaction_uses::ContentUse,
};

/// The entries that describe how the data of an image was stored, or have copies of it.
const DROPPED_ENTRIES: [&[u8]; 9] = [
    b"Filter",
    b"DecodeParms",
    b"Length",
    b"Alternates",
    b"Metadata",
    b"OPI",
    b"SMaskInData",
    b"StructParent",
    b"Measure",
];

/// An image drawn by a content stream, to overwrite some pixels of.
pub(crate) struct ImageOverwriter<'a> {
    /// The document, which gets the new images.
    pub(crate) document: &'a mut EditedDocument,
    /// The areas to overwrite, in the unit square that images are drawn in.
    pub(crate) areas: Vec<ConvexArea>,
    /// What was found, which gets the data of the originals.
    pub(crate) findings: &'a mut RedactionFindings,
}

/// The areas of `areas` in the unit square of an image that `transform` maps to the page. `None`
/// when it maps it to no area.
pub(crate) fn areas_in_image(
    areas: &[ConvexArea],
    transform: &Transform,
) -> Option<Vec<ConvexArea>> {
    let to_image = transform.try_inverse().ok()?;
    areas
        .iter()
        .map(|area| ConvexArea::new(&quad_of(area)?.transformed(&to_image)))
        .collect()
}

/// The areas of `areas`, which are in the unit square of an image, in its pixels.
pub(crate) fn areas_in_pixels(areas: &[ConvexArea], size: &Rect<usize>) -> Option<Vec<ConvexArea>> {
    let (width, height) = (size.width().to_f32()?, size.height().to_f32()?);
    // The first row of pixels is at the top of the unit square.
    let to_pixels = Transform::from_row(width, 0.0, 0.0, -height, 0.0, height);
    areas
        .iter()
        .map(|area| ConvexArea::new(&quad_of(area)?.transformed(&to_pixels)))
        .collect()
}

/// The corners of `area`.
fn quad_of(area: &ConvexArea) -> Option<Quad> {
    let corners = area.corners().try_into().ok()?;
    Some(Quad { corners })
}

impl ImageOverwriter<'_> {
    /// Adds a copy of the image `id` with zeros for the pixels in the areas, in it and in its
    /// masks.
    ///
    /// # Errors
    /// Fails with the reason when the image or a mask cannot be decoded or encoded.
    pub(crate) fn overwrite(&mut self, id: ObjectId) -> Result<ObjectId, String> {
        self.overwrite_stream(id, true)
    }

    /// Does so for an image, or for a mask, which has none itself.
    fn overwrite_stream(&mut self, id: ObjectId, has_masks: bool) -> Result<ObjectId, String> {
        let reader = self.document.reader();
        let stream: StreamObject = reader
            .read_indirect(id)
            .map_err(|error| error.to_string())?;
        let image: PdfImage = reader
            .read_indirect(id)
            .map_err(|error| error.to_string())?;
        let is_stencil: bool = reader
            .lenient(&stream.dictionary, b"ImageMask")
            .unwrap_or(false);
        drop(reader);

        let areas =
            areas_in_pixels(&self.areas, &image.size()).ok_or("an area has no extent in it")?;
        let overwritten = image.overwrite(&areas).map_err(|error| error.to_string())?;
        if is_stencil && overwritten.converted.is_some() {
            return Err("a stencil mask is stored in color".to_owned());
        }

        let mut entries = stream.dictionary;
        for key in DROPPED_ENTRIES {
            entries.take(key);
        }
        describe(&overwritten, is_stencil, &mut entries)?;
        if has_masks {
            for key in [b"SMask".as_slice(), b"Mask"] {
                if let Some(mask) = entries.reference(key) {
                    let mask = self.overwrite_stream(mask, false)?;
                    entries.insert(key, ObjectVariant::Reference(mask));
                }
            }
            self.add_opacity(&overwritten, &mut entries)?;
        }
        self.findings.uses.add(ContentUse {
            object: id,
            data: vec![stream.data.clone()],
            output: vec![overwritten.samples.clone()],
            is_image: true,
            is_covered: true,
        });
        self.findings.originals.push(stream.data);
        self.add(entries, overwritten.samples)
    }

    /// Makes the opacity that the image data stated a soft mask of its own.
    fn add_opacity(
        &mut self,
        image: &OverwrittenImage,
        entries: &mut Dictionary,
    ) -> Result<(), String> {
        let Some(opacity) = &image.opacity else {
            return Ok(());
        };
        if entries.get(b"SMask").is_some() {
            return Ok(());
        }
        let mut mask = Dictionary::from_entries([
            (b"Type", ObjectVariant::name_from_bytes(b"XObject")),
            (b"Subtype", ObjectVariant::name_from_bytes(b"Image")),
            (b"ColorSpace", ObjectVariant::name_from_bytes(b"DeviceGray")),
            (b"BitsPerComponent", ObjectVariant::Integer(8)),
        ]);
        describe_size(&image.size, &mut mask)?;
        let mask = self.add(mask, opacity.clone())?;
        entries.insert(b"SMask", ObjectVariant::Reference(mask));
        Ok(())
    }

    /// Adds the stream of `data` with `entries`.
    fn add(&mut self, entries: Dictionary, data: Bytes) -> Result<ObjectId, String> {
        let objects = &mut self.document.assets.objects;
        let id = objects.allocate().map_err(|error| error.to_string())?;
        let stream = StreamObject::new(id.number, id.generation, entries, data);
        objects.replace(id, ObjectVariant::Stream(stream));
        Ok(id)
    }
}

/// Makes `entries` describe the samples of `image`.
fn describe(
    image: &OverwrittenImage,
    is_stencil: bool,
    entries: &mut Dictionary,
) -> Result<(), String> {
    describe_size(&image.size, entries)?;
    if !is_stencil {
        let bits = i64::try_from(image.bits_per_component).map_err(|error| error.to_string())?;
        entries.insert(b"BitsPerComponent", ObjectVariant::Integer(bits));
    }
    if let Some(color) = image.converted {
        entries.insert(b"ColorSpace", ObjectVariant::name_from_bytes(color.name()));
        entries.take(b"Decode");
        // The colors it names are not those of the samples any more.
        if entries.reference(b"Mask").is_none() {
            entries.take(b"Mask");
        }
    }
    Ok(())
}

/// Makes `entries` state `size`.
fn describe_size(size: &Rect<usize>, entries: &mut Dictionary) -> Result<(), String> {
    for (key, side) in [
        (b"Width".as_slice(), size.width()),
        (b"Height", size.height()),
    ] {
        let side = i64::try_from(side).map_err(|error| error.to_string())?;
        entries.insert(key, ObjectVariant::Integer(side));
    }
    Ok(())
}

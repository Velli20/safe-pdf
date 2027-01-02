//! Font programs prepared for shaping, measuring and embedding.

use std::collections::BTreeMap;

use bytes::Bytes;
use num_traits::ToPrimitive;
use pdf_font::{FontProgramFormat, FontSource, FontTraits, GlyphId};
use pdf_font_subset::{FontOutlines, FontSubset, FontSubsetError, SubsetSource};
use pdf_graphics::point::Point;
use read_fonts::{
    FontRef, ReadError, TableProvider,
    ps::cff::{CffFontRef, charset::Charset},
    tables::name::Name,
    types::{NameId, Tag},
};
use rustybuzz::{BufferFlags, Direction, UnicodeBuffer};
use self_cell::self_cell;

use crate::{
    error::{FontEmbeddingError, FontEmbeddingResult},
    shaped_text::ShapedGlyph,
};

/// Tag of the table that holds a CFF program.
const CFF: Tag = Tag::new(b"CFF ");
/// Units per em of PDF glyph widths and text adjustments.
pub const GLYPH_SPACE_UNITS: f32 = 1000.0;
/// The `OS/2` embedding permissions, which exclude each other.
const FS_TYPE_PERMISSIONS: u16 = 0x000F;
/// The permission of fonts that must not be embedded.
const FS_TYPE_RESTRICTED: u16 = 0x0002;
/// Set when the whole program must be embedded.
const FS_TYPE_NO_SUBSETTING: u16 = 0x0100;
/// Set when only bitmaps, not outlines, may be embedded.
const FS_TYPE_BITMAPS_ONLY: u16 = 0x0200;
/// The name of a font whose program has none.
const UNNAMED: &str = "Unnamed";

/// Parsed views of a font program.
pub(crate) struct FontProgramRef<'a> {
    /// The tables.
    pub(crate) tables: FontRef<'a>,
    /// The outlines.
    pub(crate) outlines: FontOutlines<'a>,
    /// The program as the shaper reads it.
    shaper: rustybuzz::Face<'a>,
    /// The CID of each glyph, for a program that viewers look up by CID.
    cids: Option<Charset<'a>>,
}

impl<'a> FontProgramRef<'a> {
    /// Parses the face at `face_index` of an OpenType file.
    fn parse(data: &'a [u8], face_index: u32) -> FontEmbeddingResult<Self> {
        let malformed = |error: ReadError| FontEmbeddingError::MalformedFont(error.to_string());
        let tables = FontRef::from_index(data, face_index).map_err(malformed)?;
        let outlines = if let Some(cff) = tables.table_data(CFF) {
            CffFontRef::new_cff(cff.as_bytes(), 0, None)
                .map(FontOutlines::Cff)
                .map_err(|error| FontEmbeddingError::MalformedFont(error.to_string()))?
        } else if tables.glyf().is_ok() {
            FontOutlines::Glyf
        } else {
            return Err(FontEmbeddingError::UnsupportedFont(
                "it has no usable outlines",
            ));
        };
        let cids = match &outlines {
            FontOutlines::Cff(cff) if cff.is_cid() => cff.charset(),
            _ => None,
        };
        let shaper = rustybuzz::Face::from_slice(data, face_index).ok_or_else(|| {
            FontEmbeddingError::MalformedFont("its tables cannot be read".to_owned())
        })?;
        Ok(Self {
            tables,
            outlines,
            shaper,
            cids,
        })
    }

    /// The restrictions its license bits put on embedding; none when it does not say.
    fn embedding_restrictions(&self) -> u16 {
        self.tables.os2().map_or(0, |os2| os2.fs_type())
    }
}

self_cell!(
    /// Keeps the bytes of a font program together with the views that borrow them.
    struct FontProgramCell {
        owner: Bytes,

        #[covariant]
        dependent: FontProgramRef,
    }
);

/// How far a line of text reaches from its baseline, in user space units.
#[derive(Debug, Clone, Copy)]
pub struct LineExtents {
    /// The distance to the top of the line.
    pub ascent: f32,
    /// The distance to the bottom of the line.
    pub descent: f32,
}

impl LineExtents {
    /// The height of the line.
    pub fn height(self) -> f32 {
        self.ascent + self.descent
    }
}

/// A font program that can be embedded.
///
/// Its glyph identifiers are glyph indices, also for programs keyed by CID.
pub struct FontProgram {
    /// The bytes and their parsed views.
    cell: FontProgramCell,
    /// The PostScript name.
    name: String,
    /// Thousandths of an em per design unit.
    scale: f32,
    /// The index of the face in its file.
    face_index: u32,
}

impl FontProgram {
    /// Loads the program of `source`.
    ///
    /// # Errors
    /// Fails when the program is malformed, is not an OpenType file, or its license bits
    /// forbid embedding.
    pub(crate) fn load(source: FontSource) -> FontEmbeddingResult<Self> {
        let FontSource::Memory {
            data,
            format,
            face_index,
        } = source
        else {
            return Err(FontEmbeddingError::UnsupportedFont(
                "its program is not in memory",
            ));
        };
        if matches!(
            format,
            FontProgramFormat::Type1
                | FontProgramFormat::Cff
                | FontProgramFormat::CidCff
                | FontProgramFormat::Type3
        ) {
            return Err(FontEmbeddingError::UnsupportedFont(
                "it is not an OpenType file",
            ));
        }
        let cell = FontProgramCell::try_new(data, |data| FontProgramRef::parse(data, face_index))?;
        let program = cell.borrow_dependent();

        let restrictions = program.embedding_restrictions();
        if restrictions & FS_TYPE_PERMISSIONS == FS_TYPE_RESTRICTED
            || restrictions & FS_TYPE_BITMAPS_ONLY != 0
        {
            return Err(FontEmbeddingError::EmbeddingForbidden);
        }
        let units_per_em = u16::try_from(program.shaper.units_per_em())
            .ok()
            .filter(|units| *units > 0)
            .ok_or_else(|| {
                FontEmbeddingError::MalformedFont("it has no units per em".to_owned())
            })?;
        let name = program
            .tables
            .name()
            .ok()
            .and_then(|names| postscript_name(&names))
            .unwrap_or_else(|| UNNAMED.to_owned());
        Ok(Self {
            name,
            scale: GLYPH_SPACE_UNITS / f32::from(units_per_em),
            cell,
            face_index,
        })
    }

    /// The look of the font.
    #[must_use]
    pub fn traits(&self) -> Option<FontTraits> {
        let data = self.cell.borrow_owner().clone();
        FontTraits::of_program(&FontSource::from_file(data, self.face_index))
    }

    /// Whether this is the program of `source`.
    pub(crate) fn is_from(&self, source: &FontSource) -> bool {
        match source {
            FontSource::Memory {
                data, face_index, ..
            } => self.face_index == *face_index && self.cell.borrow_owner() == data,
            _ => false,
        }
    }

    /// Whether this is the same program as `other`.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.face_index == other.face_index && self.cell.borrow_owner() == other.cell.borrow_owner()
    }

    /// The parsed program.
    pub(crate) fn parsed(&self) -> &FontProgramRef<'_> {
        self.cell.borrow_dependent()
    }

    /// The program to embed when the glyphs in `codes` are used: only those, or all when the
    /// license forbids leaving glyphs out.
    ///
    /// # Errors
    /// Fails when the program is malformed.
    pub(crate) fn subset(
        &self,
        codes: &BTreeMap<read_fonts::types::GlyphId, u16>,
    ) -> Result<FontSubset, FontSubsetError> {
        let program = self.parsed();
        let source = SubsetSource {
            tables: &program.tables,
            outlines: &program.outlines,
            name: &self.name,
        };
        if program.embedding_restrictions() & FS_TYPE_NO_SUBSETTING != 0 {
            return Ok(source.whole());
        }
        source.subset(codes)
    }

    /// Converts design units to thousandths of an em.
    pub(crate) fn to_glyph_space(&self, design_units: impl Into<f32>) -> f32 {
        design_units.into() * self.scale
    }

    /// The advance of `glyph` in thousandths of an em.
    pub fn advance(&self, glyph: GlyphId) -> f32 {
        let advance = self
            .parsed()
            .tables
            .hmtx()
            .ok()
            .and_then(|metrics| metrics.advance(glyph.0.into()));
        self.to_glyph_space(advance.unwrap_or_default())
    }

    /// The extents of a line of text at `size`, above and below its baseline.
    ///
    /// # Errors
    /// Fails when the program has no horizontal metrics.
    pub fn line_extents(&self, size: f32) -> FontEmbeddingResult<LineExtents> {
        let metrics = self
            .parsed()
            .tables
            .hhea()
            .map_err(|error| FontEmbeddingError::MalformedFont(error.to_string()))?;
        let scale = size / GLYPH_SPACE_UNITS;
        Ok(LineExtents {
            ascent: self.to_glyph_space(metrics.ascender().to_i16()) * scale,
            descent: -self.to_glyph_space(metrics.descender().to_i16()) * scale,
        })
    }

    /// The code that shows `glyph`: its index, or its CID in a program keyed by CID, where
    /// viewers look codes up in the program's charset.
    ///
    /// # Errors
    /// Fails when the program has no such glyph.
    pub fn code(&self, glyph: GlyphId) -> FontEmbeddingResult<u16> {
        match &self.parsed().cids {
            Some(cids) => cids.string_id(glyph.0.into()).ok().map(|cid| cid.to_u16()),
            None => u16::try_from(glyph.0).ok(),
        }
        .ok_or_else(|| FontEmbeddingError::MalformedFont(format!("it has no glyph {}", glyph.0)))
    }

    /// The glyph `character` has on its own, without shaping.
    pub(crate) fn nominal_glyph(&self, character: char) -> Option<GlyphId> {
        self.parsed()
            .shaper
            .glyph_index(character)
            .map(|glyph| GlyphId(u32::from(glyph.0)))
    }

    /// Shapes `text`, which runs in one direction, at `size`. Its script decides the direction
    /// when there is no `direction`. The glyphs are in visual order. For text from top to bottom,
    /// they get their vertical forms, and the advances are the distances down.
    pub(crate) fn shape(
        &self,
        size: f32,
        text: &str,
        direction: Option<Direction>,
    ) -> FontEmbeddingResult<Vec<ShapedGlyph>> {
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        if let Some(direction) = direction {
            buffer.set_direction(direction);
        }
        // Characters without an appearance would otherwise become spaces of no width.
        buffer.set_flags(BufferFlags::REMOVE_DEFAULT_IGNORABLES);
        let shaped = rustybuzz::shape(&self.parsed().shaper, &[], buffer);

        let clusters = shaped
            .glyph_infos()
            .iter()
            .map(|glyph| usize::try_from(glyph.cluster))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| FontEmbeddingError::TextTooLong)?;
        let mut starts = clusters.clone();
        starts.sort_unstable();
        starts.dedup();
        let user_space = |design_units: i32| {
            self.to_glyph_space(design_units.to_f32().unwrap_or_default()) * size
                / GLYPH_SPACE_UNITS
        };
        let glyphs = shaped
            .glyph_infos()
            .iter()
            .zip(shaped.glyph_positions())
            .zip(clusters)
            .map(|((glyph, position), start)| {
                let next = starts.partition_point(|other| *other <= start);
                ShapedGlyph {
                    glyph: GlyphId(glyph.glyph_id),
                    cluster: start..starts.get(next).copied().unwrap_or(text.len()),
                    advance: user_space(position.x_advance.saturating_sub(position.y_advance)),
                    offset: Point::new(
                        user_space(position.x_offset),
                        user_space(position.y_offset),
                    ),
                }
            })
            .collect();
        Ok(glyphs)
    }
}

/// The PostScript name in `names`, without the characters a PostScript name cannot have.
fn postscript_name(names: &Name<'_>) -> Option<String> {
    names
        .name_record()
        .iter()
        .filter(|record| record.name_id() == NameId::POSTSCRIPT_NAME)
        .filter_map(|record| record.string(names.string_data()).ok())
        .map(|name| {
            name.chars()
                .filter(|character| {
                    character.is_ascii_graphic() && !"[](){}<>/%".contains(*character)
                })
                .collect::<String>()
        })
        .find(|name| !name.is_empty())
}

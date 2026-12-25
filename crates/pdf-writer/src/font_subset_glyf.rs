//! Reduction of TrueType outlines.

use std::collections::BTreeSet;

use read_fonts::{
    FontRef, ReadError, TableProvider,
    tables::{
        glyf::{Glyf, Glyph},
        loca::Loca,
    },
    types::{GlyphId, Tag},
};
use write_fonts::{
    BuilderError, FontBuilder,
    from_obj::ToOwnedTable,
    tables::{
        head::Head,
        loca::{Loca as LocaTable, LocaFormat},
    },
};

use crate::{
    error::{WriteError, WriteResult},
    glyph_usage::GlyphUsage,
};

/// Tag of the table that holds the outlines.
const GLYF: Tag = Tag::new(b"glyf");
/// The other tables viewers need to draw glyphs by index, which are kept as they are.
const KEPT_TABLES: [Tag; 6] = [
    Tag::new(b"cvt "),
    Tag::new(b"fpgm"),
    Tag::new(b"hhea"),
    Tag::new(b"hmtx"),
    Tag::new(b"maxp"),
    Tag::new(b"prep"),
];
/// The alignment of outlines in the `glyf` table.
const GLYPH_ALIGNMENT: usize = 4;

/// Removes the outlines a document does not use.
pub(crate) struct GlyfSubsetter<'a> {
    /// The program.
    font: &'a FontRef<'a>,
    /// Its outlines.
    glyf: Glyf<'a>,
    /// Where each glyph's outline is.
    loca: Loca<'a>,
}

impl<'a> GlyfSubsetter<'a> {
    /// Reads the outline tables of `font`.
    pub(crate) fn new(font: &'a FontRef<'a>) -> WriteResult<Self> {
        let malformed = |error: ReadError| WriteError::MalformedFont(error.to_string());
        Ok(Self {
            font,
            glyf: font.glyf().map_err(malformed)?,
            loca: font.loca(None).map_err(malformed)?,
        })
    }

    /// The program with only the outlines of `usage`. The others are left empty.
    pub(crate) fn subset(&self, usage: &GlyphUsage) -> WriteResult<Vec<u8>> {
        let kept = self.with_components(usage);
        let mut outlines = Vec::new();
        let mut offsets = vec![0];
        for index in 0..self.loca.len() {
            if kept.contains(&GlyphId::new(u32::try_from(index)?)) {
                outlines.extend_from_slice(self.outline(index)?);
                outlines.resize(outlines.len().next_multiple_of(GLYPH_ALIGNMENT), 0);
            }
            offsets.push(u32::try_from(outlines.len())?);
        }
        self.build(outlines, &LocaTable::new(offsets))
            .map_err(|error| WriteError::MalformedFont(error.to_string()))
    }

    /// The glyphs in `usage`, `.notdef` and, recursively, the components of both.
    fn with_components(&self, usage: &GlyphUsage) -> BTreeSet<GlyphId> {
        let mut kept = BTreeSet::new();
        let mut pending = vec![GlyphId::NOTDEF];
        pending.extend(usage.glyphs.keys().map(|glyph| GlyphId::new(glyph.0)));
        while let Some(glyph) = pending.pop() {
            if kept.insert(glyph)
                && let Ok(Some(Glyph::Composite(composite))) = self.loca.get_glyf(glyph, &self.glyf)
            {
                let components = composite.component_glyphs_and_flags();
                pending.extend(components.map(|(component, _)| GlyphId::from(component)));
            }
        }
        kept
    }

    /// The outline of the glyph at `index`.
    fn outline(&self, index: usize) -> WriteResult<&'a [u8]> {
        let offset = |index| {
            let offset = self.loca.get_raw(index)?;
            usize::try_from(offset).ok()
        };
        offset(index)
            .zip(offset(index.saturating_add(1)))
            .and_then(|(start, end)| self.glyf.offset_data().as_bytes().get(start..end))
            .ok_or_else(|| WriteError::MalformedFont(format!("glyph {index} is out of bounds")))
    }

    /// Assembles the program around the new outlines.
    fn build(&self, outlines: Vec<u8>, loca: &LocaTable) -> Result<Vec<u8>, BuilderError> {
        let head = self.font.head().map(|head| head.to_owned_table());
        let head = Head {
            index_to_loc_format: match loca.format() {
                LocaFormat::Short => 0,
                LocaFormat::Long => 1,
            },
            ..head.unwrap_or_default()
        };
        let mut builder = FontBuilder::new();
        builder
            .add_table(&head)?
            .add_table(loca)?
            .add_raw(GLYF, outlines);
        for tag in KEPT_TABLES {
            if let Some(data) = self.font.table_data(tag) {
                builder.add_raw(tag, data.as_bytes());
            }
        }
        Ok(builder.build())
    }
}

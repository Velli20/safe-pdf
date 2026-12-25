//! Reduction of TrueType outlines.

use std::collections::BTreeSet;

use read_fonts::{
    FontRef, TableProvider,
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

use crate::font_subset_error::FontSubsetError;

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
    pub(crate) fn new(font: &'a FontRef<'a>) -> Result<Self, FontSubsetError> {
        Ok(Self {
            font,
            glyf: font.glyf()?,
            loca: font.loca(None)?,
        })
    }

    /// The program with only the outlines of `used` glyphs and those they are composed of. The others are left empty.
    pub(crate) fn subset(
        &self,
        used: impl Iterator<Item = GlyphId>,
    ) -> Result<Vec<u8>, FontSubsetError> {
        let kept = self.with_components(used);
        let mut outlines = Vec::new();
        let mut offsets = vec![0];
        for index in 0..self.loca.len() {
            let glyph = GlyphId::new(u32::try_from(index)?);
            if kept.contains(&glyph) {
                let outline = self
                    .outline(index)
                    .ok_or(FontSubsetError::OutlineOutOfBounds(glyph))?;
                outlines.extend_from_slice(outline);
                outlines.resize(outlines.len().next_multiple_of(GLYPH_ALIGNMENT), 0);
            }
            offsets.push(u32::try_from(outlines.len())?);
        }
        Ok(self.build(outlines, &LocaTable::new(offsets))?)
    }

    /// The `used` glyphs, `.notdef` and, recursively, the components of both.
    fn with_components(&self, used: impl Iterator<Item = GlyphId>) -> BTreeSet<GlyphId> {
        let mut kept = BTreeSet::new();
        let mut pending = vec![GlyphId::NOTDEF];
        pending.extend(used);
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

    /// The outline of the glyph at `index`, or `None` when it is out of bounds.
    fn outline(&self, index: usize) -> Option<&'a [u8]> {
        let offset = |index| {
            let offset = self.loca.get_raw(index)?;
            usize::try_from(offset).ok()
        };
        offset(index)
            .zip(offset(index.saturating_add(1)))
            .and_then(|(start, end)| self.glyf.offset_data().as_bytes().get(start..end))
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

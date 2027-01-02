//! What tells how similar two fonts look.

use read_fonts::{
    FontRef, TableProvider,
    tables::{
        head::MacStyle,
        name::{Name, NameRecord},
        os2::SelectionFlags,
    },
    types::{Fixed, NameId},
};

use crate::{
    FontWeight, Standard14Font,
    flags::FontFlags,
    font::FontSource,
    font_name::{FontName, without_subset_prefix},
    metric_family::MetricFamily,
    pdf::PdfFontDescriptor,
    pdf_font_spec::PdfFontSpec,
    standard14::GenericFontFamily,
};

/// The weight of ordinary text.
const REGULAR_WEIGHT: u16 = 400;
/// The weight of bold text.
const BOLD_WEIGHT: u16 = 700;
/// The lightest weight that is heavier than that of bold text.
const LIGHTEST_HEAVY: u16 = 800;
/// The lightest weight that stands out from ordinary text.
const LIGHTEST_BOLD: u16 = 600;

/// The weights that names state. Words come before those they contain.
const WEIGHT_WORDS: [(&str, u16); 15] = [
    ("extralight", 200),
    ("ultralight", 200),
    ("semilight", 350),
    ("demilight", 350),
    ("light", 300),
    ("thin", 100),
    ("medium", 500),
    ("semibold", LIGHTEST_BOLD),
    ("demibold", LIGHTEST_BOLD),
    ("extrabold", 800),
    ("ultrabold", 800),
    ("bold", BOLD_WEIGHT),
    ("demi", LIGHTEST_BOLD),
    ("black", 900),
    ("heavy", 900),
];
/// The widths that names state. Words come before those they contain.
const STRETCH_WORDS: [(&str, FontStretch); 10] = [
    ("ultracondensed", FontStretch(1)),
    ("extracondensed", FontStretch(2)),
    ("semicondensed", FontStretch(4)),
    ("condensed", FontStretch(3)),
    ("compressed", FontStretch(2)),
    ("narrow", FontStretch(3)),
    ("semiexpanded", FontStretch(6)),
    ("expanded", FontStretch(7)),
    ("extended", FontStretch(7)),
    ("cond", FontStretch(3)),
];

/// How wide a font is among those of its family, from 1 for the narrowest to 9.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FontStretch(pub(crate) u8);

impl FontStretch {
    /// The width of most fonts.
    pub(crate) const NORMAL: Self = Self(5);

    /// How many steps `other` is away.
    pub(crate) fn distance(self, other: Self) -> u8 {
        self.0.abs_diff(other.0)
    }
}

/// The properties by which a font is compared with others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontTraits {
    /// Its PostScript name, without the prefix of a subset.
    pub name: String,
    /// The name of its family, in small letters and digits only, without words for its style.
    pub family: String,
    /// The family whose widths it has, if it is a common one.
    pub(crate) metrics: Option<MetricFamily>,
    /// How heavy it is, from 100 for the thinnest to 900.
    pub(crate) weight: u16,
    /// How wide it is.
    pub(crate) stretch: FontStretch,
    /// Whether it is slanted.
    pub(crate) is_italic: bool,
    /// Whether it has serifs or characters of one width.
    pub(crate) kind: GenericFontFamily,
}

/// What a font name states.
struct NamedStyle {
    /// The name of the family.
    family: String,
    /// The weight.
    weight: Option<u16>,
    /// The width.
    stretch: Option<FontStretch>,
    /// Whether it states a slant.
    is_italic: bool,
}

impl NamedStyle {
    /// Takes the words for the style from `name`.
    fn read(mut name: FontName) -> Self {
        let is_italic = name.states_slant();
        let weight = WEIGHT_WORDS.iter().find(|(word, _)| name.states(word));
        let stretch = STRETCH_WORDS.iter().find(|(word, _)| name.states(word));
        // The weight can also come before the width.
        let weight = weight.or_else(|| WEIGHT_WORDS.iter().find(|(word, _)| name.states(word)));
        Self {
            weight: weight.map(|(_, weight)| *weight),
            stretch: stretch.map(|(_, stretch)| *stretch),
            is_italic,
            family: name.into_family(),
        }
    }
}

impl FontTraits {
    /// Whether it stands out from ordinary text by its weight.
    #[must_use]
    pub fn is_bold(&self) -> bool {
        self.weight >= LIGHTEST_BOLD
    }

    /// Whether it is bold, or not, as text in `weight` is.
    #[must_use]
    pub fn has_weight(&self, weight: FontWeight) -> bool {
        self.is_bold() == (weight == FontWeight::Bold)
    }

    /// Whether it is as wide as `other` is in its family, and neither is a heavier kind than bold
    /// that the other is not. Those have widths of their own.
    pub(crate) fn has_proportions_of(&self, other: &Self) -> bool {
        let is_heavy = |traits: &Self| traits.weight >= LIGHTEST_HEAVY;
        self.stretch == other.stretch && is_heavy(self) == is_heavy(other)
    }

    /// Whether it is of the same family as `other`, and as wide and slanted, in whatever weight.
    #[must_use]
    pub fn differs_at_most_in_weight(&self, other: &Self) -> bool {
        self.family == other.family
            && self.stretch == other.stretch
            && self.is_italic == other.is_italic
    }

    /// Whether it is slanted.
    #[must_use]
    pub fn is_italic(&self) -> bool {
        self.is_italic
    }

    /// The same in the weight `weight`.
    #[must_use]
    pub fn in_weight(self, weight: FontWeight) -> Self {
        let weight = match weight {
            FontWeight::Regular => REGULAR_WEIGHT,
            FontWeight::Bold => BOLD_WEIGHT,
        };
        Self { weight, ..self }
    }

    /// Reads those of the font that a document names `name` and describes by `descriptor`.
    fn described(name: &[u8], descriptor: &PdfFontDescriptor) -> Self {
        let style = NamedStyle::read(FontName::read(name));
        let metrics = MetricFamily::of(&style.family);
        let PdfFontDescriptor {
            flags,
            weight,
            stretch,
            ..
        } = *descriptor;
        let weight = style.weight.or(weight).unwrap_or(REGULAR_WEIGHT);
        Self {
            name: without_subset_prefix(&String::from_utf8_lossy(name)).to_owned(),
            weight: if flags.contains(FontFlags::FORCE_BOLD) {
                weight.max(BOLD_WEIGHT)
            } else {
                weight
            },
            stretch: style.stretch.or(stretch).unwrap_or(FontStretch::NORMAL),
            is_italic: style.is_italic || flags.contains(FontFlags::ITALIC),
            kind: metrics.map(MetricFamily::kind).unwrap_or_else(|| {
                if flags.contains(FontFlags::FIXED_PITCH) {
                    GenericFontFamily::Monospace
                } else if flags.contains(FontFlags::SERIF) {
                    GenericFontFamily::Serif
                } else {
                    GenericFontFamily::SansSerif
                }
            }),
            metrics,
            family: style.family,
        }
    }

    /// Reads those of the font program `source`; `None` when it is not an OpenType or TrueType
    /// file.
    #[must_use]
    pub fn of_program(source: &FontSource) -> Option<Self> {
        let FontSource::Memory {
            data, face_index, ..
        } = source
        else {
            return None;
        };
        let tables = FontRef::from_index(data, *face_index).ok()?;
        Some(FontTables(&tables).traits())
    }
}

impl From<Standard14Font> for FontTraits {
    fn from(font: Standard14Font) -> Self {
        let name = font.to_string();
        Self {
            kind: font.generic_family(),
            ..Self::described(name.as_bytes(), &PdfFontDescriptor::default())
        }
    }
}

impl MetricFamily {
    /// The kind of its fonts.
    fn kind(self) -> GenericFontFamily {
        match self {
            Self::Helvetica | Self::Calibri | Self::SegoeUi | Self::AvantGarde => {
                GenericFontFamily::SansSerif
            }
            Self::Courier => GenericFontFamily::Monospace,
            Self::Times
            | Self::Cambria
            | Self::Georgia
            | Self::Palatino
            | Self::CenturySchoolbook
            | Self::Bookman => GenericFontFamily::Serif,
        }
    }
}

impl PdfFontSpec {
    /// What the document says about the look of the font.
    #[must_use]
    pub fn traits(&self) -> FontTraits {
        match self {
            Self::Type0(font) => {
                FontTraits::described(&font.base_font, &font.descendant.descriptor)
            }
            Self::Simple(font) => FontTraits::described(&font.base_font, &font.descriptor),
            Self::Type3(font) => {
                FontTraits::described(&font.base_font, &PdfFontDescriptor::default())
            }
        }
    }
}

/// The tables of a font file that describe its look.
struct FontTables<'a>(&'a FontRef<'a>);

impl FontTables<'_> {
    /// Reads the traits, with those of ordinary text for what is missing.
    fn traits(&self) -> FontTraits {
        let Self(tables) = self;
        let names = tables.name().ok();
        let name_of = |id| names.as_ref().and_then(|names| names.english(id));
        let postscript = name_of(NameId::POSTSCRIPT_NAME).unwrap_or_default();
        let family = name_of(NameId::TYPOGRAPHIC_FAMILY_NAME);
        let family = family.or_else(|| name_of(NameId::FAMILY_NAME));
        let style = NamedStyle::read(match &family {
            Some(family) => FontName::of_family(family),
            None => FontName::read(postscript.as_bytes()),
        });
        // Only the full name can state the width of some fonts.
        let full = NamedStyle::read(FontName::read(postscript.as_bytes()));
        let stated = style.stretch.or(full.stretch);
        let metrics = MetricFamily::of(&style.family);
        FontTraits {
            name: if postscript.is_empty() {
                family.unwrap_or_default()
            } else {
                postscript
            },
            weight: self.weight().or(full.weight).unwrap_or(REGULAR_WEIGHT),
            stretch: self.stretch().or(stated).unwrap_or(FontStretch::NORMAL),
            is_italic: self.is_italic(),
            kind: metrics
                .map(MetricFamily::kind)
                .unwrap_or_else(|| self.kind(&style.family)),
            metrics,
            family: style.family,
        }
    }

    /// The weight, which some old fonts give in steps of one.
    fn weight(&self) -> Option<u16> {
        let os2 = self.0.os2().ok()?;
        let weight = match os2.us_weight_class() {
            0 => return None,
            step @ 1..=9 => step.saturating_mul(100),
            weight => weight,
        };
        // Some bold fonts state the weight of their family.
        let is_bold = os2.fs_selection().contains(SelectionFlags::BOLD);
        Some(if is_bold {
            weight.max(BOLD_WEIGHT)
        } else {
            weight
        })
    }

    /// The width, unless it is the normal one, which fonts often state wrongly.
    fn stretch(&self) -> Option<FontStretch> {
        let class = u8::try_from(self.0.os2().ok()?.us_width_class()).ok()?;
        let stretch = (1..=9).contains(&class).then_some(FontStretch(class));
        stretch.filter(|stretch| *stretch != FontStretch::NORMAL)
    }

    /// Whether it is slanted.
    fn is_italic(&self) -> bool {
        let slanted = SelectionFlags::ITALIC | SelectionFlags::OBLIQUE;
        let selection = self.0.os2().map(|os2| os2.fs_selection());
        if selection.is_ok_and(|selection| selection.intersects(slanted)) {
            return true;
        }
        let style = self.0.head().map(|head| head.mac_style());
        if style.is_ok_and(|style| style.contains(MacStyle::ITALIC)) {
            return true;
        }
        let angle = self.0.post().map(|post| post.italic_angle());
        angle.is_ok_and(|angle| angle != Fixed::ZERO)
    }

    /// Whether it has serifs or characters of one width, for the family `family`.
    fn kind(&self, family: &str) -> GenericFontFamily {
        /// The first number of a classification of Latin text fonts.
        const LATIN_TEXT: u8 = 2;
        if self.0.post().is_ok_and(|post| post.is_fixed_pitch() != 0) {
            return GenericFontFamily::Monospace;
        }
        if let Ok(os2) = self.0.os2()
            && let Some([LATIN_TEXT, serifs, ..]) = os2.panose_10().first_chunk::<10>()
        {
            match serifs {
                2..=10 => return GenericFontFamily::Serif,
                11..=15 => return GenericFontFamily::SansSerif,
                _ => {}
            }
        }
        if family.contains("serif") && !family.contains("sans") {
            GenericFontFamily::Serif
        } else {
            GenericFontFamily::SansSerif
        }
    }
}

/// Access to the names of a font in one language.
trait EnglishName {
    /// The name `id` in English, or else in the first language that can be read.
    fn english(&self, id: NameId) -> Option<String>;
}

impl EnglishName for Name<'_> {
    fn english(&self, id: NameId) -> Option<String> {
        /// American English on Windows, and English on the Macintosh.
        const LANGUAGES: [u16; 2] = [0x409, 0];
        let text = |record: &NameRecord| {
            let text = record.string(self.string_data()).ok()?.to_string();
            Some(text).filter(|text| !text.is_empty())
        };
        let records = self.name_record().iter();
        let readable = records.filter(|record| record.name_id() == id && text(record).is_some());
        let preferred = readable.min_by_key(|record| {
            let rank = LANGUAGES.iter().position(|id| *id == record.language_id());
            rank.unwrap_or(LANGUAGES.len())
        });
        preferred.and_then(text)
    }
}

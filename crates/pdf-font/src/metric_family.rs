//! Families of fonts whose characters have the same widths.

/// A common family, together with those made to replace it without moving text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MetricFamily {
    /// Helvetica and Arial.
    Helvetica,
    /// Times and Times New Roman.
    Times,
    /// Courier and Courier New.
    Courier,
    /// Calibri.
    Calibri,
    /// Cambria.
    Cambria,
    /// Georgia.
    Georgia,
    /// Segoe UI.
    SegoeUi,
    /// Palatino.
    Palatino,
    /// New Century Schoolbook.
    CenturySchoolbook,
    /// ITC Bookman.
    Bookman,
    /// ITC Avant Garde Gothic.
    AvantGarde,
}

impl MetricFamily {
    /// The one that the family `name` belongs to, which is in small letters and digits only.
    pub(crate) fn of(name: &str) -> Option<Self> {
        Some(match name {
            "helvetica" | "helveticaltstd" | "arial" | "arimo" | "liberationsans"
            | "nimbussans" | "nimbussansl" | "texgyreheros" | "freesans" | "albany" => {
                Self::Helvetica
            }
            "times" | "timesltstd" | "timesnewroman" | "tinos" | "liberationserif"
            | "nimbusroman" | "nimbusromanno9l" | "nimbusromno9l" | "texgyretermes"
            | "freeserif" | "thorndale" => Self::Times,
            "courier" | "courierstd" | "couriernew" | "cousine" | "liberationmono"
            | "nimbusmono" | "nimbusmonol" | "texgyrecursor" | "freemono" | "cumberland" => {
                Self::Courier
            }
            "calibri" | "carlito" => Self::Calibri,
            "cambria" | "caladea" => Self::Cambria,
            "georgia" | "gelasio" => Self::Georgia,
            "segoeui" | "selawik" => Self::SegoeUi,
            "palatino" | "palatinolinotype" | "texgyrepagella" | "urwpalladiol" | "p052" => {
                Self::Palatino
            }
            "newcenturyschlbk" | "centuryschoolbookl" | "texgyreschola" | "c059" => {
                Self::CenturySchoolbook
            }
            "bookman" | "itcbookman" | "urwbookman" | "urwbookmanl" | "texgyrebonum" => {
                Self::Bookman
            }
            "avantgarde"
            | "itcavantgardegothic"
            | "urwgothic"
            | "urwgothicl"
            | "texgyreadventor" => Self::AvantGarde,
            _ => return None,
        })
    }
}

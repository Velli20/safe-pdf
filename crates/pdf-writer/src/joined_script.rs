//! Scripts whose letters change their form with the ones next to them.

use unicode_bidi::{BidiClass, bidi_class};
use unicode_script::{Script, UnicodeScript};

/// How the form of a character depends on others.
pub(crate) trait ContextualForm {
    /// Whether it takes another form within a word than on its own, or is a mark on such a letter.
    /// Only fonts that text can be shaped with show it.
    fn joins_neighbors(self) -> bool;

    /// Whether a font shows it with the glyph that its encoding gives it, also in text from right
    /// to left.
    fn has_one_form(self) -> bool;
}

impl ContextualForm for char {
    fn joins_neighbors(self) -> bool {
        let joins = matches!(
            self.script(),
            Script::Arabic
                | Script::Syriac
                | Script::Nko
                | Script::Mandaic
                | Script::Mongolian
                | Script::Phags_Pa
                | Script::Manichaean
                | Script::Psalter_Pahlavi
                | Script::Adlam
                | Script::Hanifi_Rohingya
                | Script::Sogdian
        );
        let is_arabic_mark = matches!(self, '\u{64B}'..='\u{655}' | '\u{670}' | '\u{200D}');
        (joins && !self.is_numeric()) || is_arabic_mark
    }

    fn has_one_form(self) -> bool {
        // The place of Hebrew points depends on their letter.
        let is_point = self.script() == Script::Hebrew && bidi_class(self) == BidiClass::NSM;
        !self.joins_neighbors() && !is_point
    }
}

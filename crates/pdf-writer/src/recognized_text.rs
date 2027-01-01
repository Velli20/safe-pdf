//! Text that was recognized on the image of a page.

use pdf_graphics::{Size, quad::Quad};
use unicode_script::{Script, UnicodeScript};

/// The text that an OCR engine found on the image of a page, for
/// [`DocumentEditor::add_recognized_text`](crate::DocumentEditor::add_recognized_text).
#[derive(Debug, Clone, PartialEq)]
pub struct RecognizedText {
    /// The size of the image, which shows the whole page as it is displayed. Positions on it are in
    /// the same unit from its top left corner, with `y` pointing down.
    pub image_size: Size,
    /// The lines in the order they are read.
    pub lines: Vec<RecognizedLine>,
}

/// Words that stand on one line. They get the same height and baseline.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecognizedLine {
    /// The words in the order they are read, also when that is from right to left.
    pub words: Vec<RecognizedWord>,
}

/// A word, or another piece of text, such as a single Chinese character.
#[derive(Debug, Clone, PartialEq)]
pub struct RecognizedWord {
    /// The text in the order it is read.
    pub text: String,
    /// The area on the image. The first two corners are the top left and top right one of the text
    /// when it is held upright, whatever its script. So they are the left corners for a line that is
    /// turned a quarter counterclockwise, and the right corners for one of vertical text, which is
    /// selected like a line turned clockwise.
    pub area: Quad,
    /// Whether a space divides it from the next word of the line.
    pub is_followed_by_space: bool,
}

impl RecognizedWord {
    /// The word `text` in `area`, which can be a rectangle with its top above its bottom. A space
    /// follows unless the script of its last letter is written without spaces.
    #[must_use]
    pub fn new(text: impl Into<String>, area: impl Into<Quad>) -> Self {
        let text = text.into();
        let last = text.chars().next_back();
        Self {
            is_followed_by_space: !last.is_some_and(is_written_without_spaces),
            text,
            area: area.into(),
        }
    }
}

/// Whether no space divides words after `character`.
fn is_written_without_spaces(character: char) -> bool {
    // Punctuation is shared by scripts. These blocks hold that of Chinese and Japanese.
    if matches!(character, '\u{3000}'..='\u{303F}' | '\u{FF00}'..='\u{FF65}') {
        return true;
    }
    matches!(
        character.script(),
        Script::Han
            | Script::Hiragana
            | Script::Katakana
            | Script::Bopomofo
            | Script::Yi
            | Script::Thai
            | Script::Lao
            | Script::Khmer
            | Script::Myanmar
            | Script::Tibetan
    )
}

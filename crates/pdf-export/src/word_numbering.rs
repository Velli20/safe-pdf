//! Numbering of lists in Word files.

use std::fmt::Write;

use crate::{
    document_block::ListItem,
    list_label::{LabelPunctuation, LabelStyle, ListLabel},
    word_parts::{NAMESPACES, XML_DECLARATION},
};

/// The distance that each level is farther in, in twentieths of a point.
const INDENT: usize = 360;

/// The lists of a document, each with how its levels are numbered.
#[derive(Default)]
pub(crate) struct WordNumbering {
    /// The first label of each level, for each list.
    lists: Vec<Vec<Option<ListLabel>>>,
    /// The label that Word gives the next item of each level of the last list.
    next: Vec<Option<ListLabel>>,
}

impl WordNumbering {
    /// Starts a new list.
    pub(crate) fn start_list(&mut self) {
        self.lists.push(Vec::new());
        self.next.clear();
    }

    /// Adds `item` to the last list, and returns the number of the list that it is then in. That is
    /// a new one when its label does not continue those before.
    pub(crate) fn add(&mut self, item: &ListItem) -> usize {
        // An outer item restarts the levels in it.
        self.next.truncate(item.level.saturating_add(1));
        self.next.resize(item.level.saturating_add(1), None);
        let expected = self.next.get(item.level).copied().flatten();
        let first = self
            .lists
            .last()
            .and_then(|list| list.get(item.level).copied().flatten());
        if expected.or(first).is_some_and(|label| label != item.label) || self.lists.is_empty() {
            self.lists.push(Vec::new());
        }
        if let Some(list) = self.lists.last_mut() {
            list.resize(list.len().max(item.level.saturating_add(1)), None);
            if let Some(first) = list.get_mut(item.level) {
                first.get_or_insert(item.label);
            }
        }
        if let Some(next) = self.next.get_mut(item.level) {
            *next = Some(item.label.next());
        }
        self.lists.len()
    }

    /// The part of the file that describes the lists.
    pub(crate) fn to_xml(&self) -> String {
        let mut xml = format!("{XML_DECLARATION}<w:numbering {NAMESPACES}>");
        for (index, levels) in self.lists.iter().enumerate() {
            let _ = write!(
                xml,
                "<w:abstractNum w:abstractNumId=\"{index}\"><w:multiLevelType w:val=\"multilevel\"/>"
            );
            for (level, label) in levels.iter().enumerate() {
                let label = label.unwrap_or(ListLabel::BULLET);
                let left = INDENT.saturating_mul(level.saturating_add(1));
                let _ = write!(
                    xml,
                    "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"{}\"/><w:numFmt w:val=\"{}\"/>\
                     <w:lvlText w:val=\"{}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind \
                     w:left=\"{left}\" w:hanging=\"{INDENT}\"/></w:pPr></w:lvl>",
                    label.number.max(1),
                    label.style.word_name(),
                    label.word_text(level),
                );
            }
            xml.push_str("</w:abstractNum>");
        }
        for index in 0..self.lists.len() {
            let number = index.saturating_add(1);
            let _ = write!(
                xml,
                "<w:num w:numId=\"{number}\"><w:abstractNumId w:val=\"{index}\"/></w:num>"
            );
        }
        xml.push_str("</w:numbering>");
        xml
    }
}

impl LabelStyle {
    /// What Word calls it.
    fn word_name(self) -> &'static str {
        match self {
            Self::Bullet => "bullet",
            Self::Decimal => "decimal",
            Self::LowerLetter => "lowerLetter",
            Self::UpperLetter => "upperLetter",
            Self::LowerRoman => "lowerRoman",
            Self::UpperRoman => "upperRoman",
        }
    }
}

impl ListLabel {
    /// The pattern of the label at `level`, in which `%1` stands for the number of the first level.
    fn word_text(self, level: usize) -> String {
        let number = level.saturating_add(1);
        match (self.style, self.punctuation) {
            (LabelStyle::Bullet, _) => "\u{2022}".to_owned(),
            (_, LabelPunctuation::Period) => format!("%{number}."),
            (_, LabelPunctuation::Parenthesis) => format!("%{number})"),
            (_, LabelPunctuation::Parentheses) => format!("(%{number})"),
        }
    }
}

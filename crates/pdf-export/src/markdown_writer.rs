//! Writing of Markdown.

use crate::{
    document_block::{Block, DocumentBlocks, List, Paragraph, Table, TableCell},
    list_label::{LabelPunctuation, LabelStyle, ListLabel},
    rich_text::{RichText, TextRun},
};

impl DocumentBlocks {
    /// Writes the blocks as GitHub Flavored Markdown.
    ///
    /// Images refer to the files named [`ExportedImage::file_name`] in `image_folder`, which can be
    /// empty. The caller stores them there.
    ///
    /// Markdown has no alignment, no letters as list numbers and no cells that span others. These
    /// become plain paragraphs, bullets before the letters and empty cells. Its tables need a
    /// header, which is the first row when none is known.
    ///
    /// [`ExportedImage::file_name`]: crate::ExportedImage::file_name
    #[must_use]
    pub fn to_markdown(&self, image_folder: &str) -> String {
        let mut text = String::new();
        let mut before: Option<&Block> = None;
        for block in &self.blocks {
            let written = self.block_to_markdown(block, image_folder);
            if written.is_empty() {
                continue;
            }
            if before.is_some() {
                text.push_str("\n\n");
            }
            // Lists that follow each other would become one.
            if let (Some(Block::List(_)), Block::List(_)) = (before, block) {
                text.push_str("<!-- -->\n\n");
            }
            text.push_str(&written);
            before = Some(block);
        }
        if !text.is_empty() {
            text.push('\n');
        }
        text
    }

    /// Writes one of the blocks; nothing for an image that is not there.
    fn block_to_markdown(&self, block: &Block, image_folder: &str) -> String {
        match block {
            Block::Heading(heading) => {
                // Headings are bold anyway.
                let mut text = "#".repeat(usize::from(heading.level));
                text.push(' ');
                Inline::default().append(&mut text, &heading.paragraph.text.text());
                text
            }
            Block::Paragraph(paragraph) => paragraph.text.to_markdown(Inline::default()),
            Block::List(list) => list.to_markdown(),
            Block::Table(table) => table.to_markdown(),
            Block::Image(image) => {
                let Some(file) = self.images.get(image.image) else {
                    return String::new();
                };
                let name = file.file_name(image.image);
                let path = match image_folder.trim_end_matches('/') {
                    "" => name,
                    folder => format!("{folder}/{name}"),
                };
                let mut description = String::new();
                let shown = image.description.as_deref().unwrap_or_default();
                Inline::default().append(&mut description, shown);
                format!("![{description}](<{}>)", link_target(&path))
            }
        }
    }
}

/// How text is written within a line.
#[derive(Debug, Clone, Copy, Default)]
struct Inline {
    /// Whether it is in a table, where a vertical line ends the cell.
    is_in_table: bool,
}

impl Inline {
    /// Appends `text` to `result`, with backslashes before what would be read as Markdown.
    fn append(self, result: &mut String, text: &str) {
        let mut rest = text.chars().peekable();
        while let Some(character) = rest.next() {
            let next = rest.peek().copied();
            let is_special = match character {
                '\\' | '`' | '*' | '[' | ']' | '<' | '>' | '~' => true,
                // Within a word it is no emphasis.
                '_' => {
                    let is_in_word = result.ends_with(char::is_alphanumeric)
                        && next.is_some_and(char::is_alphanumeric);
                    !is_in_word
                }
                '&' => next.is_some_and(|next| next.is_ascii_alphanumeric() || next == '#'),
                '|' => self.is_in_table,
                _ => false,
            };
            if is_special {
                result.push('\\');
            }
            result.push(character);
        }
    }
}

/// `text`, which starts a line, with a backslash where its start would be read as a heading, list or
/// line.
fn escape_start(text: String) -> String {
    let first_word = text.split(' ').next().unwrap_or_default();
    let digits = first_word.trim_start_matches(|character: char| character.is_ascii_digit());
    let is_number = digits.len() < first_word.len() && matches!(digits, "." | ")");
    if is_number {
        let place = first_word.len().saturating_sub(1);
        let (number, rest) = text.split_at(place);
        return format!("{number}\\{rest}");
    }
    let is_repeated = |mark: char| text.chars().all(|found| found == mark || found == ' ');
    let is_mark = matches!(first_word, "-" | "+")
        || (!first_word.is_empty() && first_word.chars().all(|found| found == '#'));
    if is_mark || (!text.is_empty() && (is_repeated('-') || is_repeated('='))) {
        return format!("\\{text}");
    }
    text
}

/// `path` so that it can be between `<` and `>`.
fn link_target(path: &str) -> String {
    let mut result = String::new();
    for character in path.chars() {
        match character {
            '<' | '>' | '\\' => result.extend(['\\', character]),
            '\n' | '\r' => result.push(' '),
            _ => result.push(character),
        }
    }
    result
}

impl RichText {
    /// Writes the text with marks for bold and italic.
    fn to_markdown(&self, inline: Inline) -> String {
        let mut result = String::new();
        let mut runs = self.runs.iter().peekable();
        while let Some(run) = runs.next() {
            let after = runs.peek().and_then(|next| next.text.chars().next());
            run.append_to(&mut result, after, inline);
        }
        escape_start(result)
    }
}

impl TextRun {
    /// Appends the text to `result`, before the character `after`.
    fn append_to(&self, result: &mut String, after: Option<char>, inline: Inline) {
        let text = self.text.trim();
        let start = self.text.len().saturating_sub(self.text.trim_start().len());
        let end = self.text.trim_end().len();
        let spaces_before = self.text.get(..start).unwrap_or_default();
        let spaces_after = self.text.get(end..).unwrap_or_default();

        let before = spaces_before.chars().next_back();
        let before = before.or_else(|| result.chars().next_back());
        let after = spaces_after.chars().next().or(after);
        let marks = if text.is_empty() || !can_be_marked(text, before, after) {
            ""
        } else {
            match (self.is_bold, self.is_italic) {
                (true, true) => "***",
                (true, false) => "**",
                (false, true) => "*",
                (false, false) => "",
            }
        };
        result.push_str(spaces_before);
        result.push_str(marks);
        inline.append(result, text);
        result.push_str(marks);
        result.push_str(spaces_after);
    }
}

/// Whether marks around `text` are read as such, given the characters next to it. They are not when
/// there is punctuation inside and a letter outside, nor next to other marks.
fn can_be_marked(text: &str, before: Option<char>, after: Option<char>) -> bool {
    let is_word = |found: Option<char>| found.is_some_and(char::is_alphanumeric);
    let opens = is_word(text.chars().next()) || !is_word(before);
    let closes = is_word(text.chars().next_back()) || !is_word(after);
    opens && closes && before != Some('*')
}

impl List {
    /// Writes the items, indented to the text of the item they are in.
    fn to_markdown(&self) -> String {
        let mut indents: Vec<usize> = Vec::new();
        let mut lines = Vec::with_capacity(self.items.len());
        for item in &self.items {
            indents.truncate(item.level);
            let indent: usize = indents.iter().sum();
            let marker = item.label.to_markdown();
            indents.push(marker.len().saturating_add(1));
            let text = item.paragraph.text.clone();
            let text = match item.label.style {
                LabelStyle::Bullet | LabelStyle::Decimal => text,
                // Other text can refer to the letter.
                _ => text.after_label(&item.marker),
            };
            let text = text.to_markdown(Inline::default());
            lines.push(format!("{}{marker} {text}", " ".repeat(indent)));
        }
        lines.join("\n")
    }
}

impl ListLabel {
    /// The mark that starts the item. Letters are not among those that Markdown has.
    fn to_markdown(self) -> String {
        match (self.style, self.punctuation) {
            (LabelStyle::Decimal, LabelPunctuation::Period) => format!("{}.", self.number),
            (LabelStyle::Decimal, _) => format!("{})", self.number),
            _ => "-".to_owned(),
        }
    }
}

impl Table {
    /// Writes the rows, with the first one as the header.
    fn to_markdown(&self) -> String {
        let mut lines = Vec::with_capacity(self.rows.saturating_add(1));
        for (row, places) in self.places().into_iter().enumerate() {
            let cells = places.into_iter().enumerate().map(|(column, place)| {
                let cell = self.cells.get(place?)?;
                // The other places that a cell takes are empty.
                let is_start = cell.place.row == row && cell.place.column == column;
                is_start.then(|| cell.to_markdown())
            });
            let cells: Vec<_> = cells.map(Option::unwrap_or_default).collect();
            lines.push(format!("| {} |", cells.join(" | ")));
            if row == 0 {
                lines.push(format!("|{}", " --- |".repeat(self.columns)));
            }
        }
        lines.join("\n")
    }
}

impl TableCell {
    /// Writes the paragraphs in one line.
    fn to_markdown(&self) -> String {
        let inline = Inline { is_in_table: true };
        let paragraphs = self.paragraphs.iter();
        let text = paragraphs.map(|Paragraph { text, .. }| text.to_markdown(inline));
        text.collect::<Vec<_>>().join("<br>")
    }
}

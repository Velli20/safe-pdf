//! Text with its style.

/// Text whose parts can be bold or italic.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RichText {
    /// The parts, each with another style than the one before.
    pub runs: Vec<TextRun>,
}

/// Text in one style.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextRun {
    /// The text, in the order it is read in.
    pub text: String,
    /// Whether it is bold.
    pub is_bold: bool,
    /// Whether it is italic.
    pub is_italic: bool,
}

impl TextRun {
    /// Whether `other` looks the same.
    fn has_style_of(&self, other: &Self) -> bool {
        self.is_bold == other.is_bold && self.is_italic == other.is_italic
    }
}

impl RichText {
    /// The text without styles.
    #[must_use]
    pub fn text(&self) -> String {
        self.runs.iter().map(|run| run.text.as_str()).collect()
    }

    /// Whether there is nothing but spaces.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|run| run.text.trim().is_empty())
    }

    /// Whether all of it is bold.
    #[must_use]
    pub fn is_bold(&self) -> bool {
        !self.is_empty() && self.visible_runs().all(|run| run.is_bold)
    }

    /// The parts that are not only spaces.
    fn visible_runs(&self) -> impl Iterator<Item = &TextRun> {
        self.runs.iter().filter(|run| !run.text.trim().is_empty())
    }

    /// Appends `run`.
    pub fn push(&mut self, run: TextRun) {
        if run.text.is_empty() {
            return;
        }
        match self.runs.last_mut().filter(|last| last.has_style_of(&run)) {
            Some(last) => last.text.push_str(&run.text),
            None => self.runs.push(run),
        }
    }

    /// Appends a character with the style of `style`. Spaces that follow each other become one, and
    /// those at the start are left out.
    pub(crate) fn push_character(&mut self, character: char, style: &TextRun) {
        let is_space = character.is_whitespace() || character.is_control();
        let last = self
            .runs
            .last()
            .and_then(|run| run.text.chars().next_back());
        if is_space {
            // A space looks the same in every style.
            if let Some(run) = self.runs.last_mut()
                && last != Some(' ')
            {
                run.text.push(' ');
            }
            return;
        }
        self.push(TextRun {
            text: character.to_string(),
            ..*style
        });
    }

    /// Removes the spaces at the end.
    pub(crate) fn trim_end(&mut self) {
        while let Some(last) = self.runs.last_mut() {
            last.text.truncate(last.text.trim_end().len());
            if !last.text.is_empty() {
                break;
            }
            self.runs.pop();
        }
    }

    /// Appends `next`, the rest of a text that was divided between columns. A word that was divided
    /// by a hyphen is joined.
    pub(crate) fn append_rest(&mut self, next: Self) {
        let text = self.text();
        let mut before = text.chars().rev();
        let is_hyphenated = matches!(before.next(), Some('-' | '\u{2010}' | '\u{AD}'))
            && before.next().is_some_and(char::is_lowercase);
        if let Some(last) = self.runs.last_mut() {
            if is_hyphenated {
                last.text.pop();
            } else {
                last.text.push(' ');
            }
        }
        for run in next.runs {
            self.push(run);
        }
    }

    /// The text after `label` and a space, in the style of its start.
    pub(crate) fn after_label(mut self, label: &str) -> Self {
        match self.runs.first_mut() {
            Some(run) => run.text = format!("{label} {}", run.text),
            None => self.runs.push(TextRun {
                text: label.to_owned(),
                ..TextRun::default()
            }),
        }
        self
    }
}

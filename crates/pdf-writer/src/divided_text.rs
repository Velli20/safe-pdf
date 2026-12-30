//! Text divided by the fonts that draw it.

use std::iter;

use unicode_script::{Script, UnicodeScript};

use crate::error::{WriteError, WriteResult};

/// A part of a text that one font draws.
pub(crate) struct FontRun<F> {
    /// The font.
    pub(crate) font: F,
    /// The part.
    pub(crate) text: String,
}

impl<F: PartialEq> FontRun<F> {
    /// Divides `text` into the longest parts for which `choose` returns the same font. It is
    /// given each character with the marks on it, and the font of the one before.
    ///
    /// # Errors
    /// Fails when `choose` does, or finds no font for some characters, which the error names.
    pub(crate) fn divide(
        text: &str,
        mut choose: impl FnMut(&str, Option<&F>) -> WriteResult<Option<F>>,
    ) -> WriteResult<Vec<Self>> {
        let mut runs: Vec<Self> = Vec::new();
        let mut undrawable = String::new();
        for cluster in text.clusters() {
            let Some(font) = choose(cluster, runs.last().map(|run| &run.font))? else {
                undrawable.push_str(cluster);
                continue;
            };
            match runs.last_mut().filter(|run| run.font == font) {
                Some(run) => run.text.push_str(cluster),
                None => runs.push(Self {
                    font,
                    text: cluster.to_owned(),
                }),
            }
        }
        if undrawable.is_empty() {
            return Ok(runs);
        }
        Err(WriteError::UndrawableText(undrawable))
    }
}

/// Division of text into characters with their marks.
pub(crate) trait TextClusters {
    /// The characters in order, each with the marks on it.
    fn clusters(&self) -> impl Iterator<Item = &str>;

    /// The length of the first character with the marks on it, in bytes.
    fn cluster_len(&self) -> usize;
}

impl TextClusters for str {
    fn clusters(&self) -> impl Iterator<Item = &str> {
        let mut rest = self;
        iter::from_fn(move || {
            if rest.is_empty() {
                return None;
            }
            let (cluster, others) = rest
                .split_at_checked(rest.cluster_len())
                .unwrap_or((rest, ""));
            rest = others;
            Some(cluster)
        })
    }

    fn cluster_len(&self) -> usize {
        let marks = self.char_indices().skip(1);
        let mut others = marks.skip_while(|(_, character)| character.script() == Script::Inherited);
        others.next().map_or(self.len(), |(start, _)| start)
    }
}

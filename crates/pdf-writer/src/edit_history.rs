//! Changes to a document that can be undone.

use crate::{
    document_editor::DocumentEditor,
    error::{WriteError, WriteResult},
};

/// How many changes are made between two states that are kept to undo from.
const CHECKPOINT_INTERVAL: usize = 8;

/// A change to a document that can be made again.
pub trait DocumentChange {
    /// Makes the change to the document of `editor`. The same change to the same document has
    /// to have the same result every time.
    ///
    /// # Errors
    /// Fails when the change is not possible. What it did to `editor` until then is discarded.
    fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<()>;
}

/// The changes made to a document, which can be undone and made again.
///
/// Changes are made to a live [`DocumentEditor`], so one takes as long whatever came before.
/// Undoing starts from a state kept a few changes earlier.
///
/// Every step ends with a function of the caller that reads what it needs from the new state,
/// such as the [`DocumentEditor::revised_page`] to draw. When the change or that function
/// fails, nothing changes.
pub struct EditHistory<C> {
    /// The document with the changes that are not undone.
    editor: DocumentEditor,
    /// The document before the first change and after every [`CHECKPOINT_INTERVAL`] ones, up to
    /// the current state.
    checkpoints: Vec<DocumentEditor>,
    /// The changes, including undone ones at the end.
    changes: Vec<C>,
    /// The number of changes that are not undone.
    applied: usize,
}

impl<C: DocumentChange> EditHistory<C> {
    /// Starts with the document as `editor` has it, which cannot be undone.
    #[must_use]
    pub fn new(editor: DocumentEditor) -> Self {
        Self {
            checkpoints: vec![editor.clone()],
            editor,
            changes: Vec::new(),
            applied: 0,
        }
    }

    /// The document with the changes that are not undone. A clone of it can be saved.
    #[must_use]
    pub fn editor(&self) -> &DocumentEditor {
        &self.editor
    }

    /// Whether there is a change to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.applied > 0
    }

    /// Whether there is an undone change.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.applied < self.changes.len()
    }

    /// Makes `change` in the place of undone ones, and returns what `read` does.
    ///
    /// # Errors
    /// Fails without changing anything when `change` or `read` does.
    pub fn apply<T, E: From<WriteError>>(
        &mut self,
        change: C,
        read: impl FnOnce(&mut DocumentEditor, &C) -> Result<T, E>,
    ) -> Result<T, E> {
        let (editor, result) = self.advanced(&change, read)?;
        self.changes.truncate(self.applied);
        self.changes.push(change);
        self.advance_to(editor);
        Ok(result)
    }

    /// Makes the change again that was undone last, and returns what `read` does with it;
    /// `None` when there is none.
    ///
    /// # Errors
    /// Fails without changing anything when the change or `read` does.
    pub fn redo<T, E: From<WriteError>>(
        &mut self,
        read: impl FnOnce(&mut DocumentEditor, &C) -> Result<T, E>,
    ) -> Result<Option<T>, E> {
        let Some(change) = self.changes.get(self.applied) else {
            return Ok(None);
        };
        let (editor, result) = self.advanced(change, read)?;
        self.advance_to(editor);
        Ok(Some(result))
    }

    /// Undoes the last change, and returns what `read` does with it; `None` when there is none.
    ///
    /// # Errors
    /// Fails without undoing it when `read` does or an earlier change cannot be made again.
    pub fn undo<T, E: From<WriteError>>(
        &mut self,
        read: impl FnOnce(&mut DocumentEditor, &C) -> Result<T, E>,
    ) -> Result<Option<T>, E> {
        let Some(applied) = self.applied.checked_sub(1) else {
            return Ok(None);
        };
        let Some(undone) = self.changes.get(applied) else {
            return Ok(None);
        };
        let kept = applied / CHECKPOINT_INTERVAL;
        let Some(checkpoint) = self.checkpoints.get(kept) else {
            return Ok(None);
        };
        let mut editor = checkpoint.clone();
        let repeated = kept.saturating_mul(CHECKPOINT_INTERVAL)..applied;
        for change in self.changes.get(repeated).unwrap_or_default() {
            change.apply(&mut editor)?;
        }
        let result = read(&mut editor, undone)?;

        self.editor = editor;
        self.applied = applied;
        self.checkpoints.truncate(kept.saturating_add(1));
        Ok(Some(result))
    }

    /// The document after `change` to the current state, with what `read` returns for it.
    fn advanced<T, E: From<WriteError>>(
        &self,
        change: &C,
        read: impl FnOnce(&mut DocumentEditor, &C) -> Result<T, E>,
    ) -> Result<(DocumentEditor, T), E> {
        let mut editor = self.editor.clone();
        change.apply(&mut editor)?;
        let result = read(&mut editor, change)?;
        Ok((editor, result))
    }

    /// Makes `editor`, which has one more change, the current state.
    fn advance_to(&mut self, editor: DocumentEditor) {
        self.applied = self.applied.saturating_add(1);
        if self.applied.is_multiple_of(CHECKPOINT_INTERVAL) {
            self.checkpoints.push(editor.clone());
        }
        self.editor = editor;
    }
}

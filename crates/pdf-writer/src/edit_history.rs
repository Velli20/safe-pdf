//! Changes to a document that can be undone.

use pdf_annotation_core::{AnnotationOverlay, NextIdentities, RecordedOperations};

use crate::{
    document_editor::DocumentEditor,
    edit_step::{ChangedPages, EditStep, StepEntry},
    error::{WriteError, WriteResult},
};

/// How many changes are made between two states that are kept to undo from.
const CHECKPOINT_INTERVAL: usize = 8;

/// A change to a document that can be made again.
pub trait DocumentChange {
    /// What making the change tells about it.
    type Outcome;

    /// Makes the change to the document of `editor`. The same change to the same document has
    /// to have the same result every time.
    ///
    /// # Errors
    /// Fails when the change is not possible. What it did to `editor` until then is discarded.
    fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<Self::Outcome>;

    /// The pages that making or undoing the change affects.
    fn changed_pages(&self) -> ChangedPages;
}

/// A change that was made and can still be given up.
pub struct AppliedChange<'a, T> {
    /// The document with the change.
    pub editor: &'a mut DocumentEditor,
    /// The pages that the change affects.
    pub pages: &'a ChangedPages,
    /// What making the change told about it.
    pub outcome: T,
}

/// Something that was done in a step of an [`EditHistory`].
///
/// Doing the same to the same document, in the same order, has the same result.
#[derive(Debug, Clone, Copy)]
pub enum RecordedEdit<'a, C> {
    /// A change to the document was made.
    Change {
        /// The change.
        change: &'a C,
        /// The identities that new annotations and fields got from then on, if the change was
        /// made with [`EditHistory::apply_with_annotations`]. What was edited for it is not
        /// recorded, since it has to follow from the change.
        identities: Option<NextIdentities>,
    },
    /// Annotations or fields were edited with [`EditHistory::edit_annotations`].
    Annotations(&'a RecordedOperations),
}

/// Which step the next change belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grouping {
    /// One of its own.
    Separate,
    /// One of its own, which later changes join.
    First,
    /// The last one.
    Join,
}

/// The changes made to a document, its annotations and its form fields, which can be undone and
/// made again in one order.
///
/// Changes are made to a live [`DocumentEditor`], so one takes as long whatever came before.
/// Undoing starts from a state kept a few changes earlier.
///
/// Annotations and field values are edited in an [`AnnotationOverlay`], which the caller keeps
/// and draws from. Every call has to be given the same one, and it must only be edited through
/// [`Self::edit_annotations`] and [`Self::apply_with_annotations`]. [`DocumentEditor::apply_annotations`] writes them to a clone of
/// [`Self::editor`] when saving. Until then the annotations of a removed page stay in the
/// overlay, and are there again once the removal is undone.
///
/// Each change is one step to undo, unless [`Self::begin_group`] was called.
///
/// Changes to the document, undoing and making again end with a function of the caller that
/// reads what it needs from the new state, such as the [`DocumentEditor::revised_page`] to
/// draw. When the change or that function fails, nothing changes.
pub struct EditHistory<C> {
    /// The document with the changes that are not undone.
    editor: DocumentEditor,
    /// The document before the first change and after every [`CHECKPOINT_INTERVAL`] ones, up to
    /// the current state.
    checkpoints: Vec<DocumentEditor>,
    /// The changes to the document, including undone ones at the end.
    changes: Vec<C>,
    /// The number of `changes` that are not undone.
    applied: usize,
    /// What is undone at once, including undone steps at the end.
    steps: Vec<EditStep>,
    /// The number of `steps` that are not undone.
    applied_steps: usize,
    /// Which step the next change belongs to.
    grouping: Grouping,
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
            steps: Vec::new(),
            applied_steps: 0,
            grouping: Grouping::Separate,
        }
    }

    /// The document with the changes that are not undone, except those to annotations and
    /// fields. A clone of it can be saved.
    #[must_use]
    pub fn editor(&self) -> &DocumentEditor {
        &self.editor
    }

    /// Whether there is a step to undo.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.applied_steps > 0
    }

    /// Whether there is an undone step.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.applied_steps < self.steps.len()
    }

    /// The number of undone steps.
    #[must_use]
    pub fn undone_steps(&self) -> usize {
        self.steps.len().saturating_sub(self.applied_steps)
    }

    /// What was done in each step, in order, including the undone ones at the end. To have the
    /// same history for another copy of the document, make all of it again there with the same
    /// groups, after [`AnnotationOverlay::skip_identities`] where identities are given. Then undo
    /// the last [`Self::undone_steps`].
    pub fn recorded_steps(&self) -> impl Iterator<Item = Vec<RecordedEdit<'_, C>>> {
        let mut changes = self.changes.iter();
        self.steps.iter().map(move |step| {
            let entries = step.entries.iter();
            let edits = entries.filter_map(|entry| match entry {
                StepEntry::Change(identities) => {
                    changes.next().map(|change| RecordedEdit::Change {
                        change,
                        identities: *identities,
                    })
                }
                StepEntry::Annotations(operations) => Some(RecordedEdit::Annotations(operations)),
            });
            edits.collect()
        })
    }

    /// Whether annotations or fields were changed by steps that are not undone.
    #[must_use]
    pub fn has_annotation_changes(&self) -> bool {
        let mut applied = self.steps.iter().take(self.applied_steps);
        applied.any(|step| !step.annotations.is_empty())
    }

    /// Makes the changes from now on one step, until [`Self::end_group`], [`Self::undo`] or
    /// [`Self::redo`]. Has no effect in a group.
    pub fn begin_group(&mut self) {
        if self.grouping == Grouping::Separate {
            self.grouping = Grouping::First;
        }
    }

    /// Makes each change from now on a step of its own again.
    pub fn end_group(&mut self) {
        self.grouping = Grouping::Separate;
    }

    /// Makes `change` in the place of undone ones, and returns what `read` does.
    ///
    /// # Errors
    /// Fails without changing anything when `change` or `read` does.
    pub fn apply<T, E: From<WriteError>>(
        &mut self,
        change: C,
        read: impl FnOnce(&mut DocumentEditor, &ChangedPages) -> Result<T, E>,
    ) -> Result<T, E> {
        let pages = change.changed_pages();
        let mut editor = self.editor.clone();
        change.apply(&mut editor)?;
        let result = read(&mut editor, &pages)?;

        let step = EditStep {
            entries: vec![StepEntry::Change(None)],
            pages,
            ..EditStep::default()
        };
        self.commit(change, editor, step);
        Ok(result)
    }

    /// Makes `change` in the place of undone ones together with the edits of `annotations` that
    /// `edit` makes for it, and returns what `edit` does. Both are one step. Pages that the
    /// change adds need this, since `annotations` has to adopt them.
    ///
    /// # Errors
    /// Fails without changing the document, an annotation or a field when `change` or `edit`
    /// does.
    pub fn apply_with_annotations<T, E: From<WriteError>>(
        &mut self,
        change: C,
        annotations: &mut AnnotationOverlay,
        edit: impl FnOnce(AppliedChange<'_, C::Outcome>, &mut AnnotationOverlay) -> Result<T, E>,
    ) -> Result<T, E> {
        let pages = change.changed_pages();
        let identities = annotations.next_identities();
        let mut editor = self.editor.clone();
        let outcome = change.apply(&mut editor)?;
        let applied = AppliedChange {
            editor: &mut editor,
            pages: &pages,
            outcome,
        };
        let result = edit(applied, annotations);
        let mut edited = annotations.take_edit();
        // They follow from the change.
        edited.take_operations();
        if result.is_err() {
            annotations
                .exchange(&mut edited)
                .map_err(WriteError::from)?;
            return result;
        }
        let step = EditStep {
            entries: vec![StepEntry::Change(Some(identities))],
            pages: pages.and(ChangedPages::annotations(annotations.edited_pages(&edited))),
            annotations: edited,
        };
        self.commit(change, editor, step);
        result
    }

    /// Edits `annotations` in the place of undone changes, and returns what `edit` does. An
    /// edit that leaves all annotations and fields as they were is not a step.
    ///
    /// # Errors
    /// Fails without changing an annotation or field when `edit` does.
    pub fn edit_annotations<T, E: From<WriteError>>(
        &mut self,
        annotations: &mut AnnotationOverlay,
        edit: impl FnOnce(&mut AnnotationOverlay) -> Result<T, E>,
    ) -> Result<T, E> {
        let identities = annotations.next_identities();
        let result = edit(annotations);
        let mut edited = annotations.take_edit();
        if edited.is_empty() {
            return result;
        }
        if result.is_err() {
            annotations
                .exchange(&mut edited)
                .map_err(WriteError::from)?;
            return result;
        }
        let recorded = RecordedOperations {
            identities,
            operations: edited.take_operations(),
        };
        self.record(EditStep {
            entries: vec![StepEntry::Annotations(recorded)],
            pages: ChangedPages::annotations(annotations.edited_pages(&edited)),
            annotations: edited,
        });
        result
    }

    /// Makes the step again that was undone last, and returns what `read` does with the pages
    /// it affects; `None` when there is none.
    ///
    /// # Errors
    /// Fails without changing anything when a change or `read` does.
    pub fn redo<T, E: From<WriteError>>(
        &mut self,
        annotations: &mut AnnotationOverlay,
        read: impl FnOnce(&mut DocumentEditor, &ChangedPages) -> Result<T, E>,
    ) -> Result<Option<T>, E> {
        let Some(step) = self.steps.get_mut(self.applied_steps) else {
            return Ok(None);
        };
        let mut editor = self.editor.clone();
        let mut applied = self.applied;
        let mut checkpoints = Vec::new();
        for change in self.changes.iter().skip(applied).take(step.change_count()) {
            change.apply(&mut editor)?;
            applied = applied.saturating_add(1);
            if applied.is_multiple_of(CHECKPOINT_INTERVAL) {
                checkpoints.push(editor.clone());
            }
        }
        let result = read(&mut editor, &step.pages)?;
        annotations
            .exchange(&mut step.annotations)
            .map_err(WriteError::from)?;

        self.editor = editor;
        self.applied = applied;
        self.checkpoints.append(&mut checkpoints);
        self.applied_steps = self.applied_steps.saturating_add(1);
        self.end_group();
        Ok(Some(result))
    }

    /// Undoes the last step, and returns what `read` does with the pages it affects; `None`
    /// when there is none.
    ///
    /// # Errors
    /// Fails without undoing it when `read` does or an earlier change cannot be made again.
    pub fn undo<T, E: From<WriteError>>(
        &mut self,
        annotations: &mut AnnotationOverlay,
        read: impl FnOnce(&mut DocumentEditor, &ChangedPages) -> Result<T, E>,
    ) -> Result<Option<T>, E> {
        let Some(applied_steps) = self.applied_steps.checked_sub(1) else {
            return Ok(None);
        };
        let Some(step) = self.steps.get_mut(applied_steps) else {
            return Ok(None);
        };
        let changes = step.change_count();
        let applied = self.applied.saturating_sub(changes);
        let kept = applied / CHECKPOINT_INTERVAL;
        let mut editor = if changes == 0 {
            self.editor.clone()
        } else {
            let Some(checkpoint) = self.checkpoints.get(kept) else {
                return Ok(None);
            };
            let mut editor = checkpoint.clone();
            let repeated = kept.saturating_mul(CHECKPOINT_INTERVAL)..applied;
            for change in self.changes.get(repeated).unwrap_or_default() {
                change.apply(&mut editor)?;
            }
            editor
        };
        let result = read(&mut editor, &step.pages)?;
        annotations
            .exchange(&mut step.annotations)
            .map_err(WriteError::from)?;

        self.editor = editor;
        self.applied = applied;
        self.checkpoints.truncate(kept.saturating_add(1));
        self.applied_steps = applied_steps;
        self.end_group();
        Ok(Some(result))
    }

    /// Takes over `editor`, the document after `change`, which `step` consists of.
    fn commit(&mut self, change: C, editor: DocumentEditor, step: EditStep) {
        self.record(step);
        self.changes.push(change);
        self.applied = self.applied.saturating_add(1);
        if self.applied.is_multiple_of(CHECKPOINT_INTERVAL) {
            self.checkpoints.push(editor.clone());
        }
        self.editor = editor;
    }

    /// Adds `step`, which was just made, in the place of undone ones.
    fn record(&mut self, step: EditStep) {
        self.changes.truncate(self.applied);
        self.steps.truncate(self.applied_steps);
        if self.grouping == Grouping::Join
            && let Some(last) = self.steps.last_mut()
        {
            last.append(step);
            return;
        }
        self.steps.push(step);
        self.applied_steps = self.steps.len();
        if self.grouping == Grouping::First {
            self.grouping = Grouping::Join;
        }
    }
}

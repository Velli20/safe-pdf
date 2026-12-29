//! Existing objects drawn in other places of the drawing order.

use std::collections::{BTreeMap, BTreeSet};

use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_page_content::{PageContent, PageObject, PageObjectId};

use crate::{
    content_builder::ContentBuilder,
    content_patch::ContentPatch,
    content_sections::{ContentSections, MarkedSection, Place},
    content_splices::ContentSplices,
    error::{WriteError, WriteResult},
    object_changes::ObjectChanges,
    object_edit::ObjectEdit,
    object_writer::ObjectWriter,
    state_trail::StateTrail,
};

/// An object drawn elsewhere than where it was.
struct Drawing<'a> {
    /// The object.
    object: &'a PageObject,
    /// The changes to it.
    edit: &'a ObjectEdit,
    /// Whether the original stays.
    is_copy: bool,
}

/// Draws moved objects and copies in their new places.
pub(crate) struct ObjectRelocation<'a> {
    /// The parts of the existing content.
    sections: &'a ContentSections,
    /// What is drawn at each place, in order.
    drawings: BTreeMap<Place, Vec<Drawing<'a>>>,
    /// What sets up the state at those places, at the end and where the objects were, by position.
    trails: BTreeMap<usize, StateTrail>,
    /// Whether the existing content gets enclosed in a saved state. Nothing else can undo the
    /// changes it makes to the state outside of all saved ones.
    is_enclosed: bool,
}

impl<'a> ObjectRelocation<'a> {
    /// Finds what `changes` draw elsewhere than in its place in `content`, which has these
    /// `sections`.
    ///
    /// # Errors
    /// Fails when `content` has no such object.
    pub(crate) fn new(
        content: &'a PageContent,
        sections: &'a ContentSections,
        changes: &'a ObjectChanges,
    ) -> WriteResult<Self> {
        let find = |id: PageObjectId| content.object(id).ok_or(WriteError::UnknownPageObject(id));
        let mut drawings: BTreeMap<Place, Vec<Drawing<'a>>> = BTreeMap::new();
        let mut moves: Vec<_> = changes.moves.iter().collect();
        moves.sort_by_key(|(_, moved)| moved.rank);
        for (id, moved) in moves {
            let edit = changes.edits.get(id).unwrap_or(ObjectEdit::UNCHANGED);
            if edit.is_deleted {
                continue;
            }
            drawings.entry(moved.place).or_default().push(Drawing {
                object: find(*id)?,
                edit,
                is_copy: false,
            });
        }
        for copy in &changes.copies {
            drawings.entry(Place::End).or_default().push(Drawing {
                object: find(copy.object)?,
                edit: &copy.edit,
                is_copy: true,
            });
        }

        let mut positions: BTreeSet<usize> = drawings
            .values()
            .flatten()
            .map(|drawing| drawing.object.operators.start)
            .collect();
        positions.extend(drawings.keys().map(|place| sections.position(*place)));
        positions.insert(sections.position(Place::End));
        let trails = StateTrail::read(content, &positions);
        let is_enclosed = drawings
            .keys()
            .filter_map(|place| trails.get(&sections.position(*place)))
            .any(StateTrail::is_exposed);
        Ok(Self {
            sections,
            drawings,
            trails,
            is_enclosed,
        })
    }

    /// Whether the content returns to the graphics state it started in once this is written.
    pub(crate) fn returns_to_start(&self) -> bool {
        self.is_enclosed || self.drawings.contains_key(&Place::End)
    }

    /// The operators that draw the copies where the graphics state is that of a new page.
    ///
    /// # Errors
    /// Fails when an object cannot be transformed.
    pub(crate) fn draw_copies(
        &self,
        writer: &mut ObjectWriter<'a, '_>,
    ) -> WriteResult<ContentBuilder> {
        let mut patch = writer.patch();
        self.draw_at(Place::End, &mut patch, writer, &ContentSplices::new(&[]))?;
        Ok(patch.content)
    }

    /// Adds the objects to `splices` in their new places, and removes the moved ones from their
    /// old places together with their tags.
    ///
    /// # Errors
    /// Fails when no font can draw new text or an object cannot be transformed.
    pub(crate) fn write(
        &self,
        writer: &mut ObjectWriter<'a, '_>,
        splices: &mut ContentSplices<'_>,
    ) -> WriteResult<()> {
        let mut places: BTreeSet<Place> = self.drawings.keys().copied().collect();
        if self.is_enclosed {
            places.extend([Place::Start, Place::End]);
            // They would restore the state saved for this.
            for index in &self.sections.unmatched_restores {
                splices.remove(*index);
            }
        }
        for place in places {
            let mut patch = writer.patch();
            if place != Place::Start {
                self.leave_state(&mut patch, self.sections.position(place));
            }
            self.draw_at(place, &mut patch, writer, splices)?;
            if self.is_enclosed && place != Place::End {
                patch.push(PdfOperatorVariant::SaveGraphicsState);
            }
            if let Place::Before(position) = place {
                self.resume_state(&mut patch, position);
            }
            splices.insert(self.sections.position(place), patch.content);
        }
        self.remove_originals(writer, splices);
        Ok(())
    }

    /// Ends what is open at `position`, which leads to the graphics state of a new page.
    fn leave_state(&self, patch: &mut ContentPatch<'_>, position: usize) {
        let marked = self.sections.marked_around(position).count();
        let saves = self.trails.get(&position).map_or(0, StateTrail::saves);
        let restores = saves.saturating_add(usize::from(self.is_enclosed));
        patch
            .content
            .push_repeated(&PdfOperatorVariant::EndMarkedContent, marked);
        patch
            .content
            .push_repeated(&PdfOperatorVariant::RestoreGraphicsState, restores);
    }

    /// Begins again what was open at `position`.
    fn resume_state(&self, patch: &mut ContentPatch<'_>, position: usize) {
        let trail = self.trails.get(&position);
        for level in trail.iter().flat_map(|trail| &trail.levels) {
            if level.save.is_some() {
                patch.push(PdfOperatorVariant::SaveGraphicsState);
            }
            level.repeat(patch);
        }
        for marked in self.sections.marked_around(position) {
            patch.repeat_one(marked.section.start);
        }
    }

    /// Draws what goes to `place`. It stays in the marked content it is in, except that copies are
    /// not tagged.
    fn draw_at(
        &self,
        place: Place,
        patch: &mut ContentPatch<'a>,
        writer: &mut ObjectWriter<'a, '_>,
        splices: &ContentSplices<'_>,
    ) -> WriteResult<()> {
        let mut open: Vec<usize> = Vec::new();
        for drawing in self.drawings.get(&place).into_iter().flatten() {
            let start = drawing.object.operators.start;
            let marked: Vec<usize> = self
                .sections
                .marked_around(start)
                .filter(|marked| !(drawing.is_copy && marked.is_tagged))
                .map(|marked| marked.section.start)
                .collect();
            let shared = open.iter().zip(&marked);
            let shared = shared.take_while(|(open, begin)| open == begin).count();
            patch.content.push_repeated(
                &PdfOperatorVariant::EndMarkedContent,
                open.len().saturating_sub(shared),
            );
            for begin in marked.iter().skip(shared) {
                match splices.replacement(*begin) {
                    // It no longer states the text of what is in it.
                    Some(changed) => patch.content.extend_from_slice(changed.operators()),
                    None => patch.repeat_one(*begin),
                }
            }
            open = marked;
            if let Some(trail) = self.trails.get(&start) {
                writer.draw_apart(patch, drawing.object, drawing.edit, trail)?;
            }
        }
        patch
            .content
            .push_repeated(&PdfOperatorVariant::EndMarkedContent, open.len());
        Ok(())
    }

    /// Removes the moved objects and their tags from where they were.
    fn remove_originals(
        &self,
        writer: &mut ObjectWriter<'a, '_>,
        splices: &mut ContentSplices<'_>,
    ) {
        for drawing in self.drawings.values().flatten() {
            if drawing.is_copy {
                continue;
            }
            let operators = &drawing.object.operators;
            splices.replace(operators.clone(), writer.remove(drawing.object).content);
            for MarkedSection {
                section, is_tagged, ..
            } in self.sections.marked_around(operators.start)
            {
                if !is_tagged {
                    continue;
                }
                splices.remove(section.start);
                if let Some(end) = section.end {
                    splices.remove(end);
                }
            }
        }
    }
}

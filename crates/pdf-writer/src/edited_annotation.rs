//! Changes to one annotation of an existing document.

use pdf_annotation_core::{
    kind::AnnotationKind,
    models::{Annotation, AnnotationContent, NewAnnotation},
};
use pdf_document_edit::entry_changes::EntryChanges;
use pdf_font_embedding::EmbeddedFont;
use pdf_graphics::{Translate, point::Point};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_object_writer::{DictionaryEncoder, ObjectRef, ObjectStore, ToPdfEntries, ToPdfObject};

use crate::{
    annotation_appearance::AnnotationAppearance, annotation_object::AnnotationObject,
    document_assets::DocumentAssets, error::WriteResult, page::Page,
};

/// How far apart coordinates may be, in points, to count as equal after a move, which rounds
/// them.
const POSITION_TOLERANCE: f64 = 0.01;

/// An annotation other than a widget, before and after it was edited.
pub(crate) struct EditedAnnotation<'a> {
    /// The annotation as it was read.
    pub(crate) before: &'a Annotation,
    /// The annotation now.
    pub(crate) after: &'a Annotation,
    /// The page it is on.
    pub(crate) page: ObjectRef<Page>,
    /// The font of its text.
    pub(crate) font: Option<ObjectRef<EmbeddedFont>>,
    /// The object of the annotation a popup belonged to.
    pub(crate) parent_before: Option<ObjectId>,
    /// The object of the annotation it belongs to now.
    pub(crate) parent_after: Option<ObjectId>,
}

impl EditedAnnotation<'_> {
    /// The entries to change in the annotation's dictionary, drawing a new appearance if the
    /// existing one no longer fits.
    ///
    /// # Errors
    /// Fails when a changed value has no PDF representation, or the new appearance has text
    /// but there is no font.
    pub(crate) fn changes(&self, assets: &mut DocumentAssets) -> WriteResult<EntryChanges> {
        if self.before.content == self.after.content {
            return self.flag_changes(&mut assets.objects);
        }
        let mut before = self.before.content.clone();
        let mut after = self.after.content.clone();
        if let (AnnotationKind::Link(before), AnnotationKind::Link(after)) =
            (&mut before.payload, &mut after.payload)
            && before.action == after.action
            && before.destination == after.destination
        {
            // Not all of them are retained in full, so an unchanged one is not written.
            before.action = None;
            before.destination = None;
            after.action = None;
            after.destination = None;
        }

        let (from, to) = (before.bounds()?, after.bounds()?);
        let delta = Point::new(to.left - from.left, to.top - from.top);
        let mut moved = before.clone();
        moved.translate(delta);
        moved.style = after.style.clone();
        moved.text.clone_from(&after.text);

        let objects = &mut assets.objects;
        let moved = self.encode(self.after, moved, self.parent_after, objects)?;
        let before = self.encode(self.before, before, self.parent_before, objects)?;
        let after = self.encode(self.after, after, self.parent_after, objects)?;
        let only_moved = moved.is_near(&after);
        let mut changes = EntryChanges::between(&before.0, &after.0);

        if self.needs_drawing(only_moved) {
            self.draw(&after, &mut changes, assets)?;
        } else if only_moved && let Some(source) = self.before.source().and_then(|s| s.rect) {
            // The appearance fills the rectangle it was made for, which may be larger than
            // the one a generated appearance would have.
            let mut rect = source.normalized();
            rect.translate(delta);
            changes.put(b"Rect", Some(rect.to_pdf_object(&mut assets.objects)?));
        }
        Ok(changes)
    }

    /// The change of the flags alone.
    fn flag_changes(&self, objects: &mut ObjectStore) -> WriteResult<EntryChanges> {
        let mut changes = EntryChanges::default();
        let flags = self.after.metadata.flags;
        if flags != self.before.metadata.flags {
            let flags = i64::from(flags.bits()).to_pdf_object(objects)?;
            changes.put(b"F", Some(flags));
        }
        Ok(changes)
    }

    /// The entries of `annotation` if its content were `content`.
    fn encode(
        &self,
        annotation: &Annotation,
        content: AnnotationContent,
        parent: Option<ObjectId>,
        objects: &mut ObjectStore,
    ) -> WriteResult<EncodedAnnotation> {
        let rect = AnnotationAppearance::new(&content, None)?.rect();
        let annotation = NewAnnotation {
            metadata: annotation.metadata.clone(),
            page: annotation.page,
            content,
        };
        let mut object = AnnotationObject::new(&annotation, self.page, rect);
        object.parent = parent;
        let mut dictionary = DictionaryEncoder::new(objects);
        object.describe(&mut dictionary)?;
        Ok(EncodedAnnotation(dictionary.into_dictionary()))
    }

    /// Whether the existing appearance no longer shows the annotation. Viewers fit it into
    /// the rectangle, so it withstands a move, and icons and stamps other sizes as well.
    fn needs_drawing(&self, only_moved: bool) -> bool {
        let (before, after) = (&self.before.content, &self.after.content);
        let restyled = before.style != after.style;
        match (&before.payload, &after.payload) {
            // There is no better appearance to replace that of these.
            (
                AnnotationKind::Link(_)
                | AnnotationKind::Caret(_)
                | AnnotationKind::Popup { .. }
                | AnnotationKind::Unknown { .. },
                _,
            ) => false,
            (AnnotationKind::Stamp(before), AnnotationKind::Stamp(after)) => {
                restyled || before != after
            }
            (AnnotationKind::TextNote(before), AnnotationKind::TextNote(after)) => {
                restyled || before.name != after.name
            }
            (AnnotationKind::FreeText(_), _) => {
                restyled || !only_moved || before.text != after.text
            }
            _ => restyled || !only_moved,
        }
    }

    /// Draws a new appearance and adds the entries that go with it to `changes`.
    fn draw(
        &self,
        after: &EncodedAnnotation,
        changes: &mut EntryChanges,
        assets: &mut DocumentAssets,
    ) -> WriteResult<()> {
        let appearance = AnnotationAppearance::new(&self.after.content, self.font)?;
        let streams = appearance.draw(assets)?;
        let streams = streams
            .map(|streams| streams.to_pdf_object(&mut assets.objects))
            .transpose()?;
        changes.put(b"AP", streams);
        changes.put(b"AS", None);
        // The new appearance fills the rectangle as these entries state, whatever the
        // insets were before.
        for key in [b"Rect".as_slice(), b"RD"] {
            changes.put(key, after.0.get(key).cloned());
        }
        Ok(())
    }
}

/// The entries that represent an annotation.
struct EncodedAnnotation(Dictionary);

impl EncodedAnnotation {
    /// Whether the entries equal those of `other`, up to the rounding of a move.
    fn is_near(&self, other: &Self) -> bool {
        self.0.is_near(&other.0)
    }
}

/// Comparison of objects that disregards rounding.
trait IsNear {
    /// Whether the numbers in both are nearly, and all else exactly, the same.
    fn is_near(&self, other: &Self) -> bool;
}

impl IsNear for Dictionary {
    fn is_near(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .zip(other.iter())
                .all(|((key, value), (other_key, other))| key == other_key && value.is_near(other))
    }
}

impl IsNear for ObjectVariant {
    fn is_near(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Real(value), Self::Real(other)) => (value - other).abs() <= POSITION_TOLERANCE,
            (Self::Array(values), Self::Array(others)) => {
                values.len() == others.len()
                    && values
                        .iter()
                        .zip(others.iter())
                        .all(|(value, other)| value.is_near(other))
            }
            (Self::Dictionary(entries), Self::Dictionary(others)) => entries.is_near(others),
            _ => self == other,
        }
    }
}

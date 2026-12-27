//! Entries that belong to one kind of annotation.

use pdf_annotation_core::pdf_data::{
    CaretAnnotation, FreeTextDecoration, LinkInteraction, PathGeometry, TextAnnotation,
};

use crate::{
    annotation_style::{EdgeInsets, PointList, QuadPoints},
    dictionary_encoder::DictionaryEncoder,
    object_write_error::ObjectWriteResult,
    to_pdf_object::ByteString,
};

/// A part of an annotation that is spread over entries of the annotation's dictionary.
pub(crate) trait AnnotationEntries {
    /// Adds the entries to `dictionary`.
    ///
    /// # Errors
    /// Fails when a value has no PDF representation.
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()>;
}

impl AnnotationEntries for TextAnnotation {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"Open", self.open)?;
        dictionary.optional_name(b"Name", self.name.as_deref());
        dictionary.optional(b"State", self.state.as_deref().map(ByteString))?;
        dictionary.optional(b"StateModel", self.state_model.as_deref().map(ByteString))?;
        dictionary.optional_name(b"IT", self.intent.as_deref());
        Ok(())
    }
}

/// The destination is left out when there is an action, since only one of them may be given.
impl AnnotationEntries for LinkInteraction {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"QuadPoints", self.quads.as_deref().map(QuadPoints))?;
        dictionary.optional(b"H", self.highlight_mode.as_ref())?;
        match &self.action {
            Some(action) => dictionary.entry(b"A", action),
            None => dictionary.optional(b"Dest", self.destination.as_ref()),
        }
    }
}

/// Only the endings: the entry of the vertices depends on the kind of annotation.
impl AnnotationEntries for PathGeometry {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        match &self.endings {
            Some(endings) => dictionary.entry(b"LE", endings.as_slice()),
            None => Ok(()),
        }
    }
}

impl AnnotationEntries for FreeTextDecoration {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"RC", self.rich_contents.as_deref().map(ByteString))?;
        if let Some(callout) = &self.callout {
            dictionary.name(b"IT", b"FreeTextCallout");
            dictionary.entry(b"CL", &PointList(&callout.points))?;
        }
        dictionary.optional(b"BE", self.border_effect.as_ref())
    }
}

impl AnnotationEntries for CaretAnnotation {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"RD", self.difference_rect.map(EdgeInsets))?;
        dictionary.optional(b"Sy", self.style.as_ref())
    }
}

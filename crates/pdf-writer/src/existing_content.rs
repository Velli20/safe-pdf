//! Content added after that of an existing page.

use bytes::Bytes;
use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_document_edit::edited_objects::EditedObjects;
use pdf_graphics::transform::Transform;
use pdf_object_reader::{
    ObjectAccess, ObjectReader, dictionary::Dictionary, object_kind::ObjectKind,
    object_variant::ObjectVariant, pdf_array::PdfArray,
};
use pdf_object_writer::ObjectStore;

use crate::{
    content_builder::ContentBuilder, content_effects::ContentEffects,
    content_sections::ContentSections, error::WriteResult, resource_builder::ResourceBuilder,
};

/// The content of an existing page, with its effects.
#[derive(Default)]
pub(crate) struct ExistingContent {
    /// The elements of `/Contents`, as references.
    streams: Vec<ObjectVariant>,
    /// What it leaves behind.
    pub(crate) effects: ContentEffects,
}

impl ExistingContent {
    /// Reads the content of `page`, which uses `resources`.
    ///
    /// # Errors
    /// Fails when `/Contents` is neither a stream nor an array of streams.
    pub(crate) fn read(
        page: &Dictionary,
        resources: &ResourceBuilder,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> WriteResult<Self> {
        let content = reader.optional::<ContentStream>(page, b"Contents")?;
        let (Some(content), Some(entry)) = (content, page.get(b"Contents")) else {
            return Ok(Self::default());
        };
        let streams = match reader.session().resolve(entry)?.kind() {
            ObjectKind::Array => reader.read::<PdfArray>(entry)?.into_iter().collect(),
            _ => vec![entry.clone()],
        };
        let sections = ContentSections::read(&content.operators, resources, reader);
        Ok(Self {
            streams,
            effects: ContentEffects::of(&sections),
        })
    }

    /// The `/Contents` that draws the existing content mapped through `matrix`.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub(crate) fn transformed(
        self,
        matrix: &Transform,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectVariant> {
        let mut opening = ContentBuilder::default();
        opening.push(PdfOperatorVariant::SaveGraphicsState);
        opening.push(PdfOperatorVariant::ConcatMatrix { matrix: *matrix });
        let mut opening = opening.encode()?;
        opening.extend(self.effects.opening().encode()?);
        let mut closing = self.effects.closing();
        closing.push(PdfOperatorVariant::RestoreGraphicsState);

        let opening = objects.add_stream(opening)?;
        let closing = objects.add_stream(closing.encode()?)?;
        let mut streams = vec![ObjectVariant::Reference(opening.id())];
        streams.extend(self.streams);
        streams.push(ObjectVariant::Reference(closing.id()));
        Ok(ObjectVariant::Array(streams.into()))
    }

    /// The `/Contents` that draws the existing content, then `added` in the graphics state a
    /// page starts with.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub(crate) fn followed_by(
        self,
        added: &[u8],
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectVariant> {
        let mut streams = Vec::with_capacity(self.streams.len().saturating_add(2));
        let opening = self.effects.opening().encode()?;
        if !opening.is_empty() {
            let saves = objects.add_stream(opening)?;
            streams.push(ObjectVariant::Reference(saves.id()));
        }
        streams.extend(self.streams);

        let mut data = self.effects.closing().encode()?;
        data.extend_from_slice(added);
        let added = objects.add_stream(data)?;
        streams.push(ObjectVariant::Reference(added.id()));
        Ok(ObjectVariant::Array(streams.into()))
    }

    /// The `/Contents` that draws `added`, which restores the graphics state, and then the
    /// existing content.
    ///
    /// # Errors
    /// Fails when the document has no object numbers left.
    pub(crate) fn preceded_by(
        self,
        added: Bytes,
        objects: &mut ObjectStore,
    ) -> WriteResult<ObjectVariant> {
        let added = objects.add_stream(added)?;
        let mut streams = vec![ObjectVariant::Reference(added.id())];
        streams.extend(self.streams);
        Ok(ObjectVariant::Array(streams.into()))
    }
}

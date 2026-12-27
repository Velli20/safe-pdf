//! Content added after that of an existing page.

use std::collections::BTreeSet;

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::{
    marked_content_operators::MarkedContentProperties, variants::PdfOperatorVariant,
};
use pdf_object_reader::{
    ObjectAccess, ObjectReader, dictionary::Dictionary, object_kind::ObjectKind,
    object_variant::ObjectVariant, pdf_array::PdfArray,
};
use pdf_object_writer::ObjectStore;

use crate::{
    content_builder::ContentBuilder,
    edited_objects::EditedObjects,
    error::WriteResult,
    resource_builder::{ResourceBuilder, ResourceCategory},
};

/// The content of an existing page, with what it takes to undo its effect on the graphics
/// state.
pub(crate) struct ExistingContent {
    /// The elements of `/Contents`, as references.
    streams: Vec<ObjectVariant>,
    /// The saves needed before the content, so that one is left whatever it restores.
    saves: usize,
    /// The restores needed after the content to return to the state before it.
    restores: usize,
    /// The ends of marked content missing from the content.
    marked_content_ends: usize,
    /// The marked-content identifiers in use.
    pub(crate) marked_content: BTreeSet<u32>,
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
            return Ok(Self {
                streams: Vec::new(),
                saves: 0,
                restores: 0,
                marked_content_ends: 0,
                marked_content: BTreeSet::new(),
            });
        };
        let streams = match reader.session().resolve(entry)?.kind() {
            ObjectKind::Array => reader.read::<PdfArray>(entry)?.into_iter().collect(),
            _ => vec![entry.clone()],
        };

        let mut open_saves = 0_usize;
        let mut unmatched_restores = 0_usize;
        let mut open_marked_content = 0_usize;
        let mut marked_content = BTreeSet::new();
        for operator in &content.operators {
            match operator {
                PdfOperatorVariant::SaveGraphicsState => {
                    open_saves = open_saves.saturating_add(1);
                }
                PdfOperatorVariant::RestoreGraphicsState => match open_saves.checked_sub(1) {
                    Some(remaining) => open_saves = remaining,
                    None => unmatched_restores = unmatched_restores.saturating_add(1),
                },
                PdfOperatorVariant::BeginMarkedContent { .. } => {
                    open_marked_content = open_marked_content.saturating_add(1);
                }
                PdfOperatorVariant::BeginMarkedContentWithProps(begin) => {
                    open_marked_content = open_marked_content.saturating_add(1);
                    let properties: Option<Dictionary> = match begin.property_list() {
                        Some(MarkedContentProperties::Inline(properties)) => {
                            Some(properties.clone())
                        }
                        Some(MarkedContentProperties::Named(name)) => resources
                            .get(ResourceCategory::Properties, name)
                            .and_then(|properties| reader.read(properties).ok()),
                        None => None,
                    };
                    let identifier: Option<Option<u32>> = properties
                        .and_then(|properties| reader.optional(&properties, b"MCID").ok());
                    marked_content.extend(identifier.flatten());
                }
                PdfOperatorVariant::EndMarkedContent => {
                    open_marked_content = open_marked_content.saturating_sub(1);
                }
                _ => {}
            }
        }
        Ok(Self {
            streams,
            saves: unmatched_restores.saturating_add(1),
            restores: open_saves.saturating_add(1),
            marked_content_ends: open_marked_content,
            marked_content,
        })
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
        if self.saves > 0 {
            let mut content = ContentBuilder::default();
            content.push_repeated(&PdfOperatorVariant::SaveGraphicsState, self.saves);
            let saves = objects.add_stream(content.encode()?)?;
            streams.push(ObjectVariant::Reference(saves.id()));
        }
        streams.extend(self.streams);

        let mut content = ContentBuilder::default();
        content.push_repeated(&PdfOperatorVariant::RestoreGraphicsState, self.restores);
        content.push_repeated(
            &PdfOperatorVariant::EndMarkedContent,
            self.marked_content_ends,
        );
        let mut data = content.encode()?;
        data.extend_from_slice(added);
        let added = objects.add_stream(data)?;
        streams.push(ObjectVariant::Reference(added.id()));
        Ok(ObjectVariant::Array(streams.into()))
    }
}

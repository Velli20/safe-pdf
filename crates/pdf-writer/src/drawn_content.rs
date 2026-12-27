//! Finished drawings.

use bytes::Bytes;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    content_builder::ContentBuilder, content_canvas::ContentCanvas,
    dictionary_encoder::DictionaryEncoder, document_assets::DocumentAssets, error::WriteResult,
    marked_page::MarkedPage, object_write_error::ObjectWriteResult,
    resource_builder::ResourceBuilder,
};

/// What a page, form XObject or tiling pattern draws, with the resources it names.
#[derive(Debug)]
pub(crate) struct DrawnContent {
    /// The operators, as content-stream bytes.
    pub(crate) operators: Bytes,
    /// What the operators use.
    pub(crate) resources: ResourceBuilder,
}

impl DrawnContent {
    /// Collects what `draw` draws on an empty canvas, for content that can be drawn more than
    /// once.
    ///
    /// # Errors
    /// Propagates the failure of `draw`, and fails when an operand cannot be written.
    pub(crate) fn draw(
        assets: &mut DocumentAssets,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<Self> {
        let drawing = Drawing {
            content: ContentBuilder::default(),
            resources: ResourceBuilder::default(),
        };
        drawing.collect(assets, draw)
    }

    /// Collects what `draw` draws on `page`, sharing `resources` with its other content.
    ///
    /// # Errors
    /// Propagates the failure of `draw`, and fails when an operand cannot be written.
    pub(crate) fn draw_on_page(
        page: MarkedPage,
        resources: ResourceBuilder,
        assets: &mut DocumentAssets,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<Self> {
        let drawing = Drawing {
            content: ContentBuilder::new(Some(page)),
            resources,
        };
        drawing.collect(assets, draw)
    }

    /// The content as a stream with its resources, described further by `dictionary`.
    pub(crate) fn to_stream(
        &self,
        mut dictionary: DictionaryEncoder<'_>,
    ) -> ObjectWriteResult<ObjectVariant> {
        dictionary.entry(b"Resources", &self.resources)?;
        Ok(dictionary.finish_stream(self.operators.clone()))
    }
}

/// A drawing that is not finished.
struct Drawing {
    /// The operators so far.
    content: ContentBuilder,
    /// What they use.
    resources: ResourceBuilder,
}

impl Drawing {
    /// Finishes with what `draw` draws. When it fails, the structure tree forgets what was
    /// tagged.
    fn collect(
        mut self,
        assets: &mut DocumentAssets,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<DrawnContent> {
        let mut canvas = ContentCanvas::new(assets, &mut self.content, &mut self.resources);
        let drawn = draw(&mut canvas);
        match drawn.and_then(|()| self.content.encode()) {
            Ok(operators) => Ok(DrawnContent {
                operators: operators.into(),
                resources: self.resources,
            }),
            Err(error) => {
                assets.structure.forget_marked(self.content.marked());
                Err(error)
            }
        }
    }
}

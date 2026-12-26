//! Finished drawings.

use bytes::Bytes;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    content_builder::ContentBuilder, content_canvas::ContentCanvas,
    dictionary_encoder::DictionaryEncoder, document_assets::DocumentAssets, error::WriteResult,
    marked_page::MarkedPage, resource_builder::ResourceBuilder,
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
        let content = ContentBuilder::default();
        Self::collect(content, ResourceBuilder::default(), assets, draw)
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
        Self::collect(ContentBuilder::new(Some(page)), resources, assets, draw)
    }

    /// Appends what `draw` draws to `content`. When it fails, the structure tree forgets what
    /// was tagged.
    fn collect(
        mut content: ContentBuilder,
        mut resources: ResourceBuilder,
        assets: &mut DocumentAssets,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<Self> {
        let drawn = draw(&mut ContentCanvas::new(
            assets,
            &mut content,
            &mut resources,
        ));
        match drawn.and_then(|()| content.encode()) {
            Ok(operators) => Ok(Self {
                operators: operators.into(),
                resources,
            }),
            Err(error) => {
                assets.structure.forget_marked(content.marked());
                Err(error)
            }
        }
    }

    /// The content as a stream with its resources, described further by `dictionary`.
    pub(crate) fn to_stream(
        &self,
        mut dictionary: DictionaryEncoder<'_>,
    ) -> WriteResult<ObjectVariant> {
        dictionary.entry(b"Resources", &self.resources)?;
        Ok(dictionary.finish_stream(self.operators.clone()))
    }
}

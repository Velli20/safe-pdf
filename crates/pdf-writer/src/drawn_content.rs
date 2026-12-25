//! Finished drawings.

use bytes::Bytes;
use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    content_builder::ContentBuilder, content_canvas::ContentCanvas,
    dictionary_encoder::DictionaryEncoder, document_assets::DocumentAssets, error::WriteResult,
    resource_builder::ResourceBuilder,
};

/// What a page, form XObject or tiling pattern draws, with the resources it names.
#[derive(Debug)]
pub struct DrawnContent {
    /// The operators, as content-stream bytes.
    pub(crate) operators: Bytes,
    /// What the operators use.
    pub(crate) resources: ResourceBuilder,
}

impl DrawnContent {
    /// Collects what `draw` draws on an empty canvas.
    ///
    /// # Errors
    /// Propagates the failure of `draw`, and fails when an operand cannot be written.
    pub fn draw(
        assets: &mut DocumentAssets,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<Self> {
        Self::draw_with(ResourceBuilder::default(), assets, draw)
    }

    /// Collects what `draw` draws on an empty canvas that shares `resources` with other
    /// content.
    ///
    /// # Errors
    /// Propagates the failure of `draw`, and fails when an operand cannot be written.
    pub(crate) fn draw_with(
        mut resources: ResourceBuilder,
        assets: &mut DocumentAssets,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<Self> {
        let mut content = ContentBuilder::default();
        draw(&mut ContentCanvas::new(
            assets,
            &mut content,
            &mut resources,
        ))?;
        Ok(Self {
            operators: content.encode()?.into(),
            resources,
        })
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

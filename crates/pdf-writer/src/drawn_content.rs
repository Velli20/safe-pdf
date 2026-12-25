//! Finished drawings.

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    content_builder::ContentBuilder, content_canvas::ContentCanvas,
    dictionary_encoder::DictionaryEncoder, document_assets::DocumentAssets, error::WriteResult,
    resource_builder::ResourceBuilder,
};

/// What a page, form XObject or tiling pattern draws, with the resources it names.
#[derive(Debug, Default)]
pub struct DrawnContent {
    /// The operators.
    pub(crate) content: ContentBuilder,
    /// What the operators use.
    pub(crate) resources: ResourceBuilder,
}

impl DrawnContent {
    /// Collects what `draw` draws on an empty canvas.
    ///
    /// # Errors
    /// Propagates the failure of `draw`.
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
    /// Propagates the failure of `draw`.
    pub(crate) fn draw_with(
        resources: ResourceBuilder,
        assets: &mut DocumentAssets,
        draw: impl FnOnce(&mut ContentCanvas<'_>) -> WriteResult<()>,
    ) -> WriteResult<Self> {
        let mut drawn = Self {
            content: ContentBuilder::default(),
            resources,
        };
        draw(&mut ContentCanvas::new(
            assets,
            &mut drawn.content,
            &mut drawn.resources,
        ))?;
        Ok(drawn)
    }

    /// The content as a stream with its resources, described further by `dictionary`.
    pub(crate) fn to_stream(
        &self,
        mut dictionary: DictionaryEncoder<'_>,
    ) -> WriteResult<ObjectVariant> {
        dictionary.entry(b"Resources", &self.resources)?;
        Ok(dictionary.finish_stream(self.content.encode()?))
    }
}

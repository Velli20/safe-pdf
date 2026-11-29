use std::collections::HashSet;

use pdf_content_stream::ContentStream;

/// Maximum number of content streams that may be active at the same time.
///
/// The value is derived from PDFium. PDFium applies that limit while parsing nested
/// Form XObjects; Safe-PDF applies the same numeric limit while rendering any
/// nested content stream, including Forms, Type 3 glyph procedures, and tiling
/// patterns.
const MAX_CONTENT_STREAM_DEPTH: usize = 40;

/// Tracks the content streams active during rendering and refuses cycles.
///
/// A stream is identified by its address. An admitted stream stays borrowed by the
/// invocation drawing it until that invocation exits, so no two active streams share an
/// address. A stream reached again through shared resources (a form, a Type 3 font, or
/// a pattern decoded once and shared) is the same value, so it has the same address.
#[derive(Default)]
pub(crate) struct ContentStreamRenderState {
    /// Addresses of the streams that currently have an admitted invocation.
    active_streams: HashSet<usize>,
}

/// Records the stream whose active entry must be released when an invocation finishes.
pub(crate) struct ContentStreamInvocation {
    /// Address of the admitted content stream.
    stream: usize,
}

impl ContentStreamRenderState {
    /// Admits an invocation unless it nests too deeply or re-enters an active stream.
    ///
    /// Like PDFium for Form XObjects, a stream that is already being drawn is not drawn
    /// again inside itself. A cycle through Forms, Type 3 glyphs, or tiling patterns
    /// otherwise multiplies work at every level where it branches.
    pub(crate) fn enter(&mut self, stream: &ContentStream) -> Option<ContentStreamInvocation> {
        let stream = std::ptr::from_ref(stream).addr();
        // Every admitted stream is active, so the set size is the current depth.
        if self.active_streams.len() >= MAX_CONTENT_STREAM_DEPTH
            || !self.active_streams.insert(stream)
        {
            return None;
        }
        Some(ContentStreamInvocation { stream })
    }

    /// Releases the active entry acquired by [`Self::enter`].
    ///
    /// Reusing a stream after its invocation has finished is ordinary rendering.
    pub(crate) fn exit(&mut self, invocation: ContentStreamInvocation) {
        let _ = self.active_streams.remove(&invocation.stream);
    }
}

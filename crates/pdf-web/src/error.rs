//! Errors at the browser orchestration and interaction boundary.

/// Failure while preparing a page, browser presentation, or host interaction.
#[derive(Debug, thiserror::Error)]
pub enum WebError {
    /// The backend-neutral annotation layer rejected an import, projection, or edit.
    #[error(transparent)]
    Annotations(#[from] pdf_annotation_core::AnnotationLayerError),
    /// Browser wire serialization or decoding failed.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// Invalid host geometry or event input.
    #[error("invalid web input: {0}")]
    InvalidInput(&'static str),
    /// The document has no page with this number, or it was removed.
    #[error("the document has no page {0}")]
    UnknownPage(u32),
    /// Host identifiers or resources exceed their supported range.
    #[error("web resource limit exceeded")]
    ResourceLimit,
    /// A Canvas 2D operation failed.
    #[error(transparent)]
    Backend(#[from] pdf_graphics_web::WebCanvasBackendError),
    /// PDF interpretation failed.
    #[error(transparent)]
    Canvas(#[from] pdf_canvas::error::PdfCanvasError),
    /// The PDF file could not be read.
    #[error(transparent)]
    Read(#[from] pdf_document::error::PdfReaderError),
    /// An object of the PDF file could not be decoded.
    #[error(transparent)]
    Object(#[from] pdf_object_reader::ObjectReadError),
    /// The document could not be edited or saved.
    #[error(transparent)]
    Write(#[from] pdf_writer::WriteError),
    /// The certificates given by the host cannot be read.
    #[error(transparent)]
    Certificate(#[from] pdf_signature::CertificateError),
    /// The document could not be signed.
    #[error(transparent)]
    Signing(#[from] pdf_signature::SigningError),
    /// Form data could not be read or written.
    #[error(transparent)]
    FormData(#[from] pdf_form_data::FormDataError),
    /// A font for new text could not be prepared.
    #[error(transparent)]
    Text(#[from] pdf_text_engine::TextError),
    /// Shared viewport validation failed.
    #[error(transparent)]
    Viewport(#[from] pdf_canvas::ViewportError),
    /// Host coordinate conversion failed.
    #[error(transparent)]
    Transform(#[from] pdf_graphics::transform::TransformError),
    /// Page lookup or rendering failed.
    #[error(transparent)]
    Renderer(#[from] pdf_renderer::PdfRendererError),
    /// A renderer-owned text-selection operation failed.
    #[error(transparent)]
    TextSelection(#[from] pdf_renderer::TextSelectionError),
    /// Document export failed.
    #[error(transparent)]
    Export(#[from] pdf_export::ExportError),
    /// Pixel dimensions did not match the RGBA buffer length.
    #[error(transparent)]
    ImageSize(#[from] pdf_graphics::ImageSizeError),
}

/// Result for browser orchestration and interaction APIs.
pub type WebResult<T> = Result<T, WebError>;

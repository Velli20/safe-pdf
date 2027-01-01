//! What saving changes would do to the signatures of a document.

use pdf_document::document::PdfDocument;
use pdf_object_reader::ObjectSource;

use crate::{
    change_analysis::ChangeAnalysis,
    document_state::DocumentState,
    signature_field::SignatureField,
    signature_report::{ChangeStatus, LaterChanges},
};

/// Changes to a document that are not saved yet.
pub struct PendingChanges<'a, S: ObjectSource> {
    /// The document as it was read.
    pub document: &'a PdfDocument,
    /// The document as it would be saved.
    pub edited: DocumentState<S>,
}

/// What pending changes mean for one signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureImpact {
    /// The full name of the signature field.
    pub field: String,
    /// The pending changes. Those that are in the file already are not included.
    pub changes: LaterChanges,
}

impl SignatureImpact {
    /// Whether the changes break the signature. Those of which that is not known count too.
    #[must_use]
    pub fn breaks_signature(&self) -> bool {
        self.changes.status() > ChangeStatus::Permitted
    }
}

impl<S: ObjectSource + Copy> PendingChanges<'_, S> {
    /// What the changes would do to each signature when they are appended to the file. A file
    /// that is written anew instead keeps no signature intact.
    #[must_use]
    pub fn impacts(&self) -> Vec<SignatureImpact> {
        let objects = self.document.objects().source();
        let trailer = &self.document.origin().trailer().dictionary;
        let fields = SignatureField::list(&DocumentState::new(objects, trailer));
        fields
            .iter()
            .map(|field| SignatureImpact {
                field: field.name.clone(),
                changes: ChangeAnalysis::compare(
                    DocumentState::new(objects, trailer),
                    DocumentState::new(*self.edited.reader.source(), &self.edited.trailer),
                    &field.policy(&fields),
                ),
            })
            .collect()
    }
}

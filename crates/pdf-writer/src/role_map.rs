//! The structure types of a document that PDF 1.7 does not define.

use pdf_object_reader::{dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName};

use crate::{
    error::{WriteError, WriteResult},
    save_options::PdfVersion,
    structure_role::StructureRole,
};

/// The structure types of a document that PDF 1.7 does not define, with those they are
/// treated as.
#[derive(Debug, Default)]
pub(crate) struct RoleMap {
    /// The names of the standard types, by the name of the document's own.
    pub(crate) entries: Dictionary,
}

impl RoleMap {
    /// Maps `role`, unless it is a standard type.
    ///
    /// # Errors
    /// Fails when its name is already mapped to another type.
    pub(crate) fn add(&mut self, role: &StructureRole) -> WriteResult<()> {
        let mut role = role;
        while let Some(standard) = role.mapped_to() {
            let name = role.name(PdfVersion::V1_7)?;
            let target = ObjectVariant::name_from_bytes(&standard.name(PdfVersion::V1_7)?);
            match self.entries.get(&name) {
                // The document may map types it shares with a later version in its own way.
                Some(known) if *known != target && matches!(role, StructureRole::Custom { .. }) => {
                    return Err(WriteError::RoleMappedTwice(PdfName::from_bytes(&*name)));
                }
                Some(_) => {}
                None => {
                    self.entries.insert(&*name, target);
                }
            }
            role = standard;
        }
        Ok(())
    }
}

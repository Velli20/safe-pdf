//! Copies of the annotations on copied pages.

use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    copied_form_fonts::CopiedFormFonts, edited_document::EditedDocument, error::WriteResult,
    object_copier::ObjectCopier,
};

/// The entries that refer to other annotations of the page.
const RELATED_ENTRIES: [&[u8]; 3] = [b"Popup", b"IRT", b"Parent"];

/// An annotation on a copied page.
pub(crate) struct CopiedAnnotation {
    /// The copy.
    pub(crate) target: ObjectId,
    /// The copy of its page.
    pub(crate) page: ObjectId,
    /// The copy of the field it displays, unless it is that field itself.
    pub(crate) field: Option<ObjectId>,
    /// The entries of the original.
    pub(crate) entries: Dictionary,
}

impl CopiedAnnotation {
    /// Whether this displays a form field.
    pub(crate) fn is_widget(&self) -> bool {
        self.entries.get(b"Subtype") == Some(&ObjectVariant::name_from_bytes(b"Widget"))
    }

    /// Writes the copy.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn write(
        self,
        fonts: &mut CopiedFormFonts<'_>,
        copier: &mut ObjectCopier<'_>,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let is_widget = self.is_widget();
        let mut entries = self.entries;
        entries.take(b"P");
        entries.take(b"StructParent");
        for key in RELATED_ENTRIES {
            // What the page does not list has no copy, and must not be shared with the original.
            if let Some(ObjectVariant::Reference(related)) = entries.get(key)
                && copier.copy_of(*related).is_none()
            {
                entries.take(key);
            }
        }
        if is_widget {
            fonts.adapt(&mut entries, copier, document)?;
            fonts.copy_appearances(&entries, copier, document)?;
        }
        let objects = &mut document.assets.objects;
        let mut copy = copier.copy_dictionary(&entries, objects)?;
        copy.insert(b"P", ObjectVariant::Reference(self.page));
        if let Some(field) = self.field {
            copy.insert(b"Parent", ObjectVariant::Reference(field));
        }
        objects.replace(self.target, ObjectVariant::Dictionary(copy));
        Ok(())
    }
}

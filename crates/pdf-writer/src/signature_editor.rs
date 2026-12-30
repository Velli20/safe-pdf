//! Addition of a signature to an existing document.

use pdf_document_edit::{
    edited_form::{EditedForm, ExistingField},
    edited_page_tree::EditedPageTree,
};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_object_writer::ObjectRef;

use crate::{
    edited_annotation_list::EditedAnnotationList,
    edited_document::EditedDocument,
    error::{WriteError, WriteResult},
    interactive_form::InteractiveFormBuilder,
    page_editor::PageEditor,
    signature::SignatureRequest,
};

/// Adds the signature dictionary, and the field if the document has none to hold it.
pub(crate) struct SignatureEditor<'a> {
    /// The document.
    document: &'a mut EditedDocument,
    /// The current page tree.
    tree: &'a EditedPageTree,
    /// The form.
    form: EditedForm,
}

impl<'a> SignatureEditor<'a> {
    /// Reads the form of the document `pages` belong to.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn new(pages: PageEditor<'a>) -> WriteResult<Self> {
        let PageEditor { document, tree } = pages;
        Ok(Self {
            form: EditedForm::read(document.objects())?,
            document,
            tree,
        })
    }

    /// Adds the signature `request` asks for, still without its contents, and returns the
    /// object holding it.
    ///
    /// # Errors
    /// Fails when the field is signed already or is not for signatures, when a certifying
    /// signature would not be the first, or when a new field has no page to be on.
    pub(crate) fn add(mut self, request: &SignatureRequest<'_>) -> WriteResult<ObjectId> {
        let fields = self.form.fields(self.document.objects());
        if request.certification.is_some() && fields.iter().any(ExistingField::is_signed) {
            return Err(WriteError::CertificationNotFirst);
        }
        let existing = fields
            .into_iter()
            .find(|field| field.name == request.field_name);
        let signature = match existing {
            Some(field) => self.sign_field(&field, request)?,
            None => self.add_field(request)?,
        };
        if request.certification.is_some() {
            self.certify(signature)?;
        }
        self.form.declare_signature();
        self.form.write(&mut self.document.editor())?;
        Ok(signature)
    }

    /// Makes the signature the value of the existing field `field`.
    fn sign_field(
        &mut self,
        field: &ExistingField,
        request: &SignatureRequest<'_>,
    ) -> WriteResult<ObjectId> {
        if !field.is_signature() {
            return Err(WriteError::FieldNameTaken(field.name.clone()));
        }
        if field.is_signed() {
            return Err(WriteError::FieldAlreadySigned(field.name.clone()));
        }
        let signature = self.document.assets.objects.add(request)?.id();
        self.document.edit_dictionary(field.object, |field| {
            field.insert(b"V", ObjectVariant::Reference(signature));
        })?;
        Ok(signature)
    }

    /// Adds a field with the signature to the first page.
    fn add_field(&mut self, request: &SignatureRequest<'_>) -> WriteResult<ObjectId> {
        let page = self
            .tree
            .locate(0)
            .and_then(|position| self.tree.page(position))
            .ok_or(WriteError::PageOutOfRange(0))?;
        let objects = &mut self.document.assets.objects;
        let mut added = InteractiveFormBuilder::default();
        let field = added.add_signature(request, ObjectRef::from_id(page), objects)?;
        added.write_to(&mut self.form, self.document)?;

        let mut annotations = EditedAnnotationList::load(page, true, self.document);
        annotations.append(field.widget);
        annotations.write(self.document)?;
        if self.is_tagged()? {
            field.tag(&mut self.document.assets.structure);
        }
        Ok(field.signature)
    }

    /// Whether the document has a logical structure, or is given one.
    fn is_tagged(&self) -> WriteResult<bool> {
        if !self.document.assets.structure.is_empty() {
            return Ok(true);
        }
        let catalog = self.document.catalog()?;
        Ok(catalog.get(b"StructTreeRoot").is_some())
    }

    /// Declares in the catalog that `signature` restricts later changes.
    fn certify(&mut self, signature: ObjectId) -> WriteResult<()> {
        let catalog = self.document.catalog()?;
        let permissions = self.document.reader().optional(&catalog, b"Perms")?;
        let mut permissions: Dictionary = permissions.unwrap_or_default();
        permissions.insert(b"DocMDP", ObjectVariant::Reference(signature));
        self.document.edit_catalog(|catalog| {
            catalog.insert(b"Perms", ObjectVariant::Dictionary(permissions));
        })
    }
}

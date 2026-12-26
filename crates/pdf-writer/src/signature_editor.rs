//! Addition of a signature to an existing document.

use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    document_assets::DocumentAssets,
    edited_annotation_list::EditedAnnotationList,
    edited_catalog::EditedCatalog,
    edited_form::{EditedForm, ExistingField},
    edited_objects::EditedObjects,
    edited_page_tree::EditedPageTree,
    error::{WriteError, WriteResult},
    interactive_form::InteractiveFormBuilder,
    object_ref::ObjectRef,
    page_editor::PageEditor,
    signature::SignatureRequest,
};

/// Adds the signature dictionary, and the field if the document has none to hold it.
pub(crate) struct SignatureEditor<'a> {
    /// The document as it was read.
    document: &'a PdfDocument,
    /// The added and changed objects.
    assets: &'a mut DocumentAssets,
    /// The current page tree.
    tree: &'a EditedPageTree,
    /// The form.
    form: EditedForm<'a>,
}

impl<'a> SignatureEditor<'a> {
    /// Reads the form of the document `pages` belong to.
    ///
    /// # Errors
    /// Fails when the catalog cannot be read.
    pub(crate) fn new(pages: PageEditor<'a>) -> WriteResult<Self> {
        let PageEditor {
            document,
            assets,
            tree,
        } = pages;
        Ok(Self {
            document,
            form: EditedForm::read(document, &assets.objects)?,
            assets,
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
        let fields = self.form.fields(&self.assets.objects);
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
        self.form.write(&mut self.assets.objects)?;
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
        let objects = &mut self.assets.objects;
        let signature = objects.add(request)?.id();
        objects.edit_dictionary(self.document, field.object, |field| {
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
        let objects = &mut self.assets.objects;
        let mut added = InteractiveFormBuilder::default();
        let field = added.add_signature(request, ObjectRef::from_id(page), objects)?;
        self.form.add_fields(&added, objects)?;

        let mut annotations = EditedAnnotationList::load(page, true, self.document, objects);
        annotations.append(field.widget);
        annotations.write(self.document, objects)?;
        if self.is_tagged()? {
            field.tag(&mut self.assets.structure);
        }
        Ok(field.signature)
    }

    /// Whether the document has a logical structure, or is given one.
    fn is_tagged(&self) -> WriteResult<bool> {
        if !self.assets.structure.is_empty() {
            return Ok(true);
        }
        let catalog = EditedCatalog::read(self.document, &self.assets.objects)?;
        Ok(catalog.dictionary.get(b"StructTreeRoot").is_some())
    }

    /// Declares in the catalog that `signature` restricts later changes.
    fn certify(&mut self, signature: ObjectId) -> WriteResult<()> {
        let objects = &mut self.assets.objects;
        let mut catalog = EditedCatalog::read(self.document, objects)?;
        let mut permissions: Dictionary = EditedObjects::new(self.document, objects)
            .reader()
            .optional(&catalog.dictionary, b"Perms")?
            .unwrap_or_default();
        permissions.insert(b"DocMDP", ObjectVariant::Reference(signature));
        catalog
            .dictionary
            .insert(b"Perms", ObjectVariant::Dictionary(permissions));
        catalog.write(objects);
        Ok(())
    }
}

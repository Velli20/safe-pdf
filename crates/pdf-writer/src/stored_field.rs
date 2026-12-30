//! The fields, groups and widgets of a form as they are stored.

use pdf_object_reader::{
    ObjectReader, ObjectSource, ReadResult, dictionary::Dictionary, object_id::ObjectId,
    object_variant::ObjectVariant, pdf_array::PdfArray, pdf_name::PdfName,
};

/// A node of the hierarchy of a form: a field, a group of fields, or a widget.
///
/// The entries that place a node in the hierarchy are read and written only here.
#[derive(Clone, Default)]
pub(crate) struct StoredField {
    /// The object holding the node; `None` when it is held directly.
    pub(crate) object: Option<ObjectId>,
    /// Its entries.
    pub(crate) entries: Dictionary,
}

impl StoredField {
    /// Reads the node that the object `id` holds.
    ///
    /// # Errors
    /// Fails when there is no dictionary.
    pub(crate) fn read<S: ObjectSource>(
        id: ObjectId,
        reader: &ObjectReader<S>,
    ) -> ReadResult<Self> {
        Self::from_member(&ObjectVariant::Reference(id), reader)
    }

    /// Reads the element `member` of a list of nodes.
    ///
    /// # Errors
    /// Fails when it is no dictionary.
    pub(crate) fn from_member<S: ObjectSource>(
        member: &ObjectVariant,
        reader: &ObjectReader<S>,
    ) -> ReadResult<Self> {
        Ok(Self {
            object: match member {
                ObjectVariant::Reference(id) => Some(*id),
                _ => None,
            },
            entries: reader.read(member)?,
        })
    }

    /// Whether the node states a part of the full name, which widgets do not unless they are
    /// their own field.
    pub(crate) fn is_named(&self) -> bool {
        self.entries.get(b"T").is_some()
    }

    /// The part of the full name that the nodes above do not state, if it can be read.
    pub(crate) fn name<S: ObjectSource>(&self, reader: &ObjectReader<S>) -> Option<String> {
        reader.lenient(&self.entries, b"T")
    }

    /// Sets the part of the full name that the nodes above do not state.
    pub(crate) fn set_name(&mut self, name: ObjectVariant) {
        self.entries.insert(b"T", name);
    }

    /// The type of field, unless a node above states it or it cannot be read.
    pub(crate) fn kind<S: ObjectSource>(&self, reader: &ObjectReader<S>) -> Option<PdfName> {
        reader.lenient(&self.entries, b"FT")
    }

    /// The object holding the node, if fields can be added to it.
    pub(crate) fn as_group(&self) -> Option<ObjectId> {
        // What has a type is a field, whose kids are widgets.
        let is_group = self.entries.get(b"FT").is_none() && self.entries.get(b"Kids").is_some();
        self.object.filter(|_| is_group)
    }

    /// Places the node below `parent`, or at the top of the form. The other direction,
    /// [`Self::set_kids`], is up to the caller.
    pub(crate) fn set_parent(&mut self, parent: Option<ObjectId>) {
        match parent {
            Some(parent) => self
                .entries
                .insert(b"Parent", ObjectVariant::Reference(parent)),
            None => self.entries.take(b"Parent"),
        };
    }

    /// The nodes below, which is none when there is no list of them.
    ///
    /// # Errors
    /// Fails when the list cannot be read.
    pub(crate) fn kids<S: ObjectSource>(&self, reader: &ObjectReader<S>) -> ReadResult<PdfArray> {
        let kids = reader.optional(&self.entries, b"Kids")?;
        Ok(kids.unwrap_or_default())
    }

    /// Lists `kids` as the nodes below.
    pub(crate) fn set_kids(&mut self, kids: PdfArray) {
        self.entries.insert(b"Kids", ObjectVariant::Array(kids));
    }

    /// Takes the node out of the hierarchy, along with those below it.
    pub(crate) fn detach(&mut self) {
        self.set_parent(None);
        self.entries.take(b"Kids");
    }
}

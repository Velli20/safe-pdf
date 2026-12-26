//! The hierarchy the names of form fields describe.

use pdf_annotation_core::fields::FieldId;

use crate::{
    error::{WriteError, WriteResult},
    signature_field::SignatureField,
};

/// The character between the parts of a field's full name.
pub(crate) const NAME_SEPARATOR: char = '.';

/// A field, or a group of fields whose names start alike.
#[derive(Debug)]
pub(crate) struct FieldNode {
    /// The part of the full name that the nodes above do not state.
    pub(crate) name: String,
    /// What the name stands for.
    pub(crate) content: FieldNodeContent,
}

/// What a [`FieldNode`] stands for.
#[derive(Debug)]
pub(crate) enum FieldNodeContent {
    /// A field.
    Field(FieldId),
    /// The field of the signature added on saving.
    Signature(SignatureField),
    /// The fields and groups below the name.
    Group(FieldTree),
}

/// Fields and groups with the same names before theirs, in the order they were added.
#[derive(Debug, Default)]
pub(crate) struct FieldTree {
    /// The fields and groups.
    pub(crate) nodes: Vec<FieldNode>,
}

impl FieldTree {
    /// Adds `content` under its full name `name`.
    ///
    /// # Errors
    /// Fails when a part of the name is empty, or a field or group already has the name.
    pub(crate) fn insert(&mut self, name: &str, content: FieldNodeContent) -> WriteResult<()> {
        if name.split(NAME_SEPARATOR).any(str::is_empty) {
            return Err(WriteError::InvalidFieldName(name.to_owned()));
        }
        let (groups, name_in_group) = name.rsplit_once(NAME_SEPARATOR).unwrap_or(("", name));
        let mut tree = self;
        for group in groups.split(NAME_SEPARATOR).filter(|part| !part.is_empty()) {
            tree = tree
                .group(group)
                .ok_or_else(|| WriteError::FieldNameTaken(name.to_owned()))?;
        }
        if tree.nodes.iter().any(|node| node.name == name_in_group) {
            return Err(WriteError::FieldNameTaken(name.to_owned()));
        }
        tree.nodes.push(FieldNode {
            name: name_in_group.to_owned(),
            content,
        });
        Ok(())
    }

    /// The group `name`, created if there is none; `None` when a field has the name.
    fn group(&mut self, name: &str) -> Option<&mut Self> {
        let known = self.nodes.iter().position(|node| node.name == name);
        let index = known.unwrap_or(self.nodes.len());
        if known.is_none() {
            self.nodes.push(FieldNode {
                name: name.to_owned(),
                content: FieldNodeContent::Group(Self::default()),
            });
        }
        match &mut self.nodes.get_mut(index)?.content {
            FieldNodeContent::Group(tree) => Some(tree),
            FieldNodeContent::Field(_) | FieldNodeContent::Signature(_) => None,
        }
    }
}

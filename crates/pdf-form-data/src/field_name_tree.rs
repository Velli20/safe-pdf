//! The hierarchy that the names of fields describe.

use std::collections::BTreeMap;

use crate::{
    data_collector::MAX_NAME_PARTS,
    error::{FormDataError, FormDataResult},
    form_data::{FormData, FormDataValue},
};

/// A field or group with those below it.
#[derive(Default)]
pub(crate) struct NamedNode<'a> {
    /// The part of the name that the groups above do not state.
    pub(crate) name: &'a str,
    /// The value; `None` for one that is only a group.
    pub(crate) value: Option<&'a FormDataValue>,
    /// The fields and groups below, in the order in which they are first named.
    pub(crate) kids: Vec<NamedNode<'a>>,
    /// The indices of those by their names.
    indices: BTreeMap<&'a str, usize>,
}

impl<'a> NamedNode<'a> {
    /// The hierarchy of all fields in `data`, below a node without a name.
    ///
    /// # Errors
    /// Fails when a name has too many parts.
    pub(crate) fn root(data: &'a FormData) -> FormDataResult<Self> {
        let mut root = Self::default();
        for field in &data.fields {
            if field.name.split('.').nth(MAX_NAME_PARTS).is_some() {
                return Err(FormDataError::TooLarge);
            }
            let mut node = Some(&mut root);
            for part in field.name.split('.') {
                node = node.and_then(|node| node.kid(part));
            }
            if let Some(node) = node {
                node.value = Some(&field.value);
            }
        }
        Ok(root)
    }

    /// The node `name` below this one, which is added if there is none.
    fn kid(&mut self, name: &'a str) -> Option<&mut Self> {
        let index = *self.indices.entry(name).or_insert(self.kids.len());
        if index == self.kids.len() {
            self.kids.push(Self {
                name,
                ..Self::default()
            });
        }
        self.kids.get_mut(index)
    }
}

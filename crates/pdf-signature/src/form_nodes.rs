//! The fields, groups and widgets of a form.

use std::collections::BTreeMap;

use pdf_object_reader::{
    ObjectSource, dictionary::Dictionary, object_variant::ObjectVariant, pdf_array::PdfArray,
    pdf_name::PdfName,
};

use crate::document_state::DocumentState;

/// A field, a group of fields, or a widget.
#[derive(Debug, Clone, Default)]
pub(crate) struct FormNode {
    /// The full name of the field, or of the one a widget displays.
    pub(crate) name: String,
    /// The type of field, which can be stated by a group above.
    kind: Option<PdfName>,
    /// The entries.
    pub(crate) entries: Dictionary,
}

impl FormNode {
    /// Whether this is a field for a signature, or displays one.
    pub(crate) fn is_signature(&self) -> bool {
        let kind = self.kind.as_ref().map(PdfName::as_bytes);
        kind == Some(b"Sig")
    }

    /// The node with the entries `entries` in `group`.
    fn new<S: ObjectSource>(
        entries: Dictionary,
        group: Option<&Self>,
        document: &DocumentState<S>,
    ) -> Self {
        let own: Option<String> = document.reader.lenient(&entries, b"T");
        let group_name = group.map(|group| group.name.as_str());
        let name = match (group_name.filter(|name| !name.is_empty()), own) {
            (Some(group), Some(own)) => format!("{group}.{own}"),
            (Some(group), None) => group.to_owned(),
            (None, own) => own.unwrap_or_default(),
        };
        let kind = document.reader.lenient(&entries, b"FT");
        Self {
            name,
            kind: kind.or_else(|| group?.kind.clone()),
            entries,
        }
    }
}

/// An object in a list of nodes that has not been read yet.
struct PendingNode {
    /// The number of the object.
    number: u32,
    /// The group it is in.
    group: Option<FormNode>,
}

impl PendingNode {
    /// The objects that the entry `key` of `entries` lists as nodes of `group`.
    fn list<S: ObjectSource>(
        entries: &Dictionary,
        key: &[u8],
        group: Option<&FormNode>,
        document: &DocumentState<S>,
    ) -> Vec<Self> {
        let members: Option<PdfArray> = document.reader.lenient(entries, key);
        let members = members.unwrap_or_default().into_iter();
        members
            .filter_map(|member| match member {
                ObjectVariant::Reference(id) => Some(Self {
                    number: id.number,
                    group: group.cloned(),
                }),
                _ => None,
            })
            .collect()
    }
}

/// The nodes of a form, by the numbers of the objects holding them.
///
/// Nodes that another one holds directly are not included.
#[derive(Debug, Default)]
pub(crate) struct FormNodes {
    /// The nodes.
    pub(crate) nodes: BTreeMap<u32, FormNode>,
}

impl FormNodes {
    /// Reads the form of `document`. One that cannot be read has no nodes.
    pub(crate) fn read<S: ObjectSource>(document: &DocumentState<S>) -> Self {
        let form: Option<Dictionary> = document.reader.lenient(&document.catalog(), b"AcroForm");
        let form = form.unwrap_or_default();
        let mut nodes = BTreeMap::new();
        let mut pending = PendingNode::list(&form, b"Fields", None, document);
        while let Some(PendingNode { number, group }) = pending.pop() {
            if nodes.contains_key(&number) {
                continue;
            }
            let node = FormNode::new(document.entries(number), group.as_ref(), document);
            pending.extend(PendingNode::list(
                &node.entries,
                b"Kids",
                Some(&node),
                document,
            ));
            nodes.insert(number, node);
        }
        Self { nodes }
    }
}

//! Changes to the page tree of an existing document.

use std::{
    collections::{HashMap, VecDeque},
    iter,
};

use pdf_document::page_geometry::PageGeometry;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};
use pdf_object_writer::ObjectStore;

use crate::{
    edited_page_tree_loader::EditedPageTreeLoader,
    error::{DocumentEditError, DocumentEditResult},
    object_editor::ObjectEditor,
    source_page_tree::{SourceKid, SourceNode},
};

/// Identifies an intermediate node of an [`EditedPageTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeIndex(pub(crate) usize);

/// The root is loaded first.
const ROOT: NodeIndex = NodeIndex(0);

/// A place among the kids of a node.
#[derive(Debug, Clone, Copy)]
pub struct KidPosition {
    /// The node.
    pub parent: NodeIndex,
    /// The index in its `/Kids`.
    position: usize,
}

/// A page or node below another node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kid {
    /// A page, by the object holding it.
    Page(ObjectId),
    /// An intermediate node.
    Branch(NodeIndex),
}

/// An intermediate node.
#[derive(Clone)]
pub struct TreeNode {
    /// The object holding the node.
    pub(crate) object: ObjectId,
    /// The entries as read. `/Kids` and `/Count` are brought up to date on writing.
    pub(crate) dictionary: Dictionary,
    /// The node above; `None` for the root.
    pub(crate) parent: Option<NodeIndex>,
    /// The kids, in page order.
    pub(crate) kids: Vec<Kid>,
    /// The number of pages below, at any depth.
    pub(crate) page_count: usize,
    /// Whether the node differs from the one in the source document.
    pub(crate) changed: bool,
}

impl TreeNode {
    /// Makes the page or node with `entries` refer to this node as the one above it. Listing it
    /// among the kids is separate, since only that changes this node.
    pub fn adopt(&self, entries: &mut Dictionary) {
        entries.insert(b"Parent", ObjectVariant::Reference(self.object));
    }
}

/// The page tree of a document, kept in its original shape so that a change to one page
/// rewrites only the nodes above it.
#[derive(Clone)]
pub struct EditedPageTree {
    /// The intermediate nodes. Removed ones stay, unlinked.
    pub(crate) nodes: Vec<TreeNode>,
    /// The pages by their numbers: those the tree was read with, in their order then, followed
    /// by the added ones. Removed ones stay.
    pub numbered_pages: Vec<ObjectId>,
}

impl EditedPageTree {
    /// Reads the page tree of `document`.
    ///
    /// Every node has to be an object of its own, listed once. Those of a malformed tree that
    /// are not become new objects.
    ///
    /// # Errors
    /// Fails when the tree cannot be read or no object numbers are left.
    pub fn load(document: &mut ObjectEditor<'_>) -> DocumentEditResult<Self> {
        let catalog = document.objects().catalog()?;
        let root: SourceNode = document.reader().required(&catalog, b"Pages")?;
        let object = catalog.reference(b"Pages");

        let tree =
            EditedPageTreeLoader::new(document.changed).load(SourceKid { object, node: root })?;
        if object.is_none()
            && let Some(root) = tree.node(ROOT)
        {
            document.edit_catalog(|catalog| {
                catalog.insert(b"Pages", ObjectVariant::Reference(root.object));
            })?;
        }
        Ok(tree)
    }

    /// Finds the page at `index`.
    pub fn locate(&self, index: usize) -> Option<KidPosition> {
        let mut remaining = index;
        let mut parent = ROOT;
        'descend: loop {
            for (position, kid) in self.node(parent)?.kids.iter().enumerate() {
                let page_count = match kid {
                    Kid::Page(_) => 1,
                    Kid::Branch(branch) => self.node(*branch)?.page_count,
                };
                if let Some(after) = remaining.checked_sub(page_count) {
                    remaining = after;
                    continue;
                }
                match kid {
                    Kid::Page(_) => return Some(KidPosition { parent, position }),
                    Kid::Branch(branch) => {
                        parent = *branch;
                        continue 'descend;
                    }
                }
            }
            return None;
        }
    }

    /// Finds the place for a page inserted before the one at `index`, or after the last one
    /// when `index` is the page count.
    pub fn insertion_point(&self, index: usize) -> Option<KidPosition> {
        let root = self.node(ROOT)?;
        if index < root.page_count {
            return self.locate(index);
        }
        if index > root.page_count {
            return None;
        }
        let Some(last) = index.checked_sub(1) else {
            return Some(KidPosition {
                parent: ROOT,
                position: root.kids.len(),
            });
        };
        let KidPosition { parent, position } = self.locate(last)?;
        Some(KidPosition {
            parent,
            position: position.saturating_add(1),
        })
    }

    /// The object of the page at `position`.
    pub fn page(&self, position: KidPosition) -> Option<ObjectId> {
        match self.node(position.parent)?.kids.get(position.position)? {
            Kid::Page(object) => Some(*object),
            Kid::Branch(_) => None,
        }
    }

    /// The object of `node`.
    pub fn object(&self, node: NodeIndex) -> Option<ObjectId> {
        self.node(node).map(|node| node.object)
    }

    /// The entries of `node` and of each node above it, which pages inherit from.
    pub fn ancestry(&self, node: NodeIndex) -> impl Iterator<Item = &Dictionary> {
        iter::successors(self.node(node), |node| self.node(node.parent?))
            .map(|node| &node.dictionary)
    }

    /// Adds the boxes and rotation that a page below `node` inherits to its `entries`.
    pub fn inherit_geometry(&self, node: NodeIndex, entries: &mut Dictionary) {
        for ancestor in self.ancestry(node) {
            entries.fill_absent(ancestor, &PageGeometry::KEYS);
        }
    }

    /// Lists the new `page` at `position`, and gives it the next number.
    pub fn add(&mut self, position: KidPosition, page: ObjectId) {
        self.numbered_pages.push(page);
        self.insert(position, page);
    }

    /// Lists `page`, which has a number, at `position`.
    pub fn insert(&mut self, position: KidPosition, page: ObjectId) {
        let KidPosition { parent, position } = position;
        let Some(node) = self.nodes.get_mut(parent.0) else {
            return;
        };
        let position = position.min(node.kids.len());
        node.kids.insert(position, Kid::Page(page));
        self.update_counts(parent, |count| count.saturating_add(1));
    }

    /// Unlists the page at `position`, along with the nodes it leaves empty.
    pub fn remove(&mut self, position: KidPosition) {
        let KidPosition { parent, position } = position;
        let Some(node) = self.nodes.get_mut(parent.0) else {
            return;
        };
        if position < node.kids.len() {
            node.kids.remove(position);
            self.update_counts(parent, |count| count.saturating_sub(1));
            self.unlink_empty(parent);
        }
    }

    /// The pages in their current order.
    pub fn pages(&self) -> Vec<ObjectId> {
        let mut pages = Vec::new();
        let mut pending = vec![Kid::Branch(ROOT)];
        while let Some(kid) = pending.pop() {
            match kid {
                Kid::Page(page) => pages.push(page),
                Kid::Branch(branch) => {
                    let kids = self.node(branch).map(|node| node.kids.iter().rev());
                    pending.extend(kids.into_iter().flatten().copied());
                }
            }
        }
        pages
    }

    /// The numbers of the pages in their current order. Entries for the same page object are
    /// told apart by their order.
    pub fn page_numbers(&self) -> Vec<usize> {
        let mut numbers: HashMap<ObjectId, VecDeque<usize>> = HashMap::new();
        for (number, page) in self.numbered_pages.iter().enumerate() {
            numbers.entry(*page).or_default().push_back(number);
        }
        self.pages()
            .iter()
            .filter_map(|page| numbers.get_mut(page)?.pop_front())
            .collect()
    }

    /// Whether the page `object` is listed anywhere.
    pub fn lists(&self, object: ObjectId) -> bool {
        self.nodes
            .iter()
            .any(|node| node.kids.contains(&Kid::Page(object)))
    }

    /// Writes the nodes that changed.
    ///
    /// # Errors
    /// Fails when there are more pages than PDF can count.
    pub fn write(&self, objects: &mut ObjectStore) -> DocumentEditResult<()> {
        for node in self.nodes.iter().filter(|node| node.changed) {
            let kids = node
                .kids
                .iter()
                .filter_map(|kid| match kid {
                    Kid::Page(object) => Some(*object),
                    Kid::Branch(branch) => self.node(*branch).map(|branch| branch.object),
                })
                .map(ObjectVariant::Reference)
                .collect();
            let count =
                i64::try_from(node.page_count).map_err(|_| DocumentEditError::TooManyPages)?;
            let mut dictionary = node.dictionary.clone();
            dictionary.insert(b"Kids", ObjectVariant::Array(kids));
            dictionary.insert(b"Count", ObjectVariant::Integer(count));
            objects.replace(node.object, ObjectVariant::Dictionary(dictionary));
        }
        Ok(())
    }

    /// Changes the entries of the nodes, which pages inherit some of. `edit` returns whether it
    /// changed something.
    ///
    /// # Errors
    /// Fails halfway when `edit` does.
    pub fn edit_nodes<E>(
        &mut self,
        mut edit: impl FnMut(&mut Dictionary) -> Result<bool, E>,
    ) -> Result<(), E> {
        for node in &mut self.nodes {
            node.changed |= edit(&mut node.dictionary)?;
        }
        Ok(())
    }

    /// The node `index` identifies.
    pub fn node(&self, index: NodeIndex) -> Option<&TreeNode> {
        self.nodes.get(index.0)
    }

    /// Updates the page count of `node` and of every node above it.
    fn update_counts(&mut self, node: NodeIndex, update: impl Fn(usize) -> usize) {
        let mut next = Some(node);
        while let Some(node) = next.and_then(|index| self.nodes.get_mut(index.0)) {
            node.page_count = update(node.page_count);
            node.changed = true;
            next = node.parent;
        }
    }

    /// Unlinks `node` if it has no kids, then the nodes above that this leaves empty. The
    /// root stays.
    fn unlink_empty(&mut self, node: NodeIndex) {
        let mut index = node;
        while let Some(node) = self.nodes.get_mut(index.0)
            && node.kids.is_empty()
            && let Some(parent) = node.parent
        {
            node.changed = false;
            if let Some(parent) = self.nodes.get_mut(parent.0) {
                parent.kids.retain(|kid| *kid != Kid::Branch(index));
            }
            index = parent;
        }
    }
}

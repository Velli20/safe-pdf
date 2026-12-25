//! Changes to the page tree of an existing document.

use std::{collections::BTreeSet, iter};

use pdf_document::document::PdfDocument;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
};

use crate::{
    catalog_edit::EditedCatalog,
    edited_objects::EditedObjects,
    error::WriteResult,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    page::Page,
    page_tree::PageTree,
    page_tree_source::{SourceKid, SourceNode},
};

/// Identifies an intermediate node of an [`EditedPageTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct NodeIndex(usize);

/// The root is loaded first.
const ROOT: NodeIndex = NodeIndex(0);

/// A place among the kids of a node.
#[derive(Debug, Clone, Copy)]
pub(crate) struct KidPosition {
    /// The node.
    pub(crate) parent: NodeIndex,
    /// The index in its `/Kids`.
    position: usize,
}

/// A page or node below another node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kid {
    /// A page, by the object holding it.
    Page(ObjectId),
    /// An intermediate node.
    Branch(NodeIndex),
}

/// An intermediate node.
struct TreeNode {
    /// The object holding the node.
    object: ObjectId,
    /// The entries as read. `/Kids` and `/Count` are brought up to date on writing.
    dictionary: Dictionary,
    /// The node above; `None` for the root.
    parent: Option<NodeIndex>,
    /// The kids, in page order.
    kids: Vec<Kid>,
    /// The number of pages below, at any depth.
    page_count: usize,
    /// Whether the node differs from the one in the source document.
    changed: bool,
}

/// The page tree of a document, kept in its original shape so that a change to one page
/// rewrites only the nodes above it.
pub(crate) struct EditedPageTree {
    /// The intermediate nodes. Removed ones stay, unlinked.
    nodes: Vec<TreeNode>,
}

impl EditedPageTree {
    /// Reads the page tree of `document`.
    ///
    /// Every node has to be an object of its own, listed once. Those of a malformed tree that
    /// are not become new objects.
    ///
    /// # Errors
    /// Fails when the tree cannot be read or no object numbers are left.
    pub(crate) fn load(document: &PdfDocument, objects: &mut ObjectStore) -> WriteResult<Self> {
        let mut catalog = EditedCatalog::read(document, objects)?;
        let root: SourceNode = EditedObjects::new(document, objects)
            .reader()
            .required(&catalog.dictionary, b"Pages")?;
        let object = match catalog.dictionary.get(b"Pages") {
            Some(ObjectVariant::Reference(id)) => Some(*id),
            _ => None,
        };

        let mut loader = TreeLoader {
            tree: Self { nodes: Vec::new() },
            loaded: BTreeSet::new(),
            objects,
        };
        let kid = SourceKid { object, node: root };
        loader.add_branch(kid, None)?;
        let tree = loader.tree;
        if object.is_none()
            && let Some(root) = tree.node(ROOT)
        {
            catalog
                .dictionary
                .insert(b"Pages", ObjectVariant::Reference(root.object));
            catalog.write(objects);
        }
        Ok(tree)
    }

    /// Finds the page at `index`.
    pub(crate) fn locate(&self, index: usize) -> Option<KidPosition> {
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
    pub(crate) fn insertion_point(&self, index: usize) -> Option<KidPosition> {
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
    pub(crate) fn page(&self, position: KidPosition) -> Option<ObjectId> {
        match self.node(position.parent)?.kids.get(position.position)? {
            Kid::Page(object) => Some(*object),
            Kid::Branch(_) => None,
        }
    }

    /// The object of `node`.
    pub(crate) fn object(&self, node: NodeIndex) -> Option<ObjectRef<PageTree>> {
        self.node(node).map(|node| ObjectRef::from_id(node.object))
    }

    /// The entries of `node` and of each node above it, which pages inherit from.
    pub(crate) fn ancestry(&self, node: NodeIndex) -> impl Iterator<Item = &Dictionary> {
        iter::successors(self.node(node), |node| self.node(node.parent?))
            .map(|node| &node.dictionary)
    }

    /// Lists `page` at `position`.
    pub(crate) fn insert(&mut self, position: KidPosition, page: ObjectRef<Page>) {
        let KidPosition { parent, position } = position;
        let Some(node) = self.nodes.get_mut(parent.0) else {
            return;
        };
        let position = position.min(node.kids.len());
        node.kids.insert(position, Kid::Page(page.id()));
        self.update_counts(parent, |count| count.saturating_add(1));
    }

    /// Unlists the page at `position`, along with the nodes it leaves empty.
    pub(crate) fn remove(&mut self, position: KidPosition) {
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

    /// Whether the page `object` is listed anywhere.
    pub(crate) fn lists(&self, object: ObjectId) -> bool {
        self.nodes
            .iter()
            .any(|node| node.kids.contains(&Kid::Page(object)))
    }

    /// Writes the nodes that changed.
    ///
    /// # Errors
    /// Fails when there are more pages than PDF can count.
    pub(crate) fn write(&self, objects: &mut ObjectStore) -> WriteResult<()> {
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
            let count = i64::try_from(node.page_count)?;
            let mut dictionary = node.dictionary.clone();
            dictionary.insert(b"Kids", ObjectVariant::Array(kids));
            dictionary.insert(b"Count", ObjectVariant::Integer(count));
            objects.replace(node.object, ObjectVariant::Dictionary(dictionary));
        }
        Ok(())
    }

    /// The node `index` identifies.
    fn node(&self, index: NodeIndex) -> Option<&TreeNode> {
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

/// Builds an [`EditedPageTree`] from the nodes read.
struct TreeLoader<'a> {
    /// The tree so far.
    tree: EditedPageTree,
    /// The numbers of the objects that hold its nodes.
    loaded: BTreeSet<u32>,
    /// Receives the nodes that have to become new objects.
    objects: &'a mut ObjectStore,
}

impl TreeLoader<'_> {
    /// Adds an intermediate node with everything below it.
    fn add_branch(
        &mut self,
        branch: SourceKid,
        parent: Option<NodeIndex>,
    ) -> WriteResult<NodeIndex> {
        let SourceKid { object, node } = branch;
        let kept = object.filter(|object| self.loaded.insert(object.number));
        let object = match kept {
            Some(object) => object,
            None => self.objects.allocate()?,
        };
        let mut dictionary = node.dictionary;
        if let Some(parent) = parent.and_then(|parent| self.tree.node(parent)) {
            dictionary.insert(b"Parent", ObjectVariant::Reference(parent.object));
        }
        let index = NodeIndex(self.tree.nodes.len());
        self.tree.nodes.push(TreeNode {
            object,
            dictionary,
            parent,
            kids: Vec::new(),
            page_count: 0,
            changed: kept.is_none(),
        });
        for kid in node.kids.unwrap_or_default() {
            if kid.node.kids.is_some() {
                self.add_branch_kid(kid, index, kept.is_none())?;
            } else {
                self.add_page(kid, index, kept.is_none())?;
            }
        }
        Ok(index)
    }

    /// Adds the intermediate node `kid` below `parent`. If `moved`, the parent is a new
    /// object, which the kid has to refer to.
    fn add_branch_kid(
        &mut self,
        kid: SourceKid,
        parent: NodeIndex,
        moved: bool,
    ) -> WriteResult<()> {
        let source = kid.object;
        let index = self.add_branch(kid, Some(parent))?;
        let Some(branch) = self.tree.nodes.get_mut(index.0) else {
            return Ok(());
        };
        branch.changed |= moved;
        let page_count = branch.page_count;
        let renamed = source != Some(branch.object);
        self.link(parent, Kid::Branch(index), page_count, renamed);
        Ok(())
    }

    /// Adds the page `kid` below `parent`, writing it anew if it is no object yet or the
    /// parent has `moved`.
    fn add_page(&mut self, kid: SourceKid, parent: NodeIndex, moved: bool) -> WriteResult<()> {
        let object = match kid.object {
            Some(object) => object,
            None => self.objects.allocate()?,
        };
        let renamed = kid.object.is_none();
        if (renamed || moved)
            && let Some(parent) = self.tree.node(parent)
        {
            let mut dictionary = kid.node.dictionary;
            dictionary.insert(b"Parent", ObjectVariant::Reference(parent.object));
            self.objects
                .replace(object, ObjectVariant::Dictionary(dictionary));
        }
        self.link(parent, Kid::Page(object), 1, renamed);
        Ok(())
    }

    /// Appends `kid`, which has `page_count` pages, to the kids of `parent`. If `renamed`,
    /// the parent refers to it by another object than before.
    fn link(&mut self, parent: NodeIndex, kid: Kid, page_count: usize, renamed: bool) {
        if let Some(parent) = self.tree.nodes.get_mut(parent.0) {
            parent.kids.push(kid);
            parent.page_count = parent.page_count.saturating_add(page_count);
            parent.changed |= renamed;
        }
    }
}

//! Construction of the editable page tree from the stored one.

use std::collections::BTreeSet;

use pdf_object_reader::object_variant::ObjectVariant;
use pdf_object_writer::ObjectStore;

use crate::{
    edited_page_tree::{EditedPageTree, Kid, NodeIndex, TreeNode},
    error::WriteResult,
    source_page_tree::SourceKid,
};

/// Builds an [`EditedPageTree`] from the nodes read.
pub(crate) struct EditedPageTreeLoader<'a> {
    /// The tree so far.
    tree: EditedPageTree,
    /// The numbers of the objects that hold its nodes.
    loaded: BTreeSet<u32>,
    /// Receives the nodes that have to become new objects.
    objects: &'a mut ObjectStore,
}

impl<'a> EditedPageTreeLoader<'a> {
    /// Starts with an empty tree.
    pub(crate) fn new(objects: &'a mut ObjectStore) -> Self {
        Self {
            tree: EditedPageTree {
                nodes: Vec::new(),
                numbered_pages: Vec::new(),
            },
            loaded: BTreeSet::new(),
            objects,
        }
    }

    /// Builds the tree below `root`.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn load(mut self, root: SourceKid) -> WriteResult<EditedPageTree> {
        self.add_branch(root, None)?;
        Ok(self.tree)
    }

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
        self.tree.numbered_pages.push(object);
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

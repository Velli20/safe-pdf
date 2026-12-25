//! Bookmarks.

use pdf_annotation_core::pdf_data::AnnotationDestination;
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};

use crate::{
    dictionary_encoder::DictionaryEncoder,
    error::WriteResult,
    object_ref::ObjectRef,
    object_store::ObjectStore,
    to_pdf_object::{TextString, ToPdfObject},
};

/// The bookmarks of a document.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outline {
    /// The top-level bookmarks.
    pub items: Vec<OutlineItem>,
}

/// One bookmark.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    /// The text shown.
    pub title: String,
    /// Where it leads.
    pub destination: AnnotationDestination,
    /// Whether its children are shown when the document opens.
    pub expanded: bool,
    /// The bookmarks below it.
    pub children: Vec<OutlineItem>,
}

impl Outline {
    /// Writes the bookmarks, each as an object linked to its neighbors, and returns the
    /// object above them.
    ///
    /// # Errors
    /// Fails when a destination cannot be written or no object numbers are left.
    pub(crate) fn write(&self, objects: &mut ObjectStore) -> WriteResult<ObjectRef<Self>> {
        let root = objects.reserve()?;
        let siblings = OutlineSiblings::write(&self.items, root.id(), objects)?;
        objects.fill(root, &OutlineRoot { siblings })?;
        Ok(ObjectRef::from_id(root.id()))
    }
}

impl OutlineItem {
    /// The number of bookmarks shown below this one when it is expanded.
    fn shown_below(&self) -> i64 {
        self.children.iter().map(Self::shown).sum()
    }

    /// The number of bookmarks shown at and below this one.
    fn shown(&self) -> i64 {
        let below = if self.expanded { self.shown_below() } else { 0 };
        below.saturating_add(1)
    }
}

/// The ends of a list of written bookmarks with the same parent.
struct OutlineSiblings {
    /// The first bookmark.
    first: ObjectId,
    /// The last bookmark.
    last: ObjectId,
    /// The number of bookmarks shown in the list and below it.
    shown: i64,
}

impl OutlineSiblings {
    /// Writes `items` and everything below them as children of `parent`; `None` when there
    /// are none.
    fn write(
        items: &[OutlineItem],
        parent: ObjectId,
        objects: &mut ObjectStore,
    ) -> WriteResult<Option<Self>> {
        let references = items
            .iter()
            .map(|_| objects.reserve::<LinkedItem<'_>>())
            .collect::<WriteResult<Vec<_>>>()?;
        for (index, (item, reference)) in items.iter().zip(&references).enumerate() {
            let previous = index.checked_sub(1).and_then(|index| references.get(index));
            let next = references.get(index.saturating_add(1));
            let children = Self::write(&item.children, reference.id(), objects)?;
            let linked = LinkedItem {
                item,
                parent,
                previous: previous.copied(),
                next: next.copied(),
                children,
            };
            objects.fill(*reference, &linked)?;
        }
        let (Some(first), Some(last)) = (references.first(), references.last()) else {
            return Ok(None);
        };
        Ok(Some(Self {
            first: first.id(),
            last: last.id(),
            shown: items.iter().map(OutlineItem::shown).sum(),
        }))
    }

    /// Adds the entries that lead to the list to those of its parent.
    fn link(&self, parent: &mut DictionaryEncoder<'_>) {
        parent.object(b"First", ObjectVariant::Reference(self.first));
        parent.object(b"Last", ObjectVariant::Reference(self.last));
    }
}

/// The object above the top-level bookmarks.
struct OutlineRoot {
    /// The top-level bookmarks.
    siblings: Option<OutlineSiblings>,
}

impl ToPdfObject for OutlineRoot {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Outlines");
        if let Some(siblings) = &self.siblings {
            siblings.link(&mut dictionary);
            dictionary.entry(b"Count", &siblings.shown)?;
        }
        Ok(dictionary.finish())
    }
}

/// A bookmark with the objects around it.
struct LinkedItem<'a> {
    /// The bookmark.
    item: &'a OutlineItem,
    /// The bookmark above, or the root.
    parent: ObjectId,
    /// The bookmark before it with the same parent.
    previous: Option<ObjectRef<Self>>,
    /// The bookmark after it with the same parent.
    next: Option<ObjectRef<Self>>,
    /// The bookmarks below it.
    children: Option<OutlineSiblings>,
}

impl ToPdfObject for LinkedItem<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> WriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"Title", &TextString(&self.item.title))?;
        dictionary.object(b"Parent", ObjectVariant::Reference(self.parent));
        dictionary.optional(b"Prev", self.previous.as_ref())?;
        dictionary.optional(b"Next", self.next.as_ref())?;
        dictionary.entry(b"Dest", &self.item.destination)?;
        if let Some(children) = &self.children {
            children.link(&mut dictionary);
            // A negative count marks the bookmark as collapsed.
            let sign = if self.item.expanded { 1 } else { -1 };
            dictionary.entry(b"Count", &children.shown.saturating_mul(sign))?;
        }
        Ok(dictionary.finish())
    }
}

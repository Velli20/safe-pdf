//! Bookmarks.

use pdf_annotation_core::pdf_data::AnnotationDestination;
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};
use pdf_object_writer::{
    DictionaryEncoder, ObjectRef, ObjectStore, ObjectWriteResult, TextString, ToPdfEntries,
    ToPdfObject,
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
    /// object above them; `None` when there are none.
    ///
    /// # Errors
    /// Fails when a destination cannot be written or no object numbers are left.
    pub(crate) fn write(
        &self,
        objects: &mut ObjectStore,
    ) -> ObjectWriteResult<Option<ObjectRef<Self>>> {
        if self.items.is_empty() {
            return Ok(None);
        }
        let root = objects.reserve()?;
        let siblings = OutlineLevel {
            items: &self.items,
            parent: root.id(),
        }
        .write(objects)?;
        objects.define(root.id(), &OutlineRoot { siblings })?;
        Ok(Some(root))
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

/// Bookmarks with the same parent.
struct OutlineLevel<'a> {
    /// The bookmarks.
    items: &'a [OutlineItem],
    /// The object above them.
    parent: ObjectId,
}

impl OutlineLevel<'_> {
    /// Writes the bookmarks and everything below them; `None` when there are none.
    fn write(&self, objects: &mut ObjectStore) -> ObjectWriteResult<Option<OutlineSiblings>> {
        let references = self
            .items
            .iter()
            .map(|_| objects.allocate())
            .collect::<ObjectWriteResult<Vec<_>>>()?;
        for (index, (item, reference)) in self.items.iter().zip(&references).enumerate() {
            let previous = index.checked_sub(1).and_then(|index| references.get(index));
            let next = references.get(index.saturating_add(1));
            let children = OutlineLevel {
                items: &item.children,
                parent: *reference,
            }
            .write(objects)?;
            let linked = LinkedItem {
                item,
                parent: self.parent,
                previous: previous.copied(),
                next: next.copied(),
                children,
            };
            objects.define(*reference, &linked)?;
        }
        let (Some(first), Some(last)) = (references.first(), references.last()) else {
            return Ok(None);
        };
        Ok(Some(OutlineSiblings {
            first: *first,
            last: *last,
            shown: self.items.iter().map(OutlineItem::shown).sum(),
        }))
    }
}

/// The entries of the parent that lead to the list. The count is not included, since its sign
/// depends on the parent.
impl ToPdfEntries for OutlineSiblings {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.entry(b"First", &self.first)?;
        dictionary.entry(b"Last", &self.last)
    }
}

/// The object above the top-level bookmarks.
struct OutlineRoot {
    /// The top-level bookmarks.
    siblings: Option<OutlineSiblings>,
}

impl ToPdfObject for OutlineRoot {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.name(b"Type", b"Outlines");
        if let Some(siblings) = &self.siblings {
            siblings.describe(&mut dictionary)?;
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
    previous: Option<ObjectId>,
    /// The bookmark after it with the same parent.
    next: Option<ObjectId>,
    /// The bookmarks below it.
    children: Option<OutlineSiblings>,
}

impl ToPdfObject for LinkedItem<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        dictionary.entry(b"Title", &TextString(&self.item.title))?;
        dictionary.entry(b"Parent", &self.parent)?;
        dictionary.optional(b"Prev", self.previous)?;
        dictionary.optional(b"Next", self.next)?;
        dictionary.entry(b"Dest", &self.item.destination)?;
        if let Some(children) = &self.children {
            children.describe(&mut dictionary)?;
            // A negative count marks the bookmark as collapsed.
            let sign = if self.item.expanded { 1 } else { -1 };
            dictionary.entry(b"Count", &children.shown.saturating_mul(sign))?;
        }
        Ok(dictionary.finish())
    }
}

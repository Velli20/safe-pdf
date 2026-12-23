//! State shared by everything that draws into a document.

use crate::{font::FontSet, object_store::ObjectStore, structure_tree::StructureTree};

/// The objects, fonts and logical structure of a document under construction, whether it is
/// new or edited.
#[derive(Default)]
pub struct DocumentAssets {
    /// The indirect objects.
    pub objects: ObjectStore,
    /// The embedded fonts, which are written last, once their used glyphs are known.
    pub fonts: FontSet,
    /// The logical structure.
    pub structure: StructureTree,
}

impl DocumentAssets {
    /// Creates empty assets that store their objects in `objects`.
    #[must_use]
    pub fn new(objects: ObjectStore) -> Self {
        Self {
            objects,
            fonts: FontSet::default(),
            structure: StructureTree::default(),
        }
    }
}

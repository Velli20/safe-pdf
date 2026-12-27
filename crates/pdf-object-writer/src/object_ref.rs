//! References to indirect objects, typed by what they refer to.

use std::{fmt, marker::PhantomData};

use pdf_object_reader::object_id::ObjectId;

/// A reference to an indirect object holding a `T`.
///
/// The type parameter exists only at compile time: it keeps a font reference from being
/// used where an image is expected.
pub struct ObjectRef<T> {
    /// The object referred to.
    id: ObjectId,
    /// The kind of object, without owning or borrowing one.
    kind: PhantomData<fn() -> T>,
}

impl<T> ObjectRef<T> {
    /// Refers to an object known to hold a `T`, such as one of an edited document.
    #[must_use]
    pub fn from_id(id: ObjectId) -> Self {
        Self {
            id,
            kind: PhantomData,
        }
    }

    /// The identifier of the object.
    #[must_use]
    pub fn id(self) -> ObjectId {
        self.id
    }
}

// Derives would also require `T` to implement these traits.
impl<T> Clone for ObjectRef<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for ObjectRef<T> {}

impl<T> PartialEq for ObjectRef<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl<T> Eq for ObjectRef<T> {}

impl<T> fmt::Debug for ObjectRef<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} {} R", self.id.number, self.id.generation)
    }
}

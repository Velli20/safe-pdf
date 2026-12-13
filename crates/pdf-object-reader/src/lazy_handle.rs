//! Typed object edges decoded on first use.
//!
//! An [`ObjectHandle`](crate::ObjectHandle) decodes its target while its owner is decoded.
//! A [`LazyHandle`] records an indirect target instead and decodes it only when loaded,
//! for edges of which few are ever used, such as the appearance states of an annotation.

use std::fmt;
use std::sync::Arc;

use crate::cache::ObjectCache;
use crate::decode::FromPdfObject;
use crate::error::ReadResult;
use crate::object_id::ObjectId;
use crate::reader::ObjectReader;
use crate::source::ObjectSource;

/// A typed reference to an object that is decoded when first loaded.
///
/// An indirect target is decoded through the reader's typed cache, so every load of the
/// same object shares one value. A direct value is decoded with its owner, as it is stored
/// there, and is ready.
pub struct LazyHandle<T> {
    storage: LazyStorage<T>,
}

enum LazyStorage<T> {
    Indirect(ObjectId),
    Direct(Arc<T>),
}

impl<T> LazyHandle<T> {
    /// Records an indirect target without decoding it.
    pub(crate) fn indirect(id: ObjectId) -> Self {
        Self {
            storage: LazyStorage::Indirect(id),
        }
    }

    /// Returns the referenced object's identity, or `None` for a direct value.
    pub fn object_id(&self) -> Option<ObjectId> {
        match &self.storage {
            LazyStorage::Indirect(id) => Some(*id),
            LazyStorage::Direct(_) => None,
        }
    }
}

impl<T: FromPdfObject + Send + Sync + 'static> LazyHandle<T> {
    /// Returns the decoded value, decoding an indirect target through `reader`'s typed
    /// cache the first time it is loaded.
    pub fn load<S, C>(&self, reader: &ObjectReader<S, C>) -> ReadResult<Arc<T>>
    where
        S: ObjectSource,
        C: ObjectCache,
    {
        match &self.storage {
            LazyStorage::Indirect(id) => reader.read_shared_indirect::<T>(*id)?.get(),
            LazyStorage::Direct(value) => Ok(Arc::clone(value)),
        }
    }
}

impl<T> From<T> for LazyHandle<T> {
    /// Wraps a ready value.
    fn from(value: T) -> Self {
        Self {
            storage: LazyStorage::Direct(Arc::new(value)),
        }
    }
}

impl<T> Clone for LazyHandle<T> {
    fn clone(&self) -> Self {
        Self {
            storage: match &self.storage {
                LazyStorage::Indirect(id) => LazyStorage::Indirect(*id),
                LazyStorage::Direct(value) => LazyStorage::Direct(Arc::clone(value)),
            },
        }
    }
}

impl<T> PartialEq for LazyHandle<T> {
    /// Handles are equal when they name the same object or share the same direct value.
    fn eq(&self, other: &Self) -> bool {
        match (&self.storage, &other.storage) {
            (LazyStorage::Indirect(left), LazyStorage::Indirect(right)) => left == right,
            (LazyStorage::Direct(left), LazyStorage::Direct(right)) => Arc::ptr_eq(left, right),
            _ => false,
        }
    }
}

impl<T> fmt::Debug for LazyHandle<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.storage {
            LazyStorage::Indirect(id) => formatter.debug_tuple("LazyHandle").field(id).finish(),
            LazyStorage::Direct(_) => formatter.write_str("LazyHandle(direct)"),
        }
    }
}

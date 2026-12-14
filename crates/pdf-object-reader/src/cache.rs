//! Completed raw-object caching and reader-owned typed resource entries.
//!
//! Raw cache implementations are public extension points. Typed coordination is
//! private: clients implement decoders, not placeholder or cache-management traits.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::error::Error;
use std::sync::{Arc, OnceLock, RwLock};

use thiserror::Error;

use crate::error::{ObjectReadError, ReadResult};
use crate::handle::ObjectHandle;
use crate::object_id::ObjectId;
use crate::pdf_object::PdfObject;

/// Stores completed immutable raw objects for one document snapshot.
///
/// Implementations must support concurrent calls and atomic `insert_if_absent`.
/// They must not coordinate in-flight source loads: duplicate acquisition is
/// permitted, and no cache lock may be held while invoking the source.
/// Each instance must be isolated from documents with overlapping object IDs.
pub trait ObjectCache: Send + Sync {
    /// The implementation-specific synchronization or storage error.
    type Error: Error + Send + Sync + 'static;

    /// Returns a completed raw object when present.
    fn get(&self, object_id: ObjectId) -> Result<Option<PdfObject>, Self::Error>;

    /// Publishes a completed value and returns the canonical cached handle.
    ///
    /// If another insertion won the race, return that existing value.
    fn insert_if_absent(
        &self,
        object_id: ObjectId,
        object: PdfObject,
    ) -> Result<PdfObject, Self::Error>;
}

/// Reports synchronization failures in the default raw cache.
#[derive(Debug, Error)]
pub enum ConcurrentObjectCacheError {
    /// A previous panic poisoned the lock needed for an operation.
    #[error("object cache lock was poisoned during {operation}")]
    LockPoisoned {
        /// The operation that could not acquire the lock.
        operation: &'static str,
    },
}

/// A standard-library raw cache containing only completed immutable objects.
///
/// The reader owns this cache; each instance belongs to one document snapshot.
#[derive(Debug)]
pub struct ConcurrentObjectCache {
    entries: RwLock<HashMap<ObjectId, PdfObject>>,
}

impl ConcurrentObjectCache {
    /// Creates an empty raw cache.
    pub fn new() -> Self {
        Self::with_capacity(0)
    }

    /// Creates a raw cache with reserved capacity for completed objects.
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            entries: RwLock::new(HashMap::with_capacity(capacity)),
        }
    }
}

impl Default for ConcurrentObjectCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ObjectCache for ConcurrentObjectCache {
    type Error = ConcurrentObjectCacheError;

    fn get(&self, object_id: ObjectId) -> Result<Option<PdfObject>, Self::Error> {
        let entries = self
            .entries
            .read()
            .map_err(|_| ConcurrentObjectCacheError::LockPoisoned { operation: "get" })?;
        Ok(entries.get(&object_id).cloned())
    }

    fn insert_if_absent(
        &self,
        object_id: ObjectId,
        object: PdfObject,
    ) -> Result<PdfObject, Self::Error> {
        let mut entries =
            self.entries
                .write()
                .map_err(|_| ConcurrentObjectCacheError::LockPoisoned {
                    operation: "insert",
                })?;
        Ok(entries.entry(object_id).or_insert(object).clone())
    }
}

/// Identifies one interpretation of an indirect object within a reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct TypedKey {
    object_id: ObjectId,
    output_type: TypeId,
}

/// Owns all typed entries until the reader is destroyed.
///
/// Erased entries are actually Arc<TypedEntry<T>> and are recovered by checked
/// Any downcasts. There is no eviction or retry API for a reader.
pub(crate) struct TypedObjectCache {
    entries: RwLock<HashMap<TypedKey, Arc<dyn Any + Send + Sync>>>,
}

impl TypedObjectCache {
    pub(crate) fn new() -> Self {
        Self {
            entries: RwLock::new(HashMap::new()),
        }
    }

    /// Atomically reserves before decoding, or observes an existing entry.
    ///
    /// An occupied failed entry reports its stored failure. An occupied loading
    /// entry yields a weak handle immediately without waiting for its owner.
    pub(crate) fn reserve<T: Send + Sync + 'static>(
        &self,
        object_id: ObjectId,
    ) -> ReadResult<Reservation<T>> {
        let key = TypedKey {
            object_id,
            output_type: TypeId::of::<T>(),
        };
        // Most requests find an entry, so they share the read lock; only a miss takes the
        // write lock, and checks again under it in case another reader reserved meanwhile.
        let entries = self
            .entries
            .read()
            .map_err(|_| ObjectReadError::TypedCache {
                operation: "lookup",
            })?;
        if let Some(entry) = entries.get(&key) {
            return key.existing(entry);
        }
        drop(entries);
        let mut entries = self
            .entries
            .write()
            .map_err(|_| ObjectReadError::TypedCache {
                operation: "reserve",
            })?;
        if let Some(entry) = entries.get(&key) {
            return key.existing(entry);
        }
        let entry = Arc::new(TypedEntry {
            object_id,
            state: OnceLock::new(),
        });
        entries.insert(key, Arc::<TypedEntry<T>>::clone(&entry));
        Ok(Reservation::Vacant(TypedReservation { entry }))
    }
}

impl TypedKey {
    /// Hands out this key's occupied entry: its failure, or a handle to its value, pending
    /// or ready.
    fn existing<T: Send + Sync + 'static>(
        &self,
        entry: &Arc<dyn Any + Send + Sync>,
    ) -> ReadResult<Reservation<T>> {
        let entry = Arc::clone(entry).downcast::<TypedEntry<T>>().map_err(|_| {
            ObjectReadError::TypedCache {
                operation: "downcast",
            }
        })?;
        // Surface a stored failure, while leaving pending entries nonblocking.
        entry.value()?;
        Ok(Reservation::Existing(ObjectHandle::indirect(
            self.object_id,
            Arc::downgrade(&entry),
        )))
    }
}

pub(crate) enum Reservation<T> {
    Existing(ObjectHandle<T>),
    Vacant(TypedReservation<T>),
}

/// The reader retains this allocation; graph edges keep weak handles to it.
///
/// The state is unset while the reservation owner decodes, and is set exactly
/// once, by that owner, to the published value or the decoding failure.
pub(crate) struct TypedEntry<T> {
    object_id: ObjectId,
    state: OnceLock<Result<Arc<T>, Arc<ObjectReadError>>>,
}

impl<T> TypedEntry<T> {
    /// Returns None while loading, the published value, or the recorded failure.
    pub(crate) fn value(&self) -> ReadResult<Option<Arc<T>>> {
        match self.state.get() {
            None => Ok(None),
            Some(Ok(value)) => Ok(Some(Arc::clone(value))),
            Some(Err(source)) => Err(ObjectReadError::CachedDecode {
                object_id: self.object_id,
                target: std::any::type_name::<T>(),
                source: Arc::clone(source),
            }),
        }
    }
}

/// Owns the right to finish an entry without holding a cache lock.
///
/// Drop marks an unfinished reservation as aborted without panicking or
/// waiting on another decoder, including when a decoder unwinds.
pub(crate) struct TypedReservation<T> {
    entry: Arc<TypedEntry<T>>,
}

impl<T> TypedReservation<T> {
    /// Exposes a weak pending handle before invoking a recursive decoder.
    pub(crate) fn handle(&self) -> ObjectHandle<T> {
        ObjectHandle::indirect(self.entry.object_id, Arc::downgrade(&self.entry))
    }

    /// Publishes a completed value, which disarms abort-on-drop behavior.
    pub(crate) fn publish(self, value: Arc<T>) -> ObjectHandle<T> {
        self.finish(Ok(value));
        self.handle()
    }

    /// Retains a shared failure so every existing handle observes the same cause.
    pub(crate) fn fail(self, error: Arc<ObjectReadError>) {
        self.finish(Err(error));
    }

    /// Sets the terminal state; only this reservation sets it, so it is still unset.
    fn finish(&self, state: Result<Arc<T>, Arc<ObjectReadError>>) {
        // `set` cannot fail: the entry is unset until its single owner finishes it.
        self.entry.state.set(state).ok();
    }
}

impl<T> Drop for TypedReservation<T> {
    fn drop(&mut self) {
        if self.entry.state.get().is_none() {
            self.finish(Err(Arc::new(ObjectReadError::LoadAborted {
                object_id: self.entry.object_id,
            })));
        }
    }
}

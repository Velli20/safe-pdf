//! Allocation of object numbers.

use pdf_object_reader::object_id::ObjectId;

use crate::object_write_error::{ObjectWriteError, ObjectWriteResult};

/// Hands out the object numbers above those already in use.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ObjectNumbers {
    /// The highest number in use.
    highest: u32,
}

impl ObjectNumbers {
    /// Allocates numbers above `highest`.
    pub(crate) fn above(highest: u32) -> Self {
        Self { highest }
    }

    /// The highest number in use.
    pub(crate) fn highest(self) -> u32 {
        self.highest
    }

    /// Marks `number` as in use, along with every number below it.
    pub(crate) fn include(&mut self, number: u32) {
        self.highest = self.highest.max(number);
    }

    /// Allocates the next number, at generation 0.
    ///
    /// # Errors
    /// Fails when no numbers are left.
    pub(crate) fn allocate(&mut self) -> ObjectWriteResult<ObjectId> {
        self.highest = self
            .highest
            .checked_add(1)
            .ok_or(ObjectWriteError::TooManyObjects)?;
        Ok(ObjectId::new(self.highest, 0))
    }
}

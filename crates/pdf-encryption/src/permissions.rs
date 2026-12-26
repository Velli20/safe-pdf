//! Operations a document opened with its user password permits.

use bitflags::bitflags;

bitflags! {
    /// The permission bits of an encryption dictionary's `/P` entry.
    ///
    /// The remaining bits of `/P` are reserved.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct Permissions: i32 {
        /// Print the document, possibly at reduced quality.
        const PRINT = 1 << 2;
        /// Modify the contents by operations no other bit controls.
        const MODIFY = 1 << 3;
        /// Copy text and graphics out of the document.
        const COPY = 1 << 4;
        /// Add or modify annotations and fill in form fields.
        const ANNOTATE = 1 << 5;
        /// Fill in existing form fields, even without [`Self::ANNOTATE`].
        const FILL_FORMS = 1 << 8;
        /// Extract text and graphics for accessibility. PDF 2.0 requires it to be set.
        const ACCESSIBILITY = 1 << 9;
        /// Insert, rotate or delete pages and create outline items or thumbnails.
        const ASSEMBLE = 1 << 10;
        /// Print at full quality.
        const PRINT_HIGH_QUALITY = 1 << 11;
    }
}

impl Permissions {
    /// The value of `/P` that grants these permissions. The two lowest reserved bits must be
    /// clear and the others set, as must the bit for accessibility since PDF 2.0.
    pub(crate) fn to_entry(self) -> i32 {
        const CLEAR: i32 = 0b11;
        let reserved = !Self::all().bits() & !CLEAR;
        (self & Self::all()).bits() | Self::ACCESSIBILITY.bits() | reserved
    }
}

//! The trailer of a file or of one cross-reference section.

use pdf_object_reader::dictionary::Dictionary;

/// Represents the trailer of a PDF document.
///
/// It contains a dictionary with global information about the document, such as
/// a reference to the document catalog (`/Root`) and the total number of
/// objects (`/Size`).
#[derive(Debug, PartialEq, Clone)]
pub struct Trailer {
    /// The dictionary object containing the trailer information.
    pub dictionary: Box<Dictionary>,
    /// The byte offset from the beginning of the file to a cross-reference section.
    ///
    /// For a document's merged cross-reference table this is its newest section, the one a
    /// later revision names in `/Prev`, and `None` when any section was not usable where the
    /// file declares it. Repairs to the entries of a usable section do not clear it.
    ///
    /// For a trailer parsed on its own it is the `startxref` value that follows, if there is
    /// one.
    pub offset: Option<usize>,
}

impl Trailer {
    pub fn new(dictionary: Box<Dictionary>, offset: Option<usize>) -> Self {
        Trailer { dictionary, offset }
    }
}

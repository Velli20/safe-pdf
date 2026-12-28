//! Pages added to a document after its annotations were imported.

use std::collections::BTreeMap;

use crate::{
    fields::Field,
    models::{Annotation, AnnotationId},
};

/// Pages that were added at once, with their annotations and fields as they were read, before
/// any edit.
///
/// Comparing these with the live ones tells what has to be written to the added pages.
#[derive(Clone, Debug, PartialEq)]
pub struct AdoptedPages {
    /// The number of the first page. The others have the numbers after it.
    pub first: u32,
    /// The number of pages.
    pub count: u32,
    /// The annotations, in the order of their identities.
    pub annotations: Vec<Annotation>,
    /// The fields they display, in the order of their identities.
    pub fields: Vec<Field>,
    /// The position of each annotation among the source annotations of its page.
    pub positions: BTreeMap<AnnotationId, usize>,
}

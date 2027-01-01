//! The uses of content that is drawn in several places.
//!
//! An area covers content in one place. When the same content is drawn elsewhere as well, and
//! something else or nothing is removed from it there, the document keeps what the area covered.

use std::collections::HashMap;

use bytes::Bytes;
use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_object_reader::object_id::ObjectId;

/// One use of a content stream or an image.
#[derive(Debug)]
pub(crate) struct ContentUse {
    /// The object that holds it.
    pub(crate) object: ObjectId,
    /// The data of its streams. The same data can be in several objects.
    pub(crate) data: Vec<Bytes>,
    /// What this use became: the same data when nothing changed.
    pub(crate) output: Vec<Bytes>,
    /// Whether it is an image.
    pub(crate) is_image: bool,
    /// Whether an area covered some of it.
    pub(crate) is_covered: bool,
}

/// All uses that were redacted.
#[derive(Debug, Default)]
pub(crate) struct ContentUses {
    /// The uses.
    uses: Vec<ContentUse>,
}

impl ContentUses {
    /// Adds a use.
    pub(crate) fn add(&mut self, content: ContentUse) {
        self.uses.push(content);
    }

    /// The objects with content from which not every use lost what an area covered in one.
    pub(crate) fn divided(&self) -> Vec<ObjectId> {
        let mut by_data: HashMap<&Bytes, Vec<&ContentUse>> = HashMap::new();
        for content in &self.uses {
            for data in &content.data {
                by_data.entry(data).or_default().push(content);
            }
        }
        let shared = by_data.into_iter().filter(|(data, uses)| {
            let mut outputs = uses.iter().map(|content| &content.output);
            let first = outputs.next();
            uses.iter().any(|content| content.is_covered)
                && outputs.any(|output| Some(output) != first)
                && (uses.iter().any(|content| content.is_image) || draws_something(data))
        });
        let first = shared.filter_map(|(_, uses)| Some(uses.first()?.object));
        let mut objects: Vec<ObjectId> = first.collect();
        objects.sort_by_key(|object| object.number);
        objects.dedup();
        objects
    }
}

/// Whether the content stream `data` paints something. Many pages can have others in common.
pub(crate) fn draws_something(data: &[u8]) -> bool {
    let operators = ContentStream::parse(data).operators;
    operators.iter().any(|operator| {
        operator.shown_text().is_some()
            || operator.path_painting().is_some()
            || matches!(
                operator,
                Operator::InvokeXObject { .. }
                    | Operator::InlineImage(_)
                    | Operator::PaintShading { .. }
            )
    })
}

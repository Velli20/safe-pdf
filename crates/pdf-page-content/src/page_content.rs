//! The content of a page.

use pdf_content_stream::ContentStream;
use pdf_resources::resources::Resources;
use pdf_text_engine::FontSystem;

use crate::{
    content_interpreter::ContentInterpreter,
    line_builder::LineBuilder,
    page_object::{PageObject, PageObjectId},
    text_line::{TextLine, TextSpan},
    text_query::TextQuery,
};

/// The content of a page, with the objects it paints.
#[derive(Clone, Default)]
pub struct PageContent {
    /// The operators.
    pub stream: ContentStream,
    /// The objects in drawing order, so later ones cover earlier ones.
    pub objects: Vec<PageObject>,
    /// The lines of text in drawing order.
    pub lines: Vec<TextLine>,
}

impl PageContent {
    /// Finds the objects that `stream` paints with `resources`.
    ///
    /// Like drawing, this is best-effort: operators that use missing resources paint nothing.
    #[must_use]
    pub fn read(stream: ContentStream, resources: &Resources, fonts: &FontSystem) -> Self {
        let objects = ContentInterpreter::new(resources, fonts).interpret(&stream.operators);
        let lines = LineBuilder::build(&objects);
        Self {
            stream,
            objects,
            lines,
        }
    }

    /// The object `id`.
    #[must_use]
    pub fn object(&self, id: PageObjectId) -> Option<&PageObject> {
        self.objects.get(id.0)
    }

    /// Where `query` occurs, without overlaps. It is only found within lines, and not in form
    /// XObjects, whose text cannot be changed. [`PageText`](crate::PageText) has that too.
    #[must_use]
    pub fn find(&self, query: &TextQuery) -> Vec<TextSpan> {
        let needle = query.needle();
        let spans = |(line, content): (usize, &TextLine)| {
            needle
                .occurrences(&content.characters)
                .into_iter()
                .map(move |characters| TextSpan { line, characters })
                .collect::<Vec<_>>()
        };
        self.lines.iter().enumerate().flat_map(spans).collect()
    }
}

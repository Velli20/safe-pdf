//! The content of a page.

use pdf_content_stream::ContentStream;
use pdf_resources::resources::Resources;
use pdf_text_engine::FontSystem;

use crate::{
    content_interpreter::ContentInterpreter,
    line_builder::LineBuilder,
    page_object::{PageObject, PageObjectId},
    text_line::{TextLine, TextSpan},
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

    /// Where `text` occurs, without overlaps. It is only found within lines; a space in it
    /// matches any gap between words.
    #[must_use]
    pub fn find(&self, text: &str) -> Vec<TextSpan> {
        // Several spaces match the same gap as one.
        let mut needle: Vec<char> = text.chars().collect();
        needle.dedup_by(|next, previous| next.is_whitespace() && previous.is_whitespace());
        let spans = |(line, content): (usize, &TextLine)| {
            content
                .occurrences(&needle)
                .into_iter()
                .map(move |characters| TextSpan { line, characters })
                .collect::<Vec<_>>()
        };
        self.lines.iter().enumerate().flat_map(spans).collect()
    }
}

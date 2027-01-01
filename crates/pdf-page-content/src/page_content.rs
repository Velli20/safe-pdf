//! The content of a page.

use pdf_content_stream::ContentStream;
use pdf_resources::{form::FormXObject, resources::Resources};
use pdf_text_engine::FontSystem;

use crate::{
    column_builder::{DirectedRows, PlacedColumn},
    content_interpreter::{ContentInterpreter, InterpretedContent},
    content_mark::ContentMark,
    content_place::ContentPlace,
    line_builder::LineBuilder,
    page_object::{PageObject, PageObjectId},
    text_line::{TextLine, TextSpan},
    text_paragraph::TextColumn,
    text_query::TextQuery,
};

/// The content of a page or form XObject, with the objects it paints.
#[derive(Clone, Default)]
pub struct PageContent {
    /// The operators.
    pub stream: ContentStream,
    /// The objects in drawing order, so later ones cover earlier ones.
    pub objects: Vec<PageObject>,
    /// The lines of text in drawing order.
    pub lines: Vec<TextLine>,
    /// The marked content, in the order it begins.
    pub marks: Vec<ContentMark>,
    /// Where it is on the page.
    pub place: ContentPlace,
}

impl PageContent {
    /// Finds the objects that `stream` paints with `resources`.
    ///
    /// Like drawing, this is best-effort: operators that use missing resources paint nothing.
    #[must_use]
    pub fn read(stream: ContentStream, resources: &Resources, fonts: &FontSystem) -> Self {
        Self::read_at(ContentPlace::default(), stream, resources, fonts)
    }

    /// Finds the objects that `form` paints with `resources`, where `object` of this content
    /// paints it. Their positions are in page space too.
    ///
    /// A form without resources of its own uses those of the content that paints it.
    #[must_use]
    pub fn read_form(
        &self,
        object: &PageObject,
        form: FormXObject,
        resources: &Resources,
        fonts: &FontSystem,
    ) -> Self {
        let place = self.place.of_form(object, &form);
        Self::read_at(place, form.content_stream, resources, fonts)
    }

    /// Finds the objects that `stream` paints at `place`.
    fn read_at(
        place: ContentPlace,
        stream: ContentStream,
        resources: &Resources,
        fonts: &FontSystem,
    ) -> Self {
        let InterpretedContent { objects, marks } = ContentInterpreter::new(resources, fonts)
            .starting_at(&place)
            .interpret(&stream.operators);
        let lines = LineBuilder::build(&objects);
        Self {
            stream,
            objects,
            lines,
            marks,
            place,
        }
    }

    /// The object `id`.
    #[must_use]
    pub fn object(&self, id: PageObjectId) -> Option<&PageObject> {
        self.objects.get(id.0)
    }

    /// The marked content around `object`, from the inside out.
    pub fn marks_around(&self, object: &PageObject) -> impl Iterator<Item = &ContentMark> {
        ContentMark::around(&self.marks, object.mark)
    }

    /// The columns that the lines form, divided into paragraphs. Columns come in the order their
    /// text is drawn in, which can differ from the one they are read in.
    ///
    /// Pages only place glyphs, so this is a guess from positions and sizes. The cells of a table
    /// can form columns, and a line that is broken by wide gaps can end one. Columns less than two
    /// font sizes apart are not divided when they are drawn row by row, as [`TextLine`]s then
    /// continue across them. Lines without visible characters belong to no paragraph.
    #[must_use]
    pub fn text_columns(&self) -> Vec<TextColumn> {
        let groups = DirectedRows::read(self).into_iter();
        let mut columns: Vec<_> = groups.flat_map(DirectedRows::into_columns).collect();
        columns.sort_by_key(PlacedColumn::first_line);
        columns
            .into_iter()
            .filter_map(PlacedColumn::into_text_column)
            .collect()
    }

    /// Where `query` occurs, without overlaps. It is only found within lines, and not in form
    /// XObjects. [`PageText`](crate::PageText) has the text of those too, and
    /// [`Self::find_in_paragraphs`] finds text that continues on the next line.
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

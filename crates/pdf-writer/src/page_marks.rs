//! Marks around objects that a page draws already.

use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

use pdf_content_stream_operators::{
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant, pdf_name::PdfName,
};
use pdf_object_writer::ObjectRef;
use pdf_page_content::{PageContent, PageObject, PageObjectId};
use pdf_structure::{DocumentStructure, MarkedContent, StructureContent};
use pdf_text_engine::FontSystem;

use crate::{
    content_builder::ContentBuilder,
    content_effects::ContentEffects,
    content_sections::ContentSections,
    content_splices::ContentSplices,
    drawn_content::DrawnContent,
    edited_document::EditedDocument,
    error::{WriteError, WriteResult},
    marked_page::MarkedPage,
    page_editor::{PageEditor, PageEntries},
};

/// What is inserted between two operators.
#[derive(Default)]
struct Border {
    /// Whether marked content ends there.
    is_end: bool,
    /// The operator that begins other marked content after that.
    start: Option<PdfOperatorVariant>,
}

/// A page whose objects are being marked. Its operators stay the same until all marks are written,
/// and so do the identities of its objects.
pub(crate) struct PageMarks {
    /// What the object of the page holds.
    entries: PageEntries,
    /// What it draws.
    pub(crate) content: PageContent,
    /// The identifiers in use.
    marked: MarkedPage,
    /// The objects that are marked now, whether they were before or not.
    taken: BTreeSet<PageObjectId>,
    /// What is inserted, by the number of operators before it.
    borders: BTreeMap<usize, Border>,
}

impl PageMarks {
    /// Starts without new marks on the page at `index` of the document with the structure
    /// `structure`. Identifiers that no element refers to say nothing, so their content is free.
    ///
    /// # Errors
    /// Fails when there is no such page or its content cannot be read.
    pub(crate) fn open(
        pages: &PageEditor<'_>,
        index: usize,
        structure: &DocumentStructure,
        fonts: &FontSystem,
    ) -> WriteResult<Self> {
        let entries = pages.entries(index)?;
        let content = pages.read_content(&entries, fonts)?;
        let sections = ContentSections::read(
            &content.stream.operators,
            &entries.resources,
            &pages.document.reader(),
        );
        let used = ContentEffects::of(&sections).marked_content;
        let contents = structure.page_contents(entries.object).iter();
        let referenced: BTreeSet<_> = contents
            .filter_map(|tagged| match &tagged.content {
                StructureContent::Marked(marked) if marked.form.is_none() => {
                    Some(marked.identifier)
                }
                _ => None,
            })
            .collect();
        let taken = content.objects.iter().filter(|object| {
            content.marks_around(object).any(|mark| {
                let identifier = mark.entries.identifier;
                mark.is_artifact || identifier.is_some_and(|it| referenced.contains(&it))
            })
        });
        Ok(Self {
            marked: MarkedPage::new(ObjectRef::from_id(entries.object), used),
            taken: taken.map(|object| object.id).collect(),
            entries,
            content,
            borders: BTreeMap::new(),
        })
    }

    /// The object of the page.
    pub(crate) fn page(&self) -> ObjectId {
        self.entries.object
    }

    /// The objects that neither belong to a structure element nor are artifacts.
    pub(crate) fn unmarked(&self) -> impl Iterator<Item = &PageObject> {
        let objects = self.content.objects.iter();
        objects.filter(|object| !self.taken.contains(&object.id))
    }

    /// Marks `objects` as content with the tag `tag` and returns it. There are several parts when
    /// something else is drawn between the objects.
    ///
    /// # Errors
    /// Fails as [`Self::take`] does, or when no identifiers are left.
    pub(crate) fn tag(
        &mut self,
        objects: &[PageObjectId],
        tag: &[u8],
    ) -> WriteResult<Vec<MarkedContent>> {
        let mut added = Vec::new();
        for operators in self.take(objects)? {
            let marked = self.marked.mark()?;
            let identifier = ObjectVariant::Integer(i64::from(marked.identifier));
            let properties = Dictionary::from_entries([(b"MCID", identifier)]);
            let start =
                PdfOperatorVariant::BeginMarkedContentWithProps(BeginMarkedContentWithProps::new(
                    PdfName::from_bytes(tag),
                    Some(MarkedContentProperties::Inline(properties)),
                ));
            self.enclose(operators, start);
            added.push(marked);
        }
        Ok(added)
    }

    /// Marks `objects` as artifacts.
    ///
    /// # Errors
    /// Fails as [`Self::take`] does.
    pub(crate) fn tag_artifact(&mut self, objects: &[PageObjectId]) -> WriteResult<()> {
        for operators in self.take(objects)? {
            let tag = PdfName::from(b"Artifact");
            self.enclose(operators, PdfOperatorVariant::BeginMarkedContent { tag });
        }
        Ok(())
    }

    /// Takes `objects`, and returns the operators that paint them, where those of objects that can
    /// be marked together are one range.
    ///
    /// # Errors
    /// Fails without taking any when the page draws no such object, or one is marked already.
    fn take(&mut self, objects: &[PageObjectId]) -> WriteResult<Vec<Range<usize>>> {
        let wanted: BTreeSet<_> = objects.iter().copied().collect();
        if let Some(marked) = wanted.iter().find(|object| self.taken.contains(object)) {
            return Err(WriteError::ContentAlreadyMarked(*marked));
        }
        let mut ranges: Vec<Range<usize>> = Vec::new();
        let mut previous: Option<PageObjectId> = None;
        for id in &wanted {
            let object = self.content.object(*id);
            let object = object.ok_or(WriteError::UnknownPageObject(*id))?;
            let follows = previous.is_some_and(|previous| previous.0.checked_add(1) == Some(id.0));
            match ranges.last_mut() {
                Some(last) if follows && self.can_enclose(last.end..object.operators.start) => {
                    last.end = object.operators.end;
                }
                _ => ranges.push(object.operators.clone()),
            }
            previous = Some(*id);
        }
        self.taken.extend(wanted);
        Ok(ranges)
    }

    /// Whether marked content can go on across `operators`, which begin and end nothing then.
    fn can_enclose(&self, operators: Range<usize>) -> bool {
        let between = self.content.stream.operators.get(operators);
        between.is_some_and(|between| {
            !between.iter().any(|operator| {
                matches!(
                    operator,
                    PdfOperatorVariant::SaveGraphicsState
                        | PdfOperatorVariant::RestoreGraphicsState
                        | PdfOperatorVariant::BeginText
                        | PdfOperatorVariant::EndText
                        | PdfOperatorVariant::BeginMarkedContent { .. }
                        | PdfOperatorVariant::BeginMarkedContentWithProps(_)
                        | PdfOperatorVariant::EndMarkedContent
                )
            })
        })
    }

    /// Puts `operators` between `start` and the operator that ends marked content.
    fn enclose(&mut self, operators: Range<usize>, start: PdfOperatorVariant) {
        self.borders.entry(operators.start).or_default().start = Some(start);
        self.borders.entry(operators.end).or_default().is_end = true;
    }

    /// Writes the marks into `document`.
    ///
    /// # Errors
    /// Fails when the content cannot be written or no object numbers are left.
    pub(crate) fn write(self, document: &mut EditedDocument) -> WriteResult<()> {
        if self.borders.is_empty() {
            return Ok(());
        }
        let mut splices = ContentSplices::new(&self.content.stream.operators);
        for (position, border) in self.borders {
            let mut inserted = ContentBuilder::default();
            if border.is_end {
                inserted.push(PdfOperatorVariant::EndMarkedContent);
            }
            if let Some(start) = border.start {
                inserted.push(start);
            }
            splices.insert(position, inserted);
        }
        let edited = DrawnContent {
            operators: splices.encode()?.into(),
            resources: self.entries.resources.clone(),
        };
        self.entries.replace_content(document, edited)
    }
}

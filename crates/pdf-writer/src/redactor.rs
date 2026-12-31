//! Redaction of a whole document.

use std::collections::{BTreeMap, BTreeSet};

use pdf_graphics::{ConvexArea, quad::Quad};
use pdf_object_reader::{object_id::ObjectId, object_variant::ObjectVariant};
use pdf_page_content::TextQuery;
use pdf_text_engine::FontSystem;

use crate::{
    edited_document::EditedDocument,
    error::WriteResult,
    page_editor::{PageEditor, PageEntries},
    redaction::{Redaction, RepeatedText, SharedContent},
    redaction_annotations::{AnnotatedPage, AnnotationRedactor, appearances},
    redaction_content::{ContentRedactor, encode},
    redaction_findings::RedactionFindings,
    redaction_image_areas::ImageAreas,
    redaction_report::RedactionProblem,
    redaction_request::ContentTargets,
    redaction_sequences::MarkedPlace,
    redaction_strings::StringRedactor,
    redaction_tags::TaggedElements,
    redaction_tree::TreeReader,
};

/// Removes what a redaction asks for from the objects of a document.
pub(crate) struct Redactor<'a> {
    /// What to remove.
    pub(crate) redaction: &'a Redaction,
    /// The areas by the index of their page.
    areas: BTreeMap<usize, Vec<ConvexArea>>,
    /// Loads fonts.
    fonts: &'a FontSystem,
    /// What was found.
    pub(crate) findings: RedactionFindings,
}

impl<'a> Redactor<'a> {
    /// Starts with a request for a document of `page_count` pages. What is wrong with it becomes a
    /// problem.
    pub(crate) fn new(redaction: &'a Redaction, page_count: usize, fonts: &'a FontSystem) -> Self {
        let mut findings = RedactionFindings::default();
        let mut areas: BTreeMap<usize, Vec<ConvexArea>> = BTreeMap::new();
        for (index, area) in redaction.areas.iter().enumerate() {
            match ConvexArea::new(&area.quad).filter(|_| area.page < page_count) {
                Some(convex) => areas.entry(area.page).or_default().push(convex),
                None => findings.add_problem(RedactionProblem::InvalidArea(index)),
            }
        }
        for (index, query) in redaction.texts.iter().enumerate() {
            if query.text.trim().is_empty() {
                findings.add_problem(RedactionProblem::EmptyText(index));
            }
        }
        Self {
            redaction,
            areas,
            fonts,
            findings,
        }
    }

    /// Changes the document whose pages `editor` edits.
    ///
    /// # Errors
    /// Fails when something cannot be read or written. What cannot be removed becomes a problem
    /// instead.
    pub(crate) fn run(&mut self, editor: PageEditor<'_>) -> WriteResult<()> {
        let count = editor.tree.pages().len();
        let targets = ContentTargets {
            areas: &[],
            image_areas: &[],
            texts: &self.redaction.texts,
        };
        let tags = TaggedElements::read(editor.document, &targets, &mut self.findings)?;
        let stated = tags.stated_places();
        let mut pages = Vec::with_capacity(count);
        for index in 0..count {
            let page = editor.entries(index)?;
            pages.push(self.redact_page(index, page, &stated, editor.document)?);
        }

        let document = editor.document;
        AnnotationRedactor {
            document,
            pages: &pages,
            findings: &mut self.findings,
        }
        .remove()?;
        for page in &pages {
            self.redact_appearances(page.page, &stated, document)?;
        }
        tags.remove_texts(document, &mut self.findings)?;
        if self.redaction.shared_content == SharedContent::Refuse {
            for object in self.findings.uses.divided() {
                self.findings
                    .add_problem(RedactionProblem::DividedContent(object));
            }
        }

        let mut texts: Vec<TextQuery> = self.redaction.texts.clone();
        if self.redaction.repeated_text == RepeatedText::Remove {
            texts.extend(self.findings.covered_queries());
        }
        StringRedactor {
            texts: &texts,
            attachments: self.redaction.attachments,
            report: &mut self.findings.report,
        }
        .run(document);
        Ok(())
    }

    /// Redacts what the page at `index` draws, and gives it resources of its own.
    fn redact_page(
        &mut self,
        index: usize,
        page: PageEntries,
        stated: &BTreeSet<MarkedPlace>,
        document: &mut EditedDocument,
    ) -> WriteResult<AnnotatedPage> {
        let areas = self.areas.get(&index).cloned().unwrap_or_default();
        let mut tree = TreeReader::new(document.objects(), self.fonts);
        let node = tree.read_page(page)?;
        let problems = std::mem::take(&mut tree.problems);
        drop(tree);
        for problem in problems {
            self.findings.add_problem(problem);
        }

        let targets = ContentTargets {
            areas: &areas,
            image_areas: &[],
            texts: &self.redaction.texts,
        };
        let image_areas = if targets.texts.is_empty() {
            Vec::new()
        } else {
            ImageAreas::find(&node, targets, stated, &document.reader())
        };
        self.findings.changed_rows.clear();
        let mut redactor = ContentRedactor {
            document,
            targets: ContentTargets {
                image_areas: &image_areas,
                ..targets
            },
            stated,
            mark: self.redaction.mark.as_ref(),
            findings: &mut self.findings,
        };
        let redacted = redactor.redact(&node)?;

        let quads: Vec<Quad> = self
            .redaction
            .areas
            .iter()
            .filter(|area| area.page == index)
            .map(|area| area.quad.clone())
            .collect();
        let mut resources = redacted.resources;
        let marks = redactor.marks(&node, &quads, &mut resources);
        let mut entries = node.entries.clone();
        if redacted.is_changed || !marks.is_empty() {
            let mut operators = redacted.operators;
            operators.extend(marks);
            if redacted.has_removals {
                redactor.keep_original(&node);
            }
            document.rewrite_contents(node.object, &mut entries, encode(&operators)?.into())?;
        }
        entries.insert(b"Resources", resources.dictionary());
        let entries = ObjectVariant::Dictionary(entries);
        document.assets.objects.replace(node.object, entries);
        Ok(AnnotatedPage {
            page: node.object,
            areas,
            rows: std::mem::take(&mut self.findings.changed_rows),
        })
    }

    /// Removes the texts from what annotations of `page` show.
    fn redact_appearances(
        &mut self,
        page: ObjectId,
        stated: &BTreeSet<MarkedPlace>,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        for form in appearances(page, &document.reader())? {
            let mut tree = TreeReader::new(document.objects(), self.fonts);
            let node = tree.read_appearance(form)?;
            let problems = std::mem::take(&mut tree.problems);
            drop(tree);
            for problem in problems {
                self.findings.add_problem(problem);
            }
            let mut redactor = ContentRedactor {
                document,
                targets: ContentTargets {
                    areas: &[],
                    image_areas: &[],
                    texts: &self.redaction.texts,
                },
                stated,
                mark: self.redaction.mark.as_ref(),
                findings: &mut self.findings,
            };
            let redacted = redactor.redact(&node)?;
            redactor.write_stream(form, &node, &redacted)?;
        }
        Ok(())
    }
}

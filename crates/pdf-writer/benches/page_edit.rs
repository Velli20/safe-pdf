//! The time a change to a page takes, by the number of pages and of earlier changes.
#![allow(clippy::expect_used)]

use std::{error::Error, hint::black_box, sync::Arc};

use criterion::{BatchSize, BenchmarkId, Criterion, criterion_group, criterion_main};
use pdf_annotation_core::AnnotationOverlay;
use pdf_document::{document::PdfDocument, reader::PdfReader};
use pdf_graphics::{Size, pdf_path::PdfPath, rect::Rect, transform::Transform};
use pdf_page_content::PageObjectId;
use pdf_writer::{
    ChangedPages, ColorSpec, DocumentBuilder, DocumentChange, DocumentEditor, DocumentMetadata,
    EditHistory, EntropySource, PageSetup, PathPaint, SaveOptions, WriteError, WriteResult,
};

/// The page counts of the documents.
const PAGE_COUNTS: [usize; 3] = [1, 100, 1_000];
/// The numbers of changes made before the measured one.
const EARLIER_CHANGES: [usize; 2] = [0, 200];
/// The change to undo after the earlier ones. The seven before it have to be made again, which is
/// the most that undoing takes.
const UNDONE_CHANGE: usize = 8;
/// The number of rectangles on a page.
const RECTANGLES: u8 = 100;

/// Fills buffers with a constant, so that every run writes the same file.
struct FixedEntropy;

impl EntropySource for FixedEntropy {
    fn fill(&mut self, buffer: &mut [u8]) -> Result<(), Box<dyn Error + Send + Sync>> {
        buffer.fill(7);
        Ok(())
    }
}

/// Moves the first object of a page.
struct Move {
    /// The index of the page.
    page: usize,
}

impl DocumentChange for Move {
    type Outcome = ();

    fn apply(&self, editor: &mut DocumentEditor) -> WriteResult<()> {
        editor.edit_page_content(self.page, |page| {
            page.transform(PageObjectId(0), &Transform::from_translate(1.0, 1.0))
        })
    }

    fn changed_pages(&self) -> ChangedPages {
        ChangedPages::content(self.page)
    }
}

/// Reads the changed pages, as a host does to draw it.
fn read_pages(editor: &mut DocumentEditor, changed: &ChangedPages) -> Result<(), WriteError> {
    for page in changed.changed_content() {
        black_box(editor.revised_page(page)?);
    }
    Ok(())
}

/// Writes a document of `page_count` pages.
fn file(page_count: usize) -> Vec<u8> {
    let mut document = DocumentBuilder::new(DocumentMetadata::default());
    for _ in 0..page_count {
        document
            .draw_page(PageSetup::new(Size::A4), |canvas| {
                for index in 0..RECTANGLES {
                    let edge = f32::from(index);
                    let path = PdfPath::from(&Rect {
                        left: edge,
                        top: edge,
                        right: edge + 50.0,
                        bottom: edge + 50.0,
                    });
                    canvas.draw_path(&path, &PathPaint::filled(ColorSpec::Gray(0.5)));
                }
                Ok(())
            })
            .expect("page should be drawn");
    }
    let mut file = Vec::new();
    document
        .save(&SaveOptions::default(), &mut FixedEntropy, &mut file)
        .expect("document should be written");
    file
}

/// Opens `file`.
fn open(file: &[u8]) -> Arc<PdfDocument> {
    let document = PdfReader
        .read_from_bytes(file.to_vec(), None)
        .expect("document should open");
    Arc::new(document)
}

/// Makes `count` changes to the first page of `document`. Every change to an object adds operators
/// to its page, so the measured change is to the last one, which is only the same page in a
/// document of one page.
fn history(document: &Arc<PdfDocument>, count: usize) -> EditHistory<Move> {
    let mut history = EditHistory::new(DocumentEditor::new(Arc::clone(document)));
    for _ in 0..count {
        history
            .apply(Move { page: 0 }, |applied| {
                read_pages(applied.editor, applied.pages)
            })
            .expect("change should be made");
    }
    history
}

/// A change to the last page of `document`.
fn last_page(document: &PdfDocument) -> Move {
    Move {
        page: document.page_count().saturating_sub(1),
    }
}

fn page_edit(criterion: &mut Criterion) {
    for page_count in PAGE_COUNTS {
        let file = file(page_count);
        let document = open(&file);
        let mut annotations =
            AnnotationOverlay::new([], None, None).expect("annotations should be read");
        let mut group = criterion.benchmark_group(format!("page_edit/{page_count}-pages"));
        group.sample_size(10);
        for earlier in EARLIER_CHANGES {
            let name = |step: &str| BenchmarkId::new(step.to_owned(), earlier);
            group.bench_function(name("apply"), |bencher| {
                bencher.iter_batched_ref(
                    || history(&document, earlier),
                    |history| {
                        history.apply(last_page(&document), |applied| {
                            read_pages(applied.editor, applied.pages)
                        })
                    },
                    BatchSize::PerIteration,
                );
            });
            group.bench_function(name("undo"), |bencher| {
                bencher.iter_batched_ref(
                    || history(&document, earlier.saturating_add(UNDONE_CHANGE)),
                    |history| history.undo(&mut annotations, read_pages),
                    BatchSize::PerIteration,
                );
            });
            // Opens the file, repeats all changes, and writes and opens the result.
            group.bench_function(name("rewrite"), |bencher| {
                bencher.iter(|| {
                    let mut editor = DocumentEditor::new(open(&file));
                    for _ in 0..earlier {
                        Move { page: 0 }
                            .apply(&mut editor)
                            .expect("change should be made");
                    }
                    last_page(&document)
                        .apply(&mut editor)
                        .expect("change should be made");
                    let mut edited = Vec::new();
                    editor
                        .save_rewritten(&SaveOptions::default(), &mut FixedEntropy, &mut edited)
                        .expect("document should be written");
                    black_box(open(&edited))
                });
            });
        }
        group.finish();
    }
}

criterion_group!(benches, page_edit);
criterion_main!(benches);

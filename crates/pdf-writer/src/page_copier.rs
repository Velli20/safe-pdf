//! Page copying, page extraction, document merging, and overlay composition
//! built on top of [`PdfWriter`].

use std::collections::{HashMap, HashSet};
use std::io::Write;

use pdf_document::document::PdfDocument;
use pdf_object_collection::object_collection::ObjectCollection;
use pdf_object_reader::{
    dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_array::PdfArray, stream::StreamObject,
};

use crate::document_writer::{PdfWriter, WriterOptions};
use crate::error::WriteError;

/// Inheritable page tree attributes (ISO 32000-1 Table 30) materialized onto
/// copied leaf `/Page` dictionaries so each copied page is self-contained.
const INHERITABLE_PAGE_KEYS: [&[u8]; 4] = [b"MediaBox", b"CropBox", b"Rotate", b"Resources"];

/// Recursively copies indirect objects from a single source [`PdfDocument`] into
/// a destination [`PdfWriter`], remapping object numbers and breaking reference cycles.
///
/// Create a separate [`ObjectCopier`] (or call [`Self::clear_remap`]) for each
/// distinct source document so overlapping source object numbers do not collide.
#[derive(Debug)]
pub struct ObjectCopier<'a, W: Write> {
    writer: &'a mut PdfWriter<W>,
    remap: HashMap<u32, ObjectId>,
}

impl<'a, W: Write> ObjectCopier<'a, W> {
    /// Creates a new copier targeting `writer` with an empty remap table.
    pub fn new(writer: &'a mut PdfWriter<W>) -> Self {
        Self {
            writer,
            remap: HashMap::new(),
        }
    }

    /// Clears the source-to-destination object remap table so this copier can be
    /// reused with a different source document.
    pub fn clear_remap(&mut self) {
        self.remap.clear();
    }

    /// Returns the destination [`ObjectId`] already assigned to `source_id`, if any.
    pub fn mapped_id(&self, source_id: ObjectId) -> Option<ObjectId> {
        self.remap.get(&source_id.number).copied()
    }

    /// Copies the indirect object identified by `source_id` from `source` into the
    /// destination [`PdfWriter`], recursively copying and remapping any referenced
    /// indirect objects.
    ///
    /// Reference cycles are handled safely by allocating the destination [`ObjectId`]
    /// and recording it in the remap table before traversing the object's children.
    /// If `source_id` is missing from `source`, a PDF `null` object is written at the
    /// allocated destination ID (matching PDF semantics for dangling references).
    pub fn copy_object(
        &mut self,
        source: &ObjectCollection,
        source_id: ObjectId,
    ) -> Result<ObjectId, WriteError> {
        if let Some(&dest_id) = self.remap.get(&source_id.number) {
            return Ok(dest_id);
        }

        let dest_id = self.writer.alloc_id()?;
        // Pre-insert before recursing so cycles back to `source_id` resolve to `dest_id`.
        self.remap.insert(source_id.number, dest_id);

        let rewritten = match source.get(source_id.number) {
            Some(object) => self.rewrite_indirect_value(source, object, dest_id)?,
            None => ObjectVariant::Null,
        };

        self.writer.write_object(dest_id, &rewritten)?;
        Ok(dest_id)
    }

    /// Rewrites an [`ObjectVariant`], copying any indirect references reachable from it
    /// into the destination [`PdfWriter`] and replacing them with their remapped IDs.
    pub fn rewrite_object(
        &mut self,
        source: &ObjectCollection,
        object: &ObjectVariant,
    ) -> Result<ObjectVariant, WriteError> {
        match object {
            ObjectVariant::Reference(id) => {
                let dest_id = self.copy_object(source, *id)?;
                Ok(ObjectVariant::Reference(dest_id))
            }
            ObjectVariant::Dictionary(dict) => {
                let rewritten = self.rewrite_dictionary(source, dict)?;
                Ok(ObjectVariant::Dictionary(rewritten))
            }
            ObjectVariant::Array(array) => {
                let rewritten = self.rewrite_array(source, array)?;
                Ok(ObjectVariant::Array(rewritten))
            }
            ObjectVariant::Stream(stream) => {
                let rewritten = self.rewrite_stream(source, stream, None)?;
                Ok(ObjectVariant::Stream(rewritten))
            }
            ObjectVariant::String(_)
            | ObjectVariant::Integer(_)
            | ObjectVariant::Real(_)
            | ObjectVariant::Boolean(_)
            | ObjectVariant::Null
            | ObjectVariant::Trailer(_)
            | ObjectVariant::CrossReferenceTable(_)
            | ObjectVariant::EndOfFile => Ok(object.clone()),
        }
    }

    /// Copies page `page_index` (zero-based) from `doc` into the destination writer
    /// as a self-contained `/Page` object whose `/Parent` points to `parent_pages_id`.
    ///
    /// Inherited `/MediaBox`, `/CropBox`, `/Rotate`, and `/Resources` attributes are
    /// walked up the source `/Parent` chain and materialized onto the copied page
    /// dictionary before its `/Parent` is replaced. The source `/Pages` tree is never
    /// copied.
    ///
    /// When `overlay_content` is `Some(bytes)`, a new content stream object is written
    /// and appended to the copied page's `/Contents` entry.
    pub fn copy_page(
        &mut self,
        doc: &PdfDocument,
        page_index: usize,
        parent_pages_id: ObjectId,
        overlay_content: Option<&[u8]>,
    ) -> Result<ObjectId, WriteError> {
        let source_page_id = doc.page_object_id(page_index).ok_or_else(|| {
            WriteError::InvalidSourcePage(format!(
                "page index {page_index} out of bounds (document has {} pages)",
                doc.page_count()
            ))
        })?;

        let source = doc.objects().source();
        let leaf_dict = match source.get(source_page_id.number) {
            Some(ObjectVariant::Dictionary(dict)) => dict,
            Some(_) => {
                return Err(WriteError::InvalidSourcePage(format!(
                    "page object {} is not a dictionary",
                    source_page_id.number
                )));
            }
            None => {
                return Err(WriteError::InvalidSourcePage(format!(
                    "page object {} is missing from object collection",
                    source_page_id.number
                )));
            }
        };

        let mut materialized = materialize_inherited_attributes(source, source_page_id, leaf_dict);
        // Never copy the source `/Pages` parent tree.
        materialized.take(b"Parent");

        // Allocate the destination page ID and map the source page ID to it so any
        // back-references (e.g. annotation `/P` entries) point to this copied page
        // instead of copying the raw source page again.
        let dest_page_id = self.writer.alloc_id()?;
        let previous_mapping = self.remap.insert(source_page_id.number, dest_page_id);

        let rewrite_result = self.build_and_write_copied_page(
            source,
            materialized,
            dest_page_id,
            parent_pages_id,
            overlay_content,
        );

        // Restore any previous mapping if this page was duplicated, or keep the current one.
        if let Some(prev) = previous_mapping {
            self.remap.insert(source_page_id.number, prev);
        }

        rewrite_result?;
        Ok(dest_page_id)
    }

    fn build_and_write_copied_page(
        &mut self,
        source: &ObjectCollection,
        mut materialized: Dictionary,
        dest_page_id: ObjectId,
        parent_pages_id: ObjectId,
        overlay_content: Option<&[u8]>,
    ) -> Result<(), WriteError> {
        // If an overlay is requested and `/Contents` is an indirect reference to an
        // array, inline that array so we can append the overlay stream reference cleanly.
        if overlay_content.is_some()
            && let Some(ObjectVariant::Reference(contents_id)) = materialized.get(b"Contents")
            && let Some(ObjectVariant::Array(contents_array)) = source.get(contents_id.number)
        {
            materialized.insert(b"Contents", ObjectVariant::Array(contents_array.clone()));
        }

        let mut rewritten = self.rewrite_dictionary(source, &materialized)?;
        rewritten.insert(b"Parent", ObjectVariant::Reference(parent_pages_id));

        if let Some(bytes) = overlay_content {
            let overlay_id = self.writer.alloc_id()?;
            self.writer
                .write_stream(overlay_id, Dictionary::default(), bytes)?;
            append_overlay_content(&mut rewritten, overlay_id);
        }

        self.writer
            .write_object(dest_page_id, &ObjectVariant::Dictionary(rewritten))?;
        Ok(())
    }

    fn rewrite_indirect_value(
        &mut self,
        source: &ObjectCollection,
        object: &ObjectVariant,
        dest_id: ObjectId,
    ) -> Result<ObjectVariant, WriteError> {
        match object {
            ObjectVariant::Stream(stream) => {
                let rewritten = self.rewrite_stream(source, stream, Some(dest_id))?;
                Ok(ObjectVariant::Stream(rewritten))
            }
            other => self.rewrite_object(source, other),
        }
    }

    fn rewrite_dictionary(
        &mut self,
        source: &ObjectCollection,
        dict: &Dictionary,
    ) -> Result<Dictionary, WriteError> {
        let mut out = Dictionary::default();
        for (key, value) in dict.iter() {
            let rewritten = self.rewrite_object(source, value)?;
            out.insert(key, rewritten);
        }
        Ok(out)
    }

    fn rewrite_array(
        &mut self,
        source: &ObjectCollection,
        array: &PdfArray,
    ) -> Result<PdfArray, WriteError> {
        let mut out = Vec::with_capacity(array.len());
        for item in array.iter() {
            out.push(self.rewrite_object(source, item)?);
        }
        Ok(PdfArray::new(out))
    }

    fn rewrite_stream(
        &mut self,
        source: &ObjectCollection,
        stream: &StreamObject,
        dest_id: Option<ObjectId>,
    ) -> Result<StreamObject, WriteError> {
        let mut cloned = stream.clone();
        if let Some(id) = dest_id {
            cloned.object_number = id.number;
            cloned.generation_number = id.generation;
        }

        let mut out_dict = Dictionary::default();
        let filters_applied = stream.filters_applied();
        for (key, value) in stream.dictionary.iter() {
            // `write_stream_object` always recomputes `/Length` as a direct integer, and
            // strips `/Filter` + `/DecodeParms` when `filters_applied` is true. Skipping
            // them here prevents copying orphaned indirect objects (e.g. indirect `/Length`).
            if key == b"Length" || (filters_applied && (key == b"Filter" || key == b"DecodeParms"))
            {
                continue;
            }
            let rewritten = self.rewrite_object(source, value)?;
            out_dict.insert(key, rewritten);
        }

        cloned.dictionary = out_dict;
        Ok(cloned)
    }
}

/// Copies a single page from `doc` into `writer`, materializing inherited attributes
/// and optionally appending an `overlay_content` stream.
///
/// For copying multiple pages from the same source document while sharing indirect
/// resources (such as fonts and images), prefer creating one [`ObjectCopier`] and
/// calling [`ObjectCopier::copy_page`] repeatedly.
pub fn copy_page<W: Write>(
    writer: &mut PdfWriter<W>,
    doc: &PdfDocument,
    page_index: usize,
    parent_pages_id: ObjectId,
    overlay_content: Option<&[u8]>,
) -> Result<ObjectId, WriteError> {
    let mut copier = ObjectCopier::new(writer);
    copier.copy_page(doc, page_index, parent_pages_id, overlay_content)
}

/// Extracts the pages at zero-based `page_indices` from `doc` into a new standalone PDF.
///
/// Pages appear in the order given by `page_indices`. Shared indirect resources
/// across extracted pages are copied once and reused.
pub fn extract_pages(
    doc: &PdfDocument,
    page_indices: &[usize],
    options: WriterOptions,
) -> Result<Vec<u8>, WriteError> {
    let mut writer = PdfWriter::new(Vec::new(), options)?;
    let catalog_id = writer.alloc_id()?;
    let pages_id = writer.alloc_id()?;

    let mut kids = Vec::with_capacity(page_indices.len());
    {
        let mut copier = ObjectCopier::new(&mut writer);
        for &page_index in page_indices {
            let page_id = copier.copy_page(doc, page_index, pages_id, None)?;
            kids.push(ObjectVariant::Reference(page_id));
        }
    }

    finish_page_tree_document(writer, catalog_id, pages_id, kids)
}

/// Merges all pages from `docs` (in document and page order) into a single PDF.
///
/// Each source document is copied with its own object remap table so overlapping
/// source object numbers remain isolated.
pub fn merge_documents(
    docs: &[&PdfDocument],
    options: WriterOptions,
) -> Result<Vec<u8>, WriteError> {
    let mut writer = PdfWriter::new(Vec::new(), options)?;
    let catalog_id = writer.alloc_id()?;
    let pages_id = writer.alloc_id()?;

    let mut kids = Vec::new();
    for &doc in docs {
        let mut copier = ObjectCopier::new(&mut writer);
        for page_index in 0..doc.page_count() {
            let page_id = copier.copy_page(doc, page_index, pages_id, None)?;
            kids.push(ObjectVariant::Reference(page_id));
        }
    }

    finish_page_tree_document(writer, catalog_id, pages_id, kids)
}

/// Walks up the `/Parent` chain from a leaf `/Page` dictionary and copies any
/// missing inheritable attributes onto a cloned copy of `leaf_dict`.
fn materialize_inherited_attributes(
    source: &ObjectCollection,
    source_page_id: ObjectId,
    leaf_dict: &Dictionary,
) -> Dictionary {
    let mut materialized = leaf_dict.clone();
    let mut visited = HashSet::new();
    visited.insert(source_page_id.number);

    let mut current_parent = materialized.get(b"Parent").cloned();
    while INHERITABLE_PAGE_KEYS
        .iter()
        .any(|key| materialized.get(key).is_none())
    {
        let Some(ObjectVariant::Reference(parent_id)) = current_parent else {
            break;
        };
        if !visited.insert(parent_id.number) {
            break;
        }
        let Some(ObjectVariant::Dictionary(parent_dict)) = source.get(parent_id.number) else {
            break;
        };
        for key in INHERITABLE_PAGE_KEYS {
            if materialized.get(key).is_none()
                && let Some(value) = parent_dict.get(key)
            {
                materialized.insert(key, value.clone());
            }
        }
        current_parent = parent_dict.get(b"Parent").cloned();
    }

    materialized
}

/// Appends `overlay_id` to a page dictionary's `/Contents` entry.
fn append_overlay_content(page_dict: &mut Dictionary, overlay_id: ObjectId) {
    let overlay_ref = ObjectVariant::Reference(overlay_id);
    let new_contents = match page_dict.take(b"Contents") {
        None | Some(ObjectVariant::Null) => overlay_ref,
        Some(ObjectVariant::Array(existing)) => {
            let mut items = Vec::with_capacity(existing.len().saturating_add(1));
            items.extend(existing.iter().cloned());
            items.push(overlay_ref);
            ObjectVariant::Array(PdfArray::new(items))
        }
        Some(existing) => ObjectVariant::Array(PdfArray::new(vec![existing, overlay_ref])),
    };
    page_dict.insert(b"Contents", new_contents);
}

/// Writes `/Pages`, `/Catalog`, and the trailer to finalize a newly assembled PDF.
fn finish_page_tree_document(
    mut writer: PdfWriter<Vec<u8>>,
    catalog_id: ObjectId,
    pages_id: ObjectId,
    kids: Vec<ObjectVariant>,
) -> Result<Vec<u8>, WriteError> {
    let count = i64::try_from(kids.len())
        .map_err(|_| WriteError::ValueOverflow("page count exceeds i64::MAX"))?;

    let pages_dict = Dictionary::from_entries([
        (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Pages")),
        (
            b"Kids".as_slice(),
            ObjectVariant::Array(PdfArray::new(kids)),
        ),
        (b"Count".as_slice(), ObjectVariant::Integer(count)),
    ]);
    writer.write_object(pages_id, &ObjectVariant::Dictionary(pages_dict))?;

    let catalog_dict = Dictionary::from_entries([
        (
            b"Type".as_slice(),
            ObjectVariant::name_from_bytes(b"Catalog"),
        ),
        (b"Pages".as_slice(), ObjectVariant::Reference(pages_id)),
    ]);
    writer.write_object(catalog_id, &ObjectVariant::Dictionary(catalog_dict))?;

    let trailer =
        Dictionary::from_entries([(b"Root".as_slice(), ObjectVariant::Reference(catalog_id))]);
    writer.finish(trailer)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use pdf_document::reader::PdfReader;
    use pdf_object_reader::version::Version;

    fn rect_array(x0: i64, y0: i64, x1: i64, y1: i64) -> ObjectVariant {
        ObjectVariant::Array(PdfArray::new(vec![
            ObjectVariant::Integer(x0),
            ObjectVariant::Integer(y0),
            ObjectVariant::Integer(x1),
            ObjectVariant::Integer(y1),
        ]))
    }

    /// Builds a PDF where `/MediaBox`, `/Rotate`, and `/Resources` are defined on the
    /// parent `/Pages` node and inherited by the leaf `/Page`.
    fn build_pdf_with_inherited_attributes(options: WriterOptions) -> Vec<u8> {
        let mut writer = PdfWriter::new(Vec::new(), options).unwrap();

        let catalog_id = writer.alloc_id().unwrap();
        let pages_id = writer.alloc_id().unwrap();
        let page_id = writer.alloc_id().unwrap();
        let content_id = writer.alloc_id().unwrap();
        let resources_id = writer.alloc_id().unwrap();

        let resources = Dictionary::from_entries([(
            b"ProcSet".as_slice(),
            ObjectVariant::Array(PdfArray::new(vec![ObjectVariant::name_from_bytes(b"PDF")])),
        )]);
        writer
            .write_object(resources_id, &ObjectVariant::Dictionary(resources))
            .unwrap();

        let pages = Dictionary::from_entries([
            (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Pages")),
            (
                b"Kids".as_slice(),
                ObjectVariant::Array(PdfArray::new(vec![ObjectVariant::Reference(page_id)])),
            ),
            (b"Count".as_slice(), ObjectVariant::Integer(1)),
            (b"MediaBox".as_slice(), rect_array(0, 0, 500, 700)),
            (b"Rotate".as_slice(), ObjectVariant::Integer(90)),
            (
                b"Resources".as_slice(),
                ObjectVariant::Reference(resources_id),
            ),
        ]);
        writer
            .write_object(pages_id, &ObjectVariant::Dictionary(pages))
            .unwrap();

        // Leaf page intentionally omits `/MediaBox`, `/Rotate`, and `/Resources`.
        let page = Dictionary::from_entries([
            (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Page")),
            (b"Parent".as_slice(), ObjectVariant::Reference(pages_id)),
            (b"Contents".as_slice(), ObjectVariant::Reference(content_id)),
        ]);
        writer
            .write_object(page_id, &ObjectVariant::Dictionary(page))
            .unwrap();

        writer
            .write_stream(content_id, Dictionary::default(), b"0 0 500 700 re f\n")
            .unwrap();

        let catalog = Dictionary::from_entries([
            (
                b"Type".as_slice(),
                ObjectVariant::name_from_bytes(b"Catalog"),
            ),
            (b"Pages".as_slice(), ObjectVariant::Reference(pages_id)),
        ]);
        writer
            .write_object(catalog_id, &ObjectVariant::Dictionary(catalog))
            .unwrap();

        let trailer =
            Dictionary::from_entries([(b"Root".as_slice(), ObjectVariant::Reference(catalog_id))]);
        writer.finish(trailer).unwrap()
    }

    /// Builds a multi-page PDF with distinct page sizes and content streams.
    fn build_multipage_pdf(page_specs: &[(i64, i64, &[u8])], options: WriterOptions) -> Vec<u8> {
        let mut writer = PdfWriter::new(Vec::new(), options).unwrap();

        let catalog_id = writer.alloc_id().unwrap();
        let pages_id = writer.alloc_id().unwrap();
        let mut kids = Vec::new();

        for &(width, height, content) in page_specs {
            let page_id = writer.alloc_id().unwrap();
            let content_id = writer.alloc_id().unwrap();

            writer
                .write_stream(content_id, Dictionary::default(), content)
                .unwrap();

            let page = Dictionary::from_entries([
                (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Page")),
                (b"Parent".as_slice(), ObjectVariant::Reference(pages_id)),
                (b"MediaBox".as_slice(), rect_array(0, 0, width, height)),
                (b"Contents".as_slice(), ObjectVariant::Reference(content_id)),
            ]);
            writer
                .write_object(page_id, &ObjectVariant::Dictionary(page))
                .unwrap();
            kids.push(ObjectVariant::Reference(page_id));
        }

        let pages = Dictionary::from_entries([
            (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Pages")),
            (
                b"Kids".as_slice(),
                ObjectVariant::Array(PdfArray::new(kids)),
            ),
            (
                b"Count".as_slice(),
                ObjectVariant::Integer(i64::try_from(page_specs.len()).unwrap()),
            ),
        ]);
        writer
            .write_object(pages_id, &ObjectVariant::Dictionary(pages))
            .unwrap();

        let catalog = Dictionary::from_entries([
            (
                b"Type".as_slice(),
                ObjectVariant::name_from_bytes(b"Catalog"),
            ),
            (b"Pages".as_slice(), ObjectVariant::Reference(pages_id)),
        ]);
        writer
            .write_object(catalog_id, &ObjectVariant::Dictionary(catalog))
            .unwrap();

        let trailer =
            Dictionary::from_entries([(b"Root".as_slice(), ObjectVariant::Reference(catalog_id))]);
        writer.finish(trailer).unwrap()
    }

    #[test]
    fn extract_pages_materializes_inherited_attributes() {
        let source_bytes = build_pdf_with_inherited_attributes(WriterOptions::default());
        let source_doc = PdfReader.read_from_bytes(source_bytes, None).unwrap();

        let extracted_bytes = extract_pages(&source_doc, &[0], WriterOptions::default()).unwrap();
        let extracted_doc = PdfReader.read_from_bytes(extracted_bytes, None).unwrap();

        assert_eq!(extracted_doc.page_count(), 1);
        let page = extracted_doc.get_page(0).unwrap();
        let media_box = page.media_box.expect("media box should be materialized");
        assert_eq!(media_box.width(), 500.0);
        assert_eq!(media_box.height(), 700.0);
        assert_eq!(page.rotation, Some(90));

        // Verify the leaf `/Page` dictionary itself directly carries `/MediaBox`, `/Rotate`,
        // and `/Resources` (not merely inherited from `/Pages`).
        let page_id = extracted_doc.page_object_id(0).unwrap();
        let leaf_dict = extracted_doc
            .objects()
            .source()
            .get(page_id.number)
            .unwrap()
            .dictionary()
            .unwrap();
        assert!(leaf_dict.get(b"MediaBox").is_some());
        assert!(leaf_dict.get(b"Rotate").is_some());
        assert!(leaf_dict.get(b"Resources").is_some());

        let stream = extracted_doc.content_stream(page).unwrap().unwrap();
        assert_eq!(stream.operators.len(), 2); // `re` and `f`
    }

    #[test]
    fn extract_pages_selects_and_reorders_subset_with_compressed_streams() {
        let compressed_opts = WriterOptions {
            version: Version::new(1, 7),
            compress_streams: true,
            ..WriterOptions::default()
        };
        let p0_content = b"0 0 200 300 re f\n".repeat(20);
        let p1_content = b"10 10 400 500 re S\n".repeat(20);
        let p2_content = b"0 0 612 792 re f\n10 20 m 30 40 l S\n".repeat(15);

        let source_bytes = build_multipage_pdf(
            &[
                (200, 300, &p0_content),
                (400, 500, &p1_content),
                (612, 792, &p2_content),
            ],
            compressed_opts,
        );
        let source_doc = PdfReader.read_from_bytes(source_bytes, None).unwrap();
        assert_eq!(source_doc.page_count(), 3);

        // Extract page 2 followed by page 0.
        let extracted_bytes = extract_pages(&source_doc, &[2, 0], compressed_opts).unwrap();
        let extracted_doc = PdfReader.read_from_bytes(extracted_bytes, None).unwrap();

        assert_eq!(extracted_doc.page_count(), 2);

        let first = extracted_doc.get_page(0).unwrap();
        assert_eq!(first.media_box.unwrap().width(), 612.0);
        assert_eq!(first.media_box.unwrap().height(), 792.0);
        let first_ops = extracted_doc.content_stream(first).unwrap().unwrap();
        assert_eq!(first_ops.operators.len(), 15 * 5); // re, f, m, l, S repeated 15x

        let second = extracted_doc.get_page(1).unwrap();
        assert_eq!(second.media_box.unwrap().width(), 200.0);
        assert_eq!(second.media_box.unwrap().height(), 300.0);
        let second_ops = extracted_doc.content_stream(second).unwrap().unwrap();
        assert_eq!(second_ops.operators.len(), 20 * 2); // re, f repeated 20x
    }

    #[test]
    fn extract_pages_rejects_out_of_bounds_index() {
        let source_bytes = build_pdf_with_inherited_attributes(WriterOptions::default());
        let source_doc = PdfReader.read_from_bytes(source_bytes, None).unwrap();

        let err = extract_pages(&source_doc, &[1], WriterOptions::default()).unwrap_err();
        assert!(matches!(err, WriteError::InvalidSourcePage(_)));
    }

    #[test]
    fn merge_documents_combines_multiple_pdfs_with_isolated_object_ids() {
        let doc1_bytes = build_pdf_with_inherited_attributes(WriterOptions::default());
        let doc2_bytes = build_multipage_pdf(
            &[
                (300, 400, b"0 0 300 400 re f\n"),
                (612, 792, b"10 10 100 100 re S\n"),
            ],
            WriterOptions::default(),
        );

        let doc1 = PdfReader.read_from_bytes(doc1_bytes, None).unwrap();
        let doc2 = PdfReader.read_from_bytes(doc2_bytes, None).unwrap();

        let merged_bytes = merge_documents(&[&doc1, &doc2], WriterOptions::default()).unwrap();
        let merged_doc = PdfReader.read_from_bytes(merged_bytes, None).unwrap();

        assert_eq!(merged_doc.page_count(), 3);

        let p0 = merged_doc.get_page(0).unwrap();
        assert_eq!(p0.media_box.unwrap().width(), 500.0);
        assert_eq!(p0.media_box.unwrap().height(), 700.0);
        assert_eq!(p0.rotation, Some(90));
        assert_eq!(
            merged_doc
                .content_stream(p0)
                .unwrap()
                .unwrap()
                .operators
                .len(),
            2
        );

        let p1 = merged_doc.get_page(1).unwrap();
        assert_eq!(p1.media_box.unwrap().width(), 300.0);
        assert_eq!(p1.media_box.unwrap().height(), 400.0);
        assert_eq!(
            merged_doc
                .content_stream(p1)
                .unwrap()
                .unwrap()
                .operators
                .len(),
            2
        );

        let p2 = merged_doc.get_page(2).unwrap();
        assert_eq!(p2.media_box.unwrap().width(), 612.0);
        assert_eq!(p2.media_box.unwrap().height(), 792.0);
        assert_eq!(
            merged_doc
                .content_stream(p2)
                .unwrap()
                .unwrap()
                .operators
                .len(),
            2
        );
    }

    #[test]
    fn copy_page_appends_overlay_to_single_array_and_missing_contents() {
        let options = WriterOptions::default();

        // Build a 3-page PDF:
        // page 0: single `/Contents` ref
        // page 1: array `/Contents`
        // page 2: no `/Contents`
        let mut src_writer = PdfWriter::new(Vec::new(), options).unwrap();
        let catalog_id = src_writer.alloc_id().unwrap();
        let pages_id = src_writer.alloc_id().unwrap();

        let p0_id = src_writer.alloc_id().unwrap();
        let p0_c = src_writer.alloc_id().unwrap();
        src_writer
            .write_stream(p0_c, Dictionary::default(), b"0 0 100 100 re f\n")
            .unwrap();
        src_writer
            .write_object(
                p0_id,
                &ObjectVariant::Dictionary(Dictionary::from_entries([
                    (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Page")),
                    (b"Parent".as_slice(), ObjectVariant::Reference(pages_id)),
                    (b"MediaBox".as_slice(), rect_array(0, 0, 612, 792)),
                    (b"Contents".as_slice(), ObjectVariant::Reference(p0_c)),
                ])),
            )
            .unwrap();

        let p1_id = src_writer.alloc_id().unwrap();
        let p1_c1 = src_writer.alloc_id().unwrap();
        let p1_c2 = src_writer.alloc_id().unwrap();
        src_writer
            .write_stream(p1_c1, Dictionary::default(), b"0 0 50 50 re f\n")
            .unwrap();
        src_writer
            .write_stream(p1_c2, Dictionary::default(), b"50 50 50 50 re S\n")
            .unwrap();
        src_writer
            .write_object(
                p1_id,
                &ObjectVariant::Dictionary(Dictionary::from_entries([
                    (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Page")),
                    (b"Parent".as_slice(), ObjectVariant::Reference(pages_id)),
                    (b"MediaBox".as_slice(), rect_array(0, 0, 612, 792)),
                    (
                        b"Contents".as_slice(),
                        ObjectVariant::Array(PdfArray::new(vec![
                            ObjectVariant::Reference(p1_c1),
                            ObjectVariant::Reference(p1_c2),
                        ])),
                    ),
                ])),
            )
            .unwrap();

        let p2_id = src_writer.alloc_id().unwrap();
        src_writer
            .write_object(
                p2_id,
                &ObjectVariant::Dictionary(Dictionary::from_entries([
                    (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Page")),
                    (b"Parent".as_slice(), ObjectVariant::Reference(pages_id)),
                    (b"MediaBox".as_slice(), rect_array(0, 0, 612, 792)),
                ])),
            )
            .unwrap();

        src_writer
            .write_object(
                pages_id,
                &ObjectVariant::Dictionary(Dictionary::from_entries([
                    (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Pages")),
                    (
                        b"Kids".as_slice(),
                        ObjectVariant::Array(PdfArray::new(vec![
                            ObjectVariant::Reference(p0_id),
                            ObjectVariant::Reference(p1_id),
                            ObjectVariant::Reference(p2_id),
                        ])),
                    ),
                    (b"Count".as_slice(), ObjectVariant::Integer(3)),
                ])),
            )
            .unwrap();
        src_writer
            .write_object(
                catalog_id,
                &ObjectVariant::Dictionary(Dictionary::from_entries([
                    (
                        b"Type".as_slice(),
                        ObjectVariant::name_from_bytes(b"Catalog"),
                    ),
                    (b"Pages".as_slice(), ObjectVariant::Reference(pages_id)),
                ])),
            )
            .unwrap();
        let src_bytes = src_writer
            .finish(Dictionary::from_entries([(
                b"Root".as_slice(),
                ObjectVariant::Reference(catalog_id),
            )]))
            .unwrap();
        let src_doc = PdfReader.read_from_bytes(src_bytes, None).unwrap();

        // Copy all 3 pages with an overlay stream containing 3 operators (`q`, `re`, `Q`).
        let overlay = b"q 10 10 20 20 re Q\n";
        let mut dst_writer = PdfWriter::new(Vec::new(), options).unwrap();
        let dst_catalog = dst_writer.alloc_id().unwrap();
        let dst_pages = dst_writer.alloc_id().unwrap();

        let copied0 = copy_page(&mut dst_writer, &src_doc, 0, dst_pages, Some(overlay)).unwrap();
        let copied1 = copy_page(&mut dst_writer, &src_doc, 1, dst_pages, Some(overlay)).unwrap();
        let copied2 = copy_page(&mut dst_writer, &src_doc, 2, dst_pages, Some(overlay)).unwrap();

        let dst_bytes = finish_page_tree_document(
            dst_writer,
            dst_catalog,
            dst_pages,
            vec![
                ObjectVariant::Reference(copied0),
                ObjectVariant::Reference(copied1),
                ObjectVariant::Reference(copied2),
            ],
        )
        .unwrap();

        let dst_doc = PdfReader.read_from_bytes(dst_bytes, None).unwrap();
        assert_eq!(dst_doc.page_count(), 3);

        // Page 0: original 2 ops + overlay 3 ops = 5 ops, `/Contents` is a 2-element array.
        let out_p0 = dst_doc.get_page(0).unwrap();
        assert_eq!(
            dst_doc
                .content_stream(out_p0)
                .unwrap()
                .unwrap()
                .operators
                .len(),
            5
        );
        let out_p0_dict = dst_doc
            .objects()
            .source()
            .get(dst_doc.page_object_id(0).unwrap().number)
            .unwrap()
            .dictionary()
            .unwrap();
        assert!(matches!(
            out_p0_dict.get(b"Contents"),
            Some(ObjectVariant::Array(arr)) if arr.len() == 2
        ));

        // Page 1: original 4 ops + overlay 3 ops = 7 ops, `/Contents` is a 3-element array.
        let out_p1 = dst_doc.get_page(1).unwrap();
        assert_eq!(
            dst_doc
                .content_stream(out_p1)
                .unwrap()
                .unwrap()
                .operators
                .len(),
            7
        );
        let out_p1_dict = dst_doc
            .objects()
            .source()
            .get(dst_doc.page_object_id(1).unwrap().number)
            .unwrap()
            .dictionary()
            .unwrap();
        assert!(matches!(
            out_p1_dict.get(b"Contents"),
            Some(ObjectVariant::Array(arr)) if arr.len() == 3
        ));

        // Page 2: overlay only (3 ops), `/Contents` is a single reference.
        let out_p2 = dst_doc.get_page(2).unwrap();
        assert_eq!(
            dst_doc
                .content_stream(out_p2)
                .unwrap()
                .unwrap()
                .operators
                .len(),
            3
        );
        let out_p2_dict = dst_doc
            .objects()
            .source()
            .get(dst_doc.page_object_id(2).unwrap().number)
            .unwrap()
            .dictionary()
            .unwrap();
        assert!(matches!(
            out_p2_dict.get(b"Contents"),
            Some(ObjectVariant::Reference(_))
        ));
    }

    #[test]
    fn object_copier_handles_reference_cycles_safely() {
        let mut source = ObjectCollection::default();
        let a_id = ObjectId::new(10, 0);
        let b_id = ObjectId::new(20, 0);

        source
            .insert(
                a_id,
                ObjectVariant::Dictionary(Dictionary::from_entries([
                    (b"Name".as_slice(), ObjectVariant::name_from_bytes(b"NodeA")),
                    (b"Next".as_slice(), ObjectVariant::Reference(b_id)),
                ])),
            )
            .unwrap();
        source
            .insert(
                b_id,
                ObjectVariant::Dictionary(Dictionary::from_entries([
                    (b"Name".as_slice(), ObjectVariant::name_from_bytes(b"NodeB")),
                    (b"Prev".as_slice(), ObjectVariant::Reference(a_id)),
                ])),
            )
            .unwrap();

        let mut writer = PdfWriter::new(Vec::new(), WriterOptions::default()).unwrap();
        let mut copier = ObjectCopier::new(&mut writer);

        let dest_a = copier.copy_object(&source, a_id).unwrap();
        let dest_b = copier.mapped_id(b_id).expect("NodeB should be remapped");
        assert_ne!(dest_a, dest_b);
        // Copying `a_id` again returns the same destination ID without duplicating.
        assert_eq!(copier.copy_object(&source, a_id).unwrap(), dest_a);
    }

    #[test]
    fn copy_page_preserves_annotation_back_reference_without_duplicating_page() {
        let options = WriterOptions::default();
        let mut src_writer = PdfWriter::new(Vec::new(), options).unwrap();
        let catalog_id = src_writer.alloc_id().unwrap();
        let pages_id = src_writer.alloc_id().unwrap();
        let page_id = src_writer.alloc_id().unwrap();
        let annot_id = src_writer.alloc_id().unwrap();

        let annot = Dictionary::from_entries([
            (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Annot")),
            (
                b"Subtype".as_slice(),
                ObjectVariant::name_from_bytes(b"Link"),
            ),
            (b"Rect".as_slice(), rect_array(10, 10, 100, 30)),
            (b"P".as_slice(), ObjectVariant::Reference(page_id)),
        ]);
        src_writer
            .write_object(annot_id, &ObjectVariant::Dictionary(annot))
            .unwrap();

        let page = Dictionary::from_entries([
            (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Page")),
            (b"Parent".as_slice(), ObjectVariant::Reference(pages_id)),
            (b"MediaBox".as_slice(), rect_array(0, 0, 612, 792)),
            (
                b"Annots".as_slice(),
                ObjectVariant::Array(PdfArray::new(vec![ObjectVariant::Reference(annot_id)])),
            ),
        ]);
        src_writer
            .write_object(page_id, &ObjectVariant::Dictionary(page))
            .unwrap();

        let pages = Dictionary::from_entries([
            (b"Type".as_slice(), ObjectVariant::name_from_bytes(b"Pages")),
            (
                b"Kids".as_slice(),
                ObjectVariant::Array(PdfArray::new(vec![ObjectVariant::Reference(page_id)])),
            ),
            (b"Count".as_slice(), ObjectVariant::Integer(1)),
        ]);
        src_writer
            .write_object(pages_id, &ObjectVariant::Dictionary(pages))
            .unwrap();

        let catalog = Dictionary::from_entries([
            (
                b"Type".as_slice(),
                ObjectVariant::name_from_bytes(b"Catalog"),
            ),
            (b"Pages".as_slice(), ObjectVariant::Reference(pages_id)),
        ]);
        src_writer
            .write_object(catalog_id, &ObjectVariant::Dictionary(catalog))
            .unwrap();

        let src_bytes = src_writer
            .finish(Dictionary::from_entries([(
                b"Root".as_slice(),
                ObjectVariant::Reference(catalog_id),
            )]))
            .unwrap();
        let src_doc = PdfReader.read_from_bytes(src_bytes, None).unwrap();

        let extracted_bytes = extract_pages(&src_doc, &[0], options).unwrap();
        let extracted_doc = PdfReader.read_from_bytes(extracted_bytes, None).unwrap();
        assert_eq!(extracted_doc.page_count(), 1);

        let new_page_id = extracted_doc.page_object_id(0).unwrap();
        let new_page_dict = extracted_doc
            .objects()
            .source()
            .get(new_page_id.number)
            .unwrap()
            .dictionary()
            .unwrap();
        let annots = match new_page_dict.get(b"Annots") {
            Some(ObjectVariant::Array(arr)) => Some(arr),
            _ => None,
        }
        .expect("expected Annots array");
        let new_annot_id = match annots.first() {
            Some(ObjectVariant::Reference(id)) => Some(*id),
            _ => None,
        }
        .expect("expected Annot ref");
        let new_annot_dict = extracted_doc
            .objects()
            .source()
            .get(new_annot_id.number)
            .unwrap()
            .dictionary()
            .unwrap();
        assert_eq!(
            new_annot_dict.get(b"P"),
            Some(&ObjectVariant::Reference(new_page_id))
        );
    }
}

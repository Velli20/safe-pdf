//! Accessibility auditing, metadata reading/editing, and encrypted save options.

use pdf_object_reader::{
    dictionary::Dictionary, object_variant::ObjectVariant, stream::StreamObject,
};
use pdf_writer::{
    AccessibilityFinding, AccessibilityFindingKind, CompressionLevel, Conformance, DocumentEditor,
    DocumentMetadata, EncryptionSettings, EntropySource, Permissions, SaveOptions,
};
use serde::{Deserialize, Serialize};

use crate::{
    edit_session::SavedDocument,
    error::{WebError, WebResult},
};

/// Single accessibility finding serialized by `WebDocument::check_accessibility`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebAccessibilityFinding {
    /// Stable finding code (enum variant name of violation or review topic).
    pub code: String,
    /// Severity: `"error"` for standard violations, `"warning"` for manual review items.
    pub severity: &'static str,
    /// Human-readable description of the finding.
    pub message: String,
    /// Zero-based page index when the finding is tied to a specific page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<usize>,
}

/// Complete accessibility audit report returned by `WebDocument::check_accessibility`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WebAccessibilityReport {
    /// Normalized standard identifier (`"pdf-ua-1"` or `"pdf-ua-2"`).
    pub conformance: &'static str,
    /// Whether zero violations (`error_count == 0`) were detected.
    pub passed: bool,
    /// Count of automated conformance violations.
    pub error_count: usize,
    /// Count of items requiring human review.
    pub warning_count: usize,
    /// All findings in document order.
    pub findings: Vec<WebAccessibilityFinding>,
}

/// Document metadata serialized by `WebDocument::metadata` and accepted by `set_metadata`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebDocumentMetadata {
    /// Document title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Document author(s), comma-separated when multiple.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Document subject.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    /// Document keywords, comma-separated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keywords: Option<String>,
    /// Creator application name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    /// Producer application name (read-only in PDF Info dictionary updates).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub producer: Option<String>,
    /// BCP 47 natural language tag (e.g. `"en-US"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// Permission flags accepted by `WebDocument::save_with_options`.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
pub struct WebSavePermissions {
    /// Allow printing (defaults to `true`).
    pub print: Option<bool>,
    /// Allow copying text and graphics (defaults to `true`).
    pub copy: Option<bool>,
    /// Allow modifying content and assembling pages (defaults to `true`).
    pub modify: Option<bool>,
    /// Allow adding/editing annotations and filling forms (defaults to `true`).
    pub annotate: Option<bool>,
}

/// Stream compression mode accepted by `WebDocument::save_with_options`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebSaveCompression {
    /// Balanced Flate compression.
    #[default]
    Default,
    /// Maximum Flate compression.
    Smallest,
    /// Fastest minimal compression.
    None,
}

/// JSON options accepted by `WebDocument::save_with_options`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct WebSaveOptions {
    /// User password required to open the PDF (optional).
    pub user_password: Option<String>,
    /// Owner password granting full permissions (defaults to `user_password` when omitted).
    pub owner_password: Option<String>,
    /// Permissions granted to readers authenticating with `user_password`.
    pub permissions: Option<WebSavePermissions>,
    /// Compression level (`"default"`, `"smallest"`, or `"none"`).
    pub compression: Option<WebSaveCompression>,
}

/// Parses the optional conformance string (`"pdf-ua-1"` or `"pdf-ua-2"`, default `"pdf-ua-2"`).
pub(crate) fn parse_conformance(name: Option<&str>) -> WebResult<(Conformance, &'static str)> {
    match name.map(str::trim) {
        None | Some("") => Ok((Conformance::PdfUa2, "pdf-ua-2")),
        Some(value) => match value.to_ascii_lowercase().as_str() {
            "pdf-ua-1" | "pdf/ua-1" | "ua-1" => Ok((Conformance::PdfUa1, "pdf-ua-1")),
            "pdf-ua-2" | "pdf/ua-2" | "ua-2" => Ok((Conformance::PdfUa2, "pdf-ua-2")),
            _ => Err(WebError::InvalidInput(
                "conformance must be \"pdf-ua-1\" or \"pdf-ua-2\"",
            )),
        },
    }
}

/// Runs an accessibility audit on `editor` for `conformance`.
pub(crate) fn run_accessibility_audit(
    mut editor: DocumentEditor,
    conformance: Option<&str>,
) -> WebResult<WebAccessibilityReport> {
    let (standard, label) = parse_conformance(conformance)?;
    let findings = editor.check_accessibility(standard)?;
    let mut error_count = 0_usize;
    let mut warning_count = 0_usize;
    let mapped = findings
        .into_iter()
        .map(|finding| map_finding(finding, &mut error_count, &mut warning_count))
        .collect();
    Ok(WebAccessibilityReport {
        conformance: label,
        passed: error_count == 0,
        error_count,
        warning_count,
        findings: mapped,
    })
}

/// Maps one [`AccessibilityFinding`] into a [`WebAccessibilityFinding`].
fn map_finding(
    finding: AccessibilityFinding,
    error_count: &mut usize,
    warning_count: &mut usize,
) -> WebAccessibilityFinding {
    match finding.kind {
        AccessibilityFindingKind::Violation(violation) => {
            *error_count = error_count.saturating_add(1);
            WebAccessibilityFinding {
                code: format!("{violation:?}"),
                severity: "error",
                message: violation.to_string(),
                page: finding.page,
            }
        }
        AccessibilityFindingKind::Review(topic) => {
            *warning_count = warning_count.saturating_add(1);
            WebAccessibilityFinding {
                code: format!("{topic:?}"),
                severity: "warning",
                message: topic.to_string(),
                page: finding.page,
            }
        }
    }
}

/// Reads metadata (merging `/Info`, catalog `/Lang`, and XMP `/Metadata` stream) from `editor`.
pub(crate) fn read_web_metadata(editor: &DocumentEditor) -> WebResult<WebDocumentMetadata> {
    let effective = read_effective_metadata(editor)?;
    let producer = read_producer(editor).or_else(|| read_xmp_producer(editor));
    let join_list = |items: Vec<String>| {
        if items.is_empty() {
            None
        } else {
            Some(items.join(", "))
        }
    };
    Ok(WebDocumentMetadata {
        title: effective.title,
        author: join_list(effective.authors),
        subject: effective.subject,
        keywords: join_list(effective.keywords),
        creator: effective.creator,
        producer,
        language: effective.language,
    })
}

/// Reads effective [`DocumentMetadata`] from `editor`, combining `/Info` with XMP `/Metadata`
/// and catalog `/Lang` so documents without an `/Info` dictionary still report and update cleanly.
pub(crate) fn read_effective_metadata(editor: &DocumentEditor) -> WebResult<DocumentMetadata> {
    let info_meta = editor.metadata()?;
    let (catalog_lang, xmp_xml, xmp_was_edited) = read_catalog_lang_and_xmp(editor);
    let xmp_meta = xmp_xml.as_deref().map(parse_xmp_metadata);

    let base = match (info_meta, xmp_meta) {
        (Some(info), Some(xmp)) if xmp_was_edited => DocumentMetadata {
            title: xmp.title.or(info.title),
            authors: if xmp.authors.is_empty() {
                info.authors
            } else {
                xmp.authors
            },
            subject: xmp.subject.or(info.subject),
            keywords: if xmp.keywords.is_empty() {
                info.keywords
            } else {
                xmp.keywords
            },
            creator: xmp.creator.or(info.creator),
            language: catalog_lang.or(info.language),
            created: info.created,
            modified: info.modified,
        },
        (Some(info), Some(xmp)) => DocumentMetadata {
            title: info.title.or(xmp.title),
            authors: if info.authors.is_empty() {
                xmp.authors
            } else {
                info.authors
            },
            subject: info.subject.or(xmp.subject),
            keywords: if info.keywords.is_empty() {
                xmp.keywords
            } else {
                info.keywords
            },
            creator: info.creator.or(xmp.creator),
            language: catalog_lang.or(info.language),
            created: info.created,
            modified: info.modified,
        },
        (Some(mut info), None) => {
            if info.language.is_none() {
                info.language = catalog_lang;
            }
            info
        }
        (None, Some(mut xmp)) => {
            xmp.language = catalog_lang;
            xmp
        }
        (None, None) => DocumentMetadata {
            language: catalog_lang,
            ..DocumentMetadata::default()
        },
    };
    Ok(base)
}

/// Reads catalog `/Lang` and XMP `/Metadata` stream XML from the current edited state of `editor`.
fn read_catalog_lang_and_xmp(editor: &DocumentEditor) -> (Option<String>, Option<String>, bool) {
    let mut cloned = editor.clone();
    let document = cloned.document().origin();
    let Some(root_ref) = document.trailer().dictionary.reference(b"Root") else {
        return (None, None, false);
    };
    let catalog: Option<Dictionary> = match cloned.assets().objects.get(root_ref.number) {
        Some(ObjectVariant::Dictionary(dict)) => Some(dict.clone()),
        _ => cloned.document().objects().read_indirect(root_ref).ok(),
    };
    let Some(catalog) = catalog else {
        return (None, None, false);
    };
    let lang: Option<String> = cloned.document().objects().lenient(&catalog, b"Lang");
    let Some(meta_ref) = catalog.reference(b"Metadata") else {
        return (lang, None, false);
    };
    if let Some(ObjectVariant::Stream(stream)) = cloned.assets().objects.get(meta_ref.number) {
        let xml = std::str::from_utf8(&stream.data).ok().map(str::to_owned);
        return (lang, xml, true);
    }
    let stream: Option<StreamObject> = cloned.document().objects().read_indirect(meta_ref).ok();
    let xml = stream.and_then(|s| std::str::from_utf8(&s.data).ok().map(str::to_owned));
    (lang, xml, false)
}

/// Reads `pdf:Producer` from the current XMP stream, if present.
fn read_xmp_producer(editor: &DocumentEditor) -> Option<String> {
    let (_, xml, _) = read_catalog_lang_and_xmp(editor);
    xmp_element_text(xml.as_deref()?, "pdf:Producer")
}

/// Parses standard Dublin Core / XMP / PDF properties from an XMP XML packet.
fn parse_xmp_metadata(xml: &str) -> DocumentMetadata {
    let authors = xmp_list_items(xml, "dc:creator");
    let keywords = xmp_element_text(xml, "pdf:Keywords")
        .map(|raw| {
            raw.split([',', ';'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    DocumentMetadata {
        title: xmp_element_text(xml, "dc:title"),
        authors,
        subject: xmp_element_text(xml, "dc:description"),
        keywords,
        creator: xmp_element_text(xml, "xmp:CreatorTool"),
        language: None,
        created: None,
        modified: None,
    }
}

/// Extracts the first non-empty text node inside `<tag ...>...</tag>` from XMP XML.
fn xmp_element_text(xml: &str, tag: &str) -> Option<String> {
    let inner = xmp_element_inner(xml, tag)?;
    let mut rest = inner;
    while let Some((_, after)) = rest.split_once('>') {
        let (text, tail) = after.split_once('<')?;
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            return Some(unescape_xml(trimmed));
        }
        rest = tail;
    }
    let trimmed = inner.trim();
    (!trimmed.is_empty() && !trimmed.contains('<')).then(|| unescape_xml(trimmed))
}

/// Extracts all `<rdf:li ...>...</rdf:li>` text items inside `<tag ...>...</tag>`.
fn xmp_list_items(xml: &str, tag: &str) -> Vec<String> {
    let Some(inner) = xmp_element_inner(xml, tag) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    let mut rest = inner;
    while let Some((_, after_open)) = rest.split_once("<rdf:li") {
        let Some((_, after_gt)) = after_open.split_once('>') else {
            break;
        };
        let Some((text, tail)) = after_gt.split_once("</rdf:li>") else {
            break;
        };
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            items.push(unescape_xml(trimmed));
        }
        rest = tail;
    }
    if items.is_empty()
        && let Some(single) = xmp_element_text(xml, tag)
    {
        items.push(single);
    }
    items
}

/// Returns the substring strictly inside `<tag ...>...</tag>`.
fn xmp_element_inner<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let start = xml.find(&open)?;
    let after_open = xml.get(start.saturating_add(open.len())..)?;
    let gt = after_open.find('>')?;
    let body_start = start
        .saturating_add(open.len())
        .saturating_add(gt)
        .saturating_add(1);
    let body = xml.get(body_start..)?;
    let end = body.find(&close)?;
    body.get(..end)
}

/// Unescapes standard XML character entities.
fn unescape_xml(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// Reads `/Producer` from the original document's Info dictionary, if present.
fn read_producer(editor: &DocumentEditor) -> Option<String> {
    let document = editor.document();
    let info_ref = document.origin().trailer().dictionary.reference(b"Info")?;
    let info: Dictionary = document.objects().read_indirect(info_ref).ok()?;
    document.objects().lenient(&info, b"Producer")
}

/// Merges updates from `patch` onto `current` [`DocumentMetadata`].
pub(crate) fn merge_metadata(
    current: DocumentMetadata,
    patch: &WebDocumentMetadata,
) -> DocumentMetadata {
    let merge_opt = |existing: Option<String>, next: &Option<String>| match next {
        Some(value) if value.trim().is_empty() => None,
        Some(value) => Some(value.clone()),
        None => existing,
    };
    let merge_list = |existing: Vec<String>, next: &Option<String>| match next {
        Some(value) => value
            .split([',', ';'])
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_owned)
            .collect(),
        None => existing,
    };
    DocumentMetadata {
        title: merge_opt(current.title, &patch.title),
        authors: merge_list(current.authors, &patch.author),
        subject: merge_opt(current.subject, &patch.subject),
        keywords: merge_list(current.keywords, &patch.keywords),
        creator: merge_opt(current.creator, &patch.creator),
        language: merge_opt(current.language, &patch.language),
        created: current.created,
        modified: current.modified,
    }
}

impl WebSaveOptions {
    /// Decodes save options from JSON (empty input uses defaults).
    ///
    /// # Errors
    /// Fails when JSON is malformed.
    pub fn from_json(json: &str) -> WebResult<Self> {
        if json.trim().is_empty() {
            Ok(Self::default())
        } else {
            Ok(serde_json::from_str(json)?)
        }
    }

    /// Converts these options into [`SaveOptions`].
    pub(crate) fn to_save_options(&self) -> SaveOptions {
        let compression = match self.compression.unwrap_or_default() {
            WebSaveCompression::Default => CompressionLevel::Balanced,
            WebSaveCompression::Smallest => CompressionLevel::Smallest,
            WebSaveCompression::None => CompressionLevel::Fast,
        };
        let user_pw = self.user_password.as_deref().unwrap_or_default();
        let owner_pw = self.owner_password.as_deref().unwrap_or_default();
        let encryption = if !user_pw.is_empty() || !owner_pw.is_empty() {
            let effective_owner = if owner_pw.is_empty() {
                user_pw.to_owned()
            } else {
                owner_pw.to_owned()
            };
            let perms = self.permissions.unwrap_or_default();
            let mut flags = Permissions::ACCESSIBILITY;
            if perms.print.unwrap_or(true) {
                flags |= Permissions::PRINT | Permissions::PRINT_HIGH_QUALITY;
            }
            if perms.copy.unwrap_or(true) {
                flags |= Permissions::COPY;
            }
            if perms.modify.unwrap_or(true) {
                flags |= Permissions::MODIFY | Permissions::ASSEMBLE;
            }
            if perms.annotate.unwrap_or(true) {
                flags |= Permissions::ANNOTATE | Permissions::FILL_FORMS;
            }
            Some(EncryptionSettings {
                user_password: user_pw.to_owned(),
                owner_password: effective_owner,
                permissions: flags,
                encrypt_metadata: true,
            })
        } else {
            None
        };
        SaveOptions {
            compression,
            encryption,
            ..SaveOptions::default()
        }
    }
}

/// Saves `editor` with `options` using `entropy`.
pub(crate) fn save_document_with_options(
    editor: DocumentEditor,
    names_in_scripts: std::collections::BTreeSet<String>,
    options: &WebSaveOptions,
    entropy: &mut dyn EntropySource,
) -> WebResult<SavedDocument> {
    let save_options = options.to_save_options();
    let mut file = Vec::new();
    editor.save_rewritten(&save_options, entropy, &mut file)?;
    Ok(SavedDocument {
        file,
        keeps_removed_content: false,
        names_in_scripts,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use pdf_graphics::Size;
    use pdf_object_reader::BoxedError;
    use pdf_writer::{DocumentBuilder, PageSetup};

    struct FixedEntropy;
    impl EntropySource for FixedEntropy {
        fn fill(&mut self, buffer: &mut [u8]) -> Result<(), BoxedError> {
            for (i, byte) in buffer.iter_mut().enumerate() {
                *byte = u8::try_from(i % 251).unwrap_or(0);
            }
            Ok(())
        }
    }

    #[test]
    fn accessibility_audit_and_encrypted_save_work() {
        let mut builder = DocumentBuilder::new(DocumentMetadata {
            title: Some("Audit Test".to_owned()),
            language: Some("en-US".to_owned()),
            ..DocumentMetadata::default()
        });
        builder
            .draw_page(PageSetup::new(Size::LETTER), |_| Ok(()))
            .unwrap();
        let mut raw = Vec::new();
        builder
            .save(&SaveOptions::default(), &mut FixedEntropy, &mut raw)
            .unwrap();
        let doc = pdf_document::reader::PdfReader
            .read_from_bytes(raw, None)
            .unwrap();
        let editor = DocumentEditor::new(doc);

        let report = run_accessibility_audit(editor.clone(), Some("pdf-ua-2")).unwrap();
        assert_eq!(report.conformance, "pdf-ua-2");
        assert!(!report.findings.is_empty());

        let save_opts = WebSaveOptions::from_json(
            r#"{"user_password":"secret","permissions":{"print":true,"copy":false},"compression":"smallest"}"#,
        )
        .unwrap();
        let saved = save_document_with_options(
            editor,
            std::collections::BTreeSet::new(),
            &save_opts,
            &mut FixedEntropy,
        )
        .unwrap();
        assert!(saved.file.starts_with(b"%PDF-"));
        let reopened = pdf_document::reader::PdfReader
            .read_from_bytes(saved.file, Some(b"secret"))
            .unwrap();
        assert_eq!(reopened.page_count(), 1);
    }

    #[test]
    fn edit_session_metadata_stamps_and_insert_blank_page_undo_redo() {
        use crate::{annotation_overlay::WebAnnotationOverlay, edit_session::EditSession};
        use pdf_text_engine::FontSystem;
        use std::sync::Arc;

        let mut builder = DocumentBuilder::new(DocumentMetadata {
            title: Some("Original".to_owned()),
            ..DocumentMetadata::default()
        });
        builder
            .draw_page(PageSetup::new(Size::LETTER), |_| Ok(()))
            .unwrap();
        let mut raw = Vec::new();
        builder
            .save(&SaveOptions::default(), &mut FixedEntropy, &mut raw)
            .unwrap();
        let doc = Arc::new(
            pdf_document::reader::PdfReader
                .read_from_bytes(raw, None)
                .unwrap(),
        );
        let mut overlay = WebAnnotationOverlay::new(&doc).unwrap();
        let mut session = EditSession::new(Arc::clone(&doc), FontSystem::bundled()).unwrap();

        session
            .set_metadata(r#"{"title":"Updated Title","author":"Alice, Bob","language":"en-US"}"#)
            .unwrap();
        let meta = session.web_metadata().unwrap();
        assert_eq!(meta.title.as_deref(), Some("Updated Title"));
        assert_eq!(meta.author.as_deref(), Some("Alice, Bob"));
        assert_eq!(meta.language.as_deref(), Some("en-US"));

        let (_edited, page_num) = session
            .insert_blank_page(&mut overlay, 1, Size::LETTER)
            .unwrap();
        assert_eq!(page_num, 1);
        assert_eq!(session.page_order().numbers(), &[0, 1]);

        session.undo(&mut overlay).unwrap();
        assert_eq!(session.page_order().numbers(), &[0]);

        session.redo(&mut overlay).unwrap();
        assert_eq!(session.page_order().numbers(), &[0, 1]);

        session
            .add_watermark(r#"{"text":"CONFIDENTIAL","name":"wm1"}"#)
            .unwrap();
        assert_eq!(session.stamps(0).unwrap().len(), 1);
        assert_eq!(session.stamps(1).unwrap().len(), 1);

        let (_edited, removed) = session.remove_stamps(r#"{"name":"wm1"}"#).unwrap();
        assert_eq!(removed, 2);
        assert!(session.stamps(0).unwrap().is_empty());
    }
}

//! Redaction of content streams with all that they draw.

use std::collections::BTreeMap;

use bytes::Bytes;
use pdf_content_stream::OperatorEncoder;
use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_graphics::{PaintTarget, quad::Quad};
use pdf_object_reader::object_id::ObjectId;
use pdf_object_writer::DictionaryEncoder;

use crate::{
    color::ColorSpec,
    content_builder::ContentBuilder,
    drawn_content::DrawnContent,
    edited_document::EditedDocument,
    error::WriteResult,
    redaction_bytes::EncodedTexts,
    redaction_findings::RedactionFindings,
    redaction_layout::RedactedRows,
    redaction_paint::PaintCheck,
    redaction_removals::{NodeRemovals, PartRemovals},
    redaction_report::RedactionProblem,
    redaction_request::ContentTargets,
    redaction_tree::{DrawnNode, PartKind},
    redaction_uses::{ContentUse, draws_something},
    redaction_walk::ContentWalk,
    resource_builder::{ResourceBuilder, UsedResources},
};

/// The entries that tell how the data of a stream was stored.
const STORAGE_ENTRIES: [&[u8]; 3] = [b"Filter", b"DecodeParms", b"Length"];

/// Removes content from streams and writes those that change.
pub(crate) struct ContentRedactor<'a> {
    /// The document.
    pub(crate) document: &'a mut EditedDocument,
    /// What is removed.
    pub(crate) targets: ContentTargets<'a>,
    /// The color of what stands for removed content, if anything does.
    pub(crate) mark: Option<&'a ColorSpec>,
    /// What was found.
    pub(crate) findings: &'a mut RedactionFindings,
}

/// What becomes of a content stream.
pub(crate) struct RedactedNode {
    /// The operators, which end in the state they start in.
    operators: Vec<Operator>,
    /// The new content; `None` when it is the same as before.
    changed: Option<Bytes>,
    /// The resources it uses, and no others.
    pub(crate) resources: ResourceBuilder,
    /// Whether something was removed from it, or from what it draws.
    pub(crate) has_removals: bool,
}

impl RedactedNode {
    /// The content with `marks` after it; `None` when it is the same as before.
    ///
    /// # Errors
    /// Fails when an operand cannot be written.
    pub(crate) fn with_marks(&self, marks: &[Operator]) -> WriteResult<Option<Bytes>> {
        if marks.is_empty() {
            return Ok(self.changed.clone());
        }
        let mut content = match &self.changed {
            Some(changed) => changed.to_vec(),
            None => encode(&self.operators)?,
        };
        content.extend(encode(marks)?);
        Ok(Some(content.into()))
    }
}

/// What a stream drawn by another one became.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RedactedPart {
    /// How it is drawn.
    pub(crate) kind: PartKind,
    /// The copy to draw instead, if there is one.
    pub(crate) copy: Option<ObjectId>,
    /// Whether something was removed from it.
    pub(crate) has_removals: bool,
}

impl ContentRedactor<'_> {
    /// Removes content from a stream and what it draws. What it draws is written, but not the
    /// stream itself.
    ///
    /// # Errors
    /// Fails when something cannot be read or written.
    pub(crate) fn redact(&mut self, removals: &NodeRemovals<'_>) -> WriteResult<RedactedNode> {
        let node = removals.node;
        let mut parts = BTreeMap::new();
        for (index, part) in &removals.parts {
            parts.insert(*index, self.redact_part(part)?);
        }
        self.record(removals);
        let rows = RedactedRows::new(&node.content, removals, self.targets.areas);
        let extents = rows.extents.iter().cloned();
        self.findings.changed_rows.extend(extents);

        let walk = ContentWalk::new(
            self.document,
            self.findings,
            self.targets,
            removals,
            &rows,
            &parts,
        );
        let mut walked = walk.run()?;
        let is_drawn_changed = walked.is_changed || !rows.marks.is_empty();
        let has_removals = is_drawn_changed || parts.values().any(|part| part.has_removals);
        // Comments and damaged syntax can have the texts as well. They are not written again.
        let texts = EncodedTexts::new(self.targets.texts);
        let has_unread_text = node.data.iter().any(|data| texts.are_in(data, false));
        let is_changed =
            is_drawn_changed || has_unread_text || parts.values().any(|part| part.copy.is_some());
        for sequence in &walked.touched {
            let place = sequence.place(node.object);
            self.findings.touched.extend(place);
        }
        let changed = if is_changed {
            let marks = self.marks(node, &rows.marks, &mut walked.resources);
            walked.operators.extend(marks);
            let used = UsedResources::of(&walked.operators);
            walked.resources.retain(&used);
            Some(Bytes::from(encode(&walked.operators)?))
        } else {
            let used = UsedResources::of(&node.content.stream.operators);
            walked.resources.retain(&used);
            None
        };
        self.findings.uses.add(ContentUse {
            object: node.object,
            data: node.data.clone(),
            output: changed
                .as_ref()
                .map_or_else(|| node.data.clone(), |content| vec![content.clone()]),
            is_image: false,
            is_covered: walked.is_covered || removals.has_covered_glyphs(),
        });
        Ok(RedactedNode {
            operators: walked.operators,
            changed,
            resources: walked.resources,
            has_removals,
        })
    }

    /// Records what `removals` take from a stream, and what they cannot.
    fn record(&mut self, removals: &NodeRemovals<'_>) {
        let node = removals.node;
        let reader = self.document.reader();
        let paint = PaintCheck {
            node,
            reader: &reader,
        };
        if removals.divides_picture(&paint) {
            let problem = RedactionProblem::IndivisiblePaint(node.object);
            self.findings.add_problem(problem);
        }
        for problem in &removals.problems {
            self.findings.add_problem(problem.clone());
        }
        let report = &mut self.findings.report;
        report.glyphs = report.glyphs.saturating_add(removals.glyphs.len());
        self.findings.add_covered_texts(&node.content, removals);
    }

    /// Redacts a stream that is drawn by another one, and writes it.
    fn redact_part(&mut self, part: &PartRemovals<'_>) -> WriteResult<RedactedPart> {
        let node = part.removals.node;
        let targets = self.targets;
        self.targets = targets.within(part.kind);
        let redacted = self.redact(&part.removals);
        let depends_on_place = self.targets.depends_on_place();
        self.targets = targets;
        let redacted = redacted?;

        let is_copied = (depends_on_place && redacted.changed.is_some()) || !node.has_own_resources;
        let copy = if is_copied {
            if redacted.has_removals {
                self.keep_original(node);
            }
            Some(self.document.assets.objects.allocate()?)
        } else {
            None
        };
        self.write_stream(copy.unwrap_or(node.object), node, &redacted)?;
        Ok(RedactedPart {
            kind: part.kind,
            copy,
            has_removals: redacted.has_removals,
        })
    }

    /// Makes `redacted`, which `node` became, the stream `object`, if there is a difference.
    ///
    /// # Errors
    /// Fails when the content cannot be written.
    pub(crate) fn write_stream(
        &mut self,
        object: ObjectId,
        node: &DrawnNode,
        redacted: &RedactedNode,
    ) -> WriteResult<()> {
        let is_same = redacted.changed.is_none() && redacted.resources == node.resources;
        if object == node.object && is_same {
            return Ok(());
        }
        // The same data shows that the original stays.
        let operators = match (&redacted.changed, node.data.first()) {
            (Some(changed), _) => changed.clone(),
            (None, Some(original)) => original.clone(),
            (None, None) => encode(&redacted.operators)?.into(),
        };
        let content = DrawnContent {
            operators,
            resources: redacted.resources.clone(),
        };
        let mut entries = node.entries.clone();
        for key in STORAGE_ENTRIES {
            entries.take(key);
        }
        let objects = &mut self.document.assets.objects;
        let stream = content.to_stream(DictionaryEncoder::extending(entries, objects))?;
        objects.replace(object, stream);
        Ok(())
    }

    /// Records the data of `node`, which must not stay in the file for another use. Streams that
    /// draw nothing, which many pages have in common, do not matter.
    pub(crate) fn keep_original(&mut self, node: &DrawnNode) {
        let data = node.data.iter().filter(|data| draws_something(data));
        self.findings.originals.extend(data.cloned());
    }

    /// The operators that draw boxes for removed content in `quads`, which are in page space, at
    /// the end of the content of `node`.
    pub(crate) fn marks(
        &self,
        node: &DrawnNode,
        quads: &[Quad],
        resources: &mut ResourceBuilder,
    ) -> Vec<Operator> {
        let to_start = node.content.place.transform.try_inverse();
        let (Some(color), Ok(to_start), false) = (self.mark, to_start, quads.is_empty()) else {
            return Vec::new();
        };
        let mut content = ContentBuilder::default();
        content.push(Operator::SaveGraphicsState);
        content.select_color(color, PaintTarget::Fill, resources);
        for quad in quads {
            let [start, corners @ ..] = quad.transformed(&to_start).corners;
            content.push(Operator::MoveTo {
                x: start.x,
                y: start.y,
            });
            for corner in corners {
                content.push(Operator::LineTo {
                    x: corner.x,
                    y: corner.y,
                });
            }
            content.push(Operator::ClosePath);
        }
        content.push(Operator::FillPathNonZero);
        content.push(Operator::RestoreGraphicsState);
        content.into_operators()
    }
}

/// Writes `operators` as content-stream bytes.
///
/// # Errors
/// Fails when an operand cannot be written.
fn encode(operators: &[Operator]) -> WriteResult<Vec<u8>> {
    let mut output = Vec::new();
    OperatorEncoder::new(&mut output).write_all(operators)?;
    Ok(output)
}

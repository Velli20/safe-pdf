//! Redaction of content streams with all that they draw.

use std::collections::{BTreeMap, BTreeSet};

use bytes::Bytes;
use pdf_content_stream::{ContentStream, OperatorEncoder};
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
    redaction_removals::NodeRemovals,
    redaction_report::RedactionProblem,
    redaction_request::ContentTargets,
    redaction_sequences::MarkedPlace,
    redaction_tree::{DrawnNode, DrawnPart, PartKind},
    redaction_uses::ContentUse,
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
    /// The marked content for which a structure element states a text to remove.
    pub(crate) stated: &'a BTreeSet<MarkedPlace>,
    /// The color of what stands for removed content, if anything does.
    pub(crate) mark: Option<&'a ColorSpec>,
    /// What was found.
    pub(crate) findings: &'a mut RedactionFindings,
}

/// What becomes of a content stream.
pub(crate) struct RedactedNode {
    /// The operators, which end in the state they start in.
    pub(crate) operators: Vec<Operator>,
    /// Whether they are others than before.
    pub(crate) is_changed: bool,
    /// The resources they use, and no others.
    pub(crate) resources: ResourceBuilder,
    /// Whether something was removed from it, or from what it draws.
    pub(crate) has_removals: bool,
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
    /// Removes content from `node` and what it draws. What it draws is written, but not `node`
    /// itself.
    ///
    /// # Errors
    /// Fails when something cannot be read or written.
    pub(crate) fn redact(&mut self, node: &DrawnNode) -> WriteResult<RedactedNode> {
        let mut parts = BTreeMap::new();
        for (index, part) in &node.parts {
            parts.insert(*index, self.redact_part(part)?);
        }
        let reader = self.document.reader();
        let removals = NodeRemovals::find(node, &self.targets, self.stated, &reader);
        let paint = PaintCheck {
            node,
            reader: &reader,
        };
        if removals.divides_picture(node, &paint) {
            let problem = RedactionProblem::IndivisiblePaint(node.object);
            self.findings.add_problem(problem);
        }
        drop(reader);
        self.record(node, &removals);
        let rows = RedactedRows::new(&node.content, &removals, self.targets.areas);

        let extents = rows.extents.iter().cloned();
        self.findings.changed_rows.extend(extents);

        let walk = ContentWalk::new(node, self.targets, &removals, &rows, &parts);
        let mut walked = walk.run(self.document, self.findings)?;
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
        if is_changed {
            let marks = self.marks(node, &rows.marks, &mut walked.resources);
            walked.operators.extend(marks);
        }
        let used = if is_changed {
            &walked.operators
        } else {
            &node.content.stream.operators
        };
        walked.resources.retain(&UsedResources::of(used));
        self.findings.uses.add(ContentUse {
            object: node.object,
            data: drawn_data(node).cloned().collect(),
            output: encode(used)?.into(),
            is_covered: walked.is_covered || removals.has_covered_glyphs(),
        });
        Ok(RedactedNode {
            operators: walked.operators,
            is_changed,
            resources: walked.resources,
            has_removals,
        })
    }

    /// Records what `removals` take from `node`, and what they cannot.
    fn record(&mut self, node: &DrawnNode, removals: &NodeRemovals) {
        for problem in &removals.problems {
            self.findings.add_problem(problem.clone());
        }
        let report = &mut self.findings.report;
        report.glyphs = report.glyphs.saturating_add(removals.glyphs.len());
        self.findings.add_covered_texts(&node.content, removals);
    }

    /// Redacts a stream that is drawn by another one, and writes it.
    fn redact_part(&mut self, part: &DrawnPart) -> WriteResult<RedactedPart> {
        let node = &part.node;
        let targets = self.targets;
        if part.kind == PartKind::Pattern {
            // Nothing is known about where its cells are.
            self.targets = ContentTargets {
                areas: &[],
                image_areas: &[],
                ..targets
            };
        }
        let redacted = self.redact(node);
        let depends_on_place = self.targets.depends_on_place();
        self.targets = targets;
        let redacted = redacted?;

        let is_copied = (depends_on_place && redacted.is_changed) || !node.has_own_resources;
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
        let is_same =
            object == node.object && !redacted.is_changed && redacted.resources == node.resources;
        if is_same {
            return Ok(());
        }
        // The same data shows that the original stays.
        let original = node.data.first().filter(|_| !redacted.is_changed);
        let operators = match original {
            Some(original) => original.clone(),
            None => encode(&redacted.operators)?.into(),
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
        self.findings.originals.extend(drawn_data(node).cloned());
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

/// The data of the streams of `node` that draw something.
fn drawn_data(node: &DrawnNode) -> impl Iterator<Item = &Bytes> {
    node.data.iter().filter(|data| {
        let operators = ContentStream::parse(data).operators;
        operators.iter().any(draws)
    })
}

/// Whether `operator` paints something.
fn draws(operator: &Operator) -> bool {
    operator.shown_text().is_some()
        || (operator.ends_path() && !matches!(operator, Operator::EndPath))
        || matches!(
            operator,
            Operator::InvokeXObject { .. }
                | Operator::InlineImage(_)
                | Operator::PaintShading { .. }
        )
}

/// Writes `operators` as content-stream bytes.
///
/// # Errors
/// Fails when an operand cannot be written.
pub(crate) fn encode(operators: &[Operator]) -> WriteResult<Vec<u8>> {
    let mut output = Vec::new();
    OperatorEncoder::new(&mut output).write_all(operators)?;
    Ok(output)
}

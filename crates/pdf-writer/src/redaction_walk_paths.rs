//! The paths of a content stream without what is removed.

use std::mem;

use pdf_content_stream_operators::variants::PdfOperatorVariant as Operator;
use pdf_page_content::PageObject;

use crate::{
    redaction_paint::PaintCheck, redaction_paths::PaintedPath, redaction_walk::ContentWalk,
};

/// How much further than half their width lines can reach, at corners and ends.
const CORNER_REACH: f32 = 1.5;
/// The least that a line reaches, on the page, since no line is thinner than a pixel.
const LEAST_REACH: f32 = 0.25;

impl ContentWalk<'_> {
    /// Holds operators that construct a path back until it ends. Returns whether `operator` is
    /// one.
    pub(crate) fn construct_path(&mut self, operator: &Operator) -> bool {
        if matches!(operator, Operator::ClipNonZero | Operator::ClipEvenOdd) {
            self.clip = Some(operator.clone());
        } else if !operator.extend_path(&mut self.path) {
            return false;
        }
        self.path_operators.push(operator.clone());
        true
    }

    /// Copies the path that `operator` ends, without what is removed. Returns whether it ends one.
    pub(crate) fn end_path(&mut self, index: usize, operator: &Operator) -> bool {
        if !operator.ends_path() {
            return false;
        }
        let painting = operator.path_painting();
        let mut path = mem::take(&mut self.path);
        if painting.is_some_and(|painting| painting.closes) {
            path.close();
        }
        let path_operators = mem::take(&mut self.path_operators);
        let state = self.state();
        let half = state.line_width * state.transform.max_scale() / 2.0;
        let painted = PaintedPath {
            path: &path,
            transform: state.transform,
            painting,
            clip: self.clip.take(),
            line_reach: (half * CORNER_REACH).max(LEAST_REACH),
        };
        let object = self.painted.get(&index).copied();
        let is_removed = object.is_some_and(|object| self.is_removed(object));
        if painting.is_some() && (is_removed || self.decorates_row(&painted)) {
            self.count_changed_path();
            if painted.clip.is_some() {
                self.output.extend(path_operators);
                self.output.push(Operator::EndPath);
            }
            return true;
        }
        let Some(cut) = painted.cut(self.targets.areas) else {
            self.output.extend(path_operators);
            self.output.push(operator.clone());
            return true;
        };
        if let Some(object) = object {
            let mut stays = cut.iter();
            self.check_cut(
                object,
                stays.any(|operator| operator.path_painting().is_some()),
            );
        }
        self.count_changed_path();
        self.is_covered = true;
        self.output.extend(cut);
        true
    }

    /// Counts a path that is cut or removed.
    fn count_changed_path(&mut self) {
        self.is_changed = true;
        let paths = &mut self.findings.report.paths;
        *paths = paths.saturating_add(1);
    }

    /// Looks at what the path `object` is painted with, which an area covers some of. A picture
    /// cannot be divided when some of the path `stays`, and must not be kept when none does.
    fn check_cut(&mut self, object: &PageObject, stays: bool) {
        if stays {
            self.check_paint(object);
            return;
        }
        let reader = self.document.reader();
        let paint = PaintCheck {
            node: self.node,
            reader: &reader,
        };
        self.findings.originals.extend(paint.pictures(object));
    }

    /// Whether `painted` is an underline or background of a row from which text is removed, whose
    /// length tells that of the text.
    fn decorates_row(&self, painted: &PaintedPath<'_>) -> bool {
        if self.rows.extents.is_empty() {
            return false;
        }
        let points: Vec<_> = painted
            .path
            .flattened(&painted.transform)
            .into_iter()
            .flat_map(|subpath| subpath.points)
            .collect();
        let mut rows = self.rows.extents.iter();
        !points.is_empty() && rows.any(|row| row.contains_all(&points))
    }
}

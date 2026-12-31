//! Collection of what a document breaks.

use pdf_object_reader::object_id::ObjectId;

use crate::conformance::{Conformance, ConformanceIssue, ConformanceViolation};

/// The ways a document breaks one standard.
pub(crate) struct ConformanceReport {
    /// The standard.
    pub(crate) conformance: Conformance,
    /// What was found so far.
    pub(crate) issues: Vec<ConformanceIssue>,
}

impl ConformanceReport {
    /// Creates a report without issues.
    pub(crate) fn new(conformance: Conformance) -> Self {
        Self {
            conformance,
            issues: Vec::new(),
        }
    }

    /// Adds what `object` breaks.
    pub(crate) fn of(&mut self, object: ObjectId) -> ObjectReport<'_> {
        ObjectReport {
            report: self,
            object,
        }
    }

    /// Adds `violation` by the document as a whole unless `is_met`.
    pub(crate) fn require(&mut self, is_met: bool, violation: ConformanceViolation) {
        if !is_met {
            self.add(violation, None);
        }
    }

    /// Adds `violation` by `object`, or by the document as a whole, once.
    fn add(&mut self, violation: ConformanceViolation, object: Option<ObjectId>) {
        let issue = ConformanceIssue {
            conformance: self.conformance,
            violation,
            object,
        };
        if !self.issues.contains(&issue) {
            self.issues.push(issue);
        }
    }
}

/// The ways one object breaks a standard.
pub(crate) struct ObjectReport<'a> {
    /// What the whole document breaks.
    report: &'a mut ConformanceReport,
    /// The object at fault.
    pub(crate) object: ObjectId,
}

impl ObjectReport<'_> {
    /// The standard.
    pub(crate) fn conformance(&self) -> Conformance {
        self.report.conformance
    }

    /// Adds `violation`.
    pub(crate) fn add(&mut self, violation: ConformanceViolation) {
        self.report.add(violation, Some(self.object));
    }

    /// Adds `violation` unless `is_met`.
    pub(crate) fn require(&mut self, is_met: bool, violation: ConformanceViolation) {
        if !is_met {
            self.add(violation);
        }
    }
}

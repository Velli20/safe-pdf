//! Checks of the actions a document starts.

use pdf_annotation_core::action_type::ActionType;
use pdf_object_reader::{
    FromPdfObject, ObjectAccess, ObjectContext, ObjectReader, ReadResult, dictionary::Dictionary,
    pdf_name::PdfName,
};
use pdf_object_writer::ObjectStore;

use crate::{
    conformance::{Conformance, ConformanceViolation},
    report::ObjectReport,
};

/// Checks the actions of one object.
pub(crate) struct ActionRules<'a, 'report> {
    /// Reads the objects.
    pub(crate) reader: &'a ObjectReader<&'a ObjectStore>,
    /// Receives what is wrong.
    pub(crate) report: &'a mut ObjectReport<'report>,
}

impl ActionRules<'_, '_> {
    /// Checks the actions `dictionary` starts.
    pub(crate) fn check(&mut self, dictionary: &Dictionary) {
        self.check_chain(dictionary, b"A");
        let triggered: Option<Dictionary> = self.reader.lenient(dictionary, b"AA");
        let Some(triggered) = triggered else {
            return;
        };
        self.report.require(
            !self.report.conformance().is_pdf_a2(),
            ConformanceViolation::ForbiddenAction,
        );
        for (event, _) in triggered.iter() {
            self.check_chain(&triggered, event);
        }
    }

    /// Checks the action in the entry `key` of `dictionary` and those that follow it.
    fn check_chain(&mut self, dictionary: &Dictionary, key: &[u8]) {
        let chain: Option<ActionChain> = self.reader.lenient(dictionary, key);
        for action in chain.iter().flat_map(|chain| &chain.0) {
            self.check_action(action);
        }
    }

    /// Checks `action` alone.
    fn check_action(&mut self, action: &StartedAction) {
        let conformance = self.report.conformance();
        if conformance.is_archival() {
            self.report.require(
                action.is_archival(conformance),
                ConformanceViolation::ForbiddenAction,
            );
        }
        if conformance == Conformance::PdfUa2 && action.kind == Some(ActionType::GoTo) {
            self.report.add(ConformanceViolation::PageDestination);
        }
    }
}

/// An action and those that follow it, each once.
struct ActionChain(Vec<StartedAction>);

impl FromPdfObject for ActionChain {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self(context.linked(b"Next")?))
    }
}

/// What decides whether an action is allowed. Its other entries are not read, so that an
/// action is checked even if they are malformed.
struct StartedAction {
    /// The type of the action.
    kind: Option<ActionType>,
    /// What a named action does.
    name: Option<PdfName>,
}

impl StartedAction {
    /// Whether the archival standard `conformance` allows the action.
    fn is_archival(&self, conformance: Conformance) -> bool {
        match self.kind {
            Some(
                ActionType::GoTo
                | ActionType::GoToRemote
                | ActionType::Uri
                | ActionType::SubmitForm,
            ) => true,
            Some(ActionType::Named) => matches!(
                self.name.as_deref(),
                Some(b"NextPage" | b"PrevPage" | b"FirstPage" | b"LastPage")
            ),
            Some(ActionType::JavaScript) => conformance == Conformance::PdfA4,
            _ => false,
        }
    }
}

impl FromPdfObject for StartedAction {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        let mut action = context.dictionary()?;
        Ok(Self {
            kind: action.lenient(b"S"),
            name: action.lenient(b"N"),
        })
    }
}

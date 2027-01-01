//! The scripts of form fields.

use pdf_annotation_core::{
    field_behavior::FieldBehavior,
    pdf_data::{AnnotationAction, JavaScriptAction},
};
use pdf_document_edit::entry_changes::EntryChanges;
use pdf_object_reader::{object_variant::ObjectVariant, text_string};
use pdf_object_writer::{
    DictionaryEncoder, ObjectStore, ObjectWriteResult, ToPdfEntries, ToPdfObject,
};

/// The keys of the scripts that format a value.
const FORMAT_KEYS: [&[u8]; 2] = [b"K", b"F"];
/// The key of the script that calculates a value.
const CALCULATION_KEY: &[u8] = b"C";

/// The additional actions with which viewers format and calculate a field.
pub(crate) struct FieldActionEntries<'a> {
    /// How the field does that.
    pub(crate) behavior: &'a FieldBehavior,
}

impl FieldActionEntries<'_> {
    /// Whether there are no actions to write.
    pub(crate) fn is_empty(&self) -> bool {
        self.behavior.format.scripts().is_none() && self.behavior.calculation.function().is_none()
    }

    /// What changes in the actions of a field that had the behavior `before`. Scripts that are
    /// not understood are only removed where something else takes their place.
    pub(crate) fn changes(
        &self,
        before: &FieldBehavior,
        objects: &mut ObjectStore,
    ) -> ObjectWriteResult<EntryChanges> {
        let mut encoder = DictionaryEncoder::new(objects);
        self.describe(&mut encoder)?;
        let mut actions = encoder.into_dictionary();
        let mut changes = EntryChanges::default();
        if self.behavior.format != before.format {
            for key in FORMAT_KEYS {
                changes.put(key, actions.take(key));
            }
        }
        if self.behavior.calculation != before.calculation {
            changes.put(CALCULATION_KEY, actions.take(CALCULATION_KEY));
        }
        Ok(changes)
    }
}

impl ToPdfEntries for FieldActionEntries<'_> {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        let FieldBehavior {
            format,
            calculation,
            is_validated_by_script: _,
        } = self.behavior;
        if let Some(scripts) = format.scripts() {
            dictionary.entry(b"K", &script_action(&scripts.keystroke))?;
            dictionary.entry(b"F", &script_action(&scripts.format))?;
        }
        let function = calculation.function();
        let script = function.map(|function| script_action(&function.script()));
        dictionary.optional(CALCULATION_KEY, script)
    }
}

impl ToPdfObject for FieldActionEntries<'_> {
    fn to_pdf_object(&self, objects: &mut ObjectStore) -> ObjectWriteResult<ObjectVariant> {
        let mut dictionary = DictionaryEncoder::new(objects);
        self.describe(&mut dictionary)?;
        Ok(dictionary.finish())
    }
}

/// The action that states `script`.
fn script_action(script: &str) -> AnnotationAction {
    AnnotationAction::JavaScript(JavaScriptAction {
        script: text_string::encode(script).into(),
    })
}

//! Bindings of page-local widgets to shared fields; native controls belong to hosts.

use serde::{Deserialize, Serialize};

use crate::fields::{FieldId, OptionId};

/// The appearance state of a checkbox or radio button that is off.
pub const OFF_STATE: &[u8] = b"Off";

/// Binding to shared state; a radio widget additionally names its option.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[cfg_attr(feature = "typescript", ts(export_to = "annotation_contract.ts"))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WidgetBinding {
    /// Display one export state of a checkbox group.
    CheckboxOption {
        /// Existing checkbox group.
        field: FieldId,
        /// Option shared by every view with this export state.
        option: OptionId,
    },
    /// Display a text, checkbox, listbox, or combo field; radio fields are invalid.
    Field {
        /// Existing document field whose kind determines the native control.
        field: FieldId,
    },
    /// Display one option of a radio field, sharing selection with its other views.
    RadioOption {
        /// Existing radio field.
        field: FieldId,
        /// Existing option in that field.
        option: OptionId,
    },
}

impl WidgetBinding {
    /// Shared field this binding reads and writes, whatever its option.
    pub fn field(self) -> FieldId {
        match self {
            Self::Field { field }
            | Self::RadioOption { field, .. }
            | Self::CheckboxOption { field, .. } => field,
        }
    }

    /// The option a radio or checkbox-group widget displays; `None` for a whole field.
    pub fn option(self) -> Option<OptionId> {
        match self {
            Self::Field { .. } => None,
            Self::RadioOption { option, .. } | Self::CheckboxOption { option, .. } => Some(option),
        }
    }
}

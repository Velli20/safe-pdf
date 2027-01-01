//! Values that the browser host takes out of forms and fills in, and the order of fields.

use std::collections::BTreeSet;

use pdf_annotation_core::{AnnotationOverlay, fields::FieldId, models::Revision};
use pdf_form_data::{FormDataFormat, FormFillReport};
use pdf_writer::TabOrder;
use serde::{Deserialize, Serialize};

/// A format of files with form data, as the host names it in JSON.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebFormDataFormat {
    /// The Forms Data Format.
    Fdf,
    /// The XML Forms Data Format.
    Xfdf,
}

impl From<WebFormDataFormat> for FormDataFormat {
    fn from(format: WebFormDataFormat) -> Self {
        match format {
            WebFormDataFormat::Fdf => Self::Fdf,
            WebFormDataFormat::Xfdf => Self::Xfdf,
        }
    }
}

/// What filling in form data did, as the host gets it in JSON.
#[derive(Debug, Serialize)]
pub struct WebFormFillReport {
    /// The revision of the annotations and fields afterwards.
    pub revision: Revision,
    /// The fields that got another value.
    pub changed: Vec<FieldId>,
    /// The pages whose annotations the host requests again.
    pub pages: BTreeSet<u32>,
    /// The values that were not filled in.
    pub rejected: Vec<WebRejectedValue>,
}

/// A value that was not filled in.
#[derive(Debug, Serialize)]
pub struct WebRejectedValue {
    /// The full name that the data gives.
    pub name: String,
    /// Why it was not.
    pub reason: String,
}

impl WebFormFillReport {
    /// Describes `report`, which is about the fields of `annotations`.
    pub(crate) fn new(report: FormFillReport, annotations: &AnnotationOverlay) -> Self {
        let changed: BTreeSet<_> = report.changed.iter().copied().collect();
        let snapshot = annotations.snapshot();
        let widgets = snapshot.data().annotations.iter().filter(|annotation| {
            let field = annotation.content.payload.bound_field();
            field.is_some_and(|field| changed.contains(&field))
        });
        let rejected = report.rejected.into_iter().map(|value| WebRejectedValue {
            name: value.name,
            reason: value.reason.to_string(),
        });
        Self {
            revision: annotations.revision(),
            changed: report.changed,
            pages: widgets.map(|widget| widget.page.0).collect(),
            rejected: rejected.collect(),
        }
    }
}

/// The order in which the tab key goes through a page, as the host names it in JSON.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebTabOrder {
    /// Row by row.
    Row,
    /// Column by column.
    Column,
    /// The order of the logical structure.
    Structure,
    /// The order in which the page lists its annotations.
    Annotations,
    /// The order in which the page lists its widgets, followed by the other annotations.
    Widgets,
}

impl From<WebTabOrder> for TabOrder {
    fn from(order: WebTabOrder) -> Self {
        match order {
            WebTabOrder::Row => Self::Row,
            WebTabOrder::Column => Self::Column,
            WebTabOrder::Structure => Self::Structure,
            WebTabOrder::Annotations => Self::Annotations,
            WebTabOrder::Widgets => Self::Widgets,
        }
    }
}

impl From<TabOrder> for WebTabOrder {
    fn from(order: TabOrder) -> Self {
        match order {
            TabOrder::Row => Self::Row,
            TabOrder::Column => Self::Column,
            TabOrder::Structure => Self::Structure,
            TabOrder::Annotations => Self::Annotations,
            TabOrder::Widgets => Self::Widgets,
        }
    }
}

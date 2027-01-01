//! Reading FDF.

use std::sync::Arc;

use pdf_object_reader::object_variant::ObjectVariant;

use crate::{
    data_collector::{DataCollector, MAX_NAME_PARTS, MAX_NODES},
    error::{FormDataError, FormDataResult},
    fdf_field::{FdfCatalog, FdfField},
    fdf_file::FdfFile,
    form_data::FormData,
};

/// A field or group that was not read yet.
struct PendingField {
    /// The reference to it, or its dictionary.
    value: ObjectVariant,
    /// The full name of the group it is in.
    group: Arc<str>,
    /// The number of groups above it, which ends lists that contain themselves.
    depth: usize,
}

impl FormData {
    /// Reads an FDF file. Fields without a value are left out.
    ///
    /// # Errors
    /// Fails when the file is damaged, encrypted or exceeds the limits.
    pub fn from_fdf(file: &[u8]) -> FormDataResult<Self> {
        let FdfFile { reader, trailer } = FdfFile::parse(file)?;
        let catalog: FdfCatalog = reader.required(&trailer, b"Root")?;
        let mut collector = DataCollector::default();
        // The next one is taken from the end.
        let fields = catalog.data.fields.into_iter().rev();
        let mut pending: Vec<_> = fields
            .map(|value| PendingField {
                value,
                group: Arc::default(),
                depth: 1,
            })
            .collect();
        while let Some(PendingField {
            value,
            group,
            depth,
        }) = pending.pop()
        {
            if depth > MAX_NAME_PARTS {
                return Err(FormDataError::TooLarge);
            }
            let Ok(field) = reader.read::<FdfField>(&value) else {
                continue;
            };
            let name = collector.enter(&group, &field.name)?;
            // Lists can be used more than once, so they can be longer together than the file.
            if pending.len().saturating_add(field.kids.len()) > MAX_NODES {
                return Err(FormDataError::TooLarge);
            }
            let below: Arc<str> = name.as_str().into();
            for value in field.kids.into_iter().rev() {
                pending.push(PendingField {
                    value,
                    group: Arc::clone(&below),
                    depth: depth.saturating_add(1),
                });
            }
            if let Some(value) = field.value {
                collector.add(name, value)?;
            }
        }
        Ok(collector.data)
    }
}

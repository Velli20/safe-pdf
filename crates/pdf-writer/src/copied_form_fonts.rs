//! The fonts that the text of copied form fields names.

use std::{collections::BTreeMap, sync::Arc};

use pdf_content_stream::ContentStream;
use pdf_content_stream_operators::variants::PdfOperatorVariant;
use pdf_document_edit::{
    edited_form::EditedForm, edited_objects::EditedObjects, object_copier::ObjectCopier,
};
use pdf_filter::filter::DecodedStream;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_name::PdfName, pdf_string::PdfString, stream::StreamObject, string_kind::StringKind,
};

use crate::{content_builder::ContentBuilder, edited_document::EditedDocument, error::WriteResult};

/// The entries of an appearance dictionary.
const APPEARANCES: [&[u8]; 3] = [b"N", b"R", b"D"];

/// The fonts of the form that fields are copied from, and those of the one they are added to.
///
/// Fields name the font of their text, so one that stands for another font there gets a new name.
pub(crate) struct CopiedFormFonts<'a> {
    /// The document copied from.
    reader: ObjectReader<EditedObjects<'a>>,
    /// The fonts of its form. Empty for copies within a form, whose fonts keep their names.
    source: Dictionary,
    /// The fonts of the form added to.
    target: Dictionary,
    /// The names used in the target, by those in the source.
    names: BTreeMap<Vec<u8>, PdfName>,
    /// Whether fonts were added to the target.
    is_changed: bool,
}

impl<'a> CopiedFormFonts<'a> {
    /// Prepares to copy fields from a form with the fonts `source`, which `reader` reads, to one
    /// with the fonts `target`.
    pub(crate) fn new(
        reader: ObjectReader<EditedObjects<'a>>,
        source: Dictionary,
        target: Dictionary,
    ) -> Self {
        Self {
            reader,
            source,
            target,
            names: BTreeMap::new(),
            is_changed: false,
        }
    }

    /// Makes the default appearance among the `entries` of a field or widget name the fonts of
    /// the target.
    ///
    /// # Errors
    /// Fails when it cannot be written or no object numbers are left.
    pub(crate) fn adapt(
        &mut self,
        entries: &mut Dictionary,
        copier: &mut ObjectCopier<'_>,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        let appearance: Option<Arc<[u8]>> = self.reader.lenient(entries, b"DA");
        let Some(appearance) = appearance.filter(|_| !self.source.is_empty()) else {
            return Ok(());
        };
        let mut content = ContentBuilder::default();
        let mut is_renamed = false;
        for operator in ContentStream::parse(&appearance).operators {
            let operator = match operator {
                PdfOperatorVariant::SetFont { name, size } => {
                    let new_name = self.name(&name, copier, document)?;
                    is_renamed |= new_name != name;
                    PdfOperatorVariant::SetFont {
                        name: new_name,
                        size,
                    }
                }
                operator => operator,
            };
            content.push(operator);
        }
        if is_renamed {
            let operators = content.encode()?;
            let appearance = PdfString::from(operators.trim_ascii_end(), StringKind::Literal);
            entries.insert(b"DA", appearance);
        }
        Ok(())
    }

    /// Copies the appearance streams of the widget with the `entries` that take fonts from the
    /// form instead of their own resources. The copies have those fonts themselves, since the
    /// form of the target can have others with their names.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn copy_appearances(
        &self,
        entries: &Dictionary,
        copier: &mut ObjectCopier<'_>,
        document: &mut EditedDocument,
    ) -> WriteResult<()> {
        if self.source.is_empty() {
            return Ok(());
        }
        for id in self.appearance_streams(entries) {
            if copier.copy_of(id).is_some() {
                continue;
            }
            let Some(stream) = self.completed_appearance(id) else {
                continue;
            };
            let objects = &mut document.assets.objects;
            let target = objects.allocate()?;
            copier.assign(id, target);
            let copy = copier.copy_value(&ObjectVariant::Stream(stream), objects)?;
            objects.replace(target, copy);
        }
        Ok(())
    }

    /// The appearance streams of the widget with the `entries`, in all its states.
    fn appearance_streams(&self, entries: &Dictionary) -> Vec<ObjectId> {
        let appearances: Dictionary = self.reader.lenient(entries, b"AP").unwrap_or_default();
        let mut streams = Vec::new();
        for key in APPEARANCES {
            // This is either one stream or a dictionary of those for each state.
            let states: Option<Dictionary> = self.reader.lenient(&appearances, key);
            let values = match &states {
                Some(states) => states.iter().map(|(_, value)| value).collect(),
                None => Vec::from_iter(appearances.get(key)),
            };
            streams.extend(values.into_iter().filter_map(|value| match value {
                ObjectVariant::Reference(id) => Some(*id),
                _ => None,
            }));
        }
        streams
    }

    /// The appearance stream `id` with the fonts it takes from the form added to its resources;
    /// `None` when it takes none or cannot be read.
    fn completed_appearance(&self, id: ObjectId) -> Option<StreamObject> {
        let reference = ObjectVariant::Reference(id);
        let mut stream: StreamObject = self.reader.read(&reference).ok()?;
        let mut resources: Dictionary = self
            .reader
            .lenient(&stream.dictionary, b"Resources")
            .unwrap_or_default();
        let mut fonts: Dictionary = self.reader.lenient(&resources, b"Font").unwrap_or_default();
        let count = fonts.len();

        let DecodedStream(content) = self.reader.read(&reference).ok()?;
        for operator in ContentStream::parse(&content).operators {
            let PdfOperatorVariant::SetFont { name, .. } = operator else {
                continue;
            };
            if fonts.get(name.as_bytes()).is_some() {
                continue;
            }
            if let Some(font) = self.source.get(name.as_bytes()) {
                fonts.insert(name.as_bytes(), font.clone());
            }
        }
        if fonts.len() == count {
            return None;
        }
        resources.insert(b"Font", ObjectVariant::Dictionary(fonts));
        stream
            .dictionary
            .insert(b"Resources", ObjectVariant::Dictionary(resources));
        Some(stream)
    }

    /// The name in the target of the font that is called `name` in the source.
    fn name(
        &mut self,
        name: &PdfName,
        copier: &mut ObjectCopier<'_>,
        document: &mut EditedDocument,
    ) -> WriteResult<PdfName> {
        if let Some(known) = self.names.get(name.as_bytes()) {
            return Ok(known.clone());
        }
        let Some(font) = self.source.get(name.as_bytes()) else {
            return Ok(name.clone());
        };
        let mut new_name = name.clone();
        let mut number = 2_u64;
        let is_known = loop {
            let Some(existing) = self.target.get(new_name.as_bytes()) else {
                break false;
            };
            if self.is_same_font(font, existing, document) {
                break true;
            }
            let suffix = format!("_{number}");
            new_name = PdfName::from_bytes([name.as_bytes(), suffix.as_bytes()].concat());
            number = number.saturating_add(1);
        };
        if !is_known {
            let font = copier.copy_value(font, &mut document.assets.objects)?;
            self.target.insert(new_name.as_bytes(), font);
            self.is_changed = true;
        }
        self.names
            .insert(name.as_bytes().to_vec(), new_name.clone());
        Ok(new_name)
    }

    /// Whether `font` of the source and `existing` of `document` are described alike, without
    /// objects that would have to be compared as well.
    fn is_same_font(
        &self,
        font: &ObjectVariant,
        existing: &ObjectVariant,
        document: &EditedDocument,
    ) -> bool {
        let font = self.reader.read::<Dictionary>(font);
        let existing = document.reader().read::<Dictionary>(existing);
        let (Ok(font), Ok(existing)) = (font, existing) else {
            return false;
        };
        let is_simple = |value: &ObjectVariant| {
            !matches!(
                value,
                ObjectVariant::Reference(_)
                    | ObjectVariant::Array(_)
                    | ObjectVariant::Dictionary(_)
            )
        };
        font.iter().all(|(_, value)| is_simple(value)) && font.iter().eq(existing.iter())
    }

    /// Adds the fonts to `form`, the one of the target.
    ///
    /// # Errors
    /// Fails when the resources of `form` cannot be read.
    pub(crate) fn finish(
        self,
        form: &mut EditedForm,
        document: &EditedDocument,
    ) -> WriteResult<()> {
        if self.is_changed {
            form.set_fonts(self.target, document.objects())?;
        }
        Ok(())
    }
}

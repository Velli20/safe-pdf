//! Copies of the form fields that copied pages display.

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    text_string,
};

use crate::{
    copied_annotation::CopiedAnnotation,
    copied_form_fonts::CopiedFormFonts,
    edited_document::EditedDocument,
    edited_form::EditedForm,
    edited_objects::EditedObjects,
    error::WriteResult,
    field_placement::FieldPlacement,
    field_tree::NAME_SEPARATOR,
    object_copier::ObjectCopier,
    page_copy_report::{PageCopyReport, RenamedField},
};

/// The entries that a field takes from the groups above it.
const INHERITED_ENTRIES: [&[u8]; 8] = [b"FT", b"Ff", b"V", b"DV", b"DA", b"Q", b"MaxLen", b"Opt"];

/// The entries that a field takes from the form.
const FORM_DEFAULTS: [&[u8]; 2] = [b"DA", b"Q"];

/// The part of a name that a field without one gets.
const UNNAMED: &str = "field";

/// A field as the document states it.
struct FieldOrigin {
    /// The object holding it; `None` when that is the widget.
    object: Option<ObjectId>,
    /// Its entries, with those it takes from the groups above.
    entries: Dictionary,
    /// The parts of its full name.
    path: Vec<String>,
}

impl FieldOrigin {
    /// Finds the field that the widget with the entries `widget` displays, if there is one.
    fn of_widget(widget: &Dictionary, reader: &ObjectReader<EditedObjects<'_>>) -> Option<Self> {
        let mut object = None;
        let mut entries = widget.clone();
        let mut visited = BTreeSet::new();
        while entries.get(b"T").is_none() {
            let parent = Self::parent(&entries).filter(|parent| visited.insert(parent.number))?;
            entries = reader.read_indirect(parent).ok()?;
            object = Some(parent);
        }

        let mut path = vec![Self::own_name(&entries, reader)?];
        let mut node = entries.clone();
        while let Some(parent) = Self::parent(&node)
            && visited.insert(parent.number)
            && let Ok(group) = reader.read_indirect::<Dictionary>(parent)
        {
            path.extend(Self::own_name(&group, reader));
            for key in INHERITED_ENTRIES {
                if entries.get(key).is_none()
                    && let Some(inherited) = group.get(key)
                {
                    entries.insert(key, inherited.clone());
                }
            }
            node = group;
        }
        path.reverse();
        Some(Self {
            object,
            entries,
            path,
        })
    }

    /// The node above the one with `entries`.
    fn parent(entries: &Dictionary) -> Option<ObjectId> {
        match entries.get(b"Parent") {
            Some(ObjectVariant::Reference(parent)) => Some(*parent),
            _ => None,
        }
    }

    /// The part of the full name that the node with `entries` states.
    fn own_name(entries: &Dictionary, reader: &ObjectReader<EditedObjects<'_>>) -> Option<String> {
        entries.get(b"T")?;
        let name: Option<Arc<[u8]>> = reader.lenient(entries, b"T");
        let name = name.and_then(|name| text_string::decode(&name).ok());
        Some(
            name.filter(|name| !name.is_empty())
                .unwrap_or_else(|| UNNAMED.to_owned()),
        )
    }
}

/// A field that copied pages display.
struct CopiedField {
    /// The copy.
    target: ObjectId,
    /// The parts of the full name of the original.
    path: Vec<String>,
    /// The entries of the original; `None` when the field is its own widget, which is copied as
    /// an annotation.
    entries: Option<Dictionary>,
    /// The copies of its widgets.
    widgets: Vec<ObjectId>,
}

/// The fields that copied pages display.
///
/// The copies are fields of their own, with the same value. They can therefore be filled in
/// separately from the originals.
pub(crate) struct CopiedFields<'a> {
    /// The document copied from.
    reader: ObjectReader<EditedObjects<'a>>,
    /// What fields take from the form they are in, when that is another one than the target.
    defaults: Dictionary,
    /// The fields, in the order of their first widget.
    fields: Vec<CopiedField>,
    /// The index of each by the number of the original object.
    known: BTreeMap<u32, usize>,
}

impl<'a> CopiedFields<'a> {
    /// Starts to copy fields that `reader` reads. `form` is the one they are in, when that is
    /// another one than the target.
    pub(crate) fn new(reader: ObjectReader<EditedObjects<'a>>, form: Option<&EditedForm>) -> Self {
        let defaults = FORM_DEFAULTS
            .into_iter()
            .filter_map(|key| Some((key, form?.entries().get(key)?.clone())))
            .collect();
        Self {
            reader,
            defaults,
            fields: Vec::new(),
            known: BTreeMap::new(),
        }
    }

    /// Whether there are none.
    pub(crate) fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Adds the field that `widget` displays. A widget without one is left as it is.
    ///
    /// # Errors
    /// Fails when no object numbers are left.
    pub(crate) fn add_widget(
        &mut self,
        widget: &mut CopiedAnnotation,
        copier: &mut ObjectCopier<'_>,
        document: &mut EditedDocument,
        report: &mut PageCopyReport,
    ) -> WriteResult<()> {
        let origin = FieldOrigin::of_widget(&widget.entries, &self.reader);
        widget.entries.take(b"Parent");
        let Some(FieldOrigin {
            object,
            mut entries,
            path,
        }) = origin
        else {
            return Ok(());
        };
        let known = object.and_then(|object| self.known.get(&object.number));
        if let Some(field) = known.and_then(|index| self.fields.get_mut(*index)) {
            field.widgets.push(widget.target);
            widget.field = Some(field.target);
            return Ok(());
        }

        for (key, default) in self.defaults.iter() {
            if entries.get(key).is_none() {
                entries.insert(key, default.clone());
            }
        }
        let is_signature = entries.get(b"FT") == Some(&ObjectVariant::name_from_bytes(b"Sig"));
        // A signature covers the document it was made in.
        if is_signature && entries.take(b"V").is_some() {
            report
                .unsigned_fields
                .push(path.join(NAME_SEPARATOR.encode_utf8(&mut [0; 4])));
        }
        for key in [b"Parent".as_slice(), b"Kids"] {
            entries.take(key);
        }

        let Some(object) = object else {
            widget.entries = entries;
            self.fields.push(CopiedField {
                target: widget.target,
                path,
                entries: None,
                widgets: Vec::new(),
            });
            return Ok(());
        };
        let target = document.assets.objects.allocate()?;
        copier.assign(object, target);
        widget.field = Some(target);
        self.known.insert(object.number, self.fields.len());
        self.fields.push(CopiedField {
            target,
            path,
            entries: Some(entries),
            widgets: vec![widget.target],
        });
        Ok(())
    }

    /// Writes the fields and lists them in `form`. Their widgets have to be written before.
    ///
    /// # Errors
    /// Fails when `form` cannot be read or no object numbers are left.
    pub(crate) fn write(
        self,
        form: &mut EditedForm,
        fonts: &mut CopiedFormFonts<'_>,
        copier: &mut ObjectCopier<'_>,
        document: &mut EditedDocument,
        report: &mut PageCopyReport,
    ) -> WriteResult<()> {
        let mut placement = FieldPlacement::new(form);
        for field in self.fields {
            if let Some(mut entries) = field.entries {
                fonts.adapt(&mut entries, copier, document)?;
                let objects = &mut document.assets.objects;
                let mut copy = copier.copy_dictionary(&entries, objects)?;
                let widgets = field.widgets.into_iter().map(ObjectVariant::Reference);
                copy.insert(b"Kids", ObjectVariant::Array(widgets.collect()));
                objects.replace(field.target, ObjectVariant::Dictionary(copy));
            }
            let from = field.path.join(NAME_SEPARATOR.encode_utf8(&mut [0; 4]));
            let to = placement.place(&field.path, field.target, document)?;
            if from != to {
                report.renamed_fields.push(RenamedField { from, to });
            }
        }
        placement.finish(document)
    }
}

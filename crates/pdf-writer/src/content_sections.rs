//! The parts of existing content that begin and end with an operator.

use pdf_content_stream_operators::{
    marked_content_operators::{BeginMarkedContentWithProps, MarkedContentProperties},
    variants::PdfOperatorVariant,
};
use pdf_document_edit::edited_objects::EditedObjects;
use pdf_object_reader::{ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant};

use crate::{
    resource_builder::{ResourceBuilder, ResourceCategory},
    stamp::{ARTIFACT, Stamp},
};

/// Where the parts of existing content are.
#[derive(Default)]
pub(crate) struct ContentSections {
    /// The number of operators.
    length: usize,
    /// Those between `q` and `Q`.
    pub(crate) groups: Vec<Section>,
    /// The text objects.
    text: Vec<Section>,
    /// The marked content.
    pub(crate) marked: Vec<MarkedSection>,
    /// The operators that restore a graphics state although none is saved.
    pub(crate) unmatched_restores: Vec<usize>,
    /// Whether anything outside of saves and restores can change the graphics state.
    pub(crate) is_exposed: bool,
}

/// The operators from one that begins something to the one that ends it.
pub(crate) struct Section {
    /// The operator that begins it.
    pub(crate) start: usize,
    /// The operator that ends it, unless the content ends first.
    pub(crate) end: Option<usize>,
}

/// Marked content.
pub(crate) struct MarkedSection {
    /// Its operators.
    pub(crate) section: Section,
    /// Its marked-content identifier.
    pub(crate) identifier: Option<u32>,
    /// What it is when it is marked as a page header, footer or watermark.
    pub(crate) stamp: Option<Stamp>,
    /// Whether it belongs to a structure element or states its text, so that it can only be in
    /// the content once.
    pub(crate) is_tagged: bool,
}

/// A place between the operators of existing content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Place {
    /// Before all of them.
    Start,
    /// Before this one, which is not the first.
    Before(usize),
    /// After all of them.
    End,
}

impl Section {
    /// Starts a section that has not ended.
    fn begin(start: usize) -> Self {
        Self { start, end: None }
    }

    /// Whether `position`, which is between the operator with that index and the one before, is
    /// within the section.
    pub(crate) fn encloses(&self, position: usize) -> bool {
        self.start < position && self.end.is_none_or(|end| position <= end)
    }
}

impl ContentSections {
    /// Finds the sections of `operators`, which use `resources`.
    pub(crate) fn read(
        operators: &[PdfOperatorVariant],
        resources: &ResourceBuilder,
        reader: &ObjectReader<EditedObjects<'_>>,
    ) -> Self {
        let mut sections = SectionReader {
            resources,
            reader,
            sections: Self {
                length: operators.len(),
                ..Self::default()
            },
            open_groups: Vec::new(),
            open_marked: Vec::new(),
            is_in_text: false,
        };
        for (index, operator) in operators.iter().enumerate() {
            sections.visit(index, operator);
        }
        sections.sections
    }

    /// The number of operators before `place`.
    pub(crate) fn position(&self, place: Place) -> usize {
        match place {
            Place::Start => 0,
            Place::Before(position) => position,
            Place::End => self.length,
        }
    }

    /// The place after `position` operators.
    fn place(&self, position: usize) -> Place {
        if position == 0 {
            Place::Start
        } else if position < self.length {
            Place::Before(position)
        } else {
            Place::End
        }
    }

    /// The `q` and `Q` of the group that the operator `save` begins.
    pub(crate) fn group(&self, save: usize) -> Option<&Section> {
        let found = self.groups.binary_search_by_key(&save, |group| group.start);
        self.groups.get(found.ok()?)
    }

    /// The marked content around `position`, from the outside to the inside.
    pub(crate) fn marked_around(&self, position: usize) -> impl Iterator<Item = &MarkedSection> {
        self.marked
            .iter()
            .filter(move |marked| marked.section.encloses(position))
    }

    /// The first place after the operator `last` that is outside of text objects and tagged
    /// content.
    pub(crate) fn place_after(&self, last: usize) -> Place {
        let mut position = last.saturating_add(1);
        while let Some(section) = self.undivided_around(position) {
            let Some(end) = section.end else {
                return Place::End;
            };
            position = end.saturating_add(1);
        }
        self.place(position)
    }

    /// The last place before the operator `first` that is outside of text objects and tagged
    /// content.
    pub(crate) fn place_before(&self, first: usize) -> Place {
        let mut position = first;
        while let Some(section) = self.undivided_around(position) {
            position = section.start;
        }
        self.place(position)
    }

    /// A text object or tagged content around `position`.
    fn undivided_around(&self, position: usize) -> Option<&Section> {
        let tagged = self.marked.iter().filter(|marked| marked.is_tagged);
        self.text
            .iter()
            .chain(tagged.map(|marked| &marked.section))
            .find(|section| section.encloses(position))
    }
}

/// Finds the sections of content, operator by operator.
struct SectionReader<'a> {
    /// The resources of the content.
    resources: &'a ResourceBuilder,
    /// Reads the properties of marked content.
    reader: &'a ObjectReader<EditedObjects<'a>>,
    /// Those found so far.
    sections: ContentSections,
    /// The indices of the groups that have not ended.
    open_groups: Vec<usize>,
    /// The indices of the marked content that has not ended.
    open_marked: Vec<usize>,
    /// Whether a text object has begun.
    is_in_text: bool,
}

impl SectionReader<'_> {
    /// Handles the operator `index`.
    fn visit(&mut self, index: usize, operator: &PdfOperatorVariant) {
        match operator {
            PdfOperatorVariant::SaveGraphicsState => {
                self.open_groups.push(self.sections.groups.len());
                self.sections.groups.push(Section::begin(index));
            }
            PdfOperatorVariant::RestoreGraphicsState => self.end_group(index),
            PdfOperatorVariant::BeginMarkedContent { .. } => {
                self.begin_marked(index, None, None);
            }
            PdfOperatorVariant::BeginMarkedContentWithProps(begin) => {
                let properties = self.properties(begin);
                let stamp = match &properties {
                    Some(properties) if begin.tag() == ARTIFACT => self
                        .reader
                        .read(&ObjectVariant::Dictionary(properties.clone()))
                        .ok(),
                    _ => None,
                };
                self.begin_marked(index, properties, stamp);
            }
            PdfOperatorVariant::EndMarkedContent => self.end_marked(index),
            _ => {
                self.sections.is_exposed |= self.open_groups.is_empty();
                self.visit_text(index, operator);
            }
        }
    }

    /// Ends the innermost group.
    fn end_group(&mut self, index: usize) {
        let Some(group) = self.open_groups.pop() else {
            self.sections.unmatched_restores.push(index);
            return;
        };
        if let Some(group) = self.sections.groups.get_mut(group) {
            group.end = Some(index);
        }
    }

    /// Begins marked content with `properties`, which is `stamp` if it is one.
    fn begin_marked(&mut self, index: usize, properties: Option<Dictionary>, stamp: Option<Stamp>) {
        let identifier: Option<u32> = properties
            .as_ref()
            .and_then(|properties| self.reader.optional(properties, b"MCID").ok().flatten());
        let states_text = properties
            .as_ref()
            .is_some_and(|properties| properties.get(b"ActualText").is_some());
        self.open_marked.push(self.sections.marked.len());
        self.sections.marked.push(MarkedSection {
            section: Section::begin(index),
            identifier,
            stamp,
            is_tagged: identifier.is_some() || states_text,
        });
    }

    /// Ends the innermost marked content.
    fn end_marked(&mut self, index: usize) {
        let marked = self.open_marked.pop();
        if let Some(marked) = marked.and_then(|marked| self.sections.marked.get_mut(marked)) {
            marked.section.end = Some(index);
        }
    }

    /// Begins or ends a text object, if `operator` does.
    fn visit_text(&mut self, index: usize, operator: &PdfOperatorVariant) {
        match operator {
            PdfOperatorVariant::BeginText if !self.is_in_text => {
                self.is_in_text = true;
                self.sections.text.push(Section::begin(index));
            }
            PdfOperatorVariant::EndText if self.is_in_text => {
                self.is_in_text = false;
                if let Some(text) = self.sections.text.last_mut() {
                    text.end = Some(index);
                }
            }
            _ => {}
        }
    }

    /// The properties that `begin` gives marked content, if they can be read.
    fn properties(&self, begin: &BeginMarkedContentWithProps) -> Option<Dictionary> {
        match begin.property_list()? {
            MarkedContentProperties::Inline(properties) => Some(properties.clone()),
            MarkedContentProperties::Named(name) => {
                let properties = self.resources.get(ResourceCategory::Properties, name)?;
                self.reader.read(properties).ok()
            }
        }
    }
}

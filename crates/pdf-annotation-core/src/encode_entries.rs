//! Encoding of the entries that belong to one kind of annotation.

use pdf_object_writer::{ByteString, DictionaryEncoder, ObjectWriteResult, ToPdfEntries};

use crate::{
    encode_styles::{EdgeInsets, PointList, QuadPoints},
    kind::AnnotationKind,
    pdf_data::{
        CaretAnnotation, FreeTextDecoration, LinkInteraction, PathGeometry, TextAnnotation,
    },
};

/// The entries only this kind of annotation has.
///
/// Those that refer to other annotations, fields or fonts are not included, since the kind
/// does not know their objects.
impl ToPdfEntries for AnnotationKind {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        match self {
            Self::Highlight(quads)
            | Self::Underline(quads)
            | Self::Squiggly(quads)
            | Self::StrikeOut(quads) => dictionary.entry(b"QuadPoints", &QuadPoints(quads)),
            Self::TextNote(note) => note.describe(dictionary),
            Self::Ink(strokes) => {
                let strokes: Vec<_> = strokes.iter().map(|path| PointList(&path.points)).collect();
                dictionary.entry(b"InkList", strokes.as_slice())
            }
            Self::FreeText(decoration) => decoration.describe(dictionary),
            Self::Link(link) => link.describe(dictionary),
            Self::Line(path) => {
                dictionary.entry(b"L", &PointList(&path.vertices.points))?;
                path.describe(dictionary)
            }
            Self::Polygon(path) | Self::PolyLine(path) => {
                dictionary.entry(b"Vertices", &PointList(&path.vertices.points))?;
                path.describe(dictionary)
            }
            Self::Stamp(name) => {
                dictionary.optional_name(b"Name", Some(&**name).filter(|name| !name.is_empty()));
                Ok(())
            }
            Self::Caret(caret) => caret.describe(dictionary),
            Self::Popup { open, .. } => dictionary.entry(b"Open", open),
            Self::Widget(_) | Self::Square | Self::Circle | Self::Unknown { .. } => Ok(()),
        }
    }
}

impl ToPdfEntries for TextAnnotation {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"Open", self.open)?;
        dictionary.optional_name(b"Name", self.name.as_deref());
        dictionary.optional(b"State", self.state.as_deref().map(ByteString))?;
        dictionary.optional(b"StateModel", self.state_model.as_deref().map(ByteString))?;
        dictionary.optional_name(b"IT", self.intent.as_deref());
        Ok(())
    }
}

/// The destination is left out when there is an action, since only one of them may be given.
impl ToPdfEntries for LinkInteraction {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"QuadPoints", self.quads.as_deref().map(QuadPoints))?;
        dictionary.optional(b"H", self.highlight_mode.as_ref())?;
        match &self.action {
            Some(action) => dictionary.entry(b"A", action),
            None => dictionary.optional(b"Dest", self.destination.as_ref()),
        }
    }
}

/// Only the endings: the entry of the vertices depends on the kind of annotation.
impl ToPdfEntries for PathGeometry {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        match &self.endings {
            Some(endings) => dictionary.entry(b"LE", endings.as_slice()),
            None => Ok(()),
        }
    }
}

impl ToPdfEntries for FreeTextDecoration {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"RC", self.rich_contents.as_deref().map(ByteString))?;
        if let Some(callout) = &self.callout {
            dictionary.name(b"IT", b"FreeTextCallout");
            dictionary.entry(b"CL", &PointList(&callout.points))?;
        }
        dictionary.optional(b"BE", self.border_effect.as_ref())
    }
}

impl ToPdfEntries for CaretAnnotation {
    fn describe(&self, dictionary: &mut DictionaryEncoder<'_>) -> ObjectWriteResult<()> {
        dictionary.optional(b"RD", self.difference_rect.map(EdgeInsets))?;
        dictionary.optional(b"Sy", self.style.as_ref())
    }
}

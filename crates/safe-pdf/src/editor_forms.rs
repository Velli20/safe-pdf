//! Changing the forms of documents.

use std::sync::Arc;

use pdf_annotation_core::AnnotationOverlay;
use pdf_font::{FontProgramFormat, FontSource, PdfFontSpec, SimpleFontSpec, Standard14Font};
use pdf_form_data::{FormData, FormFillReport};
use pdf_writer::{AppliedAnnotations, EmbeddedFont, ObjectRef, TabOrder, WriteError};

use crate::{Editor, Error};

impl Editor {
    /// The annotations and form fields as they were when the document was opened. Commands edit
    /// them: they fill in, create and remove fields and widgets, and change how fields are
    /// defined. [`Self::apply_annotations`] writes the result.
    pub fn annotations(&mut self) -> Result<AnnotationOverlay, Error> {
        let document = self.document_editor().document();
        let pages = document
            .pages
            .iter()
            .map(|page| page.annotations.as_deref().unwrap_or_default());
        let form = document.interactive_form.as_ref();
        Ok(AnnotationOverlay::new(
            pages,
            document.optional_content.as_ref(),
            form.and_then(|form| form.default_appearance.as_deref()),
        )?)
    }

    /// Writes what was changed in `annotations`, which [`Self::annotations`] returned. This can
    /// be done once. `font` draws new text of annotations and fields, a standard font by default.
    /// The result lists the old names of renamed fields that scripts still use.
    ///
    /// When this fails, the document stays as it was.
    pub fn apply_annotations(
        &mut self,
        annotations: &AnnotationOverlay,
        font: Option<ObjectRef<EmbeddedFont>>,
    ) -> Result<AppliedAnnotations, Error> {
        let font = match font {
            Some(font) => Some(font),
            None => self.standard_font()?,
        };
        let editor = self.document_editor();
        Ok(editor.apply_annotations(&annotations.snapshot(), font)?)
    }

    /// The values of the form fields as they were when the document was opened. Passwords and
    /// signatures are left out.
    pub fn form_data(&mut self) -> Result<FormData, Error> {
        let annotations = self.annotations()?;
        Ok(FormData::of_fields(&annotations.snapshot().data().fields))
    }

    /// Fills `data` into the form as [`FormData::fill`] does, and writes the result as
    /// [`Self::apply_annotations`] does. The report tells what was not filled in.
    pub fn fill_form(
        &mut self,
        data: &FormData,
        font: Option<ObjectRef<EmbeddedFont>>,
    ) -> Result<FormFillReport, Error> {
        let mut annotations = self.annotations()?;
        let report = data.fill(&mut annotations)?;
        self.apply_annotations(&annotations, font)?;
        Ok(report)
    }

    /// The order in which the tab key goes through the fields and annotations of the page at
    /// `index`; `None` when the page leaves it to the viewer.
    pub fn tab_order(&mut self, index: usize) -> Result<Option<TabOrder>, Error> {
        Ok(self.document_editor().page_tab_order(index)?)
    }

    /// Sets the order in which the tab key goes through the fields and annotations of the page
    /// at `index`, or leaves it to the viewer.
    pub fn set_tab_order(&mut self, index: usize, order: Option<TabOrder>) -> Result<(), Error> {
        Ok(self.document_editor().set_page_tab_order(index, order)?)
    }

    /// Embeds the standard font for text; `None` when there is no such font.
    pub(crate) fn standard_font(&mut self) -> Result<Option<ObjectRef<EmbeddedFont>>, Error> {
        let font = Standard14Font::Helvetica;
        let spec = Arc::new(PdfFontSpec::Simple(SimpleFontSpec::win_ansi(font)));
        let editor = self.document_editor();
        let program = editor
            .font_system()
            .host_font_program(spec, &font.to_string(), None)
            .map_err(WriteError::from)?;
        let Some(program) = program else {
            return Ok(None);
        };
        let source = FontSource::Memory {
            data: program.into_data().into(),
            format: FontProgramFormat::OpenTypeCff,
            face_index: 0,
        };
        Ok(Some(editor.assets().embed_font(source)?))
    }
}

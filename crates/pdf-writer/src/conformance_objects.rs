//! Checks of the objects of a document.

use pdf_annotation_core::metadata::AnnotationFlags;
use pdf_content_stream::ContentStream;
use pdf_graphics::rect::Rect;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_id::ObjectId, object_variant::ObjectVariant,
    pdf_name::PdfName, string_kind::StringKind,
};

use crate::{
    conformance::{Conformance, ConformanceReport, ConformanceViolation},
    conformance_color::{DeviceColor, OutputProfiles},
    conformance_content::ContentRules,
    object_store::ObjectStore,
};

/// The most bytes PDF/A-2 allows in a string.
pub(crate) const STRING_LIMIT: usize = 32767;
/// The most bytes PDF/A-2 allows in a name.
const NAME_LIMIT: usize = 127;
/// The highest object number PDF/A-2 allows.
const OBJECT_NUMBER_LIMIT: u32 = 8_388_607;
/// The least width and height of a page in PDF/A-2.
const LEAST_PAGE_SIZE: f32 = 3.0;
/// The greatest width and height of a page in PDF/A-2.
const GREATEST_PAGE_SIZE: f32 = 14400.0;

/// Checks objects as they will be written.
pub(crate) struct ObjectRules<'a> {
    /// Reads the objects.
    reader: &'a ObjectReader<&'a ObjectStore>,
    /// The output conditions.
    output: &'a OutputProfiles,
    /// Receives what is wrong.
    report: &'a mut ConformanceReport,
}

impl<'a> ObjectRules<'a> {
    /// Creates the rules for the objects `reader` reads.
    pub(crate) fn new(
        reader: &'a ObjectReader<&'a ObjectStore>,
        output: &'a OutputProfiles,
        report: &'a mut ConformanceReport,
    ) -> Self {
        Self {
            reader,
            output,
            report,
        }
    }

    /// Checks every object of `objects`.
    pub(crate) fn check(mut self, objects: &ObjectStore) {
        let conformance = self.report.conformance;
        if conformance.is_archival() {
            self.output.check(self.report);
        }
        for (id, object) in objects.iter() {
            if conformance.is_pdf_a2() {
                self.report.require(
                    id.number <= OBJECT_NUMBER_LIMIT,
                    ConformanceViolation::LimitExceeded,
                    Some(id),
                );
            }
            self.check_value(object, id);
        }
    }

    /// Checks `value`, which is part of the object `owner`, with the values in it.
    fn check_value(&mut self, value: &ObjectVariant, owner: ObjectId) {
        if self.report.conformance.is_pdf_a2() {
            self.check_limits(value, owner);
        }
        match value {
            ObjectVariant::Array(array) => {
                if self.report.conformance.is_archival() {
                    self.output
                        .check_color_space(array, owner, self.reader, self.report);
                }
                for value in array.iter() {
                    self.check_value(value, owner);
                }
            }
            ObjectVariant::Dictionary(dictionary) => {
                self.check_dictionary(dictionary, owner);
                if self
                    .name(dictionary, b"Type")
                    .is_some_and(|it| it.as_bytes() == b"Page")
                {
                    self.check_page(dictionary, owner);
                }
            }
            ObjectVariant::Stream(stream) => {
                self.check_dictionary(&stream.dictionary, owner);
                let is_form = self
                    .name(&stream.dictionary, b"Subtype")
                    .is_some_and(|subtype| subtype.as_bytes() == b"Form");
                if is_form || stream.dictionary.get(b"PatternType").is_some() {
                    let content = ContentStream::parse(stream.raw_data());
                    ContentRules::new(owner, false, self.output, self.report).check(&content);
                }
            }
            _ => {}
        }
    }

    /// Checks the size of `value`.
    fn check_limits(&mut self, value: &ObjectVariant, owner: ObjectId) {
        let is_within = match value {
            ObjectVariant::String(string) => {
                let limit = match string.kind() {
                    StringKind::Name => NAME_LIMIT,
                    _ => STRING_LIMIT,
                };
                string.as_bytes().len() <= limit
            }
            ObjectVariant::Integer(integer) => i32::try_from(*integer).is_ok(),
            _ => true,
        };
        self.report
            .require(is_within, ConformanceViolation::LimitExceeded, Some(owner));
    }

    /// Checks the page `page`.
    fn check_page(&mut self, page: &Dictionary, owner: ObjectId) {
        if self.report.conformance.is_pdf_a2() {
            for key in [b"MediaBox".as_slice(), b"CropBox", b"TrimBox", b"BleedBox"] {
                let bounds: Option<Rect> = self.reader.optional(page, key).ok().flatten();
                let is_within = bounds.is_none_or(|bounds| {
                    [bounds.width(), bounds.height()]
                        .iter()
                        .all(|size| (LEAST_PAGE_SIZE..=GREATEST_PAGE_SIZE).contains(size))
                });
                self.report
                    .require(is_within, ConformanceViolation::LimitExceeded, Some(owner));
            }
        }
        let content: Option<ContentStream> = self.reader.optional(page, b"Contents").ok().flatten();
        if let Some(content) = content {
            ContentRules::new(owner, true, self.output, self.report).check(&content);
        }
    }

    /// Checks `dictionary`, which is part of the object `owner`, with the values in it.
    fn check_dictionary(&mut self, dictionary: &Dictionary, owner: ObjectId) {
        let kind = self.name(dictionary, b"Type");
        let kind = kind.as_ref().map_or(b"".as_slice(), PdfName::as_bytes);
        if self.report.conformance.is_archival() {
            self.check_archival(dictionary, kind, owner);
        }
        if kind == b"Annot" {
            self.check_annotation(dictionary, owner);
        }
        // Structure elements keep their attributes in this entry.
        if kind != b"StructElem" {
            self.check_actions(dictionary, owner);
        }
        if self.report.conformance == Conformance::PdfUa2
            && (dictionary.get(b"Dest").is_some() || dictionary.get(b"Dests").is_some())
        {
            self.report
                .add(ConformanceViolation::PageDestination, Some(owner));
        }
        if kind == b"Catalog" {
            self.check_layers(dictionary, owner);
        }
        for (key, value) in dictionary.iter() {
            if self.report.conformance.is_pdf_a2() {
                self.report.require(
                    key.len() <= NAME_LIMIT,
                    ConformanceViolation::LimitExceeded,
                    Some(owner),
                );
            }
            self.check_value(value, owner);
        }
    }

    /// Checks that layers are not printed differently from how they are shown.
    fn check_layers(&mut self, catalog: &Dictionary, owner: ObjectId) {
        // PDF/A-4 has no such rule.
        if self.report.conformance == Conformance::PdfA4 {
            return;
        }
        let configuration = self
            .dictionary(catalog, b"OCProperties")
            .and_then(|properties| self.dictionary(&properties, b"D"));
        let prints_differently =
            configuration.is_some_and(|configuration| configuration.get(b"AS").is_some());
        self.report.require(
            !prints_differently,
            ConformanceViolation::LayerPrintState,
            Some(owner),
        );
    }

    /// Checks what only PDF/A restricts in a dictionary of the type `kind`.
    fn check_archival(&mut self, dictionary: &Dictionary, kind: &[u8], owner: ObjectId) {
        for key in [b"ColorSpace".as_slice(), b"CS"] {
            match dictionary.get(key) {
                Some(ObjectVariant::String(name)) => {
                    if let Some(color) = DeviceColor::from_name(name.as_bytes()) {
                        self.output.check_device_color(color, owner, self.report);
                    }
                }
                Some(ObjectVariant::Dictionary(named)) => {
                    self.output
                        .check_named(named, owner, self.reader, self.report);
                }
                _ => {}
            }
        }
        self.report.require(
            dictionary.get(b"EF").is_none(),
            ConformanceViolation::ForbiddenAttachment,
            Some(owner),
        );
        if self.is_transparent(dictionary, kind) {
            self.output.check_transparency(owner, self.report);
        }
        self.check_image(dictionary, owner);
    }

    /// Checks how an image is encoded and drawn.
    fn check_image(&mut self, dictionary: &Dictionary, owner: ObjectId) {
        self.report.require(
            dictionary.get(b"Interpolate") != Some(&ObjectVariant::Boolean(true)),
            ConformanceViolation::InterpolatedImage,
            Some(owner),
        );
        let is_jpeg_2000 = self
            .name(dictionary, b"Filter")
            .is_some_and(|filter| filter.as_bytes() == b"JPXDecode");
        self.report.require(
            !is_jpeg_2000,
            ConformanceViolation::UnverifiedImage,
            Some(owner),
        );
    }

    /// Whether a dictionary of the type `kind` makes something let its backdrop show through.
    fn is_transparent(&self, dictionary: &Dictionary, kind: &[u8]) -> bool {
        let is_partial = |key| {
            let opacity: Option<f32> = self.reader.optional(dictionary, key).ok().flatten();
            opacity.is_some_and(|opacity| opacity < 1.0)
        };
        match kind {
            b"ExtGState" => {
                let is_masked = dictionary
                    .get(b"SMask")
                    .is_some_and(|mask| !matches!(mask, ObjectVariant::String(_)));
                let is_blended = self
                    .name(dictionary, b"BM")
                    .is_some_and(|mode| mode.as_bytes() != b"Normal");
                is_masked || is_blended || is_partial(b"ca") || is_partial(b"CA")
            }
            b"XObject" => {
                dictionary.get(b"SMask").is_some() || dictionary.get(b"SMaskInData").is_some()
            }
            b"Annot" => is_partial(b"CA"),
            b"Group" => true,
            _ => false,
        }
    }

    /// Checks the actions `dictionary` starts.
    fn check_actions(&mut self, dictionary: &Dictionary, owner: ObjectId) {
        if let Some(action) = self.dictionary(dictionary, b"A") {
            self.check_action(&action, owner);
        }
        let Some(triggered) = self.dictionary(dictionary, b"AA") else {
            return;
        };
        self.report.require(
            !self.report.conformance.is_pdf_a2(),
            ConformanceViolation::ForbiddenAction,
            Some(owner),
        );
        for (event, _) in triggered.iter() {
            if let Some(action) = self.dictionary(&triggered, event) {
                self.check_action(&action, owner);
            }
        }
    }

    /// Checks `action` and those that follow it.
    fn check_action(&mut self, action: &Dictionary, owner: ObjectId) {
        let conformance = self.report.conformance;
        let kind = self.name(action, b"S");
        let kind = kind.as_ref().map_or(b"".as_slice(), PdfName::as_bytes);
        if conformance.is_archival() {
            let is_allowed = match kind {
                b"GoTo" | b"GoToR" | b"URI" | b"SubmitForm" => true,
                b"Named" => self.name(action, b"N").is_some_and(|name| {
                    matches!(
                        name.as_bytes(),
                        b"NextPage" | b"PrevPage" | b"FirstPage" | b"LastPage"
                    )
                }),
                b"JavaScript" => conformance == Conformance::PdfA4,
                _ => false,
            };
            self.report.require(
                is_allowed,
                ConformanceViolation::ForbiddenAction,
                Some(owner),
            );
        }
        if conformance == Conformance::PdfUa2 && kind == b"GoTo" {
            self.report
                .add(ConformanceViolation::PageDestination, Some(owner));
        }
        match action.get(b"Next") {
            Some(ObjectVariant::Array(following)) => {
                for next in following.iter() {
                    if let Ok(next) = self.reader.read::<Dictionary>(next) {
                        self.check_action(&next, owner);
                    }
                }
            }
            Some(ObjectVariant::Dictionary(next)) => self.check_action(next, owner),
            _ => {}
        }
    }

    /// Checks that `annotation` is of an allowed kind and always looks the same.
    fn check_annotation(&mut self, annotation: &Dictionary, owner: ObjectId) {
        let conformance = self.report.conformance;
        let subtype = self.name(annotation, b"Subtype");
        let subtype = subtype.as_ref().map_or(b"".as_slice(), PdfName::as_bytes);
        let flags: Option<i32> = self.reader.optional(annotation, b"F").ok().flatten();
        let flags = AnnotationFlags::from_bits_retain(flags.unwrap_or_default());
        let is_popup = subtype == b"Popup";
        if conformance == Conformance::PdfUa2 {
            let concealed = AnnotationFlags::INVISIBLE | AnnotationFlags::NO_VIEW;
            self.report.require(
                !flags.intersects(concealed),
                ConformanceViolation::ForbiddenAnnotationFlags,
                Some(owner),
            );
        }
        if !conformance.is_archival() {
            return;
        }

        let is_allowed = matches!(
            subtype,
            b"Text"
                | b"Link"
                | b"FreeText"
                | b"Line"
                | b"Square"
                | b"Circle"
                | b"Polygon"
                | b"PolyLine"
                | b"Highlight"
                | b"Underline"
                | b"Squiggly"
                | b"StrikeOut"
                | b"Stamp"
                | b"Caret"
                | b"Ink"
                | b"Popup"
                | b"Widget"
        );
        self.report.require(
            is_allowed,
            ConformanceViolation::ForbiddenAnnotation,
            Some(owner),
        );
        let concealed = AnnotationFlags::INVISIBLE
            | AnnotationFlags::HIDDEN
            | AnnotationFlags::NO_VIEW
            | AnnotationFlags::TOGGLE_NO_VIEW;
        let is_shown = flags.contains(AnnotationFlags::PRINT) && !flags.intersects(concealed);
        self.report.require(
            is_shown || is_popup,
            ConformanceViolation::ForbiddenAnnotationFlags,
            Some(owner),
        );

        let appearance = self.dictionary(annotation, b"AP");
        let bounds: Option<Rect> = self.reader.optional(annotation, b"Rect").ok().flatten();
        let is_empty = bounds.is_some_and(|it| it.width() == 0.0 && it.height() == 0.0);
        self.report.require(
            appearance.is_some() || is_popup || is_empty || subtype == b"Link",
            ConformanceViolation::MissingAppearance,
            Some(owner),
        );
        if subtype == b"Widget" {
            self.check_widget(annotation, appearance, owner);
        }
    }

    /// Checks what PDF/A restricts in form fields only.
    fn check_widget(
        &mut self,
        widget: &Dictionary,
        appearance: Option<Dictionary>,
        owner: ObjectId,
    ) {
        self.report.require(
            widget.get(b"A").is_none(),
            ConformanceViolation::ForbiddenAction,
            Some(owner),
        );
        // Buttons need an appearance for each state, which push buttons do not have.
        let is_button = self
            .dictionary(widget, b"Parent")
            .and_then(|field| self.name(&field, b"FT"))
            .is_some_and(|kind| kind.as_bytes() == b"Btn");
        let has_states = appearance
            .and_then(|appearance| self.dictionary(&appearance, b"N"))
            .is_some();
        self.report.require(
            has_states || !is_button,
            ConformanceViolation::ForbiddenAnnotation,
            Some(owner),
        );
    }

    /// The name in the entry `key`.
    fn name(&self, dictionary: &Dictionary, key: &[u8]) -> Option<PdfName> {
        self.reader.optional(dictionary, key).ok().flatten()
    }

    /// The dictionary in the entry `key`.
    fn dictionary(&self, dictionary: &Dictionary, key: &[u8]) -> Option<Dictionary> {
        self.reader.optional(dictionary, key).ok().flatten()
    }
}

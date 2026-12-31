//! Checks of the objects of a document.

use pdf_color_space::device_color::DeviceColor;
use pdf_content_stream::ContentStream;
use pdf_graphics::rect::Rect;
use pdf_object_reader::{
    ObjectReader, dictionary::Dictionary, object_variant::ObjectVariant, pdf_name::PdfName,
    string_kind::StringKind,
};
use pdf_object_writer::ObjectStore;

use crate::{
    action_rules::ActionRules,
    conformance::{Conformance, ConformanceViolation},
    content_rules::ContentRules,
    output_profiles::OutputProfiles,
    report::ObjectReport,
};

/// The most bytes PDF/A-2 allows in a string.
pub(crate) const STRING_LIMIT: usize = 32767;
/// The most bytes PDF/A-2 allows in a name.
const NAME_LIMIT: usize = 127;
/// The highest object number PDF/A-2 allows.
const OBJECT_NUMBER_LIMIT: u32 = 8_388_607;
/// The boxes of a page whose size PDF/A-2 limits.
const SIZE_LIMITED_BOXES: [&[u8]; 4] = [b"MediaBox", b"CropBox", b"TrimBox", b"BleedBox"];
/// The least width and height of a page in PDF/A-2.
const LEAST_PAGE_SIZE: f32 = 3.0;
/// The greatest width and height of a page in PDF/A-2.
const GREATEST_PAGE_SIZE: f32 = 14400.0;

/// Checks one object as it will be written.
pub(crate) struct ObjectRules<'a> {
    /// Reads the objects.
    pub(crate) reader: &'a ObjectReader<&'a ObjectStore>,
    /// The output conditions.
    pub(crate) output: &'a OutputProfiles,
    /// Receives what is wrong.
    pub(crate) report: ObjectReport<'a>,
}

impl ObjectRules<'_> {
    /// Checks `object`.
    pub(crate) fn check(mut self, object: &ObjectVariant) {
        if self.report.conformance().is_pdf_a2() {
            let is_within = self.report.object.number <= OBJECT_NUMBER_LIMIT;
            self.report
                .require(is_within, ConformanceViolation::LimitExceeded);
        }
        self.check_value(object);
    }

    /// Checks `value`, which is the object or part of it, with the values in it.
    fn check_value(&mut self, value: &ObjectVariant) {
        if self.report.conformance().is_pdf_a2() {
            self.check_limits(value);
        }
        match value {
            ObjectVariant::Array(array) => {
                if self.report.conformance().is_archival() {
                    self.output
                        .check_color_space(value, self.reader, &mut self.report);
                }
                for value in array.iter() {
                    self.check_value(value);
                }
            }
            ObjectVariant::Dictionary(dictionary) => {
                self.check_dictionary(dictionary);
                let kind: Option<PdfName> = self.reader.lenient(dictionary, b"Type");
                if kind.is_some_and(|kind| kind.as_bytes() == b"Page") {
                    self.check_page(dictionary);
                }
            }
            ObjectVariant::Stream(stream) => {
                self.check_dictionary(&stream.dictionary);
                let subtype: Option<PdfName> = self.reader.lenient(&stream.dictionary, b"Subtype");
                let is_form = subtype.is_some_and(|subtype| subtype.as_bytes() == b"Form");
                if is_form || stream.dictionary.get(b"PatternType").is_some() {
                    let content = ContentStream::parse(stream.raw_data());
                    ContentRules::new(false, self.output, &mut self.report).check(&content);
                }
            }
            _ => {}
        }
    }

    /// Checks the size of `value`.
    fn check_limits(&mut self, value: &ObjectVariant) {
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
            .require(is_within, ConformanceViolation::LimitExceeded);
    }

    /// Checks the sizes of the boxes of `page` as they are written, not as a viewer repairs them.
    fn check_box_sizes(&mut self, page: &Dictionary) {
        for key in SIZE_LIMITED_BOXES {
            let bounds: Option<Rect> = self.reader.lenient(page, key);
            let is_within = bounds.is_none_or(|bounds| {
                let size = bounds.normalized().size();
                [size.width, size.height]
                    .iter()
                    .all(|length| (LEAST_PAGE_SIZE..=GREATEST_PAGE_SIZE).contains(length))
            });
            self.report
                .require(is_within, ConformanceViolation::LimitExceeded);
        }
    }

    /// Checks the page `page`.
    fn check_page(&mut self, page: &Dictionary) {
        if self.report.conformance().is_pdf_a2() {
            self.check_box_sizes(page);
        }
        let content: Option<ContentStream> = self.reader.lenient(page, b"Contents");
        if let Some(content) = content {
            ContentRules::new(true, self.output, &mut self.report).check(&content);
        }
    }

    /// Checks `dictionary`, which is the object or part of it, with the values in it.
    fn check_dictionary(&mut self, dictionary: &Dictionary) {
        let kind: Option<PdfName> = self.reader.lenient(dictionary, b"Type");
        let kind = kind.as_deref().unwrap_or_default();
        if self.report.conformance().is_archival() {
            self.check_archival(dictionary, kind);
        }
        // Structure elements keep their attributes in this entry.
        if kind != b"StructElem" {
            ActionRules {
                reader: self.reader,
                report: &mut self.report,
            }
            .check(dictionary);
        }
        if self.report.conformance() == Conformance::PdfUa2
            && (dictionary.get(b"Dest").is_some() || dictionary.get(b"Dests").is_some())
        {
            self.report.add(ConformanceViolation::PageDestination);
        }
        if kind == b"Catalog" {
            self.check_layers(dictionary);
        }
        for (key, value) in dictionary.iter() {
            if self.report.conformance().is_pdf_a2() {
                self.report
                    .require(key.len() <= NAME_LIMIT, ConformanceViolation::LimitExceeded);
            }
            self.check_value(value);
        }
    }

    /// Checks that layers are not printed differently from how they are shown.
    fn check_layers(&mut self, catalog: &Dictionary) {
        // PDF/A-4 has no such rule.
        if self.report.conformance() == Conformance::PdfA4 {
            return;
        }
        let properties: Option<Dictionary> = self.reader.lenient(catalog, b"OCProperties");
        let configuration: Option<Dictionary> =
            properties.and_then(|properties| self.reader.lenient(&properties, b"D"));
        let prints_differently =
            configuration.is_some_and(|configuration| configuration.get(b"AS").is_some());
        self.report
            .require(!prints_differently, ConformanceViolation::LayerPrintState);
    }

    /// Checks what only PDF/A restricts in a dictionary of the type `kind`.
    fn check_archival(&mut self, dictionary: &Dictionary, kind: &[u8]) {
        for key in [b"ColorSpace".as_slice(), b"CS"] {
            match dictionary.get(key) {
                Some(ObjectVariant::String(name)) => {
                    if let Some(color) = DeviceColor::from_name(name.as_bytes()) {
                        self.output.check_device_color(color, &mut self.report);
                    }
                }
                Some(ObjectVariant::Dictionary(named)) => {
                    self.output
                        .check_named(named, self.reader, &mut self.report);
                }
                _ => {}
            }
        }
        self.report.require(
            dictionary.get(b"EF").is_none(),
            ConformanceViolation::ForbiddenAttachment,
        );
        if self.is_transparent(dictionary, kind) {
            self.output.check_transparency(&mut self.report);
        }
        self.check_image(dictionary);
    }

    /// Checks how an image is encoded and drawn.
    fn check_image(&mut self, dictionary: &Dictionary) {
        self.report.require(
            dictionary.get(b"Interpolate") != Some(&ObjectVariant::Boolean(true)),
            ConformanceViolation::InterpolatedImage,
        );
        let filter: Option<PdfName> = self.reader.lenient(dictionary, b"Filter");
        let is_jpeg_2000 = filter.is_some_and(|filter| filter.as_bytes() == b"JPXDecode");
        self.report
            .require(!is_jpeg_2000, ConformanceViolation::UnverifiedImage);
    }

    /// Whether a dictionary of the type `kind` makes something let its backdrop show through.
    fn is_transparent(&self, dictionary: &Dictionary, kind: &[u8]) -> bool {
        let is_partial = |key| {
            let opacity: Option<f32> = self.reader.lenient(dictionary, key);
            opacity.is_some_and(|opacity| opacity < 1.0)
        };
        match kind {
            b"ExtGState" => {
                let is_masked = dictionary
                    .get(b"SMask")
                    .is_some_and(|mask| !matches!(mask, ObjectVariant::String(_)));
                let mode: Option<PdfName> = self.reader.lenient(dictionary, b"BM");
                let is_blended = mode.is_some_and(|mode| mode.as_bytes() != b"Normal");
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
}

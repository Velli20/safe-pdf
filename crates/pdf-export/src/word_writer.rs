//! The text of Word files.

use std::fmt::Write;

use num_traits::ToPrimitive;
use pdf_graphics::{TextAlignment, size::Size};

use crate::{
    document_block::{Block, DocumentBlocks, List, Paragraph, PlacedImage, Table, TableCell},
    rich_text::RichText,
    word_numbering::WordNumbering,
    word_parts::{NAMESPACES, XML_DECLARATION},
    xml_text::XmlText,
};

/// The size of a page when the document does not tell, in points.
const PAGE_SIZE: Size = Size {
    width: 612.0,
    height: 792.0,
};
/// The largest side of a page that Word allows, in points.
const LARGEST_PAGE: f32 = 1584.0;
/// The widest margin, in points.
const WIDEST_MARGIN: f32 = 72.0;
/// The units of a point that the sizes of pages and tables are in.
const TWIPS: f32 = 20.0;
/// The units of a point that the sizes of images are in.
const EMUS: f32 = 12700.0;

/// Writes the blocks of a document.
pub(crate) struct WordWriter {
    /// The text so far.
    xml: String,
    /// The lists so far.
    pub(crate) numbering: WordNumbering,
    /// The size of the pages, in points.
    page: Size,
    /// The margins on all sides, in points.
    margin: f32,
    /// How many images are placed.
    images: usize,
}

impl WordWriter {
    /// Starts a document with pages like those of `document`.
    pub(crate) fn new(document: &DocumentBlocks) -> Self {
        let page = document.properties.page_size.unwrap_or(PAGE_SIZE);
        let page = Size {
            width: page.width.clamp(1.0, LARGEST_PAGE),
            height: page.height.clamp(1.0, LARGEST_PAGE),
        };
        Self {
            xml: format!("{XML_DECLARATION}<w:document {NAMESPACES}><w:body>"),
            numbering: WordNumbering::default(),
            page,
            margin: WIDEST_MARGIN.min(page.width.min(page.height) / 8.0),
            images: 0,
        }
    }

    /// Ends the document and returns the part with its text.
    pub(crate) fn finish(&mut self) -> String {
        let margin = units(self.margin, TWIPS);
        let _ = write!(
            self.xml,
            "<w:sectPr><w:pgSz w:w=\"{}\" w:h=\"{}\"/><w:pgMar w:top=\"{margin}\" \
             w:right=\"{margin}\" w:bottom=\"{margin}\" w:left=\"{margin}\" w:header=\"0\" \
             w:footer=\"0\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>",
            units(self.page.width, TWIPS),
            units(self.page.height, TWIPS),
        );
        std::mem::take(&mut self.xml)
    }

    /// Appends `block`.
    pub(crate) fn write(&mut self, block: &Block) {
        match block {
            Block::Heading(heading) => {
                let properties = ParagraphProperties {
                    style: Some(format!("Heading{}", heading.level)),
                    is_right_to_left: heading.is_right_to_left,
                    ..ParagraphProperties::default()
                };
                self.write_paragraph(&properties, &heading.text);
            }
            Block::Paragraph(paragraph) => self.write_plain(paragraph),
            Block::List(list) => self.write_list(list),
            Block::Table(table) => self.write_table(table),
            Block::Image(image) => self.write_image(image),
        }
    }

    /// Appends a paragraph without a style of its own.
    fn write_plain(&mut self, paragraph: &Paragraph) {
        let properties = ParagraphProperties {
            alignment: paragraph.alignment,
            is_right_to_left: paragraph.is_right_to_left,
            ..ParagraphProperties::default()
        };
        self.write_paragraph(&properties, &paragraph.text);
    }

    /// Appends a paragraph.
    fn write_paragraph(&mut self, properties: &ParagraphProperties, text: &RichText) {
        self.xml.push_str("<w:p>");
        properties.write(&mut self.xml);
        for run in &text.runs {
            self.xml.push_str("<w:r><w:rPr>");
            if run.is_bold {
                self.xml.push_str("<w:b/><w:bCs/>");
            }
            if run.is_italic {
                self.xml.push_str("<w:i/><w:iCs/>");
            }
            if properties.is_right_to_left {
                self.xml.push_str("<w:rtl/>");
            }
            let _ = write!(
                self.xml,
                "</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>",
                XmlText(&run.text)
            );
        }
        self.xml.push_str("</w:p>");
    }

    /// Appends the items of a list.
    fn write_list(&mut self, list: &List) {
        self.numbering.start_list();
        for item in &list.items {
            let properties = ParagraphProperties {
                style: Some("ListParagraph".to_owned()),
                list: Some(ListPlace {
                    number: self.numbering.add(item),
                    level: item.level,
                }),
                is_right_to_left: item.is_right_to_left,
                ..ParagraphProperties::default()
            };
            self.write_paragraph(&properties, &item.text);
        }
    }

    /// Appends a table, and a paragraph, since tables that follow each other would become one.
    fn write_table(&mut self, table: &Table) {
        if table.columns == 0 || table.rows == 0 {
            return;
        }
        let width = self.page.width - 2.0 * self.margin;
        let width = width / table.columns.to_f32().unwrap_or(f32::MAX);
        self.xml.push_str("<w:tbl><w:tblPr>");
        if table.is_right_to_left {
            self.xml.push_str("<w:bidiVisual/>");
        }
        self.xml.push_str("<w:tblW w:w=\"0\" w:type=\"auto\"/>");
        if table.has_borders {
            self.xml.push_str("<w:tblBorders>");
            for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
                let _ = write!(
                    self.xml,
                    "<w:{side} w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/>"
                );
            }
            self.xml.push_str("</w:tblBorders>");
        }
        self.xml.push_str("</w:tblPr><w:tblGrid>");
        for _ in 0..table.columns {
            let _ = write!(self.xml, "<w:gridCol w:w=\"{}\"/>", units(width, TWIPS));
        }
        self.xml.push_str("</w:tblGrid>");
        for (row, places) in table.places().iter().enumerate() {
            self.xml.push_str("<w:tr>");
            if row < table.header_rows {
                self.xml.push_str("<w:trPr><w:tblHeader/></w:trPr>");
            }
            // A cell that takes several columns is there once in each row.
            for places in places.chunk_by(|place, next| place.is_some() && place == next) {
                let cell = places.first().copied().flatten();
                self.write_cell(cell.and_then(|cell| table.cells.get(cell)), row);
            }
            self.xml.push_str("</w:tr>");
        }
        self.xml.push_str("</w:tbl><w:p/>");
    }

    /// Appends what `cell` has in `row`; an empty cell when there is none.
    fn write_cell(&mut self, cell: Option<&TableCell>, row: usize) {
        self.xml.push_str("<w:tc><w:tcPr>");
        let mut paragraphs: &[Paragraph] = &[];
        if let Some(cell) = cell {
            if cell.column_span > 1 {
                let _ = write!(self.xml, "<w:gridSpan w:val=\"{}\"/>", cell.column_span);
            }
            if cell.row == row {
                paragraphs = &cell.paragraphs;
            }
            if cell.row_span > 1 {
                let merge = if cell.row == row {
                    "restart"
                } else {
                    "continue"
                };
                let _ = write!(self.xml, "<w:vMerge w:val=\"{merge}\"/>");
            }
        }
        self.xml.push_str("</w:tcPr>");
        for paragraph in paragraphs {
            self.write_plain(paragraph);
        }
        if paragraphs.is_empty() {
            self.xml.push_str("<w:p/>");
        }
        self.xml.push_str("</w:tc>");
    }

    /// Appends a paragraph with an image, no larger than the text area.
    fn write_image(&mut self, image: &PlacedImage) {
        let PlacedImage {
            image,
            size,
            description,
        } = image;
        let area = Size {
            width: self.page.width - 2.0 * self.margin,
            height: self.page.height - 2.0 * self.margin,
        };
        let scale = (area.width / size.width).min(area.height / size.height);
        let scale = scale.min(1.0);
        let width = units(size.width * scale, EMUS);
        let height = units(size.height * scale, EMUS);
        self.images = self.images.saturating_add(1);
        let id = self.images;
        let description = XmlText(description.as_deref().unwrap_or_default());
        let _ = write!(
            self.xml,
            "<w:p><w:r><w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\">\
             <wp:extent cx=\"{width}\" cy=\"{height}\"/>\
             <wp:docPr id=\"{id}\" name=\"Image {id}\" descr=\"{description}\"/>\
             <a:graphic><a:graphicData \
             uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic>\
             <pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"Image {id}\"/><pic:cNvPicPr/>\
             </pic:nvPicPr><pic:blipFill><a:blip r:embed=\"image{image}\"/><a:stretch>\
             <a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/>\
             <a:ext cx=\"{width}\" cy=\"{height}\"/></a:xfrm><a:prstGeom prst=\"rect\">\
             <a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic>\
             </wp:inline></w:drawing></w:r></w:p>"
        );
    }
}

/// How a paragraph is set.
#[derive(Default)]
struct ParagraphProperties {
    /// The name of its style.
    style: Option<String>,
    /// Where it is in a list.
    list: Option<ListPlace>,
    /// How its lines fill the width.
    alignment: TextAlignment,
    /// Whether it is read from right to left.
    is_right_to_left: bool,
}

/// The place of an item in the lists of a document.
struct ListPlace {
    /// The number of the list, from 1.
    number: usize,
    /// The level, from 0.
    level: usize,
}

impl ParagraphProperties {
    /// Appends the properties to `xml`, in the order that the format requires.
    fn write(&self, xml: &mut String) {
        xml.push_str("<w:pPr>");
        if let Some(style) = &self.style {
            let _ = write!(xml, "<w:pStyle w:val=\"{style}\"/>");
        }
        if let Some(ListPlace { number, level }) = self.list {
            let _ = write!(
                xml,
                "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{number}\"/></w:numPr>"
            );
        }
        if self.is_right_to_left {
            xml.push_str("<w:bidi/>");
        }
        // The left is where a paragraph starts, also when that is on the right.
        let alignment = match self.alignment {
            TextAlignment::Start => None,
            TextAlignment::Left => self.is_right_to_left.then_some("right"),
            TextAlignment::Right if self.is_right_to_left => None,
            TextAlignment::End | TextAlignment::Right => Some("right"),
            TextAlignment::Center => Some("center"),
            TextAlignment::Justify => Some("both"),
        };
        if let Some(alignment) = alignment {
            let _ = write!(xml, "<w:jc w:val=\"{alignment}\"/>");
        }
        xml.push_str("</w:pPr>");
    }
}

/// A length in points as a whole number of units, of which a point has `per_point`.
fn units(length: f32, per_point: f32) -> u32 {
    (length * per_point)
        .round()
        .to_u32()
        .unwrap_or_default()
        .max(1)
}

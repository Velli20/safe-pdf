//! Shapes and fonts of content that the browser host adds to pages.

use std::sync::Arc;

use bytes::Bytes;
use pdf_font::{
    FontSource, PdfFontSpec, Standard14Font, font::FontProgramFormat,
    simple_font_spec::SimpleFontSpec,
};
use pdf_graphics::{LineStyle, pdf_path::PdfPath, point::Point, rect::Rect, transform::Transform};
use pdf_text_engine::FontSystem;
use pdf_writer::{ColorSpec, DocumentAssets, PathFill, PathPaint, PathStroke};
use serde::{Deserialize, Serialize};

use crate::error::{WebError, WebResult};

/// The outline of a new shape, in device coordinates.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebShape {
    /// A rectangle with these left, top, right and bottom edges.
    Rectangle([f32; 4]),
    /// The ellipse that fills the rectangle with these edges.
    Ellipse([f32; 4]),
    /// A line between two points, given as the coordinates of the first and then the second.
    Line([f32; 4]),
}

impl WebShape {
    /// The outline in page space, or `None` when it is empty or not finite.
    pub(crate) fn path(self, device_to_page: &Transform) -> Option<PdfPath> {
        let place = |edges: [f32; 4]| {
            let bounds = device_to_page.map_rect(&Rect::from(edges).normalized());
            Some(bounds.normalized()).filter(|bounds| bounds.is_valid())
        };
        match self {
            Self::Rectangle(edges) => place(edges).map(|bounds| PdfPath::from(&bounds)),
            Self::Ellipse(edges) => place(edges).map(|bounds| PdfPath::ellipse(&bounds)),
            Self::Line([start_x, start_y, end_x, end_y]) => {
                let start = device_to_page.map_point(Point::new(start_x, start_y));
                let end = device_to_page.map_point(Point::new(end_x, end_y));
                let length = (end.x - start.x).hypot(end.y - start.y);
                if !length.is_finite() || length <= 0.0 {
                    return None;
                }
                let mut path = PdfPath::default();
                path.move_to(start.x, start.y);
                path.line_to(end.x, end.y);
                Some(path)
            }
        }
    }
}

/// How a new shape is painted.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WebShapePaint {
    /// The red, green and blue components of its interior, from 0 to 1. It is empty without them.
    pub fill: Option<[f32; 3]>,
    /// The components of its outline, which is not drawn without them.
    pub stroke: Option<[f32; 3]>,
    /// The width of the outline, in points.
    #[serde(default = "WebShapePaint::default_line_width")]
    pub line_width: f32,
}

impl WebShapePaint {
    /// The width of an outline when the host gives none.
    fn default_line_width() -> f32 {
        LineStyle::default().width
    }

    /// Fails when this would draw nothing or cannot be drawn.
    pub(crate) fn validate(&self) -> WebResult<()> {
        if self.fill.is_none() && self.stroke.is_none() {
            return Err(WebError::InvalidInput("a shape without fill and stroke"));
        }
        if !self.line_width.is_finite() || self.line_width <= 0.0 {
            return Err(WebError::InvalidInput("line width"));
        }
        Ok(())
    }

    /// The paint of the path.
    pub(crate) fn to_paint(self) -> PathPaint {
        PathPaint {
            fill: self.fill.map(ColorSpec::Rgb).map(PathFill::winding),
            stroke: self.stroke.map(|color| PathStroke {
                color: ColorSpec::Rgb(color),
                line: LineStyle {
                    width: self.line_width,
                    ..LineStyle::default()
                },
            }),
        }
    }
}

/// The font of new text.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebFont {
    /// A bundled font for Western European text.
    Bundled {
        /// Its family.
        family: WebFontFamily,
        /// Whether it is bold.
        #[serde(default)]
        bold: bool,
        /// Whether it is italic.
        #[serde(default)]
        italic: bool,
    },
    /// The font for which `add_font` returned this number.
    Added(usize),
}

/// The family of a bundled font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebFontFamily {
    /// Like Helvetica.
    SansSerif,
    /// Like Times.
    Serif,
    /// Like Courier.
    Monospace,
}

impl WebFontFamily {
    /// The font of this family in a style.
    fn font(self, bold: bool, italic: bool) -> Standard14Font {
        use Standard14Font as Font;
        let [regular, bold_only, italic_only, both] = match self {
            Self::SansSerif => [
                Font::Helvetica,
                Font::HelveticaBold,
                Font::HelveticaOblique,
                Font::HelveticaBoldOblique,
            ],
            Self::Serif => [
                Font::TimesRoman,
                Font::TimesBold,
                Font::TimesItalic,
                Font::TimesBoldItalic,
            ],
            Self::Monospace => [
                Font::Courier,
                Font::CourierBold,
                Font::CourierOblique,
                Font::CourierBoldOblique,
            ],
        };
        if bold && italic {
            both
        } else if bold {
            bold_only
        } else if italic {
            italic_only
        } else {
            regular
        }
    }
}

/// The fonts that new text can be drawn with.
pub(crate) struct NewTextFonts {
    /// Supplies the bundled ones.
    system: Arc<FontSystem>,
    /// The files of those the host added.
    added: Vec<Bytes>,
}

impl NewTextFonts {
    /// Starts with the bundled fonts of `system`.
    pub(crate) fn new(system: Arc<FontSystem>) -> Self {
        Self {
            system,
            added: Vec::new(),
        }
    }

    /// Adds a TrueType or OpenType font `file`, and returns its number.
    ///
    /// # Errors
    /// Fails when it cannot be embedded in documents.
    pub(crate) fn add(&mut self, file: Bytes) -> WebResult<usize> {
        self.added.push(file);
        let number = self.added.len().saturating_sub(1);
        // Only to find out now whether it can be embedded.
        let embedded = self
            .added(number)
            .and_then(|source| Ok(DocumentAssets::default().embed_font(source)?));
        if let Err(error) = embedded {
            self.added.pop();
            return Err(error);
        }
        Ok(number)
    }

    /// The files of the fonts that the host added, in the order of their numbers.
    pub(crate) fn added_files(&self) -> &[Bytes] {
        &self.added
    }

    /// The program of the font that the host added as `number`.
    fn added(&self, number: usize) -> WebResult<FontSource> {
        let file = self.added.get(number);
        Ok(FontSource::Memory {
            data: file.ok_or(WebError::InvalidInput("font number"))?.clone(),
            format: FontProgramFormat::TrueType,
            face_index: 0,
        })
    }

    /// The program of a bundled font, or `None` when there is none.
    ///
    /// # Errors
    /// Fails when it cannot be prepared.
    pub(crate) fn bundled(&self, font: Standard14Font) -> WebResult<Option<FontSource>> {
        let spec = Arc::new(PdfFontSpec::Simple(SimpleFontSpec::win_ansi(font)));
        let program = self
            .system
            .host_font_program(spec, &font.to_string(), None)?;
        Ok(program.map(|program| FontSource::Memory {
            data: program.into_data().into(),
            format: FontProgramFormat::OpenTypeCff,
            face_index: 0,
        }))
    }

    /// The program of `font`, followed by the one for characters it lacks.
    ///
    /// # Errors
    /// Fails when the host did not add `font` or it cannot be prepared.
    pub(crate) fn choose(&self, font: WebFont) -> WebResult<Vec<FontSource>> {
        let chosen = match font {
            WebFont::Bundled {
                family,
                bold,
                italic,
            } => self.bundled(family.font(bold, italic))?,
            WebFont::Added(number) => Some(self.added(number)?),
        };
        let fallback = self.bundled(Standard14Font::Helvetica)?;
        Ok(chosen.into_iter().chain(fallback).collect())
    }
}

//! Variable-text state decoded from source records: the `/DA` default appearance string
//! and the `/Q` quadding.
use crate::pdf_data::DefaultAppearance;
use crate::style::Alignment;
use pdf_graphics::color::Color;
use pdf_object_reader::{FromPdfObject, ObjectAccess, ObjectContext, ReadResult};
use std::sync::Arc;

/// Operands retained before an operator; `k` takes the most.
const MAX_OPERANDS: usize = 4;

impl DefaultAppearance {
    /// Parses the `/DA` string `bytes`.
    ///
    /// `Tf` needs a name and a size, and `g`, `rg` and `k` take one, three and four finite
    /// components; other operands are invalid and ignored. Unknown operators clear pending
    /// operands. Parsing performs no resource access and does not panic.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        let mut font = None;
        let mut font_size = None;
        let mut color = None;
        let mut operands: Vec<&[u8]> = Vec::with_capacity(MAX_OPERANDS);
        for token in tokens(bytes) {
            match token {
                b"Tf" => {
                    if let [name, size] = operands.as_slice()
                        && let Some(name) = name.strip_prefix(b"/")
                    {
                        font = Some(Arc::from(name));
                        font_size = number(size);
                    }
                }
                b"g" | b"rg" | b"k" => {
                    if let Some(selected) = device_color(token, &operands) {
                        color = Some(selected);
                    }
                }
                _ if (token.starts_with(b"/") || number(token).is_some())
                    && operands.len() < MAX_OPERANDS =>
                {
                    operands.push(token);
                    continue;
                }
                _ => {}
            }
            operands.clear();
        }
        Self {
            font,
            font_size,
            color,
        }
    }

    /// The positive font size `Tf` selects; `None` when absent or automatic.
    pub(crate) fn fixed_font_size(&self) -> Option<f32> {
        self.font_size.filter(|size| *size > 0.0)
    }

    /// Whether `Tf` requests automatic sizing with a zero font size.
    pub(crate) fn requests_auto_size(&self) -> bool {
        self.font_size == Some(0.0)
    }

    /// The generic font family of the selected Standard 14 font; unknown resources and
    /// an absent `Tf` use sans-serif.
    pub(crate) fn generic_font_family(&self) -> &'static str {
        match self.font.as_deref().unwrap_or_default() {
            b"Courier"
            | b"Courier-Bold"
            | b"Courier-Oblique"
            | b"Courier-BoldOblique"
            | b"Cour" => "monospace",
            b"Times-Roman" | b"Times-Bold" | b"Times-Italic" | b"Times-BoldItalic" | b"TiRo" => {
                "serif"
            }
            _ => "sans-serif",
        }
    }
}

/// The tokens of `bytes`, with `%` comments removed.
fn tokens(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes
        .split(|byte| matches!(byte, b'\r' | b'\n'))
        .flat_map(|line| {
            line.split(|byte| *byte == b'%')
                .next()
                .unwrap_or_default()
                .split(|byte| matches!(byte, b' ' | b'\t' | b'\x0c' | b'\0'))
        })
        .filter(|token| !token.is_empty())
}

/// The finite number `token` spells.
fn number(token: &[u8]) -> Option<f32> {
    std::str::from_utf8(token)
        .ok()?
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
}

/// The color the device-color `operator` selects from `operands`, which must be exactly
/// its component count of finite numbers.
fn device_color(operator: &[u8], operands: &[&[u8]]) -> Option<Color> {
    let count = match operator {
        b"g" => 1,
        b"rg" => 3,
        b"k" => 4,
        _ => return None,
    };
    if operands.len() != count {
        return None;
    }
    let components = operands
        .iter()
        .map(|operand| number(operand))
        .collect::<Option<Vec<_>>>()?;
    Color::from_device_components(&components)
}

/// Reads a `/DA` string and keeps the font and color it selects.
impl FromPdfObject for DefaultAppearance {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(Self::parse(&context.decode::<Arc<[u8]>>()?))
    }
}

/// Reads a `/Q` quadding code: 1 centers, 2 right-aligns, and any other code left-aligns.
impl FromPdfObject for Alignment {
    fn from_pdf_object(context: ObjectContext<'_, impl ObjectAccess + ?Sized>) -> ReadResult<Self> {
        Ok(match context.decode::<i32>()? {
            1 => Self::Center,
            2 => Self::Right,
            _ => Self::Left,
        })
    }
}

//! Generic-region context modelling over packed rows (T.88 section 6.2.5.3).
//!
//! The fixed pixels of every generic template form one run of adjacent columns per
//! template row, and each run's context bits are consecutive, the rightmost column at
//! the lowest bit. Each row the template reads is held in a bit register, so a run,
//! or an adaptive pixel, is a shift and mask of its row's register rather than a fresh
//! read of every neighbor.
//!
//! The decoding row's register takes in each pixel as it is decoded. The registers
//! of finished rows share one lead column, so they stay byte aligned and take in a
//! whole byte of storage together every eight pixels; between loads, a shared count
//! of columns read ahead locates the decoded column in them.

use crate::{
    Jbig2Error, Result,
    bitmap::DecodingRow,
    template::{GenericTemplate, GenericTemplateId},
};

/// Most windows of any generic template: three fixed runs and four adaptive pixels.
const WINDOWS_MAX: usize = 7;

/// Register slots; slot zero is the decoding row, the rest finished rows.
const REGISTERS: usize = 8;

/// Bits one register holds.
const REGISTER_BITS: i64 = 64;

/// Most columns a finished row's register holds beyond its lead column.
const AHEAD_MAX: i64 = 7;

/// One context window: `len` adjacent columns ending `right` columns from the decoded
/// pixel, `rows_up` rows above it, whose context bits start at `shift`.
#[derive(Clone, Copy)]
struct Window {
    /// Rows above the decoded pixel; zero is the decoding row itself.
    rows_up: u32,
    /// Column offset of the window's rightmost pixel.
    right: i8,
    /// Number of adjacent pixels.
    len: u8,
    /// Context bit of the rightmost pixel.
    shift: u8,
}

impl Window {
    const fn new(rows_up: u32, right: i8, len: u8, shift: u8) -> Self {
        Self {
            rows_up,
            right,
            len,
            shift,
        }
    }

    /// Join `left` onto this window when it continues it: the adjacent columns on
    /// the left, on the same row, at the adjacent context bits.
    fn join(&mut self, left: &Window) -> bool {
        let continues = left.rows_up == self.rows_up
            && i16::from(left.right) == i16::from(self.right).saturating_sub(i16::from(self.len))
            && u16::from(left.shift) == u16::from(self.shift).saturating_add(u16::from(self.len));
        if continues {
            self.len = self.len.saturating_add(left.len);
        }
        continues
    }

    /// Read this window from register slot `register`, whose bit zero holds column
    /// `lead` relative to the decoded pixel, or `None` when it lies right of `lead`.
    fn extract(&self, register: usize, ahead: bool, lead: i8) -> Option<Extract> {
        let offset = i64::from(lead).saturating_sub(i64::from(self.right));
        Some(Extract {
            register,
            ahead,
            offset: u32::try_from(offset).ok()?,
            mask: (1_u64 << self.len).wrapping_sub(1),
            shift: u32::from(self.shift),
        })
    }

    /// Return the columns from this window's leftmost pixel to `lead`.
    fn reach(&self, lead: i8) -> i64 {
        i64::from(lead)
            .saturating_sub(i64::from(self.right))
            .saturating_add(i64::from(self.len))
    }
}

/// Fixed runs of each generic template (T.88 figures 3 through 6).
const TEMPLATE_0: [Window; 3] = [
    Window::new(0, -1, 4, 0),
    Window::new(1, 2, 5, 5),
    Window::new(2, 1, 3, 12),
];
const TEMPLATE_1: [Window; 3] = [
    Window::new(0, -1, 3, 0),
    Window::new(1, 2, 5, 4),
    Window::new(2, 2, 4, 9),
];
const TEMPLATE_2: [Window; 3] = [
    Window::new(0, -1, 2, 0),
    Window::new(1, 1, 4, 3),
    Window::new(2, 1, 3, 7),
];
const TEMPLATE_3: [Window; 2] = [Window::new(0, -1, 4, 0), Window::new(1, 1, 5, 5)];

/// The fixed runs of one generic template and its adaptive pixels' context bits.
struct TemplateShape {
    fixed: &'static [Window],
    adaptive_bits: &'static [u8],
}

const SHAPE_0: TemplateShape = TemplateShape {
    fixed: &TEMPLATE_0,
    adaptive_bits: &[4, 10, 11, 15],
};
const SHAPE_1: TemplateShape = TemplateShape {
    fixed: &TEMPLATE_1,
    adaptive_bits: &[3],
};
const SHAPE_2: TemplateShape = TemplateShape {
    fixed: &TEMPLATE_2,
    adaptive_bits: &[2],
};
const SHAPE_3: TemplateShape = TemplateShape {
    fixed: &TEMPLATE_3,
    adaptive_bits: &[4],
};

/// A window read from a register: `(register >> offset) & mask`, placed at context
/// bit `shift`. Finished-row registers add the columns read ahead to `offset`.
#[derive(Clone, Copy, Default)]
struct Extract {
    /// Register slot.
    register: usize,
    /// Whether the register is a finished row's, which reads ahead.
    ahead: bool,
    offset: u32,
    mask: u64,
    shift: u32,
}

/// An adaptive pixel too far from its row's register, sampled directly.
#[derive(Clone, Copy, Default)]
struct FarPixel {
    /// Rows above the decoded pixel; zero is the decoding row itself.
    rows_up: u32,
    /// Column offset.
    dx: i8,
    /// Context bit.
    shift: u32,
}

/// Resolved registers and windows of one generic template and its adaptive pixels.
pub(crate) struct ContextLayout {
    /// Rows above held by finished-row register slots one onwards.
    rows: [u32; REGISTERS],
    /// Number of finished-row registers.
    row_count: usize,
    /// Lead column of every finished-row register.
    lead: i8,
    extracts: [Extract; WINDOWS_MAX],
    extract_count: usize,
    far: [FarPixel; WINDOWS_MAX],
    far_count: usize,
}

impl ContextLayout {
    /// Resolve the registers and windows of `template`.
    pub(crate) fn new(template: GenericTemplate) -> Result<Self> {
        let shape = match template.id() {
            GenericTemplateId::Zero => &SHAPE_0,
            GenericTemplateId::One => &SHAPE_1,
            GenericTemplateId::Two => &SHAPE_2,
            GenericTemplateId::Three => &SHAPE_3,
        };
        let mut windows = [Window::new(0, -1, 0, 0); WINDOWS_MAX];
        let mut count = 0_usize;
        let mut slots = windows.iter_mut();
        for (window, slot) in shape.fixed.iter().zip(&mut slots) {
            *slot = *window;
            count = count.saturating_add(1);
        }
        for ((index, &shift), slot) in shape.adaptive_bits.iter().enumerate().zip(&mut slots) {
            let (dx, dy) = template
                .pixel(index)
                .ok_or(Jbig2Error::InvalidResource("generic adaptive pixel"))?;
            // Adaptive pixels never lie below the decoding row.
            *slot = Window::new(u32::from(dy.unsigned_abs()), dx, 1, shift);
            count = count.saturating_add(1);
        }
        let count = Self::join_adjacent(&mut windows, count);
        let windows = windows.get(..count).unwrap_or(&[]);
        let mut layout = Self {
            rows: [0; REGISTERS],
            row_count: 0,
            lead: Self::finished_lead(windows),
            extracts: [Extract::default(); WINDOWS_MAX],
            extract_count: 0,
            far: [FarPixel::default(); WINDOWS_MAX],
            far_count: 0,
        };
        for window in windows {
            layout.place(window);
        }
        Ok(layout)
    }

    /// Join windows that continue one another, so that the nominal adaptive pixels,
    /// which extend the fixed runs, cost no extra reads. Returns the window count.
    fn join_adjacent(windows: &mut [Window; WINDOWS_MAX], mut count: usize) -> usize {
        let mut index = 0_usize;
        while index < count {
            let joined = (0..count).filter(|&other| other != index).find(|&other| {
                let Some(left) = windows.get(other).copied() else {
                    return false;
                };
                windows
                    .get_mut(index)
                    .is_some_and(|window| window.join(&left))
            });
            match joined {
                Some(other) => {
                    // Remove the joined window, keeping the rest in order.
                    if let Some(tail) = windows.get_mut(other..count) {
                        tail.rotate_left(1);
                    }
                    count = count.saturating_sub(1);
                    index = 0;
                }
                None => index = index.saturating_add(1),
            }
        }
        count
    }

    /// Return the lead column shared by finished-row registers: the rightmost
    /// column of the fixed runs on finished rows, widened to adaptive pixels that
    /// still let every fixed run fit.
    fn finished_lead(windows: &[Window]) -> i8 {
        let fits = |lead: i8| {
            windows
                .iter()
                .filter(|window| window.rows_up > 0 && window.len > 1)
                .all(|window| window.reach(lead).saturating_add(AHEAD_MAX) <= REGISTER_BITS)
        };
        windows
            .iter()
            .filter(|window| window.rows_up > 0)
            .map(|window| window.right)
            .filter(|&lead| fits(lead))
            .max()
            .unwrap_or(0)
    }

    /// Resolve `window` against its row's register, or sample it directly when it
    /// lies too far from the register.
    fn place(&mut self, window: &Window) {
        let extract = match window.rows_up {
            // Decoding-row pixels at or right of the decoded pixel are still white.
            0 if window.right >= 0 => return,
            // The decoding row's register leads with the column just decoded.
            0 if window.reach(-1) <= REGISTER_BITS => window.extract(0, false, -1),
            rows_up
                if rows_up > 0
                    && window.right <= self.lead
                    && window.reach(self.lead).saturating_add(AHEAD_MAX) <= REGISTER_BITS =>
            {
                window.extract(self.register(rows_up), true, self.lead)
            }
            rows_up => {
                if let Some(far) = self.far.get_mut(self.far_count) {
                    *far = FarPixel {
                        rows_up,
                        dx: window.right,
                        shift: u32::from(window.shift),
                    };
                    self.far_count = self.far_count.saturating_add(1);
                }
                return;
            }
        };
        let Some(extract) = extract else {
            return;
        };
        if let Some(slot) = self.extracts.get_mut(self.extract_count) {
            *slot = extract;
            self.extract_count = self.extract_count.saturating_add(1);
        }
    }

    /// Return the register slot holding the row `rows_up` rows above, adding it when new.
    fn register(&mut self, rows_up: u32) -> usize {
        let existing = self
            .rows
            .iter()
            .take(self.row_count)
            .position(|&row| row == rows_up);
        let index = existing.unwrap_or_else(|| {
            let index = self.row_count;
            if let Some(slot) = self.rows.get_mut(index) {
                *slot = rows_up;
                self.row_count = index.saturating_add(1);
            }
            index
        });
        index.saturating_add(1)
    }

    /// Start the registers for decoding `row` from its first pixel.
    pub(crate) fn row_windows<'r>(&'r self, row: &DecodingRow<'r>) -> RowWindows<'r> {
        let mut windows = RowWindows {
            extracts: self.extracts(),
            far: self.far(),
            row_count: self.row_count,
            bits: [0; REGISTERS],
            sources: [None; REGISTERS],
            ahead: 0,
            next_byte: 0,
        };
        // Lead the registers so that their next load starts on a byte boundary.
        let lead = i64::from(self.lead);
        let ahead = AHEAD_MAX.saturating_sub(lead.rem_euclid(8));
        let newest = lead.saturating_add(ahead);
        for (slot, &rows_up) in self.rows.iter().take(self.row_count).enumerate() {
            let source = row.above(rows_up);
            let mut bits = 0_u64;
            for column in newest.saturating_sub(REGISTER_BITS).saturating_add(1)..=newest {
                bits = (bits << 1) | u64::from(row.sample(source, column));
            }
            let slot = slot.saturating_add(1);
            if let Some(register) = windows.bits.get_mut(slot) {
                *register = bits;
            }
            if let Some(entry) = windows.sources.get_mut(slot) {
                *entry = source;
            }
        }
        windows.ahead = u32::try_from(ahead).unwrap_or(0);
        windows.next_byte = newest.saturating_add(1).div_euclid(8);
        windows
    }

    fn extracts(&self) -> &[Extract] {
        self.extracts.get(..self.extract_count).unwrap_or(&[])
    }

    fn far(&self) -> &[FarPixel] {
        self.far.get(..self.far_count).unwrap_or(&[])
    }
}

/// Row registers sliding along one decoding row.
pub(crate) struct RowWindows<'r> {
    /// Windows read from registers.
    extracts: &'r [Extract],
    /// Adaptive pixels sampled directly.
    far: &'r [FarPixel],
    /// Number of finished-row registers.
    row_count: usize,
    /// Register bits; slot zero is the decoding row, with bit zero the column just
    /// decoded. In a finished row's slot, bit `ahead` is the lead column.
    bits: [u64; REGISTERS],
    /// Storage of each finished row; `None` above the bitmap.
    sources: [Option<&'r [u8]>; REGISTERS],
    /// Columns finished-row registers hold beyond their lead column.
    ahead: u32,
    /// Index of the byte of storage finished-row registers load next.
    next_byte: i64,
}

impl RowWindows<'_> {
    /// Return the context of the pixel at column `x`.
    #[inline(always)]
    pub(crate) fn context(&self, row: &DecodingRow<'_>, x: u32) -> usize {
        let mut value = 0_u64;
        for extract in self.extracts {
            let bits = self
                .bits
                .get(extract.register % REGISTERS)
                .copied()
                .unwrap_or(0);
            let ahead = if extract.ahead { self.ahead } else { 0 };
            let offset = extract.offset.wrapping_add(ahead);
            value |= (bits.wrapping_shr(offset) & extract.mask).wrapping_shl(extract.shift);
        }
        for far in self.far {
            value |= u64::from(row.sample_at(far.rows_up, x, far.dx)).wrapping_shl(far.shift);
        }
        usize::try_from(value).unwrap_or(usize::MAX)
    }

    /// Return the last eight pixels taken into the decoding row's register, the
    /// newest at bit zero.
    #[inline(always)]
    pub(crate) fn decoded_byte(&self) -> u8 {
        let [newest, ..] = self.bits.first().copied().unwrap_or(0).to_le_bytes();
        newest
    }

    /// Slide the registers one column right, after the pixel just decoded was `black`.
    #[inline(always)]
    pub(crate) fn advance(&mut self, black: bool) {
        if let Some(decoded) = self.bits.first_mut() {
            *decoded = (*decoded << 1) | u64::from(black);
        }
        if self.ahead == 0 {
            self.load();
        }
        self.ahead = self.ahead.wrapping_sub(1);
    }

    /// Take the next byte of storage into every finished-row register.
    #[inline(never)]
    fn load(&mut self) {
        let index = usize::try_from(self.next_byte).ok();
        let registers = self.bits.iter_mut().zip(self.sources.iter()).skip(1);
        for (bits, source) in registers.take(self.row_count) {
            let byte = index
                .and_then(|index| source.and_then(|row| row.get(index)))
                .copied()
                .unwrap_or(0);
            *bits = (*bits << 8) | u64::from(byte);
        }
        self.next_byte = self.next_byte.saturating_add(1);
        self.ahead = 8;
    }
}

#[cfg(test)]
mod tests {
    use super::ContextLayout;
    use crate::{
        Result,
        bitmap::Bitmap,
        cursor::ByteCursor,
        document::{DecodeBudget, DecodeLimits},
        error::{InputOrigin, SourceLocation},
        template::{GenericTemplate, GenericTemplateId},
    };

    /// One context pixel of the T.88 template figures.
    struct Neighbor {
        dx: i32,
        dy: i32,
        bit: u32,
    }

    const fn n(dx: i32, dy: i32, bit: u32) -> Neighbor {
        Neighbor { dx, dy, bit }
    }

    const FIXED_0: [Neighbor; 12] = [
        n(-1, 0, 0),
        n(-2, 0, 1),
        n(-3, 0, 2),
        n(-4, 0, 3),
        n(2, -1, 5),
        n(1, -1, 6),
        n(0, -1, 7),
        n(-1, -1, 8),
        n(-2, -1, 9),
        n(1, -2, 12),
        n(0, -2, 13),
        n(-1, -2, 14),
    ];
    const FIXED_1: [Neighbor; 12] = [
        n(-1, 0, 0),
        n(-2, 0, 1),
        n(-3, 0, 2),
        n(2, -1, 4),
        n(1, -1, 5),
        n(0, -1, 6),
        n(-1, -1, 7),
        n(-2, -1, 8),
        n(2, -2, 9),
        n(1, -2, 10),
        n(0, -2, 11),
        n(-1, -2, 12),
    ];
    const FIXED_2: [Neighbor; 9] = [
        n(-1, 0, 0),
        n(-2, 0, 1),
        n(1, -1, 3),
        n(0, -1, 4),
        n(-1, -1, 5),
        n(-2, -1, 6),
        n(1, -2, 7),
        n(0, -2, 8),
        n(-1, -2, 9),
    ];
    const FIXED_3: [Neighbor; 9] = [
        n(-1, 0, 0),
        n(-2, 0, 1),
        n(-3, 0, 2),
        n(-4, 0, 3),
        n(1, -1, 5),
        n(0, -1, 6),
        n(-1, -1, 7),
        n(-2, -1, 8),
        n(-3, -1, 9),
    ];

    /// Fixed pixels of each template, read one by one as T.88 figures 3 to 6 draw them.
    fn fixed(id: GenericTemplateId) -> &'static [Neighbor] {
        match id {
            GenericTemplateId::Zero => &FIXED_0,
            GenericTemplateId::One => &FIXED_1,
            GenericTemplateId::Two => &FIXED_2,
            GenericTemplateId::Three => &FIXED_3,
        }
    }

    fn adaptive_bits(id: GenericTemplateId) -> &'static [u32] {
        match id {
            GenericTemplateId::Zero => &[4, 10, 11, 15],
            GenericTemplateId::One => &[3],
            GenericTemplateId::Two => &[2],
            GenericTemplateId::Three => &[4],
        }
    }

    /// Decoded pixels, one per entry, white outside the bitmap.
    struct Pixels {
        width: i64,
        height: i64,
        values: Vec<bool>,
    }

    impl Pixels {
        fn index(&self, x: i64, y: i64) -> Option<usize> {
            if x < 0 || y < 0 || x >= self.width || y >= self.height {
                return None;
            }
            usize::try_from(y.checked_mul(self.width)?.checked_add(x)?).ok()
        }

        fn get(&self, x: i64, y: i64) -> bool {
            self.index(x, y)
                .and_then(|index| self.values.get(index))
                .copied()
                .unwrap_or(false)
        }

        fn set(&mut self, x: i64, y: i64, black: bool) {
            if let Some(value) = self
                .index(x, y)
                .and_then(|index| self.values.get_mut(index))
            {
                *value = black;
            }
        }

        /// The context of pixel `(x, y)`, read neighbor by neighbor.
        fn context(&self, template: GenericTemplate, x: i64, y: i64) -> usize {
            let pixel = |dx: i64, dy: i64| self.get(x.saturating_add(dx), y.saturating_add(dy));
            let mut value = 0;
            for neighbor in fixed(template.id()) {
                value |= usize::from(pixel(i64::from(neighbor.dx), i64::from(neighbor.dy)))
                    << neighbor.bit;
            }
            for (index, bit) in adaptive_bits(template.id()).iter().enumerate() {
                let (dx, dy) = template.pixel(index).unwrap();
                value |= usize::from(pixel(i64::from(dx), i64::from(dy))) << bit;
            }
            value
        }
    }

    fn template(id: GenericTemplateId, adaptive: &[i8]) -> GenericTemplate {
        let bytes: Vec<u8> = adaptive
            .iter()
            .map(|value| value.to_ne_bytes()[0])
            .collect();
        let location = SourceLocation {
            origin: InputOrigin::Embedded,
            byte_offset: 0,
            bit_offset: None,
        };
        GenericTemplate::parse(id, &mut ByteCursor::new(&bytes, location)).unwrap()
    }

    /// Sliding registers give every pixel the context T.88 defines, for each template
    /// with its nominal adaptive pixels, which join the fixed runs, and with adaptive
    /// pixels far enough away to be sampled directly.
    #[test]
    fn registers_match_template_contexts() -> Result<()> {
        let templates = [
            template(GenericTemplateId::Zero, &[3, -1, -3, -1, 2, -2, -2, -2]),
            template(
                GenericTemplateId::Zero,
                &[-100, 0, 100, -1, 5, -3, -128, -128],
            ),
            template(GenericTemplateId::One, &[3, -1]),
            template(GenericTemplateId::One, &[-7, -2]),
            template(GenericTemplateId::Two, &[2, -1]),
            template(GenericTemplateId::Two, &[4, -5]),
            template(GenericTemplateId::Three, &[2, -1]),
            template(GenericTemplateId::Three, &[-70, 0]),
        ];
        let width = 150_u32;
        let height = 6_u32;
        for template in templates {
            let layout = ContextLayout::new(template)?;
            let mut budget = DecodeBudget::new(DecodeLimits {
                input_bytes: 0,
                segments: 0,
                references: 0,
                pixels: 1 << 20,
                allocation_bytes: 1 << 20,
                symbols: 0,
                work: 0,
            });
            let mut bitmap = Bitmap::new(width, height, false, &mut budget)?;
            let mut pixels = Pixels {
                width: i64::from(width),
                height: i64::from(height),
                values: vec![false; 900],
            };
            let mut seed = 0x2545_f491_u32;
            for y in 0..height {
                let mut row = bitmap.decoding_row(y)?;
                let mut windows = layout.row_windows(&row);
                for x in 0..width {
                    let expected = pixels.context(template, i64::from(x), i64::from(y));
                    assert_eq!(
                        windows.context(&row, x),
                        expected,
                        "{template:?} at ({x}, {y})"
                    );
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    let black = seed.is_multiple_of(3);
                    pixels.set(i64::from(x), i64::from(y), black);
                    windows.advance(black);
                    if x % 8 == 7 {
                        row.store_byte(x / 8, windows.decoded_byte());
                    }
                }
                row.store_byte(width / 8, windows.decoded_byte() << (8 - width % 8));
            }
        }
        Ok(())
    }
}

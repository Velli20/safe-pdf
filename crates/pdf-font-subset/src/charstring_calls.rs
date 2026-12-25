//! The subroutines CFF outlines call.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
};

use read_fonts::{
    ps::{
        cff::index::Index,
        cs::{self, CharstringContext, CharstringKind, CommandSink},
        error::Error,
    },
    types::Fixed,
};

/// Subroutines with the ones known to be called.
pub(crate) struct CalledSubrs<'a> {
    /// The subroutines.
    subrs: Index<'a>,
    /// The positions of the ones called.
    called: RefCell<BTreeSet<usize>>,
}

impl<'a> CalledSubrs<'a> {
    /// Starts with none of `subrs` called.
    pub(crate) fn new(subrs: Index<'a>) -> Self {
        Self {
            subrs,
            called: RefCell::default(),
        }
    }

    /// The subroutine a charstring calls by the biased `index`.
    fn call(&self, index: i32) -> Result<&'a [u8], Error> {
        let index = index
            .checked_add(self.subrs.subr_bias())
            .and_then(|index| usize::try_from(index).ok())
            .ok_or(Error::MissingSubroutines)?;
        let subr = self.subrs.get(index)?;
        self.called.borrow_mut().insert(index);
        Ok(subr)
    }

    /// The subroutines, with those not called left empty; none if no subroutine is called,
    /// since some viewers reject a list of only empty ones.
    pub(crate) fn into_called(self) -> Vec<&'a [u8]> {
        let called = self.called.into_inner();
        if called.is_empty() {
            return Vec::new();
        }
        let count = usize::try_from(self.subrs.count()).unwrap_or_default();
        (0..count)
            .map(|index| match called.contains(&index) {
                true => self.subrs.get(index).unwrap_or_default(),
                false => &[],
            })
            .collect()
    }
}

/// Evaluates outlines to learn what they call.
pub(crate) struct CharstringCalls<'c, 'a> {
    /// The subroutines all glyphs can call.
    pub(crate) global: &'c CalledSubrs<'a>,
    /// The subroutines of the glyph's private dictionary.
    pub(crate) local: &'c CalledSubrs<'a>,
    /// Whether an outline is composed of other glyphs, found by their names.
    composed: Cell<bool>,
}

impl<'c, 'a> CharstringCalls<'c, 'a> {
    /// Records calls in `global` and `local`.
    pub(crate) fn new(global: &'c CalledSubrs<'a>, local: &'c CalledSubrs<'a>) -> Self {
        Self {
            global,
            local,
            composed: Cell::new(false),
        }
    }

    /// Records the calls of `outline`. Returns whether they are all it depends on: not when
    /// it is composed of other glyphs or cannot be evaluated.
    pub(crate) fn record(&self, outline: &[u8]) -> bool {
        let evaluated = cs::evaluate(self, None, outline, &mut IgnoredOutline);
        evaluated.is_ok() && !self.composed.get()
    }
}

impl CharstringContext for CharstringCalls<'_, '_> {
    fn kind(&self) -> CharstringKind {
        CharstringKind::Type2
    }

    fn seac_components(&self, _: i32, _: i32) -> Result<[&[u8]; 2], Error> {
        self.composed.set(true);
        Ok([&[], &[]])
    }

    fn global_subr(&self, index: i32) -> Result<&[u8], Error> {
        self.global.call(index)
    }

    fn subr(&self, index: i32) -> Result<&[u8], Error> {
        self.local.call(index)
    }
}

/// Discards an outline.
struct IgnoredOutline;

impl CommandSink for IgnoredOutline {
    fn move_to(&mut self, _: Fixed, _: Fixed) {}
    fn line_to(&mut self, _: Fixed, _: Fixed) {}
    fn curve_to(&mut self, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed, _: Fixed) {}
    fn close(&mut self) {}
}

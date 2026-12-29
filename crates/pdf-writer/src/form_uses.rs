//! The places a change to a form XObject applies to.

/// Which uses of a form XObject change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FormUses {
    /// Only the one that is edited. The form is copied for it, and so are the forms around it.
    #[default]
    This,
    /// Every place that draws the form, also on other pages and in annotations.
    All,
}

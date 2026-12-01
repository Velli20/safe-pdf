//! Hiding of marked-content sequences whose optional content is off.
use pdf_optional_content::{OptionalContentMembership, OptionalContentState};

/// Hides content in marked-content sequences whose optional content is off.
///
/// Only the outermost hiding sequence is tracked: everything nested inside hidden
/// content is hidden too, so inner sequences need no visibility lookup.
pub(crate) struct OptionalContentFilter<'a> {
    /// Group visibility the filter applies.
    state: &'a OptionalContentState,
    /// Number of open marked-content sequences.
    depth: usize,
    /// Depth of the outermost open sequence that hides its content.
    hidden_from: Option<usize>,
    /// Number of open sequences that belong to the streams around the current one; an
    /// `EMC` in the current stream cannot close them.
    floor: usize,
}

/// The marked-content nesting of the stream that drew a nested content stream, restored
/// when that nested stream ends.
pub(crate) struct MarkedContentScope {
    /// Number of sequences open when the nested stream started.
    depth: usize,
    /// The floor of the stream that drew the nested stream.
    floor: usize,
}

impl<'a> OptionalContentFilter<'a> {
    /// Creates a filter for `state`.
    ///
    /// Content can be hidden even when every group is on, by an `/AnyOff` or `/AllOff`
    /// policy or a `/Not` visibility expression, so every state is filtered.
    pub(crate) fn new(state: &'a OptionalContentState) -> Self {
        Self {
            state,
            depth: 0,
            hidden_from: None,
            floor: 0,
        }
    }

    /// Returns a filter over the same state with no open sequences, for a nested canvas.
    pub(crate) fn restarted(&self) -> Self {
        Self::new(self.state)
    }

    /// Opens a marked-content sequence tagged `tag`.
    ///
    /// `content` names the optional content an `OC` sequence belongs to; it is only
    /// consulted while nothing is hidden yet.
    pub(crate) fn begin<'c>(
        &mut self,
        tag: &[u8],
        content: impl FnOnce() -> Option<&'c OptionalContentMembership>,
    ) {
        self.depth = self.depth.saturating_add(1);
        if self.hidden_from.is_none()
            && tag == b"OC"
            && content().is_some_and(|content| !self.state.is_visible(content))
        {
            self.hidden_from = Some(self.depth);
        }
    }

    /// Closes the innermost open sequence; an unbalanced close, including one that would
    /// close a sequence opened by an enclosing stream, is ignored.
    pub(crate) fn end(&mut self) {
        if self.depth <= self.floor {
            return;
        }
        if self.hidden_from == Some(self.depth) {
            self.hidden_from = None;
        }
        self.depth = self.depth.saturating_sub(1);
    }

    /// Returns whether an open sequence hides the content being drawn.
    pub(crate) fn is_hidden(&self) -> bool {
        self.hidden_from.is_some()
    }

    /// Starts a nested content stream, whose `EMC` operators cannot close the sequences
    /// open now.
    pub(crate) fn enter_stream(&mut self) -> MarkedContentScope {
        let scope = MarkedContentScope {
            depth: self.depth,
            floor: self.floor,
        };
        self.floor = self.depth;
        scope
    }

    /// Ends the nested content stream started by [`Self::enter_stream`], closing the
    /// sequences it left open, since marked-content sequences cannot span streams.
    pub(crate) fn exit_stream(&mut self, scope: MarkedContentScope) {
        if self
            .hidden_from
            .is_some_and(|hidden_from| hidden_from > scope.depth)
        {
            self.hidden_from = None;
        }
        self.depth = self.depth.min(scope.depth);
        self.floor = scope.floor;
    }
}

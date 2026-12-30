//! Optional content groups: the catalog's `/OCProperties`, the `/OCG` and `/OCMD`
//! references that make page content and annotations conditional, and the runtime
//! visibility state that decides whether they are shown. The layers of new documents are
//! declared through [`LayerList`].

mod decode;
mod encode;
/// Errors decoding optional content declarations.
pub mod error;
/// A layer of a new document.
pub mod layer;
/// The layers of a new document and their declaration in the catalog.
pub mod layer_list;
/// Optional content group state operations of `SetOCGState` actions.
pub mod ocg_state;
/// Optional content group visibility applied to page content and annotations.
pub mod optional_content;
/// `/VE` visibility expressions of optional content membership dictionaries.
pub mod visibility_expression;

pub use error::OptionalContentError;
pub use layer::Layer;
pub use layer_list::{LayerList, LayerProperties, PrintStates};
pub use ocg_state::{OcgOperation, OcgState, OcgStateChange, OcgTarget};
pub use optional_content::{
    OptionalContentBaseState, OptionalContentConfiguration, OptionalContentGroup,
    OptionalContentGroupId, OptionalContentMembership, OptionalContentPolicy,
    OptionalContentProperties, OptionalContentState,
};
pub use visibility_expression::VisibilityExpression;

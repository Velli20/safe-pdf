//! What the pixels of a scanned page tell.
//!
//! [`Skew`] finds out how far the paper was turned in the scanner, so that the page can be
//! straightened. This crate only reads pixels that the caller drew. It does not recognize text.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod edge_points;
mod ink;
mod skew;

pub use skew::Skew;

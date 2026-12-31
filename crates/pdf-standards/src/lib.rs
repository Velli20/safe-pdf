//! Checks of documents against archival and accessibility standards: PDF/A and PDF/UA.
//!
//! A [`ConformanceSubject`] is a document that is about to be written. Checking it against the
//! [`Conformance`]s it is to be saved as lists every [`ConformanceIssue`] found. Its objects are
//! checked as they will be written, so nothing depends on how they were made.
//!
//! The checks only read. Writing what a standard requires, such as metadata and output intents,
//! is the work of `pdf-writer`.
//!
//! # Structure
//!
//! ```text
//! ConformanceSubject -> font_rules
//!                    -> object_rules -> action_rules, content_rules, output_profiles
//!                    -> annotation_rules -> tagged_annotation_rules
//!                    -> structure_rules
//! ```
//!
//! Each adds what it finds to the report of one standard.
#![deny(missing_docs)]
#![warn(unreachable_pub)]

mod action_rules;
mod annotation_rules;
mod conformance;
mod conformance_subject;
mod content_rules;
mod font_rules;
mod object_rules;
mod output_profiles;
mod report;
mod structure_rules;
mod tagged_annotation_rules;

pub use conformance::{Conformance, ConformanceIssue, ConformanceViolation};
pub use conformance_subject::ConformanceSubject;

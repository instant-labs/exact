//! The shipped `host/web-js/src/reads.rs` and `runner/src/instance/deps_core.rs`,
//! compiled on their own with zero crate dependencies so Charon and Aeneas can
//! extract both pure passes directly to Lean (`semantics/Contract/WebExtractSpec.lean`).
#![allow(missing_docs, rustdoc::broken_intra_doc_links)]

#[path = "../../../host/web-js/src/reads.rs"]
pub mod reads;

#[path = "../../../runner/src/instance/deps_core.rs"]
pub mod deps_core;

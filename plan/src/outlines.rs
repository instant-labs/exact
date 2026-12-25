//! The Contract `fn` bodies that a plan holds expanded at several calls.
use alloc::{boxed::Box, vec::Vec};

/// One `fn`, compiled with its parameters as the first locals.
#[derive(Debug, Clone)]
pub struct Outline {
    /// For each parameter, whether its type is an option.
    pub options: Box<[bool]>,
    /// Its code, in the ids of the plan that holds it.
    pub body: Box<[u8]>,
}

/// A hint for a printer that can write a body once and call it. The plan runs the same without
/// it, so the wire leaves it out and two plans that differ only here are equal.
#[derive(Debug, Clone, Default)]
pub struct Outlines(pub Vec<Outline>);

impl PartialEq for Outlines {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

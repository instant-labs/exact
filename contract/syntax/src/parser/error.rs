use super::Related;
use crate::lexer::LexError;
use crate::Span;

/// A parse failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    /// Stable id.
    pub id: &'static str,
    /// What went wrong.
    pub message: String,
    /// Where.
    pub span: Span,
    /// Other declarations or bindings involved in this rejection.
    pub related: Vec<Related>,
}

impl SyntaxError {
    /// A syntax refusal with no related locations.
    pub fn new(id: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self {
            id,
            message: message.into(),
            span,
            related: Vec::new(),
        }
    }
}

impl From<LexError> for SyntaxError {
    fn from(e: LexError) -> Self {
        SyntaxError::new(e.id, e.message, e.span)
    }
}

impl std::fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} [{}] {}", self.span, self.id, self.message)?;
        for related in &self.related {
            write!(f, "\n  {}: {}", related.span, related.note)?;
        }
        Ok(())
    }
}

/// At most this many refusals from one file's lexing or parsing.
pub const MAX_REFUSALS: usize = 20;

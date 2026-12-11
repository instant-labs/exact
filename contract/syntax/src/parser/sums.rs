//! `enum Name` with its variants, and the `case Variant(x)` arms of a
//! `match` on one ([`crate::sums`]).
//!
//! A `match` on an enum is parsed as a chain of option matches, one an arm,
//! whose subjects are the match's subject ascribed the arm's variant
//! (`Expr::Typed` spanning the `match` word): no later pass sees the chain,
//! since [`crate::sums::elaborate`] writes it out before checking, and the
//! loader renames each variant as the type it is.

use super::*;
pub(crate) use crate::sums::{chain, Arm};

/// Whether `word` names a variant where a `case` reads one: capitalized.
pub(crate) fn variant_word(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_uppercase())
}

impl Parser {
    /// `enum Name`, then each variant on its own line with its fields
    /// indented under it (`sum_ahead` has seen the first). The enum and each
    /// variant are a shape to the loader, which scopes them as it does any
    /// shape.
    pub(super) fn sum_decl(&mut self, file: &mut File) -> R<()> {
        let span = self.expect_word("enum")?;
        let name = self.named_ident(span)?;
        if !variant_word(&name) {
            return Err(SyntaxError {
                id: "syntax-enum-name",
                message: format!(
                    "an enum's name is capitalized, as a shape's is: `enum {}`",
                    capitalized(&name)
                ),
                span,
                related: Vec::new(),
            });
        }
        self.newline()?;
        let variants = self.block(|p| {
            let (name, span) = p.ident()?;
            if !variant_word(&name) {
                return Err(SyntaxError {
                    id: "syntax-variant-name",
                    message: format!(
                        "a variant's name is capitalized, so a `case` and a construction read it apart from a value: `{}`; a named enum's members are quoted strings, `\"{name}\"`",
                        capitalized(&name)
                    ),
                    span,
                    related: Vec::new(),
                });
            }
            if p.at_punct("(") {
                return p.err(
                    "syntax-variant-fields",
                    format!("a variant's fields go on the lines under it, as a shape's do: `{name}` then `  field: type`"),
                );
            }
            p.newline()?;
            let fields = p.field_block("variant field")?;
            Ok(Variant {
                declared: name.clone(),
                name,
                fields,
                span,
            })
        })?;
        for (index, variant) in variants.iter().enumerate() {
            if let Some(first) = variants[..index]
                .iter()
                .find(|prior| prior.name == variant.name)
            {
                return duplicate("variant", &variant.name, variant.span, first.span);
            }
        }
        file.shapes.push(ShapeDecl {
            name: name.clone(),
            fields: Vec::new(),
            span,
        });
        for variant in &variants {
            file.shapes.push(ShapeDecl {
                name: variant.name.clone(),
                fields: variant.fields.clone(),
                span: variant.span,
            });
        }
        file.sums.push(SumDecl {
            name,
            variants,
            span,
            elaborated: false,
        });
        Ok(())
    }

    /// Whether the `enum Name` ahead declares variants, its first member a name: a named enum's members are quoted
    /// strings (`enum_decl`, #2290).
    pub(super) fn sum_ahead(&self) -> bool {
        let mut at = self.tokens[self.pos..].iter().map(|t| &t.kind).skip(2);
        matches!(at.next(), Some(TokenKind::Newline))
            && matches!(at.next(), Some(TokenKind::Indent))
            && matches!(
                at.find(|k| !matches!(k, TokenKind::Newline)),
                Some(TokenKind::Ident(_))
            )
    }

    /// Whether a block `match`'s indented arms ahead name variants: its
    /// first `case` is a capitalized name, not `some` or `none`.
    pub(super) fn enum_arms_ahead(&self) -> bool {
        let at = |k: usize| self.tokens.get(self.pos + k).map(|t| &t.kind);
        matches!(at(0), Some(TokenKind::Indent))
            && matches!(at(1), Some(TokenKind::Ident(w)) if w == "case")
            && matches!(at(2), Some(TokenKind::Ident(w)) if variant_word(w))
    }

    /// After `case`: a variant and its optional binding, `Loading(l)` or
    /// `Local`.
    pub(super) fn variant_case(&mut self, owner: Span) -> R<(String, Option<String>, Span)> {
        let (variant, span) = self.ident()?;
        let binding = if self.eat_punct("(") {
            let var = self.named_ident(owner)?;
            self.expect_punct(")")?;
            Some(var)
        } else {
            None
        };
        Ok((variant, binding, span))
    }

    /// An arm's `case` word where an enum's arms are expected: a variant,
    /// never `some`, `none` or a value.
    pub(super) fn enum_arm_case(&mut self, owner: Span) -> R<(String, Option<String>, Span)> {
        self.expect_word("case")?;
        match self.peek_kind() {
            TokenKind::Ident(w) if variant_word(w) => self.variant_case(owner),
            other => self.err(
                "syntax-expected",
                format!(
                    "an enum's `match` names its variants, found {}: each `case` is a variant, `case Loading(l)` or `case Local`; an option's `match` takes `case some(x)` and `case none`",
                    describe(other)
                ),
            ),
        }
    }
}

fn capitalized(name: &str) -> String {
    let mut chars = name.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

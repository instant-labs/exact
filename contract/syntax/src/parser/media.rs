//! Authored CSS media query blocks (`@media (min-width: 900px)`,
//! `@media (hover: hover)`, `@media (pointer: coarse)`,
//! `@media (prefers-reduced-motion: reduce)`, LLP 1048.003 D3):
//! indented blocks of literal CSS style rows (and optional `:hover`,
//! `:focus-visible`, `:active` blocks) inside a `style` declaration or under a
//! view node.

use super::*;
use crate::media::{
    media_attr, media_condition, media_of, MediaQuery, WidthBound, MEDIA_FEAT_ANY_POINTER_COARSE,
    MEDIA_FEAT_ANY_POINTER_FINE, MEDIA_FEAT_ANY_POINTER_NONE, MEDIA_HOVER_HOVER, MEDIA_HOVER_NONE,
    MEDIA_POINTER_COARSE, MEDIA_POINTER_FINE, MEDIA_POINTER_NONE,
    MEDIA_REDUCED_MOTION_NO_PREFERENCE, MEDIA_REDUCED_MOTION_REDUCE,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum CmpOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
}

impl Parser {
    /// Whether the line starts a media query block (`@media`).
    pub(super) fn at_media(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Punct("@media"))
    }

    /// Parse `@media <query>` and its indented block of literal style rows
    /// (plus optional `:hover` / `:focus-visible` / `:active` blocks), adding
    /// them to `attrs`.
    pub(super) fn media_part(&mut self, owner: &str, attrs: &mut Vec<Attr>) -> R<()> {
        let start = self.next().span;
        let query = self.media_query(start)?;
        let end = self.tokens[self.pos.saturating_sub(1)].span;
        let span = Span {
            end_col: end.end_col,
            ..start
        };
        let canonical = query.to_css();
        if attrs
            .iter()
            .any(|a| media_of(&a.name).is_some_and(|(q, _)| media_condition(q) == canonical))
        {
            return Err(SyntaxError {
                id: "syntax-media",
                message: format!(
                    "a second `@media {canonical}` in {owner}: write its rows in one block"
                ),
                span,
                related: Vec::new(),
            });
        }
        if matches!(self.peek_kind(), TokenKind::Punct("{")) {
            return self.err(
                "syntax-media",
                "`@media` uses an indented block in Contract, not `{ ... }`: indent its `attr=literal` rows on the lines below",
            );
        }
        self.newline()?;
        let within = format!("{owner} @media {canonical}");
        let mut declared: Vec<(Option<String>, Attr)> = Vec::new();
        let mut seen_states: Vec<String> = Vec::new();
        self.block(|p| {
            if p.at_state() {
                p.media_state_block(&within, &mut seen_states, &mut declared)?;
                return Ok(());
            }
            if p.at_media()
                || p.at_part()
                || (matches!(p.peek_kind(), TokenKind::Ident(_)) && !p.at_continuation())
            {
                return p.err(
                    "syntax-media",
                    "`@media` holds `attr=literal` style rows or `:hover` / `:focus-visible` / `:active` blocks only, never nested `@media` or child elements",
                );
            }
            for a in p.literal_line(&within)? {
                declared.push((None, a));
            }
            Ok(())
        })?;
        if declared.is_empty() {
            return Err(SyntaxError {
                id: "syntax-empty-block",
                message: format!(
                    "`@media {canonical}` needs its style rows indented under it: `flex-direction=\"row\"`"
                ),
                span, related: Vec::new() });
        }
        for (state_opt, a) in declared {
            let key = match &state_opt {
                Some(st) => format!("{canonical} {st}"),
                None => canonical.clone(),
            };
            let name = media_attr(&key, &a.name);
            if attrs.iter().any(|b| b.name == name) {
                let where_in = match &state_opt {
                    Some(st) => format!("`{st}` in `@media {canonical}`"),
                    None => format!("`@media {canonical}`"),
                };
                return Err(SyntaxError {
                    id: "syntax-duplicate-attr",
                    message: format!("`{}` appears twice in {where_in} of {owner}", a.name),
                    span: a.span,
                    related: Vec::new(),
                });
            }
            attrs.push(Attr { name, ..a });
        }
        Ok(())
    }

    fn media_state_block(
        &mut self,
        owner: &str,
        seen_states: &mut Vec<String>,
        declared: &mut Vec<(Option<String>, Attr)>,
    ) -> R<()> {
        let colon = self.next().span;
        let at = self.next();
        let TokenKind::Ident(name) = at.kind.clone() else {
            unreachable!("at_state saw a name");
        };
        let span = Span {
            end_col: at.span.end_col,
            ..colon
        };
        let state = format!(":{name}");
        if MediaQuery::state_from_name(&name).is_none() {
            return Err(SyntaxError {
                id: "syntax-media",
                message: format!(
                    "`{state}` is not supported inside `@media`: `@media` admits `:hover`, `:focus-visible`, and `:active` state blocks only"
                ),
                span,
                related: Vec::new(),
            });
        }
        if matches!(self.peek_kind(), TokenKind::Punct(":")) {
            return Err(SyntaxError {
                id: "syntax-media",
                message: format!(
                    "`{state}` stands alone inside `@media`: a state block names one state, never a combination"
                ),
                span,
                related: Vec::new(),
            });
        }
        if seen_states.iter().any(|s| s == &name) {
            return Err(SyntaxError {
                id: "syntax-media",
                message: format!("a second `{state}` in {owner}: write its rows in one block"),
                span,
                related: Vec::new(),
            });
        }
        seen_states.push(name);
        self.newline()?;
        let within = format!("{owner} {state}");
        let mut rows = Vec::new();
        self.block(|p| {
            if p.at_media()
                || p.at_state()
                || p.at_part()
                || (matches!(p.peek_kind(), TokenKind::Ident(_)) && !p.at_continuation())
            {
                return p.err(
                    "syntax-media",
                    format!(
                        "`{state}` inside `@media` holds `attr=literal` style rows only, never nested blocks or child elements"
                    ),
                );
            }
            rows.extend(p.literal_line(&within)?);
            Ok(())
        })?;
        if rows.is_empty() {
            return Err(SyntaxError {
                id: "syntax-empty-block",
                message: format!(
                    "`{state}` inside `@media` needs its style rows indented under it: `background-color=\"#222222\"`"
                ),
                span,
                related: Vec::new(),
            });
        }
        for a in rows {
            declared.push((Some(state.clone()), a));
        }
        Ok(())
    }

    fn media_query(&mut self, start: Span) -> R<MediaQuery> {
        let mut q = MediaQuery::empty();
        let mut contradictory = false;
        if matches!(self.peek_kind(), TokenKind::Ident(w) if w == "only" || w == "screen" || w == "print" || w == "all")
        {
            let w = match self.peek_kind() {
                TokenKind::Ident(w) => w.clone(),
                _ => unreachable!(),
            };
            return self.err(
                "syntax-media",
                format!(
                    "`@media {w}` is not supported: `@media` takes feature clauses in parentheses, such as `@media (min-width: 900px)` or `@media (hover: hover)`"
                ),
            );
        }
        self.media_clause(&mut q, &mut contradictory)?;
        loop {
            match self.peek_kind() {
                TokenKind::Ident(w) if w == "and" => {
                    self.next();
                    self.media_clause(&mut q, &mut contradictory)?;
                }
                TokenKind::Ident(w) if w == "or" => {
                    return self.err(
                        "syntax-media",
                        "`or` is not supported in `@media`; write separate `@media` blocks instead",
                    );
                }
                TokenKind::Punct(",") => {
                    return self.err(
                        "syntax-media",
                        "comma-separated `@media` lists are not supported; write separate `@media` blocks instead",
                    );
                }
                _ => break,
            }
        }
        if contradictory || !q.is_valid() {
            return Err(SyntaxError {
                id: "syntax-media",
                message: "`@media` clauses are contradictory and can never match".into(),
                span: start,
                related: Vec::new(),
            });
        }
        Ok(q)
    }

    fn media_clause(&mut self, q: &mut MediaQuery, contradictory: &mut bool) -> R<()> {
        if matches!(self.peek_kind(), TokenKind::Ident(w) if w == "not") {
            let not_span = self.next().span;
            return self.negated_media_clause(q, contradictory, not_span);
        }
        if !self.at_punct("(") {
            return self.err(
                "syntax-media",
                format!(
                    "expected a media clause like `(min-width: 900px)`, `(hover: hover)`, or `not (pointer: fine)`, found {}",
                    describe(self.peek_kind())
                ),
            );
        }
        self.next();
        if matches!(self.peek_kind(), TokenKind::Ident(w) if w == "not") {
            let not_span = self.next().span;
            self.negated_media_clause(q, contradictory, not_span)?;
            return self.expect_media_rparen();
        }
        match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                let name_span = self.next().span;
                match name.as_str() {
                    "min-width" | "max-width" => {
                        self.expect_media_colon(&name, "900px")?;
                        let px = self.media_px()?;
                        let bound = WidthBound {
                            px,
                            inclusive: true,
                        };
                        if name == "min-width" {
                            q.tighten_min(bound);
                        } else {
                            q.tighten_max(bound);
                        }
                    }
                    "width" => {
                        if self.at_punct(":") {
                            self.next();
                            let px = self.media_px()?;
                            q.tighten_min(WidthBound {
                                px,
                                inclusive: true,
                            });
                            q.tighten_max(WidthBound {
                                px,
                                inclusive: true,
                            });
                        } else if let Some(op) = self.media_cmp_op() {
                            let px = self.media_px()?;
                            apply_width_cmp(q, op, px);
                        } else {
                            return self.err(
                                "syntax-media",
                                "expected `:`, `<`, `<=`, `>`, `>=`, or `=` after `width`, as `(width >= 900px)`",
                            );
                        }
                    }
                    "hover" => {
                        self.expect_media_colon(&name, "hover")?;
                        let val = self.media_keyword(&name, &["hover", "none"])?;
                        let ok = match val.as_str() {
                            "hover" => q.set_hover(MEDIA_HOVER_HOVER),
                            "none" => q.set_hover(MEDIA_HOVER_NONE),
                            _ => unreachable!(),
                        };
                        if !ok {
                            *contradictory = true;
                        }
                    }
                    "pointer" => {
                        self.expect_media_colon(&name, "fine")?;
                        let val = self.media_keyword(&name, &["fine", "coarse", "none"])?;
                        let ok = match val.as_str() {
                            "fine" => q.set_pointer(MEDIA_POINTER_FINE),
                            "coarse" => q.set_pointer(MEDIA_POINTER_COARSE),
                            "none" => q.set_pointer(MEDIA_POINTER_NONE),
                            _ => unreachable!(),
                        };
                        if !ok {
                            *contradictory = true;
                        }
                    }
                    "any-hover" => {
                        self.expect_media_colon(&name, "hover")?;
                        let val = self.media_keyword(&name, &["hover", "none"])?;
                        let ok = match val.as_str() {
                            "hover" => q.set_any_hover(MEDIA_HOVER_HOVER),
                            "none" => q.set_any_hover(MEDIA_HOVER_NONE),
                            _ => unreachable!(),
                        };
                        if !ok {
                            *contradictory = true;
                        }
                    }
                    "any-pointer" => {
                        self.expect_media_colon(&name, "fine")?;
                        let val = self.media_keyword(&name, &["fine", "coarse", "none"])?;
                        let ok = match val.as_str() {
                            "fine" => q.set_any_pointer(MEDIA_FEAT_ANY_POINTER_FINE),
                            "coarse" => q.set_any_pointer(MEDIA_FEAT_ANY_POINTER_COARSE),
                            "none" => q.set_any_pointer(MEDIA_FEAT_ANY_POINTER_NONE),
                            _ => unreachable!(),
                        };
                        if !ok {
                            *contradictory = true;
                        }
                    }
                    "prefers-reduced-motion" => {
                        self.expect_media_colon(&name, "reduce")?;
                        let val = self.media_keyword(&name, &["reduce", "no-preference"])?;
                        let ok = match val.as_str() {
                            "reduce" => q.set_reduced_motion(MEDIA_REDUCED_MOTION_REDUCE),
                            "no-preference" => {
                                q.set_reduced_motion(MEDIA_REDUCED_MOTION_NO_PREFERENCE)
                            }
                            _ => unreachable!(),
                        };
                        if !ok {
                            *contradictory = true;
                        }
                    }
                    "prefers-color-scheme" => {
                        return Err(SyntaxError {
                            id: "syntax-media",
                            message: "`@media (prefers-color-scheme: ...)` is not supported: use `light-dark(light, dark)` or `theme` tokens instead".into(),
                            span: name_span, related: Vec::new() });
                    }
                    "prefers-contrast" => {
                        return Err(SyntaxError {
                            id: "syntax-media",
                            message: "`@media (prefers-contrast: ...)` is not supported: write `when contrast=more:` on tokens in `app.forma`, or read `exactViewport().preferences.contrast` for behavior".into(),
                            span: name_span, related: Vec::new() });
                    }
                    "prefers-reduced-transparency" => {
                        return Err(SyntaxError {
                            id: "syntax-media",
                            message: "`@media (prefers-reduced-transparency: ...)` is not supported: read `exactViewport()` for preference-driven behavior".into(),
                            span: name_span,
                            related: Vec::new(),
                        });
                    }
                    _ => {
                        return Err(SyntaxError {
                            id: "syntax-media",
                            message: format!(
                                "`{name}` is not a supported `@media` feature: `@media` supports `min-width`, `max-width`, `width`, `hover`, `pointer`, `any-hover`, `any-pointer`, and `prefers-reduced-motion`"
                            ),
                            span: name_span, related: Vec::new() });
                    }
                }
            }
            TokenKind::Number(_) | TokenKind::Punct("-") => {
                // Range with length on the left: `(600px <= width)` or `(600px <= width < 1200px)`.
                let left = self.media_px()?;
                let Some(op1) = self.media_cmp_op() else {
                    return self.err(
                        "syntax-media",
                        "expected `<`, `<=`, `>`, `>=`, or `=` before `width`, as `(600px <= width < 1200px)`",
                    );
                };
                match self.peek_kind().clone() {
                    TokenKind::Ident(w) if w == "width" => {
                        self.next();
                    }
                    other => {
                        return self.err(
                            "syntax-media",
                            format!(
                                "expected `width` in range media query, found {}",
                                describe(&other)
                            ),
                        );
                    }
                }
                apply_width_cmp(q, flip_cmp(op1), left);
                if let Some(op2) = self.media_cmp_op() {
                    // CSS Media Queries Level 4: chained range operators must point in the same direction.
                    let same_dir = matches!(
                        (op1, op2),
                        (CmpOp::Lt | CmpOp::Le, CmpOp::Lt | CmpOp::Le)
                            | (CmpOp::Gt | CmpOp::Ge, CmpOp::Gt | CmpOp::Ge)
                    );
                    if !same_dir {
                        return self.err(
                            "syntax-media",
                            "chained width range operators must point in the same direction, as `(600px <= width < 1200px)`",
                        );
                    }
                    let right = self.media_px()?;
                    apply_width_cmp(q, op2, right);
                }
            }
            other => {
                return self.err(
                    "syntax-media",
                    format!(
                        "expected a `@media` feature (`min-width`, `max-width`, `width`, `hover`, `pointer`, `any-hover`, `any-pointer`, or `prefers-reduced-motion`) inside `@media (...)`, found {}",
                        describe(&other)
                    ),
                );
            }
        }
        self.expect_media_rparen()
    }

    fn negated_media_clause(
        &mut self,
        q: &mut MediaQuery,
        contradictory: &mut bool,
        not_span: Span,
    ) -> R<()> {
        if !self.at_punct("(") {
            return Err(SyntaxError {
                id: "syntax-media",
                message: "`not` in `@media` supports `not (pointer: fine)` and `not (pointer: coarse)` only".into(),
                span: not_span,
                related: Vec::new(),
            });
        }
        self.next();
        let TokenKind::Ident(name) = self.peek_kind().clone() else {
            return self.err(
                "syntax-media",
                "expected `(pointer: fine)` or `(pointer: coarse)` after `not` in `@media`",
            );
        };
        let name_span = self.next().span;
        if name != "pointer" {
            let hint = match name.as_str() {
                "hover" => " (write `(hover: none)` or `(hover: hover)` instead)",
                "any-hover" => " (write `(any-hover: none)` or `(any-hover: hover)` instead)",
                "prefers-reduced-motion" => {
                    " (write `(prefers-reduced-motion: no-preference)` or `(prefers-reduced-motion: reduce)` instead)"
                }
                "min-width" | "max-width" | "width" => {
                    " (write an explicit range like `(width < 900px)` instead)"
                }
                _ => "",
            };
            return Err(SyntaxError {
                id: "syntax-media",
                message: format!(
                    "`not ({name}: ...)` is not supported: `not` in `@media` supports `not (pointer: fine)` and `not (pointer: coarse)` only{hint}"
                ),
                span: name_span,
                related: Vec::new(),
            });
        }
        self.expect_media_colon("pointer", "fine")?;
        let val = self.media_keyword("not (pointer: ...)", &["fine", "coarse"])?;
        let ok = match val.as_str() {
            "fine" => q.set_not_pointer(true),
            "coarse" => q.set_not_pointer(false),
            _ => unreachable!(),
        };
        if !ok {
            *contradictory = true;
        }
        self.expect_media_rparen()
    }

    fn expect_media_colon(&mut self, name: &str, example: &str) -> R<()> {
        if !self.at_punct(":") {
            return self.err(
                "syntax-media",
                format!("expected `:` after `{name}`, as `({name}: {example})`"),
            );
        }
        self.next();
        Ok(())
    }

    fn expect_media_rparen(&mut self) -> R<()> {
        if !self.at_punct(")") {
            return self.err(
                "syntax-media",
                format!(
                    "expected `)` to close `@media` clause, found {}",
                    describe(self.peek_kind())
                ),
            );
        }
        self.next();
        Ok(())
    }

    fn media_keyword(&mut self, feature: &str, allowed: &[&str]) -> R<String> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(ref val) if allowed.contains(&val.as_str()) => {
                self.next();
                Ok(val.clone())
            }
            _ => {
                let list = allowed
                    .iter()
                    .map(|v| format!("`{v}`"))
                    .collect::<Vec<_>>()
                    .join(" or ");
                Err(SyntaxError {
                    id: "syntax-media",
                    message: format!(
                        "expected {list} for `{feature}` in `@media`, found {}",
                        describe(&tok.kind)
                    ),
                    span: tok.span,
                    related: Vec::new(),
                })
            }
        }
    }

    fn media_cmp_op(&mut self) -> Option<CmpOp> {
        let op = match self.peek_kind() {
            TokenKind::Punct("<") => CmpOp::Lt,
            TokenKind::Punct("<=") => CmpOp::Le,
            TokenKind::Punct(">") => CmpOp::Gt,
            TokenKind::Punct(">=") => CmpOp::Ge,
            TokenKind::Punct("=") => CmpOp::Eq,
            _ => return None,
        };
        self.next();
        Some(op)
    }

    fn media_px(&mut self) -> R<f64> {
        if self.at_punct("-") {
            return self.err(
                "syntax-media",
                "`@media` width thresholds must be non-negative `px` lengths",
            );
        }
        let tok = self.peek().clone();
        let TokenKind::Number(n) = tok.kind else {
            return self.err(
                "syntax-media",
                format!(
                    "expected a `px` width length like `900px`, found {}",
                    describe(&tok.kind)
                ),
            );
        };
        self.next();
        if !n.is_finite() || n < 0.0 {
            return Err(SyntaxError {
                id: "syntax-media",
                message: "`@media` width thresholds must be non-negative `px` lengths".into(),
                span: tok.span,
                related: Vec::new(),
            });
        }
        match self.peek_kind() {
            TokenKind::Ident(u) if u == "px" => {
                self.next();
                Ok(n)
            }
            TokenKind::Ident(u) => {
                let u = u.clone();
                self.err(
                    "syntax-media",
                    format!(
                        "`{u}` is not supported in `@media`: width media queries take `px` lengths, such as `@media (min-width: 900px)`"
                    ),
                )
            }
            TokenKind::Punct("%") => self.err(
                "syntax-media",
                "`%` is not supported in `@media`: width media queries take `px` lengths, such as `@media (min-width: 900px)`",
            ),
            _ if n == 0.0 => Ok(0.0),
            _ => self.err(
                "syntax-media",
                format!(
                    "expected `px` after `{n}` in `@media`, such as `@media (min-width: {n}px)`"
                ),
            ),
        }
    }
}

fn flip_cmp(op: CmpOp) -> CmpOp {
    match op {
        CmpOp::Lt => CmpOp::Gt,
        CmpOp::Le => CmpOp::Ge,
        CmpOp::Gt => CmpOp::Lt,
        CmpOp::Ge => CmpOp::Le,
        CmpOp::Eq => CmpOp::Eq,
    }
}

fn apply_width_cmp(q: &mut MediaQuery, op: CmpOp, px: f64) {
    match op {
        CmpOp::Gt => q.tighten_min(WidthBound {
            px,
            inclusive: false,
        }),
        CmpOp::Ge => q.tighten_min(WidthBound {
            px,
            inclusive: true,
        }),
        CmpOp::Lt => q.tighten_max(WidthBound {
            px,
            inclusive: false,
        }),
        CmpOp::Le => q.tighten_max(WidthBound {
            px,
            inclusive: true,
        }),
        CmpOp::Eq => {
            q.tighten_min(WidthBound {
                px,
                inclusive: true,
            });
            q.tighten_max(WidthBound {
                px,
                inclusive: true,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::parse;

    #[test]
    fn parses_capability_motion_and_state_blocks_inside_media() {
        let src = r##"component App
  view
    button "Go"
      @media (min-width: 900px) and (hover: hover)
        color="#111111"
        :hover
          background-color="#222222"
        :focus-visible
          outline="2px solid #0055cc"
        :active
          opacity=0.8
      @media (min-width: 900px)
        padding=24
      @media not (pointer: fine)
        padding=16
      @media (any-pointer: coarse) and (prefers-reduced-motion: reduce)
        transition="none"
"##;
        let file = parse(src).unwrap();
        let crate::Node::Element { attrs, .. } = &file.components[0].view[0] else {
            panic!("expected button");
        };
        let names: Vec<&str> = attrs.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "@media (min-width:900px) and (hover:hover) color",
                "@media (min-width:900px) and (hover:hover) :hover background-color",
                "@media (min-width:900px) and (hover:hover) :focus-visible outline",
                "@media (min-width:900px) and (hover:hover) :active opacity",
                "@media (min-width:900px) padding",
                "@media not (pointer:fine) padding",
                "@media (any-pointer:coarse) and (prefers-reduced-motion:reduce) transition",
            ]
        );
    }

    #[test]
    fn refuses_contradictory_and_unsupported_media_clauses_and_states() {
        for bad in [
            "component App\n  view\n    box\n      @media (hover: hover) and (hover: none)\n        color=\"#000\"\n",
            "component App\n  view\n    box\n      @media (pointer: fine) and not (pointer: fine)\n        padding=8\n",
            "component App\n  view\n    box\n      @media (any-pointer: fine) and (any-pointer: none)\n        padding=8\n",
            "component App\n  view\n    box\n      @media (prefers-reduced-motion: reduce) and (prefers-reduced-motion: no-preference)\n        transition=\"none\"\n",
            "component App\n  view\n    box\n      @media not (hover: hover)\n        color=\"#000\"\n",
            "component App\n  view\n    box\n      @media (hover: hover)\n        :disabled\n          opacity=0.5\n",
        ] {
            let err = parse(bad).unwrap_err();
            assert_eq!(err.id, "syntax-media", "{bad} -> {err:?}");
        }
    }
}

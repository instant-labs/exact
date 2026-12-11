//! The view arms live in separate frames from the recursive dispatcher.

use super::*;

impl Parser {
    pub(super) fn view_range(&mut self, owner: Span, start: Span) {
        if self.view_ranges {
            self.names
                .view_ranges
                .insert(owner, (start, self.tokens[self.pos - 1].span));
        }
    }

    /// `if cond`, with `else if` and `else` as an action's (@ref LLP 1116.015 D1).
    #[inline(never)]
    pub(super) fn node_if(&mut self, span: Span) -> R<Node> {
        self.next();
        let cond = self.expr()?;
        self.view_range(span, span);
        self.newline()?;
        let then = self.required_block(span, "if", |p| p.node())?;
        let mut otherwise = Vec::new();
        if self.at_ident("else") {
            self.next();
            // `else if` is an `else` whose one node is the next `if`.
            if self.at_ident("if") || self.at_ident("when") {
                let retired = self.at_ident("when");
                let first = self.retired.len();
                otherwise = vec![self.node()?];
                if retired {
                    self.retired[first].id = "syntax-else-keyword";
                }
            } else {
                self.after_else("if")?;
                otherwise = self.required_block(span, "else", |p| p.node())?;
            }
        }
        Ok(Node::When {
            tag: 0,
            cond,
            then,
            otherwise,
            span,
        })
    }
    /// `for x in xs key=…`, or `for x, i in xs key=…` (@ref LLP 1116.015 D1).
    #[inline(never)]
    pub(super) fn node_for(&mut self, span: Span) -> R<Node> {
        self.next();
        let var = self.named_ident(span)?;
        let index = if self.at_punct(",") {
            self.next();
            Some(self.named_ident(span)?)
        } else {
            None
        };
        self.expect_word("in")?;
        let list = self.expr()?;
        // @ref LLP 1116.014 D1 — the edit, with the variable the author named. The
        // parser knows no item type, so the field is described, not named.
        if !self.at_ident("key") {
            return self.err(
                "syntax-expected",
                format!(
                    "add `key={var}.<its id field>`, a field no two items share: a `for` keeps \
                     each row's state by its key"
                ),
            );
        }
        self.expect_word("key")?;
        self.expect_punct("=")?;
        let key = self.expr()?;
        self.view_range(span, span);
        self.newline()?;
        let body = self.block(|p| p.node())?;
        Ok(Node::Each {
            tag: 0,
            var,
            index,
            list,
            key,
            body,
            span,
        })
    }

    /// The word a view line begins with, once the line is a node at all.
    #[inline(never)]
    pub(super) fn node_word(&mut self) -> R<(String, Span)> {
        if self.at_state() {
            return self.err(
                "syntax-state",
                "a state part (`:disabled`) goes under its node, before the node's children",
            );
        }
        if self.at_media() {
            return self.err(
                "syntax-media",
                "`@media` goes inside a `style` or under a view element, before the element's children",
            );
        }
        let (word, span) = match self.peek_kind().clone() {
            TokenKind::Ident(w) => (w, self.peek().span),
            other => {
                return self.err(
                    "syntax-expected-node",
                    format!("expected a view node, found {}", describe(&other)),
                )
            }
        };
        if self.at_continuation() {
            return self.err(
                "syntax-continuation-indent",
                format!(
                    "`{word}=` continues an element's attributes only on a line indented deeper than the element's; a child begins with a tag or component name"
                ),
            );
        }
        Ok((word, span))
    }

    /// A word that begins no view node, refused with the edit to make.
    #[inline(never)]
    pub(super) fn refuse_view_word(&self, word: &str) -> R<()> {
        match word {
            // @ref LLP 1035.005.000 D9 — `provide` is a component section;
            // the nested view form, whose scope was its subtree, is gone.
            "provide" => {
                let name = match self.peek2() {
                    TokenKind::Ident(name) => name.clone(),
                    _ => "name".into(),
                };
                self.err(
                    "syntax-provide-in-view",
                    format!(
                        "`provide` is a component section, not a view node: write `provide` \
                         beside `props` and `inject`, with `{name} = …` (or `{name}` alone, \
                         for the value of that name) indented under it; it reaches the \
                         component's whole view"
                    ),
                )
            }
            "else" | "case" => self.err(
                "syntax-stray-keyword",
                names::stray(word),
            ),
            "map" | "filter" if matches!(self.peek2(), TokenKind::Punct("(")) => self.err(
                "syntax-map-view",
                format!("`{word}` makes a value, not view nodes: repeat children with `for x in xs key=x.id` (LLP 1017.003)"),
            ),
            // `xs.map(x => …)` as a view line: the JSX habit, as a method call.
            _ if matches!(self.peek2(), TokenKind::Punct("."))
                && matches!(
                    self.tokens.get(self.pos + 2).map(|t| &t.kind),
                    Some(TokenKind::Ident(m)) if matches!(m.as_str(), "map" | "filter" | "forEach")
                ) =>
            {
                self.err(
                    "syntax-map-view",
                    format!("`{word}.map(…)` makes a value, not view nodes: repeat children with `for x in {word} key=x.id` (LLP 1017.003)"),
                )
            }
            _ => Ok(()),
        }
    }

    #[inline(never)]
    pub(super) fn node_match(&mut self, span: Span) -> R<Node> {
        self.next();
        let subject = self.expr()?;
        self.newline()?;
        if self.enum_arms_ahead() {
            let arms = self.block(|p| {
                let (variant, binding, case_span) = p.enum_arm_case(span)?;
                p.case_end(binding.as_deref(), "elements")?;
                let body = p.block(|q| q.node())?;
                Ok(super::sums::Arm {
                    variant,
                    binding,
                    body,
                    span: case_span,
                })
            })?;
            return Ok(super::sums::chain::<Vec<Node>>(subject, arms, span)
                .pop()
                .expect("an enum match has a case"));
        }
        let is_platform = matches!(
            &subject,
            Expr::Member(base, field, _)
                if field == "platform" && matches!(&**base, Expr::Ident(..))
        );
        if !is_platform && self.at_value_case_block() {
            let arms = self.value_match_block(false, |p| p.node())?;
            let some =
                super::value_match::block_match(span, arms, |cond, then, otherwise, span| {
                    Node::When {
                        tag: 0,
                        cond,
                        then,
                        otherwise,
                        span,
                    }
                });
            return Ok(Node::Match {
                tag: 0,
                subject: Expr::Some(Box::new(subject), span),
                some,
                none: Vec::new(),
                span,
            });
        }
        let mut cases = Vec::new();
        let mut some = None;
        let mut none = None;
        if matches!(self.peek_kind(), TokenKind::Indent) {
            self.next();
            loop {
                match self.peek_kind() {
                    TokenKind::Dedent => {
                        self.next();
                        break;
                    }
                    TokenKind::Eof => break,
                    TokenKind::Newline => {
                        self.next();
                    }
                    _ if is_platform
                        && self.at_ident("case")
                        && matches!(self.peek2(), TokenKind::Str(_)) =>
                    {
                        self.platform_match_case(&mut cases, |p| p.node())?;
                    }
                    _ => {
                        let var = self.option_match_case(span, some.is_some(), none.is_some())?;
                        let body = self.block(|p| p.node())?;
                        match var {
                            Some(var) => some = Some((var, body)),
                            None => none = Some(body),
                        }
                    }
                }
            }
        }
        self.finish_match(span, subject, cases, some, none)
    }

    /// The header of an option `match`'s `case some(x)` or `case none`: the
    /// bound name, if any, once the arm is not a second of its kind.
    #[inline(never)]
    fn option_match_case(&mut self, span: Span, some: bool, none: bool) -> R<Option<String>> {
        let (var, case_span) = self.match_case_header(span)?;
        let (taken, arm) = match var {
            Some(_) => (some, "some"),
            None => (none, "none"),
        };
        if taken {
            return duplicate("match arm", arm, case_span, span);
        }
        Ok(var)
    }

    #[inline(never)]
    fn finish_match(
        &mut self,
        span: Span,
        subject: Expr,
        cases: Vec<(String, Span, Vec<Node>)>,
        some: Option<(String, Vec<Node>)>,
        none: Option<Vec<Node>>,
    ) -> R<Node> {
        if !cases.is_empty() {
            return self.finish_platform_match(
                span,
                subject,
                cases,
                some.is_some() || none.is_some(),
            );
        }
        let some = some.ok_or_else(|| SyntaxError {
            id: "contract-match-arms",
            message: "`match` needs `case some(x)`".into(),
            span,
            related: vec![],
        })?;
        let none = none.ok_or_else(|| SyntaxError {
            id: "contract-match-arms",
            message: "`match` needs `case none`".into(),
            span,
            related: vec![],
        })?;
        Ok(Node::Match {
            tag: 0,
            subject,
            some,
            none,
            span,
        })
    }

    /// Platform-match arm parsing lives outside `node_match` so nested option
    /// `match`es do not pay for its locals in unoptimized debug frames.
    #[inline(never)]
    fn platform_match_case<T>(
        &mut self,
        cases: &mut Vec<(String, Span, Vec<T>)>,
        parse: impl FnMut(&mut Self) -> R<T>,
    ) -> R<()> {
        let case = self.next().span;
        let TokenKind::Str(host) = self.next().kind else {
            unreachable!()
        };
        if !crate::MODULE_PLATFORMS.contains(&host.as_str()) {
            return Err(SyntaxError {
                id: "contract-match-platform",
                message: format!("unknown platform {host:?}"),
                span: case,
                related: vec![],
            });
        }
        if let Some((_, first, _)) = cases.iter().find(|(name, _, _)| *name == host) {
            return duplicate("platform case", &host, case, *first);
        }
        self.view_range(case, case);
        self.newline()?;
        // Later cases lower to nested else-if nodes.
        self.view_depth += cases.len();
        let body = self.required_block(case, "case", parse);
        self.view_depth -= cases.len();
        cases.push((host, case, body?));
        Ok(())
    }

    #[inline(never)]
    fn finish_platform_match(
        &mut self,
        span: Span,
        subject: Expr,
        cases: Vec<(String, Span, Vec<Node>)>,
        has_option_arms: bool,
    ) -> R<Node> {
        let Expr::Member(base, _, _) = &subject else {
            unreachable!()
        };
        let Expr::Ident(platform, _) = &**base else {
            unreachable!()
        };
        self.platform_matches.push((platform.clone(), span));
        if has_option_arms {
            return Err(SyntaxError {
                id: "contract-match-platform",
                message: "a platform match takes only quoted platform cases".into(),
                span,
                related: vec![],
            });
        }
        let mut otherwise = vec![];
        for (host, case, then) in cases.into_iter().rev() {
            otherwise = vec![Node::When {
                tag: 0,
                cond: Expr::Binary(
                    BinOp::Eq,
                    subject.clone().into(),
                    Expr::Str(host, case).into(),
                    case,
                ),
                then,
                otherwise,
                span: case,
            }];
        }
        Ok(otherwise.pop().unwrap())
    }

    #[inline(never)]
    fn match_case_header(&mut self, span: Span) -> R<(Option<String>, Span)> {
        let case_span = self.expect_word("case")?;
        if self.at_ident("some") {
            self.next();
            self.expect_punct("(")?;
            let var = self.named_ident(span)?;
            self.expect_punct(")")?;
            self.case_end(Some(&var), "elements")?;
            Ok((Some(var), case_span))
        } else {
            self.case_word("none")?;
            self.case_end(None, "elements")?;
            Ok((None, case_span))
        }
    }

    /// The end of a block `match`'s `case some(var)` or `case none` line,
    /// whose arm (`what` it holds) is the indented lines under it. `=>` is
    /// the inline `match`'s, so it is named with the form to write.
    pub(super) fn case_end(&mut self, var: Option<&str>, what: &str) -> R<()> {
        if !self.at_punct("=>") {
            return self.newline();
        }
        let case = var.map_or("case none".to_string(), |v| format!("case some({v})"));
        let inline = if what == "statements" {
            "`x = match subject { case some(v) => v, case none => 0 }`"
        } else {
            "`text (match subject { case some(v) => v, case none => \"\" })`"
        };
        self.err(
            "syntax-case-arrow",
            format!(
                "a block `match` takes no `=>`: end the line at `{case}` and write its {what} on \
                 the indented lines under it; `=>` is the inline `match`'s, which is a value: {inline}"
            ),
        )
    }
    #[inline(never)]
    pub(super) fn node_use(&mut self, word: String, span: Span) -> R<Node> {
        self.next();
        self.expect_punct("(")?;
        let args = self.named_args()?;
        self.newline()?;
        let children = self.block(|p| p.node())?;
        Ok(Node::Use {
            name: word,
            args,
            children,
            span,
        })
    }
    #[inline(never)]
    pub(super) fn node_element(&mut self, word: String, span: Span) -> R<Node> {
        self.next();
        let mut positional = Vec::new();
        let mut attrs = Vec::new();
        self.attr_line(&mut positional, &mut attrs, false)?;
        self.newline()?;
        let mut children = Vec::new();
        if matches!(self.peek_kind(), TokenKind::Indent) {
            self.next();
            // The attribute list may continue on deeper lines that
            // begin with `name=`; a child never does (LLP 1035.005 D1).
            // So may a part's block, `::placeholder` (parts.rs).
            // And a state part's, `:disabled` (states.rs).
            while self.at_continuation() || self.at_part() || self.at_state() || self.at_media() {
                if self.at_part() {
                    self.part(&format!("`{word}`"), false, &mut attrs)?;
                    continue;
                }
                if self.at_state() {
                    self.state_part(&format!("`{word}`"), false, &mut attrs)?;
                    continue;
                }
                if self.at_media() {
                    self.media_part(&format!("`{word}`"), &mut attrs)?;
                    continue;
                }
                self.attr_line(&mut positional, &mut attrs, true)?;
                self.newline()?;
            }
            children = self.block_rest(|p| p.node())?;
        }
        // A label on a container is its first text child on every host
        // (LLP 1017.001 for buttons).
        if matches!(word.as_str(), "button" | "blockquote" | "li") && positional.len() == 1 {
            if self.view_depth >= crate::MAX_SITE_DEPTH {
                return self.err(
                    "syntax-view-depth",
                    format!(
                        "views nest {} sites deep, over the limit of {}",
                        self.view_depth + 1,
                        crate::MAX_SITE_DEPTH
                    ),
                );
            }
            children.insert(
                0,
                Node::Element {
                    tag: "text".into(),
                    positional: vec![positional.remove(0)],
                    attrs: Vec::new(),
                    children: Vec::new(),
                    span,
                    instance: 0,
                    place: None,
                    panel: None,
                },
            );
        }
        let tag = heading(word, span, &mut attrs)?;
        Ok(Node::Element {
            tag,
            positional,
            attrs,
            children,
            span,
            instance: 0,
            place: None,
            panel: None,
        })
    }
}

/// LLP 1116.017 D1: HTML's heading elements are headings, the level in the
/// name; every host then sees the one form, `text role="heading"`. Apart from
/// `node_element`, whose frame every nested view node costs.
#[inline(never)]
fn heading(word: String, span: Span, attrs: &mut Vec<Attr>) -> R<String> {
    let level = match word.as_str() {
        "h1" => 1.0,
        "h2" => 2.0,
        "h3" => 3.0,
        "h4" => 4.0,
        "h5" => 5.0,
        "h6" => 6.0,
        _ => return Ok(word),
    };
    if let Some(a) = attrs
        .iter()
        .find(|a| matches!(a.name.as_str(), "role" | "aria-level"))
    {
        return Err(SyntaxError {
            id: "syntax-heading-level",
            message: format!(
                "an `{word}` is a heading of level {level}: drop its `{}`, or write `text … role=\"heading\" aria-level=…` for a level the app computes",
                a.name
            ),
            span: a.span, related: vec![] });
    }
    for (name, value) in [
        ("role", Expr::Str("heading".into(), span)),
        ("aria-level", Expr::Number(level, span)),
    ] {
        attrs.push(Attr {
            name: name.into(),
            value,
            span,
            written: true,
        });
    }
    Ok("text".into())
}

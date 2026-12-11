//! Sum types: `enum Name` with variants that carry their own fields, built by
//! the variant's name and taken apart by an exhaustive `match`.
//!
//! The program is written out in constructs every later pass already has,
//! once the loader has merged the files, so the checker, the plan, every
//! host, the Lean semantics and verify's oracle read an enum program with no
//! new construct. `enum ListSync` with variants `Local`, `Loading(session)`
//! and `Synced(session, account, saving)` becomes:
//!
//! - `shape ListSync` with `tag: enum<"Local", "Loading", "Synced">` and an
//!   option per variant that has data, holding that variant's shape
//!   (`Loading: option<Loading>`), set only for the value's own variant, so
//!   each value has one representation and `==` compares them;
//! - a construction as that record built in place (`Loading(session=s)` is
//!   `ListSync(tag="Loading", Loading=some(Loading(session=s)), Synced=none)`);
//! - a `match` as a chain over the variants: an option match of the field of
//!   a case that binds its variant's data, a test of the tag for the others,
//!   the last case untested. Only an expression match whose every case binds
//!   needs a value for the case no value reaches, the variant's zero value.
//!
//! The parser writes an enum `match` as a chain of option matches whose
//! subjects are the subject ascribed each case's variant, spanning the
//! `match` word ([`crate::parser`]); the loader renames each variant there
//! as the type it is. The checker refuses a read of an enum value's fields
//! that this pass did not write (an ascribed subject is the pass's).

use crate::ast::*;
use crate::parser::{variant_word, SyntaxError};
use crate::spans::VisitSpans;
use crate::Span;
use std::collections::{HashMap, HashSet};

/// The field naming a value's variant.
pub const TAG: &str = "tag";

/// How deep a variant's zero value may nest before its shapes are taken to
/// hold themselves.
const MAX_ZERO_DEPTH: usize = 64;

type R<T = ()> = Result<T, SyntaxError>;

fn refuse<T>(id: &'static str, message: impl Into<String>, span: Span) -> R<T> {
    Err(SyntaxError {
        id,
        message: message.into(),
        span,
        related: Vec::new(),
    })
}

/// Write `file`'s enums, constructions and enum matches as shapes, records
/// and chains over the variants; refuse a match that misses or repeats a
/// variant, a construction that gives a variant data it does not carry or
/// omits the data it does, and a name the enums' own names collide with.
pub fn elaborate(file: &mut File) -> R {
    if !file.sums.is_empty() && file.sums.iter().all(|s| s.elaborated) {
        return Ok(());
    }
    let index = Index::new(file)?;
    if !index.sums.is_empty() {
        let bound = crate::scope::bindings(file);
        let mut names: Vec<&String> = index.variants.keys().collect();
        names.sort();
        for name in names {
            if bound.contains(name) {
                let (s, v) = index.variants[name];
                return refuse(
                    "contract-variant-name",
                    format!(
                        "`{name}` is a variant of `{}`, and a binding of the name would hide it: rename the binding",
                        index.sums[s].name
                    ),
                    index.sums[s].variants[v].span,
                );
            }
        }
    }
    let mut w = Writer { index: &index };
    for f in &mut file.fns {
        w.rewrite(&mut f.body)?;
    }
    if let Some(routes) = &mut file.routes {
        for row in &mut routes.rows {
            for field in &mut row.fields {
                w.rewrite(&mut field.value)?;
            }
        }
    }
    for c in file.components.iter_mut().chain(file.members.iter_mut()) {
        w.declared_in(c)?;
    }
    if index.sums.is_empty() {
        return Ok(());
    }
    for sum in &index.sums {
        index.declare(sum, &mut file.shapes)?;
    }
    for sum in &mut file.sums {
        sum.elaborated = true;
    }
    Ok(())
}

/// What the program's enums declare, by their scoped names.
struct Index {
    sums: Vec<SumDecl>,
    /// Each enum's name to its place in `sums`.
    by_name: HashMap<String, usize>,
    /// Each variant's name to its enum and its place there.
    variants: HashMap<String, (usize, usize)>,
    /// Every shape's fields, by name, the enums' own written out.
    shapes: HashMap<String, Vec<Field>>,
}

impl Index {
    fn new(file: &File) -> R<Self> {
        let sums = file.sums.clone();
        let mut by_name = HashMap::new();
        let mut variants = HashMap::new();
        let declared = |name: &str| file.shapes.iter().filter(|s| s.name == name).count();
        let fns: HashSet<&str> = file.fns.iter().map(|f| f.name.as_str()).collect();
        let components: HashSet<&str> = file.components.iter().map(|c| c.name.as_str()).collect();
        for (s, sum) in sums.iter().enumerate() {
            by_name.insert(sum.name.clone(), s);
            for (v, variant) in sum.variants.iter().enumerate() {
                if let Some((other, _)) = variants.insert(variant.name.clone(), (s, v)) {
                    let other: &SumDecl = &sums[other];
                    return refuse(
                        "contract-variant-name",
                        format!(
                            "`{}` is a variant of both `{}` and `{}`: a variant's name is a shape's, one declaration's in the program",
                            variant.name, other.name, sum.name
                        ),
                        variant.span,
                    );
                }
            }
        }
        for sum in &sums {
            let names = std::iter::once((&sum.name, sum.span))
                .chain(sum.variants.iter().map(|v| (&v.name, v.span)));
            for (name, span) in names {
                if declared(name) > 1
                    || fns.contains(name.as_str())
                    || components.contains(name.as_str())
                {
                    return refuse(
                        "contract-variant-name",
                        format!(
                            "`{name}` is declared twice: an enum's and its variants' names are shapes', and another shape, `fn` or component has this one"
                        ),
                        span,
                    );
                }
            }
        }
        let mut shapes: HashMap<String, Vec<Field>> = file
            .shapes
            .iter()
            .map(|s| (s.name.clone(), s.fields.clone()))
            .collect();
        for sum in &sums {
            shapes.insert(sum.name.clone(), sum_fields(sum));
        }
        Ok(Index {
            sums,
            by_name,
            variants,
            shapes,
        })
    }

    fn variant(&self, name: &str) -> Option<(&SumDecl, &Variant)> {
        let &(s, v) = self.variants.get(name)?;
        Some((&self.sums[s], &self.sums[s].variants[v]))
    }

    /// `sum` as shapes: its own shape's fields, and the variants with no
    /// fields left as no shape at all. Each variant's data has a zero value,
    /// which an expression match whose every case binds falls back on.
    fn declare(&self, sum: &SumDecl, shapes: &mut Vec<ShapeDecl>) -> R {
        let fieldless: HashSet<&str> = sum
            .variants
            .iter()
            .filter(|v| v.fields.is_empty())
            .map(|v| v.name.as_str())
            .collect();
        shapes.retain(|s| !fieldless.contains(s.name.as_str()));
        if let Some(shape) = shapes.iter_mut().find(|s| s.name == sum.name) {
            shape.fields = sum_fields(sum);
        }
        for variant in sum.variants.iter().filter(|v| !v.fields.is_empty()) {
            self.zero(&TypeExpr::Named(variant.name.clone(), variant.span), 0)?;
        }
        Ok(())
    }

    /// A value of `variant` of `sum`, built in place: its tag, `data` in its
    /// own field, and no other variant's.
    fn construct(sum: &SumDecl, variant: &Variant, data: Option<Expr>, span: Span) -> Expr {
        let mut data = data;
        let mut args = vec![named(TAG, Expr::Str(variant.declared.clone(), span), span)];
        for other in sum.variants.iter().filter(|v| !v.fields.is_empty()) {
            let value = match data.take_if(|_| other.name == variant.name) {
                Some(d) => Expr::Some(Box::new(d), span),
                None => Expr::None(span),
            };
            args.push(named(&other.declared, value, span));
        }
        Expr::Call(sum.name.clone(), args, span)
    }

    /// The value of `ty` that a variant not chosen holds: nothing in it.
    fn zero(&self, ty: &TypeExpr, depth: usize) -> R<Expr> {
        let span = ty.span();
        if depth > MAX_ZERO_DEPTH {
            return refuse(
                "type-variant-field",
                "a variant's fields hold themselves: a shape that holds itself has no value to start from",
                span,
            );
        }
        Ok(match ty {
            TypeExpr::Named(name, _) => match name.as_str() {
                "number" => Expr::Number(0.0, span),
                "string" => Expr::Str(String::new(), span),
                "bool" => Expr::Bool(false, span),
                _ => {
                    if let Some(&s) = self.by_name.get(name) {
                        let sum = &self.sums[s];
                        let first = &sum.variants[0];
                        let data = if first.fields.is_empty() {
                            None
                        } else {
                            Some(self.zero(&TypeExpr::Named(first.name.clone(), span), depth + 1)?)
                        };
                        Index::construct(sum, first, data, span)
                    } else if let Some(fields) = self.shapes.get(name).filter(|f| !f.is_empty()) {
                        let args = fields
                            .iter()
                            .map(|f| Ok(named(&f.name, self.zero(&f.ty, depth + 1)?, span)))
                            .collect::<R<Vec<_>>>()?;
                        Expr::Call(name.clone(), args, span)
                    } else {
                        return refuse(
                            "type-variant-field",
                            format!(
                                "a variant's field is a number, string, bool, enum, option, list, or a shape or enum this program declares, which each have a value to start from; `{name}` is none of them: write `option<{name}>`"
                            ),
                            span,
                        );
                    }
                }
            },
            TypeExpr::Enum(values, _) => Expr::Str(values[0].clone(), span),
            TypeExpr::Option(..) => Expr::None(span),
            TypeExpr::List(..) => Expr::List(Vec::new(), span),
        })
    }
}

/// An enum's own shape's fields: its tag, then an option of each data
/// variant's shape.
fn sum_fields(sum: &SumDecl) -> Vec<Field> {
    let tag = TypeExpr::Enum(
        sum.variants.iter().map(|v| v.declared.clone()).collect(),
        sum.span,
    );
    std::iter::once(Field {
        name: TAG.into(),
        ty: tag,
        span: sum.span,
    })
    .chain(
        sum.variants
            .iter()
            .filter(|v| !v.fields.is_empty())
            .map(|v| Field {
                name: v.declared.clone(),
                ty: TypeExpr::Option(Box::new(TypeExpr::Named(v.name.clone(), v.span)), v.span),
                span: v.span,
            }),
    )
    .collect()
}

fn named(name: &str, value: Expr, span: Span) -> Expr {
    Expr::NamedArg(name.into(), Box::new(value), span)
}

/// One case of an enum `match` checked against its enum: its variant's
/// declared and scoped names, its binding when it binds the variant's data,
/// and its body.
struct Branch<B> {
    declared: String,
    variant: String,
    binding: Option<String>,
    body: B,
}

/// One case of an enum `match`, as the parser chained it.
struct Case<T> {
    variant: String,
    binding: String,
    body: T,
    span: Span,
}

/// The rewrite of every expression, statement and view.
struct Writer<'a> {
    index: &'a Index,
}

impl Writer<'_> {
    fn declared_in(&mut self, c: &mut Component) -> R {
        for b in c
            .states
            .iter_mut()
            .chain(&mut c.provides)
            .chain(&mut c.exposes)
            .chain(&mut c.derives)
        {
            self.rewrite(&mut b.expr)?;
        }
        for res in &mut c.resources {
            if let Some(each) = &mut res.each {
                self.rewrite(&mut each.list)?;
                if let Some(key) = &mut each.key {
                    self.rewrite(key)?;
                }
            }
            for e in &mut res.args {
                self.rewrite(e)?;
            }
            if let Some(p) = &mut res.placeholder {
                for e in &mut p.args {
                    self.rewrite(e)?;
                }
            }
            if let Some(g) = &mut res.gate {
                self.rewrite(g)?;
            }
        }
        for a in &mut c.actions {
            self.statements(&mut a.body)?;
        }
        for t in &mut c.tasks {
            self.rewrite(&mut t.timer.0)?;
            for e in t.gate.iter_mut().chain(t.key.iter_mut()) {
                self.rewrite(e)?;
            }
        }
        for q in &mut c.sequences {
            let options = q.options.iter_mut().map(|o| &mut o.1);
            for e in q
                .gate
                .iter_mut()
                .chain(q.key.iter_mut())
                .chain([&mut q.tracks])
                .chain(options)
            {
                self.rewrite(e)?;
            }
        }
        self.views(&mut c.view)
    }

    fn sum_of(&self, cases: &[(String, Span)], match_span: Span) -> R<&SumDecl> {
        let (first, first_span) = &cases[0];
        let Some((sum, _)) = self.index.variant(first) else {
            return refuse(
                "type-match-variant",
                format!("no enum has a variant `{first}`: each `case` of an enum's `match` is one of its variants"),
                *first_span,
            );
        };
        let mut seen: Vec<&str> = Vec::new();
        for (name, span) in cases {
            match self.index.variant(name) {
                Some((other, _)) if other.name == sum.name => {}
                Some((other, _)) => {
                    return refuse(
                        "type-match-variant",
                        format!(
                            "`{name}` is a variant of `{}`, and this `match` is on `{}`",
                            other.name, sum.name
                        ),
                        *span,
                    )
                }
                None => {
                    return refuse(
                        "type-match-variant",
                        format!(
                            "`{}` has no variant `{name}`; its variants are {}",
                            sum.name,
                            listed(sum)
                        ),
                        *span,
                    )
                }
            }
            if seen.contains(&name.as_str()) {
                return refuse(
                    "type-match-duplicate",
                    format!(
                        "`case {name}` is written twice: an enum's `match` takes each variant once"
                    ),
                    *span,
                );
            }
            seen.push(name);
        }
        let missing: Vec<String> = sum
            .variants
            .iter()
            .filter(|v| !seen.contains(&v.name.as_str()))
            .map(|v| format!("`{}`", v.declared))
            .collect();
        if !missing.is_empty() {
            return refuse(
                "type-match-missing",
                format!(
                    "this `match` on `{}` leaves out {}: an enum's `match` takes every variant once, so a variant added later is handled where it is matched",
                    sum.name,
                    missing.join(", ")
                ),
                match_span,
            );
        }
        Ok(sum)
    }

    /// The variant's declared name, refusing a binding of a variant with
    /// no data.
    fn case_variant(&self, name: &str, binding: &str, span: Span) -> R<String> {
        let (_, variant) = self.index.variant(name).expect("checked by sum_of");
        if !binding.is_empty() && variant.fields.is_empty() {
            return refuse(
                "type-match-binding",
                format!(
                    "`{}` carries no data to bind: write `case {}`",
                    variant.declared, variant.declared
                ),
                span,
            );
        }
        Ok(variant.declared.clone())
    }

    /// `cases` checked against the enum they match, which is returned by
    /// name, each body passed through `body` before its case is checked.
    fn branches<B>(
        &mut self,
        cases: Vec<Case<B>>,
        span: Span,
        mut body: impl FnMut(&mut Self, &mut B) -> R,
    ) -> R<(String, Vec<Branch<B>>)> {
        let names: Vec<_> = cases.iter().map(|c| (c.variant.clone(), c.span)).collect();
        let sum = self.sum_of(&names, span)?.name.clone();
        let mut branches = Vec::new();
        for mut case in cases {
            body(self, &mut case.body)?;
            let declared = self.case_variant(&case.variant, &case.binding, case.span)?;
            branches.push(Branch {
                declared,
                binding: (!case.binding.is_empty()).then_some(case.binding),
                body: case.body,
                variant: case.variant,
            });
        }
        Ok((sum, branches))
    }

    fn rewrite(&mut self, e: &mut Expr) -> R {
        if e.head().is_some() {
            let taken = std::mem::replace(e, Expr::None(e.span()));
            let Ok((mut subject, cases, span)) = unchain(taken) else {
                unreachable!("a marked match is a chain")
            };
            self.rewrite(&mut subject)?;
            let (sum, mut branches) = self.branches(cases, span, |w, body| w.rewrite(body))?;
            let (value, bound) = match subject {
                Expr::Ident(..) | Expr::Member(..) => (subject, None),
                other => {
                    let name = format!("sum__match_{}_{}", span.line, span.col);
                    (Expr::Ident(name.clone(), span), Some((name, other)))
                }
            };
            // An untested case that binds falls back on its variant's zero
            // value, which no value reaches.
            let last = take_untested(&mut branches);
            let mut out = match last.binding {
                None => last.body,
                Some(name) => {
                    let held = "sum__held".to_string();
                    let zero = self.index.zero(&TypeExpr::Named(last.variant, span), 0)?;
                    Expr::Let {
                        name,
                        value: Box::new(Expr::Match {
                            subject: Box::new(read(&value, &sum, &last.declared, span)),
                            var: held.clone(),
                            some: Box::new(Expr::Ident(held, span)),
                            none: Box::new(zero),
                            span,
                        }),
                        body: Box::new(last.body),
                        span,
                    }
                }
            };
            for branch in branches.into_iter().rev() {
                out = match branch.binding {
                    Some(name) => Expr::Match {
                        subject: Box::new(read(&value, &sum, &branch.declared, span)),
                        var: name,
                        some: Box::new(branch.body),
                        none: Box::new(out),
                        span,
                    },
                    None => Expr::Ternary(
                        Box::new(is(&value, &sum, &branch.declared, span)),
                        Box::new(branch.body),
                        Box::new(out),
                        span,
                    ),
                };
            }
            if let Some((name, subject)) = bound {
                out = Expr::Let {
                    name,
                    value: Box::new(subject),
                    body: Box::new(out),
                    span,
                };
            }
            *e = out;
            return Ok(());
        }
        for child in e.operands_mut() {
            self.rewrite(child)?;
        }
        match e {
            Expr::Call(name, args, span) => {
                if self.index.by_name.contains_key(name.as_str()) {
                    let sum = &self.index.sums[self.index.by_name[name.as_str()]];
                    return refuse(
                        "type-sum-construct",
                        format!("`{name}` is an enum: a value is one of its variants, built by the variant's name ({})", listed(sum)),
                        *span,
                    );
                }
                if let Some((sum, variant)) = self.index.variant(name) {
                    if variant.fields.is_empty() {
                        return refuse(
                            "type-variant-data",
                            format!(
                                "`{}` carries no data: write `{}`, without parentheses",
                                variant.declared, variant.declared
                            ),
                            *span,
                        );
                    }
                    if args.is_empty() {
                        return refuse(
                            "type-variant-data",
                            format!(
                                "`{}` carries {}: name each, `{}`",
                                variant.declared,
                                fields_of(variant),
                                example(variant)
                            ),
                            *span,
                        );
                    }
                    let data = Expr::Call(name.clone(), std::mem::take(args), *span);
                    *e = Index::construct(sum, variant, Some(data), *span);
                }
            }
            Expr::Ident(name, span) if variant_word(name) => {
                if let Some((sum, variant)) = self.index.variant(name) {
                    if !variant.fields.is_empty() {
                        return refuse(
                            "type-variant-data",
                            format!(
                                "`{}` carries {}: build it with them, `{}`",
                                variant.declared,
                                fields_of(variant),
                                example(variant)
                            ),
                            *span,
                        );
                    }
                    *e = Index::construct(sum, variant, None, *span);
                } else if self.index.by_name.contains_key(name.as_str()) {
                    let sum = &self.index.sums[self.index.by_name[name.as_str()]];
                    return refuse(
                        "type-sum-construct",
                        format!(
                            "`{name}` is an enum, not a value: write one of its variants ({})",
                            listed(sum)
                        ),
                        *span,
                    );
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn statements(&mut self, stmts: &mut [Stmt]) -> R {
        for stmt in stmts.iter_mut() {
            if let Stmt::Match { subject, span, .. } = stmt {
                if marked(subject, *span).is_some() {
                    let span = *span;
                    let taken = vec![std::mem::replace(
                        stmt,
                        Stmt::Refresh {
                            target: String::new(),
                            span,
                        },
                    )];
                    let Ok((subject, cases, span)) = unchain(taken) else {
                        unreachable!("a marked match is a chain")
                    };
                    *stmt = self.stmt_chain(subject, cases, span)?;
                    continue;
                }
            }
            match stmt {
                Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } => self.rewrite(expr)?,
                Stmt::Command { args, .. } | Stmt::Send { args, .. } => {
                    for e in args {
                        self.rewrite(e)?;
                    }
                }
                Stmt::Refresh { .. } | Stmt::Forget { .. } => {}
                Stmt::If {
                    cond,
                    then,
                    otherwise,
                    ..
                } => {
                    self.rewrite(cond)?;
                    self.statements(then)?;
                    self.statements(otherwise)?;
                }
                Stmt::Match {
                    subject,
                    some,
                    none,
                    ..
                } => {
                    self.rewrite(subject)?;
                    self.statements(&mut some.1)?;
                    self.statements(none)?;
                }
                Stmt::Call { args, body, .. } => {
                    for e in args {
                        self.rewrite(e)?;
                    }
                    self.statements(body)?;
                }
            }
        }
        Ok(())
    }

    /// A statement's enum `match`: an option match of the field of each case
    /// that binds its variant's data, an `if` on the tag for the others.
    fn stmt_chain(
        &mut self,
        mut subject: Expr,
        cases: Vec<Case<Vec<Stmt>>>,
        span: Span,
    ) -> R<Stmt> {
        self.rewrite(&mut subject)?;
        let (sum, mut branches) = self.branches(cases, span, |w, body| w.statements(body))?;
        let last = take_untested(&mut branches);
        let mut out = match last.binding {
            None => last.body,
            Some(name) => vec![Stmt::Match {
                subject: read(&subject, &sum, &last.declared, span),
                some: (name, last.body),
                none: Vec::new(),
                span,
            }],
        };
        for branch in branches.into_iter().rev() {
            out = vec![match branch.binding {
                Some(name) => Stmt::Match {
                    subject: read(&subject, &sum, &branch.declared, span),
                    some: (name, branch.body),
                    none: out,
                    span,
                },
                None => Stmt::If {
                    cond: is(&subject, &sum, &branch.declared, span),
                    then: branch.body,
                    otherwise: out,
                    span,
                },
            }];
        }
        Ok(match out.len() {
            1 => out.pop().expect("one statement"),
            _ => Stmt::If {
                cond: Expr::Bool(true, span),
                then: out,
                otherwise: Vec::new(),
                span,
            },
        })
    }

    /// Every view under `nodes`: each enum `match` written as `if`s on its
    /// tag, whose conditions and arms the walk then goes on to rewrite.
    fn views(&mut self, nodes: &mut [Node]) -> R {
        Node::walk_mut(nodes, &mut |node| {
            let chained = matches!(node, Node::Match { subject, span, .. } if marked(subject, *span).is_some());
            if chained {
                let span = node.span();
                let taken = vec![std::mem::replace(node, Node::Children { span })];
                let Ok((subject, cases, span)) = unchain(taken) else {
                    unreachable!("a marked match is a chain")
                };
                *node = self.view_chain(subject, cases, span)?;
            }
            if let Node::Element {
                positional, attrs, ..
            } = node
            {
                for e in positional.iter_mut() {
                    self.rewrite(e)?;
                }
                for a in attrs.iter_mut() {
                    match a.name.as_str() {
                        "class" | "animation-timeline" | "animationTimeline" => {
                            self.named(&mut a.value)?
                        }
                        _ => self.rewrite(&mut a.value)?,
                    }
                }
                return Ok(());
            }
            for e in node.exprs_mut() {
                self.rewrite(e)?;
            }
            Ok(())
        })
    }

    /// A `class=` or `animation-timeline=` value, which names a style or a
    /// timeline (scope.rs `class`, `timeline`): a name of one is no
    /// variant's, though a fieldless variant may be spelled alike, so only a
    /// condition, a subject and a computed value are rewritten.
    fn named(&mut self, value: &mut Expr) -> R {
        if value.head().is_some() {
            return self.rewrite(value);
        }
        match value {
            Expr::Ident(..) | Expr::Str(..) => Ok(()),
            Expr::Ternary(cond, yes, no, _) => {
                self.rewrite(cond)?;
                self.named(yes)?;
                self.named(no)
            }
            Expr::Match {
                subject,
                some,
                none,
                ..
            } => {
                self.rewrite(subject)?;
                self.named(some)?;
                self.named(none)
            }
            _ => self.rewrite(value),
        }
    }

    /// A view's enum `match`, as a statement's is, left for the walk to
    /// rewrite.
    fn view_chain(&mut self, subject: Expr, cases: Vec<Case<Vec<Node>>>, span: Span) -> R<Node> {
        let (sum, mut branches) = self.branches(cases, span, |_, _| Ok(()))?;
        // Every case but the last is tested, whatever its body: a view's arm owns the state of the children it draws,
        // so two cases written alike stay two regions, as an `if` chain written by hand is.
        let last = branches.pop().expect("an enum match has a case");
        let mut out = match last.binding {
            None => last.body,
            Some(name) => vec![Node::Match {
                tag: 0,
                subject: read(&subject, &sum, &last.declared, span),
                some: (name, last.body),
                none: Vec::new(),
                span,
            }],
        };
        for branch in branches.into_iter().rev() {
            out = vec![match branch.binding {
                Some(name) => Node::Match {
                    tag: 0,
                    subject: read(&subject, &sum, &branch.declared, span),
                    some: (name, branch.body),
                    none: out,
                    span,
                },
                None => Node::When {
                    tag: 0,
                    cond: is(&subject, &sum, &branch.declared, span),
                    then: branch.body,
                    otherwise: out,
                    span,
                },
            }];
        }
        Ok(match out.len() {
            1 => out.pop().expect("one node"),
            _ => Node::When {
                tag: 0,
                cond: Expr::Bool(true, span),
                then: out,
                otherwise: Vec::new(),
                span,
            },
        })
    }
}

/// The case no test needs to reach, taken out of `branches` with every other
/// whose body it shares (see [`untested`]), else the last case.
fn take_untested<B: Clone + PartialEq + VisitSpans>(branches: &mut Vec<Branch<B>>) -> Branch<B> {
    let Some((at, sharing)) = untested(branches) else {
        return branches.pop().expect("an enum match has a case");
    };
    // `sharing` is in order and holds `at`, so removing from the back keeps
    // each later index in place.
    let mut taken = None;
    for &index in sharing.iter().rev() {
        let branch = branches.remove(index);
        if index == at {
            taken = Some(branch);
        }
    }
    taken.expect("the untested case shares its own body")
}

/// The case of a match that no test needs to reach, and the cases that share
/// its body: of the cases that bind nothing, the one whose body the most
/// others repeat, since a value of none of the tested variants is one of
/// them; `None` when every case binds.
fn untested<B: Clone + PartialEq + VisitSpans>(
    branches: &[Branch<B>],
) -> Option<(usize, Vec<usize>)> {
    let bare = |body: &B| {
        let mut body = body.clone();
        body.visit_spans(&mut |span| *span = Span::default());
        body
    };
    let free: Vec<(usize, B)> = (branches.iter().enumerate())
        .filter(|(_, branch)| branch.binding.is_none())
        .map(|(at, branch)| (at, bare(&branch.body)))
        .collect();
    let mut best: Option<(usize, Vec<usize>)> = None;
    for (at, body) in &free {
        let sharing: Vec<usize> = (free.iter())
            .filter(|(_, other)| other == body)
            .map(|(other, _)| *other)
            .collect();
        if best
            .as_ref()
            .is_none_or(|(_, most)| sharing.len() >= most.len())
        {
            best = Some((*at, sharing));
        }
    }
    best
}

/// `value`'s tag is `variant`, a read only this pass writes.
fn is(value: &Expr, sum: &str, variant: &str, span: Span) -> Expr {
    Expr::Binary(
        BinOp::Eq,
        std::sync::Arc::new(read(value, sum, TAG, span)),
        std::sync::Arc::new(Expr::Str(variant.into(), span)),
        span,
    )
}

/// `value.field`, `value` ascribed its enum, which marks the read as this
/// pass's for the checker.
fn read(value: &Expr, sum: &str, field: &str, span: Span) -> Expr {
    Expr::Member(
        std::sync::Arc::new(Expr::Typed(
            Box::new(value.clone()),
            TypeExpr::Named(sum.into(), span),
            span,
        )),
        field.into(),
        span,
    )
}

fn listed(sum: &SumDecl) -> String {
    sum.variants
        .iter()
        .map(|v| format!("`{}`", v.declared))
        .collect::<Vec<_>>()
        .join(", ")
}

fn fields_of(variant: &Variant) -> String {
    variant
        .fields
        .iter()
        .map(|f| format!("`{}`", f.name))
        .collect::<Vec<_>>()
        .join(", ")
}

/// `variant` built with each of its fields named, as a refusal shows it.
fn example(variant: &Variant) -> String {
    let fields: Vec<String> = variant
        .fields
        .iter()
        .map(|f| format!("{}=…", f.name))
        .collect();
    format!("{}({})", variant.declared, fields.join(", "))
}

/// One `case Variant(x)` arm: the variant, the binding (none for
/// `case Variant`), the arm's body, and where its `case` is.
pub(crate) struct Arm<T> {
    pub variant: String,
    pub binding: Option<String>,
    pub body: T,
    pub span: Span,
}

/// What an enum `match`'s arms are chained as: an expression, or a block of
/// statements or of nodes holding one match.
pub(crate) trait Chain: Sized {
    /// The match of one arm: `subject` (ascribed the arm's variant), the
    /// binding, the arm, and the arms after it.
    fn arm(subject: Expr, binding: String, body: Self, rest: Self, span: Span) -> Self;
    /// What follows the last arm, which no case reaches.
    fn end(span: Span) -> Self;
    /// The first arm and the arms after it, when `self` is a chain of the
    /// `match` at `span`.
    fn split(self, span: Span) -> Result<(Expr, String, Self, Self), Self>;
    /// The `match` word's span, when `self` is a chain's first arm.
    fn head(&self) -> Option<Span>;
}

/// The parser's chain of `arms` on `subject`, for the `match` at `span`.
pub(crate) fn chain<C: Chain>(subject: Expr, arms: Vec<Arm<C>>, span: Span) -> C {
    let mut rest = C::end(span);
    for arm in arms.into_iter().rev() {
        let ascribed = Expr::Typed(
            Box::new(subject.clone()),
            TypeExpr::Named(arm.variant, arm.span),
            span,
        );
        rest = C::arm(
            ascribed,
            arm.binding.unwrap_or_default(),
            arm.body,
            rest,
            span,
        );
    }
    rest
}

/// A chain taken apart: its subject, its cases in source order, and the
/// `match` word's span; `None` for anything else.
fn unchain<C: Chain>(first: C) -> Result<(Expr, Vec<Case<C>>, Span), C> {
    let Some(span) = first.head() else {
        return Err(first);
    };
    let mut cases = Vec::new();
    let mut subject = None;
    let mut rest = first;
    while rest.head() == Some(span) {
        let Ok((ascribed, binding, body, next)) = rest.split(span) else {
            unreachable!("a chain's head splits")
        };
        let Expr::Typed(inner, TypeExpr::Named(variant, at), _) = ascribed else {
            unreachable!("an arm's subject is ascribed its variant")
        };
        subject.get_or_insert(*inner);
        cases.push(Case {
            variant,
            binding,
            body,
            span: at,
        });
        rest = next;
    }
    Ok((subject.expect("a chain has an arm"), cases, span))
}

/// The `match` span `subject` marks as a chain's: the ascription of a
/// variant spanning the match itself.
fn marked(subject: &Expr, span: Span) -> Option<Span> {
    matches!(subject, Expr::Typed(_, TypeExpr::Named(..), at) if *at == span).then_some(span)
}

impl Chain for Expr {
    fn arm(subject: Expr, binding: String, body: Self, rest: Self, span: Span) -> Self {
        Expr::Match {
            subject: Box::new(subject),
            var: binding,
            some: Box::new(body),
            none: Box::new(rest),
            span,
        }
    }
    fn end(span: Span) -> Self {
        Expr::None(span)
    }
    fn split(self, span: Span) -> Result<(Expr, String, Self, Self), Self> {
        match self {
            Expr::Match {
                subject,
                var,
                some,
                none,
                span: at,
            } if marked(&subject, span) == Some(at) => Ok((*subject, var, *some, *none)),
            other => Err(other),
        }
    }
    fn head(&self) -> Option<Span> {
        match self {
            Expr::Match { subject, span, .. } => marked(subject, *span),
            _ => None,
        }
    }
}

impl Chain for Vec<Stmt> {
    fn arm(subject: Expr, binding: String, body: Self, rest: Self, span: Span) -> Self {
        vec![Stmt::Match {
            subject,
            some: (binding, body),
            none: rest,
            span,
        }]
    }
    fn end(_: Span) -> Self {
        Vec::new()
    }
    fn split(mut self, span: Span) -> Result<(Expr, String, Self, Self), Self> {
        let matched = matches!(
            self.as_slice(),
            [Stmt::Match { subject, span: at, .. }] if marked(subject, span) == Some(*at)
        );
        if !matched {
            return Err(self);
        }
        let Some(mut stmt) = self.pop() else {
            return Err(self);
        };
        let Stmt::Match {
            subject,
            some,
            none,
            ..
        } = &mut stmt
        else {
            unreachable!()
        };
        let subject = std::mem::replace(subject, Expr::Bool(false, span));
        let binding = std::mem::take(&mut some.0);
        let body = std::mem::take(&mut some.1);
        let rest = std::mem::take(none);
        Ok((subject, binding, body, rest))
    }
    fn head(&self) -> Option<Span> {
        match self.as_slice() {
            [Stmt::Match { subject, span, .. }] => marked(subject, *span),
            _ => None,
        }
    }
}

impl Chain for Vec<Node> {
    fn arm(subject: Expr, binding: String, body: Self, rest: Self, span: Span) -> Self {
        vec![Node::Match {
            tag: 0,
            subject,
            some: (binding, body),
            none: rest,
            span,
        }]
    }
    fn end(_: Span) -> Self {
        Vec::new()
    }
    fn split(mut self, span: Span) -> Result<(Expr, String, Self, Self), Self> {
        match self.pop() {
            Some(Node::Match {
                subject,
                some,
                none,
                span: at,
                ..
            }) if self.is_empty() && marked(&subject, span) == Some(at) => {
                Ok((subject, some.0, some.1, none))
            }
            Some(other) => {
                self.push(other);
                Err(self)
            }
            None => Err(self),
        }
    }
    fn head(&self) -> Option<Span> {
        match self.as_slice() {
            [Node::Match { subject, span, .. }] => marked(subject, *span),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYNC: &str = "enum Sync\n  Local\n  Loading\n    session: string\n  Synced\n    session: string\n    saving: bool\n\n";

    fn elaborated(src: &str) -> Result<File, SyntaxError> {
        let mut file = crate::parse(&format!("{SYNC}{src}")).expect("parses");
        elaborate(&mut file).map(|()| file)
    }

    fn refused(src: &str) -> &'static str {
        elaborated(src).expect_err("refused").id
    }

    fn body(file: &File, name: &str) -> Expr {
        file.fns
            .iter()
            .find(|f| f.name == name)
            .expect("declared")
            .body
            .clone()
    }

    #[test]
    fn an_enum_is_a_shape_with_its_tag_and_an_option_of_each_variants_data() {
        let file = elaborated("").unwrap();
        let sync = file.shapes.iter().find(|s| s.name == "Sync").unwrap();
        let fields: Vec<_> = sync.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(fields, ["tag", "Loading", "Synced"]);
        assert!(
            matches!(&sync.fields[0].ty, TypeExpr::Enum(v, _) if v == &["Local", "Loading", "Synced"])
        );
        assert!(
            matches!(&sync.fields[1].ty, TypeExpr::Option(inner, _) if matches!(&**inner, TypeExpr::Named(n, _) if n == "Loading"))
        );
        // A variant without data is no shape; one with data keeps its fields.
        assert!(!file.shapes.iter().any(|s| s.name == "Local"));
        assert_eq!(
            file.shapes
                .iter()
                .find(|s| s.name == "Synced")
                .unwrap()
                .fields
                .len(),
            2
        );
        assert!(file.fns.is_empty());
    }

    #[test]
    fn a_construction_builds_the_record_in_place() {
        let file = elaborated("fn a(): Sync = Loading(session=\"x\")\nfn b(): Sync = Local\nfn c(s: Synced): Sync = Synced(s, saving=true)\n").unwrap();
        let fields = |e: Expr| {
            let Expr::Call(shape, args, _) = e else {
                panic!()
            };
            assert_eq!(shape, "Sync");
            args.into_iter()
                .map(|a| match a {
                    Expr::NamedArg(n, v, _) => (
                        n,
                        match *v {
                            Expr::Str(t, _) => t,
                            Expr::Some(inner, _) => match *inner {
                                Expr::Call(c, _, _) => format!("some {c}"),
                                _ => panic!(),
                            },
                            Expr::None(_) => "none".into(),
                            _ => panic!(),
                        },
                    ),
                    _ => panic!(),
                })
                .collect::<Vec<_>>()
        };
        let pairs = |p: &[(&str, &str)]| {
            p.iter()
                .map(|(a, b)| (a.to_string(), b.to_string()))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            fields(body(&file, "a")),
            pairs(&[
                ("tag", "Loading"),
                ("Loading", "some Loading"),
                ("Synced", "none")
            ])
        );
        assert_eq!(
            fields(body(&file, "b")),
            pairs(&[("tag", "Local"), ("Loading", "none"), ("Synced", "none")])
        );
        assert_eq!(
            fields(body(&file, "c")),
            pairs(&[
                ("tag", "Synced"),
                ("Loading", "none"),
                ("Synced", "some Synced")
            ])
        );
    }

    #[test]
    fn a_slots_bindings_are_written_out_as_a_provides_are() {
        let file = elaborated("component Frame\n  slot\n    sync = Loading(session=\"x\")\n  provide\n    held = Local\n  view\n    children\n").unwrap();
        let frame = file.components.iter().find(|c| c.name == "Frame").unwrap();
        for b in frame.exposes.iter().chain(&frame.provides) {
            assert!(
                matches!(&b.expr, Expr::Call(shape, ..) if shape == "Sync"),
                "{}: {:?}",
                b.name,
                b.expr
            );
        }
    }

    #[test]
    fn a_match_binds_through_an_option_match_and_tests_the_tag_for_the_rest() {
        let file = elaborated("fn f(s: Sync): string = match s { case Loading(l) => l.session, case Synced => \"in\", case Local => \"out\" }\n").unwrap();
        let Expr::Match {
            subject, var, none, ..
        } = body(&file, "f")
        else {
            panic!()
        };
        assert!(
            matches!(*subject, Expr::Member(ref on, ref f, _) if f == "Loading" && matches!(**on, Expr::Typed(..)))
        );
        assert_eq!(var, "l");
        let Expr::Ternary(test, synced, local, _) = *none else {
            panic!()
        };
        assert!(matches!(*test, Expr::Binary(BinOp::Eq, ref tag, ref v, _)
            if matches!(**tag, Expr::Member(_, ref f, _) if f == TAG) && matches!(**v, Expr::Str(ref s, _) if s == "Synced")));
        assert!(matches!(*synced, Expr::Str(ref s, _) if s == "in"));
        // The last case needs no test.
        assert!(matches!(*local, Expr::Str(ref s, _) if s == "out"));
        // Where every case binds, the last falls back on its variant's zero value.
        let all = elaborated("fn g(s: Sync): string = match s { case Loading(l) => l.session, case Synced(x) => x.session, case Local => \"\" }\nenum Two\n  One\n    n: number\n  Other\n    m: number\nfn h(t: Two): number = match t { case One(o) => o.n, case Other(x) => x.m }\n").unwrap();
        assert!(matches!(body(&all, "g"), Expr::Match { .. }));
        let Expr::Match { none, .. } = body(&all, "h") else {
            panic!()
        };
        let Expr::Let { name, value, .. } = *none else {
            panic!()
        };
        assert_eq!(name, "x");
        assert!(
            matches!(*value, Expr::Match { ref none, .. } if matches!(**none, Expr::Call(ref c, _, _) if c == "Other"))
        );
    }

    #[test]
    fn cases_that_share_a_body_fall_to_one_untested_default() {
        let file = elaborated("fn f(s: Sync): number = match s { case Loading(l) => 1, case Synced => 0, case Local => 0 }\n").unwrap();
        // Only the binding case is tested: a value that is not `Loading` is `Synced` or `Local`, whose bodies are one.
        let Expr::Match { none, .. } = body(&file, "f") else {
            panic!()
        };
        assert!(matches!(*none, Expr::Number(n, _) if n == 0.0));
    }

    #[test]
    fn statement_and_view_matches_bind_through_an_option_match() {
        let file = elaborated(
            "component App\n  state s: Sync = Local\n  state n = \"\"\n  action go\n    match s\n      case Loading(l)\n        n = l.session\n      case Synced\n        n = \"in\"\n      case Local\n        n = \"out\"\n  view\n    match s\n      case Synced(x)\n        text x.session\n      case Local\n        text \"out\"\n      case Loading\n        text \"wait\"\n",
        )
        .unwrap();
        let c = &file.components[0];
        let Stmt::Match {
            subject,
            some,
            none,
            ..
        } = &c.actions[0].body[0]
        else {
            panic!()
        };
        assert!(matches!(subject, Expr::Member(_, f, _) if f == "Loading"));
        assert_eq!(some.0, "l");
        assert!(matches!(&none[0], Stmt::If { .. }));
        let Node::Match { some, none, .. } = &c.view[0] else {
            panic!()
        };
        assert_eq!(some.0, "x");
        assert!(matches!(&none[0], Node::When { .. }));
    }

    #[test]
    fn a_view_matchs_cases_each_draw_in_their_own_region() {
        // Local and Synced draw alike; merged into one arm, a change between them would keep the child's state.
        let file = elaborated(
            "component App\n  state s: Sync = Local\n  view\n    match s\n      case Local\n        text \"draft\"\n      case Loading\n        text \"wait\"\n      case Synced\n        text \"draft\"\n",
        )
        .unwrap();
        let Node::When { otherwise, .. } = &file.components[0].view[0] else {
            panic!()
        };
        let Node::When { otherwise, .. } = &otherwise[0] else {
            panic!("Loading is tested apart from the last case")
        };
        assert_eq!(otherwise.len(), 1);
        assert!(!matches!(&otherwise[0], Node::When { .. }));
    }

    #[test]
    fn a_match_takes_every_variant_once() {
        assert_eq!(
            refused(
                "fn f(s: Sync): string = match s { case Local => \"a\", case Loading => \"b\" }\n"
            ),
            "type-match-missing"
        );
        assert_eq!(
            refused("fn f(s: Sync): string = match s { case Local => \"a\", case Local => \"b\", case Loading => \"c\", case Synced => \"d\" }\n"),
            "type-match-duplicate"
        );
        assert_eq!(
            refused("fn f(s: Sync): string = match s { case Local => \"a\", case Lost => \"b\", case Loading => \"c\", case Synced => \"d\" }\n"),
            "type-match-variant"
        );
        assert_eq!(
            refused("enum Other\n  Lone\nfn f(s: Sync): string = match s { case Local => \"a\", case Lone => \"b\", case Loading => \"c\", case Synced => \"d\" }\n"),
            "type-match-variant"
        );
        assert_eq!(
            refused("component App\n  state s: Sync = Local\n  view\n    match s\n      case Local\n        text \"a\"\n"),
            "type-match-missing"
        );
        assert_eq!(
            refused("component App\n  state s: Sync = Local\n  action go\n    match s\n      case Local(x)\n        s = Local\n      case Loading\n        s = Local\n      case Synced\n        s = Local\n  view\n    text \"a\"\n"),
            "type-match-binding"
        );
        // `_` and values are a switch's, which `match` does not take.
        let wildcard = crate::parse(&format!(
            "{SYNC}fn f(s: Sync): string = match s {{ case Local => \"a\", case _ => \"b\" }}\n"
        ));
        assert_eq!(wildcard.unwrap_err().id, "syntax-expected");
    }

    #[test]
    fn a_construction_gives_a_variant_the_data_it_carries() {
        assert_eq!(refused("fn f(): Sync = Local()\n"), "type-variant-data");
        assert_eq!(refused("fn f(): Sync = Loading\n"), "type-variant-data");
        assert_eq!(refused("fn f(): Sync = Loading()\n"), "type-variant-data");
        assert_eq!(
            refused("fn f(): Sync = Sync(tag=\"Local\")\n"),
            "type-sum-construct"
        );
        assert_eq!(refused("fn f(): Sync = Sync\n"), "type-sum-construct");
    }

    #[test]
    fn a_variants_name_is_one_declarations() {
        assert_eq!(
            refused("shape Local\n  x: number\n"),
            "contract-variant-name"
        );
        assert_eq!(
            refused("fn Loading(): number = 1\n"),
            "contract-variant-name"
        );
        assert_eq!(
            refused("component App\n  state Local = 1\n  view\n    text \"a\"\n"),
            "contract-variant-name"
        );
        assert_eq!(refused("enum Other\n  Local\n"), "contract-variant-name");
        assert_eq!(
            refused("enum Held\n  One\n    at: Geometry\n"),
            "type-variant-field"
        );
        let lower = crate::parse("enum sync\n  Local\n").unwrap_err();
        assert_eq!(lower.id, "syntax-enum-name");
        assert_eq!(
            crate::parse("enum Sync\n  local\n").unwrap_err().id,
            "syntax-variant-name"
        );
        // No member to read: upstream's named enum, which needs one (#2290).
        assert_eq!(crate::parse("enum Sync\n").unwrap_err().id, "syntax-enum");
        assert_eq!(
            crate::parse("enum Sync\n  Local\n  Local\n")
                .unwrap_err()
                .id,
            "syntax-duplicate-declaration"
        );
    }

    #[test]
    fn a_named_enum_of_strings_is_no_sum_type() {
        // `enum Name` of quoted strings is upstream's named enum (#2290): a string's members, not variants, so it
        // stays out of the sums and is written as no shape.
        let file = elaborated("enum Mode\n  \"open\"\n  \"closed\"\n").unwrap();
        let mode = file
            .enums
            .iter()
            .find(|e| e.name == "Mode")
            .expect("a named enum");
        let values: Vec<&str> = mode.values.iter().map(|(v, _)| v.as_str()).collect();
        assert_eq!(values, ["open", "closed"]);
        assert!(file.sums.iter().all(|s| s.name != "Mode"));
        assert!(file.shapes.iter().all(|s| s.name != "Mode"));
        assert!(file.sums.iter().any(|s| s.name == "Sync"));
    }

    #[test]
    fn a_second_elaboration_changes_nothing() {
        let mut file = elaborated("fn a(): Sync = Loading(session=\"x\")\n").unwrap();
        let once = file.clone();
        elaborate(&mut file).unwrap();
        assert_eq!(file, once);
    }

    /// EXACT: a `match` whose first `case` is a literal is upstream's value `match` (586ade92b), beside an enum's,
    /// whose first `case` is a variant.
    #[test]
    fn a_value_match_is_upstreams_beside_an_enums() {
        let file = elaborated(concat!(
            "fn named(s: Sync): string = match s { case Local => \"local\", case Loading => \"loading\", case Synced => \"synced\" }\n",
            "fn counted(t: string): number = match t { case \"one\" => 1, else => 0 }\n",
            "fn flagged(b: bool): number = match b { case true => 1, case false => 0 }\n",
        ))
        .unwrap();
        let site = |name: &str| match body(&file, name) {
            Expr::Let { name, .. } => crate::parser::value_match_site(&name),
            _ => None,
        };
        assert_eq!(site("named"), None);
        assert_eq!(site("counted"), Some(false));
        assert_eq!(site("flagged"), Some(true));
        // Neither form takes the other's case.
        let mixed = crate::parse(&format!(
            "{SYNC}fn f(s: Sync): number = match s {{ case Local => 0, case \"Loading\" => 1, case Synced => 2 }}\n"
        ));
        assert!(mixed.is_err());
    }

    #[test]
    fn an_option_match_is_left_as_it_is() {
        let src =
            "fn f(o: option<number>): number = match o { case some(n) => n, case none => 0 }\n";
        let file = elaborated(src).unwrap();
        assert!(matches!(body(&file, "f"), Expr::Match { .. }));
    }
}

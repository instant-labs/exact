//! Web Vitals LCP hero checks (`lower-hero-in-secondary` refusal and
//! `lower-lcp-secondary-resource` warning).
//!
//! Tracks whether a view node sits inside a `SecondaryContext`:
//! - a deferred container (`defer="open|idle|shown"`),
//! - an `<aside>` or `role="complementary"` container,
//! - a `<dialog>` or `popover` container,
//! - a `when` / `match` / `for` region gated on a `role=secondary` resource, or
//! - an `image` whose source expression reads a `role=secondary` resource.
//!
//! Two diagnostics run over this context:
//! 1. **Refusal (`lower-hero-in-secondary`)**: an `image` inside
//!    `SecondaryContext` must not set `fetchpriority="high"`.
//! 2. **Warning (`lower-lcp-secondary-resource`)**: on apps with a
//!    `render=build` or `render=cached` route, warn when the first visible
//!    non-lazy `image` in document order sits inside `SecondaryContext`
//!    (suppressible with `// exact-accept lower-lcp-secondary-resource`).

use crate::error::Refusals;
use crate::LowerError;
use contract_checking::Checking;
use contract_syntax::{
    Attr, BinOp, Component, Expr, FnDecl, ResourceRole, RouteDecl, Span, TemplatePart, UnOp,
};
use contract_types::Checked;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

/// Refusal id: `image` inside `SecondaryContext` explicitly sets `fetchpriority="high"`.
pub(crate) const REFUSAL_ID: &str = "lower-hero-in-secondary";
/// Warning id: first visible non-lazy `image` on a build/cached route sits in `SecondaryContext`.
pub(crate) const WARNING_ID: &str = "lower-lcp-secondary-resource";

const MAX_FN_DEPTH: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SecondaryReason {
    Defer(&'static str),
    Aside,
    DialogOrPopover,
    SecondaryResource,
}

impl SecondaryReason {
    fn describe(self) -> &'static str {
        match self {
            SecondaryReason::Defer("open") => "inside a `defer=\"open\"` container",
            SecondaryReason::Defer("idle") => "inside a `defer=\"idle\"` container",
            SecondaryReason::Defer("shown") => "inside a `defer=\"shown\"` container",
            SecondaryReason::Defer(_) => "inside a deferred container",
            SecondaryReason::Aside => "inside an `<aside>` / `role=\"complementary\"` container",
            SecondaryReason::DialogOrPopover => "inside a `<dialog>` or `popover` container",
            SecondaryReason::SecondaryResource => {
                "gated on or reading a `role=secondary` resource"
            }
        }
    }
}

struct SecondaryTracer<'a> {
    fns: &'a [FnDecl],
    secondary_vars: BTreeSet<String>,
}

impl<'a> SecondaryTracer<'a> {
    fn new(root: &Component, fns: &'a [FnDecl]) -> Self {
        let mut secondary_vars: BTreeSet<String> = root
            .resources
            .iter()
            .filter(|r| r.role == ResourceRole::Secondary)
            .map(|r| r.name.clone())
            .collect();
        if !secondary_vars.is_empty() {
            for _ in 0..=root.derives.len() + root.states.len() {
                let before = secondary_vars.len();
                let tracer = Self {
                    fns,
                    secondary_vars: secondary_vars.clone(),
                };
                for b in root.derives.iter().chain(&root.states) {
                    if tracer.expr_reads_secondary(&b.expr, &[], MAX_FN_DEPTH) {
                        secondary_vars.insert(b.name.clone());
                    }
                }
                if secondary_vars.len() == before {
                    break;
                }
            }
        }
        Self {
            fns,
            secondary_vars,
        }
    }

    fn expr_reads_secondary(&self, e: &Expr, locals: &[(String, bool)], depth: u32) -> bool {
        if self.secondary_vars.is_empty() && !locals.iter().any(|(_, tainted)| *tainted) {
            return false;
        }
        match e {
            Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::None(_) => false,
            Expr::Ident(name, _) => match locals.iter().rev().find(|(l, _)| l == name) {
                Some((_, tainted)) => *tainted,
                None => self.secondary_vars.contains(name),
            },
            Expr::Member(inner, _, _) => self.expr_reads_secondary(inner, locals, depth),
            Expr::Unary(_, inner, _)
            | Expr::Some(inner, _)
            | Expr::NamedArg(_, inner, _)
            | Expr::Typed(inner, _, _) => self.expr_reads_secondary(inner, locals, depth),
            Expr::Binary(_, a, b, _) => {
                self.expr_reads_secondary(a, locals, depth)
                    || self.expr_reads_secondary(b, locals, depth)
            }
            Expr::Ternary(c, y, n, _) => {
                self.expr_reads_secondary(c, locals, depth)
                    || self.expr_reads_secondary(y, locals, depth)
                    || self.expr_reads_secondary(n, locals, depth)
            }
            Expr::Template(parts, _) => parts.iter().any(|p| match p {
                TemplatePart::Expr(inner) => self.expr_reads_secondary(inner, locals, depth),
                TemplatePart::Text(_) => false,
            }),
            Expr::List(items, _) => items
                .iter()
                .any(|item| self.expr_reads_secondary(item, locals, depth)),
            Expr::Let {
                name, value, body, ..
            } => {
                let val_tainted = self.expr_reads_secondary(value, locals, depth);
                if val_tainted {
                    return true;
                }
                let mut inner = locals.to_vec();
                inner.push((name.clone(), false));
                self.expr_reads_secondary(body, &inner, depth)
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                let subj_tainted = self.expr_reads_secondary(subject, locals, depth);
                if subj_tainted {
                    return true;
                }
                let mut inner = locals.to_vec();
                inner.push((var.clone(), false));
                self.expr_reads_secondary(some, &inner, depth)
                    || self.expr_reads_secondary(none, locals, depth)
            }
            Expr::Arrow { params, body, .. } => {
                let mut inner = locals.to_vec();
                for p in params {
                    inner.push((p.clone(), false));
                }
                self.expr_reads_secondary(body, &inner, depth)
            }
            Expr::Call(name, args, _) => {
                if depth > 0 {
                    if let Some(f) = self.fns.iter().find(|f| &f.name == name) {
                        let callee_locals: Vec<(String, bool)> = f
                            .params
                            .iter()
                            .zip(args)
                            .map(|(p, a)| {
                                (p.name.clone(), self.expr_reads_secondary(a, locals, depth))
                            })
                            .collect();
                        if !callee_locals.iter().any(|(_, t)| *t) {
                            return false;
                        }
                        return self.expr_reads_secondary(&f.body, &callee_locals, depth - 1);
                    }
                }
                args.iter()
                    .any(|a| self.expr_reads_secondary(a, locals, depth))
            }
        }
    }
}

fn untyped(e: &Expr) -> &Expr {
    match e {
        Expr::Typed(inner, _, _) => untyped(inner),
        other => other,
    }
}

fn literal_str(e: &Expr) -> Option<&str> {
    match untyped(e) {
        Expr::Str(s, _) => Some(s.as_str()),
        Expr::Template(parts, _) => match parts.as_slice() {
            [TemplatePart::Text(s)] => Some(s.as_str()),
            _ => None,
        },
        _ => None,
    }
}

fn attr_literal<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .rev()
        .find(|a| a.name == name)
        .and_then(|a| literal_str(&a.value))
}

fn attr_bool(attrs: &[Attr], name: &str) -> Option<bool> {
    attrs
        .iter()
        .rev()
        .find(|a| a.name == name)
        .and_then(|a| match untyped(&a.value) {
            Expr::Bool(b, _) => Some(*b),
            _ => None,
        })
}

fn has_popover(attrs: &[Attr]) -> bool {
    attrs
        .iter()
        .rev()
        .find(|a| a.name == "popover")
        .is_some_and(|a| {
            !matches!(untyped(&a.value), Expr::None(_)) && literal_str(&a.value) != Some("")
        })
}

fn element_secondary_reason(tag: &str, attrs: &[Attr]) -> Option<SecondaryReason> {
    if let Some(when) = attr_literal(attrs, "defer") {
        let trimmed = when.trim();
        if !trimmed.is_empty() {
            let label = match trimmed {
                "open" => "open",
                "idle" => "idle",
                "shown" => "shown",
                _ => "defer",
            };
            return Some(SecondaryReason::Defer(label));
        }
    }
    if tag == "dialog" || has_popover(attrs) {
        return Some(SecondaryReason::DialogOrPopover);
    }
    if tag == "aside"
        || attr_literal(attrs, "role").is_some_and(|r| r.trim().eq_ignore_ascii_case("complementary"))
    {
        return Some(SecondaryReason::Aside);
    }
    None
}

fn image_src_expr<'a>(positional: &'a [Expr], attrs: &'a [Attr]) -> Option<&'a Expr> {
    attrs
        .iter()
        .rev()
        .find(|a| a.name == "src")
        .map(|a| &a.value)
        .or_else(|| positional.first())
}

fn fetchpriority_high_span(attrs: &[Attr]) -> Option<Span> {
    let attr = attrs.iter().rev().find(|a| a.name == "fetchpriority")?;
    literal_str(&attr.value)
        .filter(|v| v.trim().eq_ignore_ascii_case("high"))
        .map(|_| attr.span)
}

fn is_lazy_or_low_priority(attrs: &[Attr]) -> bool {
    attr_literal(attrs, "loading").is_some_and(|v| v.trim().eq_ignore_ascii_case("lazy"))
        || attr_literal(attrs, "fetchpriority")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("low"))
}

fn is_non_hero_src(src: &Expr) -> bool {
    if let Some(s) = literal_str(src) {
        let trimmed = s.trim();
        return trimmed.is_empty()
            || trimmed.starts_with("data:")
            || trimmed.starts_with("symbol:");
    }
    if let Expr::Template(parts, _) = untyped(src) {
        if let Some(TemplatePart::Text(prefix)) = parts.first() {
            let trimmed = prefix.trim_start();
            return trimmed.starts_with("data:") || trimmed.starts_with("symbol:");
        }
    }
    false
}

#[derive(Clone)]
struct RefusalState {
    secondary: Option<SecondaryReason>,
    locals: Vec<(String, bool)>,
}

/// Refuse any `image` inside a `SecondaryContext` that explicitly sets
/// `fetchpriority="high"` (`lower-hero-in-secondary`).
pub(crate) fn check_refusals(checked: &Checked<'_>, refusals: &mut Refusals) {
    if refusals.at_limit() {
        return;
    }
    let root = &checked.expanded.root;
    let tracer = SecondaryTracer::new(root, &checked.file.fns);
    let checking = Checking::new(checked);
    let init = RefusalState {
        secondary: None,
        locals: Vec::new(),
    };
    for (visit, state) in
        checking
            .expanded()
            .structure()
            .walk_regions_with(init, |visit, state| {
                if let Some((tag, _, attrs)) = visit.element() {
                    let ctx = state
                        .secondary
                        .or_else(|| element_secondary_reason(tag, attrs));
                    return [
                        Some(RefusalState {
                            secondary: ctx,
                            locals: state.locals.clone(),
                        }),
                        None,
                    ];
                }
                if let Some(cond) = visit.condition() {
                    let ctx = state.secondary.or_else(|| {
                        tracer
                            .expr_reads_secondary(cond, &state.locals, MAX_FN_DEPTH)
                            .then_some(SecondaryReason::SecondaryResource)
                    });
                    let child = RefusalState {
                        secondary: ctx,
                        locals: state.locals.clone(),
                    };
                    return [Some(child.clone()), Some(child)];
                }
                if let Some((subject, var)) = visit.option_match() {
                    let reads = tracer.expr_reads_secondary(subject, &state.locals, MAX_FN_DEPTH);
                    let ctx = state
                        .secondary
                        .or_else(|| reads.then_some(SecondaryReason::SecondaryResource));
                    let mut some_locals = state.locals.clone();
                    some_locals.push((var.to_string(), reads));
                    return [
                        Some(RefusalState {
                            secondary: ctx,
                            locals: some_locals,
                        }),
                        Some(RefusalState {
                            secondary: ctx,
                            locals: state.locals.clone(),
                        }),
                    ];
                }
                if let Some((_, var, index, list, _)) = visit.repetition() {
                    let reads = tracer.expr_reads_secondary(list, &state.locals, MAX_FN_DEPTH);
                    let ctx = state
                        .secondary
                        .or_else(|| reads.then_some(SecondaryReason::SecondaryResource));
                    let mut inner_locals = state.locals.clone();
                    inner_locals.push((var.to_string(), reads));
                    if let Some(idx) = index {
                        inner_locals.push((idx.to_string(), false));
                    }
                    return [
                        Some(RefusalState {
                            secondary: ctx,
                            locals: inner_locals,
                        }),
                        None,
                    ];
                }
                if visit.component_use().is_some() {
                    return [Some(state.clone()), None];
                }
                [None, None]
            })
    {
        if refusals.at_limit() {
            break;
        }
        if let Some((tag, positional, attrs)) = visit.element() {
            if tag == "image" {
                if let Some(prio_span) = fetchpriority_high_span(attrs) {
                    let ctx = state
                        .secondary
                        .or_else(|| element_secondary_reason(tag, attrs));
                    let reason = ctx.or_else(|| {
                        image_src_expr(positional, attrs)
                            .filter(|e| tracer.expr_reads_secondary(e, &state.locals, MAX_FN_DEPTH))
                            .map(|_| SecondaryReason::SecondaryResource)
                    });
                    if let Some(reason) = reason {
                        refusals.record(LowerError {
                            id: REFUSAL_ID,
                            message: format!(
                                "`fetchpriority=\"high\"` is refused on an `image` {}: high fetch priority is reserved for primary above-the-fold LCP heroes. Remove `fetchpriority=\"high\"`, move this image into primary content, or mark its resource `role=primary`",
                                reason.describe()
                            ),
                            span: prio_span,
                        });
                    }
                }
            }
        }
    }
}

fn route_render(row: &RouteDecl) -> &str {
    row.fields
        .iter()
        .rev()
        .find(|f| f.name == "render")
        .and_then(|f| match &f.value {
            Expr::Ident(word, _) => Some(word.as_str()),
            _ => None,
        })
        .unwrap_or("client")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RouteNameKind {
    TopExact,
    StackEntry,
}

struct RouteContext<'a> {
    slot: &'a str,
    all_routes: BTreeSet<String>,
    static_routes: BTreeSet<String>,
    subtrees: BTreeMap<String, BTreeSet<String>>,
    route_name_derives: BTreeSet<String>,
}

impl<'a> RouteContext<'a> {
    fn route_name_kind(
        &self,
        e: &Expr,
        entry_vars: &BTreeSet<String>,
    ) -> Option<RouteNameKind> {
        match e {
            Expr::Typed(inner, _, _) => self.route_name_kind(inner, entry_vars),
            Expr::Ident(n, _) if self.route_name_derives.contains(n) => {
                Some(RouteNameKind::TopExact)
            }
            Expr::Member(inner, field, _) if field == "name" => match inner.as_ref() {
                Expr::Call(fn_name, args, _)
                    if fn_name == "top"
                        && matches!(args.as_slice(), [Expr::Ident(s, _)] if s == self.slot) =>
                {
                    Some(RouteNameKind::TopExact)
                }
                Expr::Ident(v, _) if entry_vars.contains(v) => Some(RouteNameKind::StackEntry),
                _ => None,
            },
            _ => None,
        }
    }

    fn is_router_entries_expr(&self, e: &Expr) -> bool {
        match e {
            Expr::Typed(inner, _, _) => self.is_router_entries_expr(inner),
            Expr::Call(fn_name, args, _)
                if fn_name == "stack"
                    && matches!(args.as_slice(), [Expr::Ident(s, _)] if s == self.slot) =>
            {
                true
            }
            Expr::Member(inner, field, _)
                if field == "tabs"
                    && matches!(inner.as_ref(), Expr::Ident(s, _) if s == self.slot) =>
            {
                true
            }
            _ => false,
        }
    }

    fn narrow_cond(
        &self,
        cond: &Expr,
        entry_vars: &BTreeSet<String>,
    ) -> (Option<BTreeSet<String>>, Option<BTreeSet<String>>) {
        match cond {
            Expr::Typed(inner, _, _) => self.narrow_cond(inner, entry_vars),
            Expr::Unary(UnOp::Not, inner, _) => {
                let (t, e) = self.narrow_cond(inner, entry_vars);
                (e, t)
            }
            Expr::Binary(op @ (BinOp::Eq | BinOp::Ne), a, b, _) => {
                let (kind, lit) = if let Some(k) = self.route_name_kind(a, entry_vars) {
                    (k, literal_str(b))
                } else if let Some(k) = self.route_name_kind(b, entry_vars) {
                    (k, literal_str(a))
                } else {
                    return (None, None);
                };
                let Some(name) = lit else {
                    return (None, None);
                };
                match kind {
                    RouteNameKind::TopExact => {
                        let matched = BTreeSet::from([name.to_string()]);
                        let rest: BTreeSet<String> = self
                            .all_routes
                            .difference(&matched)
                            .cloned()
                            .collect();
                        if *op == BinOp::Eq {
                            (Some(matched), Some(rest))
                        } else {
                            (Some(rest), Some(matched))
                        }
                    }
                    RouteNameKind::StackEntry => {
                        let matched = self
                            .subtrees
                            .get(name)
                            .cloned()
                            .unwrap_or_else(|| BTreeSet::from([name.to_string()]));
                        if *op == BinOp::Eq {
                            (Some(matched), None)
                        } else {
                            (None, Some(matched))
                        }
                    }
                }
            }
            Expr::Binary(BinOp::And, a, b, _) => {
                let (at, _) = self.narrow_cond(a, entry_vars);
                let (bt, _) = self.narrow_cond(b, entry_vars);
                let then = match (at, bt) {
                    (Some(x), Some(y)) => Some(x.intersection(&y).cloned().collect()),
                    (Some(x), None) | (None, Some(x)) => Some(x),
                    (None, None) => None,
                };
                (then, None)
            }
            Expr::Binary(BinOp::Or, a, b, _) => {
                let (at, ae) = self.narrow_cond(a, entry_vars);
                let (bt, be) = self.narrow_cond(b, entry_vars);
                let then = match (at, bt) {
                    (Some(x), Some(y)) => Some(x.union(&y).cloned().collect()),
                    _ => None,
                };
                let otherwise = match (ae, be) {
                    (Some(x), Some(y)) => Some(x.intersection(&y).cloned().collect()),
                    (Some(x), None) | (None, Some(x)) => Some(x),
                    (None, None) => None,
                };
                (then, otherwise)
            }
            _ => (None, None),
        }
    }
}

fn intersect_routes(current: &BTreeSet<String>, limit: Option<&BTreeSet<String>>) -> BTreeSet<String> {
    match limit {
        Some(allowed) => current.intersection(allowed).cloned().collect(),
        None => current.clone(),
    }
}

/// Warn on `render=build` / `render=cached` apps when the first visible
/// non-lazy `image` in document order sits inside `SecondaryContext`
/// (`lower-lcp-secondary-resource`).
pub(crate) fn check_warnings(checked: &Checked<'_>, out: &mut Vec<LowerError>) {
    let Some(routes) = &checked.file.routes else {
        return;
    };
    let mut all_routes = BTreeSet::new();
    let mut static_routes = BTreeSet::new();
    for row in &routes.rows {
        all_routes.insert(row.name.clone());
        if matches!(route_render(row), "build" | "cached") {
            static_routes.insert(row.name.clone());
        }
    }
    if static_routes.is_empty() {
        return;
    }

    let mut subtrees: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for row in &routes.rows {
        subtrees
            .entry(row.name.clone())
            .or_default()
            .insert(row.name.clone());
        let mut parent = row.parent;
        while let Some(p) = parent {
            if let Some(prow) = routes.rows.get(p) {
                subtrees
                    .entry(prow.name.clone())
                    .or_default()
                    .insert(row.name.clone());
                parent = prow.parent;
            } else {
                break;
            }
        }
    }

    let root = &checked.expanded.root;
    let empty_entries = BTreeSet::new();
    let mut route_name_derives = BTreeSet::new();
    let mut ctx = RouteContext {
        slot: &routes.slot,
        all_routes: all_routes.clone(),
        static_routes,
        subtrees,
        route_name_derives: BTreeSet::new(),
    };
    for _ in 0..=root.derives.len() {
        let before = route_name_derives.len();
        ctx.route_name_derives = route_name_derives.clone();
        for d in &root.derives {
            if ctx.route_name_kind(&d.expr, &empty_entries) == Some(RouteNameKind::TopExact) {
                route_name_derives.insert(d.name.clone());
            }
        }
        if route_name_derives.len() == before {
            break;
        }
    }
    ctx.route_name_derives = route_name_derives;

    let tracer = SecondaryTracer::new(root, &checked.file.fns);
    let mut emitted = BTreeSet::new();
    let checking = Checking::new(checked);
    let joins: Rc<RefCell<Vec<Option<BranchJoin>>>> = Rc::new(RefCell::new(Vec::new()));
    let descend_joins = Rc::clone(&joins);
    let init = WarningState {
        active_routes: all_routes,
        in_nav_root: false,
        secondary: None,
        visibility_hidden: false,
        locals: Vec::new(),
        entry_vars: empty_entries,
        found: Rc::new(Cell::new(false)),
    };
    for (visit, state, entering) in
        checking
            .expanded()
            .structure()
            .events_regions_with(init, |visit, state| {
                if let Some(cond) = visit.condition() {
                    if state.active_routes.is_disjoint(&ctx.static_routes) || state.found.get() {
                        descend_joins.borrow_mut().push(None);
                        return [None, None];
                    }
                    let branch_secondary = state.secondary.or_else(|| {
                        tracer
                            .expr_reads_secondary(cond, &state.locals, MAX_FN_DEPTH)
                            .then_some(SecondaryReason::SecondaryResource)
                    });
                    let (then_limit, else_limit) = ctx.narrow_cond(cond, &state.entry_vars);
                    let then_routes = intersect_routes(&state.active_routes, then_limit.as_ref());
                    let else_routes = intersect_routes(&state.active_routes, else_limit.as_ref());
                    let then_live = !then_routes.is_disjoint(&ctx.static_routes);
                    let else_live = !else_routes.is_disjoint(&ctx.static_routes);
                    let then_found = Rc::new(Cell::new(false));
                    let else_found = Rc::new(Cell::new(false));
                    descend_joins.borrow_mut().push(Some(BranchJoin {
                        then_live,
                        then_found: Rc::clone(&then_found),
                        else_live,
                        else_found: Rc::clone(&else_found),
                    }));
                    let then_state = then_live.then(|| WarningState {
                        active_routes: then_routes,
                        in_nav_root: state.in_nav_root,
                        secondary: branch_secondary,
                        visibility_hidden: state.visibility_hidden,
                        locals: state.locals.clone(),
                        entry_vars: state.entry_vars.clone(),
                        found: then_found,
                    });
                    let else_state = else_live.then(|| WarningState {
                        active_routes: else_routes,
                        in_nav_root: state.in_nav_root,
                        secondary: branch_secondary,
                        visibility_hidden: state.visibility_hidden,
                        locals: state.locals.clone(),
                        entry_vars: state.entry_vars.clone(),
                        found: else_found,
                    });
                    return [then_state, else_state];
                }
                if let Some((subject, var)) = visit.option_match() {
                    if state.active_routes.is_disjoint(&ctx.static_routes) || state.found.get() {
                        descend_joins.borrow_mut().push(None);
                        return [None, None];
                    }
                    let reads = tracer.expr_reads_secondary(subject, &state.locals, MAX_FN_DEPTH);
                    let branch_secondary = state
                        .secondary
                        .or_else(|| reads.then_some(SecondaryReason::SecondaryResource));
                    let mut some_locals = state.locals.clone();
                    some_locals.push((var.to_string(), reads));
                    let some_found = Rc::new(Cell::new(false));
                    let none_found = Rc::new(Cell::new(false));
                    descend_joins.borrow_mut().push(Some(BranchJoin {
                        then_live: true,
                        then_found: Rc::clone(&some_found),
                        else_live: true,
                        else_found: Rc::clone(&none_found),
                    }));
                    return [
                        Some(WarningState {
                            active_routes: state.active_routes.clone(),
                            in_nav_root: state.in_nav_root,
                            secondary: branch_secondary,
                            visibility_hidden: state.visibility_hidden,
                            locals: some_locals,
                            entry_vars: state.entry_vars.clone(),
                            found: some_found,
                        }),
                        Some(WarningState {
                            active_routes: state.active_routes.clone(),
                            in_nav_root: state.in_nav_root,
                            secondary: branch_secondary,
                            visibility_hidden: state.visibility_hidden,
                            locals: state.locals.clone(),
                            entry_vars: state.entry_vars.clone(),
                            found: none_found,
                        }),
                    ];
                }
                if state.active_routes.is_disjoint(&ctx.static_routes) || state.found.get() {
                    return [None, None];
                }
                if let Some((tag, positional, attrs)) = visit.element() {
                    let Some(step) = classify_element(tag, positional, attrs, state, &ctx) else {
                        return [None, None];
                    };
                    if step.is_hero_candidate {
                        return [None, None];
                    }
                    let child_found = if step.is_route_child {
                        // Sibling routes under one navigation root are mutually exclusive.
                        Rc::new(Cell::new(false))
                    } else {
                        Rc::clone(&state.found)
                    };
                    return [
                        Some(WarningState {
                            active_routes: step.child_routes,
                            in_nav_root: if step.is_route_child {
                                true
                            } else {
                                state.in_nav_root || step.has_nav_key
                            },
                            secondary: step.child_secondary,
                            visibility_hidden: step.child_vis_hidden,
                            locals: state.locals.clone(),
                            entry_vars: state.entry_vars.clone(),
                            found: child_found,
                        }),
                        None,
                    ];
                }
                if let Some((_, var, index, list, _)) = visit.repetition() {
                    let reads = tracer.expr_reads_secondary(list, &state.locals, MAX_FN_DEPTH);
                    let body_secondary = state
                        .secondary
                        .or_else(|| reads.then_some(SecondaryReason::SecondaryResource));
                    let mut inner_locals = state.locals.clone();
                    inner_locals.push((var.to_string(), reads));
                    if let Some(idx) = index {
                        inner_locals.push((idx.to_string(), false));
                    }
                    let mut inner_entries = state.entry_vars.clone();
                    if ctx.is_router_entries_expr(list) {
                        inner_entries.insert(var.to_string());
                    }
                    // A `for` list may be empty at render time, so isolate `body_found`.
                    return [
                        Some(WarningState {
                            active_routes: state.active_routes.clone(),
                            in_nav_root: state.in_nav_root,
                            secondary: body_secondary,
                            visibility_hidden: state.visibility_hidden,
                            locals: inner_locals,
                            entry_vars: inner_entries,
                            found: Rc::new(Cell::new(false)),
                        }),
                        None,
                    ];
                }
                if visit.component_use().is_some() {
                    return [Some(state.clone()), None];
                }
                [None, None]
            })
    {
        if !entering {
            if visit.condition().is_some() || visit.option_match().is_some() {
                if let Some(join) = joins.borrow_mut().pop().expect("balanced branch join") {
                    let joined = match (join.then_live, join.else_live) {
                        (true, true) => join.then_found.get() && join.else_found.get(),
                        (true, false) => join.then_found.get(),
                        (false, true) => join.else_found.get(),
                        (false, false) => state.found.get(),
                    };
                    state.found.set(joined);
                }
            }
            continue;
        }
        if state.active_routes.is_disjoint(&ctx.static_routes) || state.found.get() {
            continue;
        }
        if let Some((tag, positional, attrs)) = visit.element() {
            let Some(step) = classify_element(tag, positional, attrs, &state, &ctx) else {
                continue;
            };
            if step.is_hero_candidate {
                let reason = step.child_secondary.or_else(|| {
                    image_src_expr(positional, attrs)
                        .filter(|e| tracer.expr_reads_secondary(e, &state.locals, MAX_FN_DEPTH))
                        .map(|_| SecondaryReason::SecondaryResource)
                });
                if let Some(reason) = reason {
                    let span = visit.span();
                    if emitted.insert((span.source_id, span.line, span.col)) {
                        out.push(LowerError {
                            id: WARNING_ID,
                            message: format!(
                                "first visible non-lazy `image` in document order sits {}: on `render=build` / `render=cached` routes this risks selecting a secondary image instead of the primary LCP hero. Mark secondary images `loading=\"lazy\"` or `fetchpriority=\"low\"`, place the primary hero earlier in document order, or suppress with `// exact-accept {WARNING_ID}`",
                                reason.describe()
                            ),
                            span,
                        });
                    }
                }
                state.found.set(true);
            }
        }
    }
}

#[derive(Clone)]
struct WarningState {
    active_routes: BTreeSet<String>,
    in_nav_root: bool,
    secondary: Option<SecondaryReason>,
    visibility_hidden: bool,
    locals: Vec<(String, bool)>,
    entry_vars: BTreeSet<String>,
    found: Rc<Cell<bool>>,
}

struct BranchJoin {
    then_live: bool,
    then_found: Rc<Cell<bool>>,
    else_live: bool,
    else_found: Rc<Cell<bool>>,
}

struct ElementStep {
    child_routes: BTreeSet<String>,
    is_route_child: bool,
    has_nav_key: bool,
    child_secondary: Option<SecondaryReason>,
    child_vis_hidden: bool,
    is_hero_candidate: bool,
}

fn classify_element(
    tag: &str,
    positional: &[Expr],
    attrs: &[Attr],
    state: &WarningState,
    ctx: &RouteContext<'_>,
) -> Option<ElementStep> {
    // Skip containers hidden on initial paint.
    if attr_literal(attrs, "display")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("none"))
        || attr_bool(attrs, "inert") == Some(true)
        || tag == "dialog"
        || has_popover(attrs)
        || attr_literal(attrs, "defer").is_some_and(|v| matches!(v.trim(), "open" | "idle"))
    {
        return None;
    }
    let mut child_vis_hidden = state.visibility_hidden;
    if let Some(vis) = attr_literal(attrs, "visibility") {
        let trimmed = vis.trim();
        if trimmed.eq_ignore_ascii_case("visible") {
            child_vis_hidden = false;
        } else if trimmed.eq_ignore_ascii_case("hidden")
            || trimmed.eq_ignore_ascii_case("collapse")
        {
            child_vis_hidden = true;
        }
    }
    let has_nav_key = attrs.iter().any(|a| a.name == "navigationKey");
    let has_nav_back = attrs.iter().any(|a| a.name == "navigationBack");
    let is_route_child = state.in_nav_root && has_nav_key && !has_nav_back;
    let mut child_routes = state.active_routes.clone();
    if is_route_child {
        if let Some(key) = attr_literal(attrs, "navigationKey") {
            if let Some(sub) = ctx.subtrees.get(key) {
                child_routes = intersect_routes(&state.active_routes, Some(sub));
            }
        }
    }
    if child_routes.is_disjoint(&ctx.static_routes) {
        return None;
    }
    let child_secondary = state
        .secondary
        .or_else(|| element_secondary_reason(tag, attrs));
    let is_hero_candidate = tag == "image"
        && !child_vis_hidden
        && !is_lazy_or_low_priority(attrs)
        && image_src_expr(positional, attrs).is_some_and(|e| !is_non_hero_src(e));
    Some(ElementStep {
        child_routes,
        is_route_child,
        has_nav_key,
        child_secondary,
        child_vis_hidden,
        is_hero_candidate,
    })
}

#[cfg(test)]
mod tests {
    use super::{check_refusals, REFUSAL_ID, WARNING_ID};
    use crate::error::Refusals;
    use crate::warnings::{warnings, WarningSelection};

    fn hero_refusals(src: &str) -> Vec<crate::LowerError> {
        let file = contract_syntax::parse(src).unwrap();
        let checked = contract_types::check(&file, crate::tags::style).unwrap();
        let mut refusals = Refusals::new();
        check_refusals(&checked, &mut refusals);
        refusals
            .into_vec()
            .into_iter()
            .filter(|e| e.id == REFUSAL_ID)
            .collect()
    }

    fn hero_warnings(src: &str) -> Vec<crate::LowerError> {
        let file = contract_syntax::parse(src).unwrap();
        let checked = contract_types::check(&file, crate::tags::style).unwrap();
        warnings(&checked, &WarningSelection::new(20, [src]))
            .into_iter()
            .filter(|w| w.id == WARNING_ID)
            .collect()
    }

    #[test]
    fn refuses_fetchpriority_high_in_every_secondary_context() {
        let cases = [
            // Inside <aside>
            r#"component App
  view
    aside
      image "https://example.com/ad.jpg" fetchpriority="high"
"#,
            // Inside role="complementary"
            r#"component App
  view
    column role="complementary"
      image "https://example.com/ad.jpg" fetchpriority="high"
"#,
            // Inside <dialog>
            r#"component App
  view
    dialog
      image "https://example.com/modal.jpg" fetchpriority="high"
"#,
            // Inside defer="shown"
            r#"component App
  view
    column defer="shown"
      image "https://example.com/deferred.jpg" fetchpriority="high"
"#,
            // Image src reading a role=secondary resource
            r#"shape Rec
  img: string

component App
  resource rec = fetchRec() as shape Rec role=secondary
  view
    image rec.img fetchpriority="high"
"#,
            // Gated by a `when` on a role=secondary resource
            r#"shape Rec
  ready: bool

component App
  resource rec = fetchRec() as shape Rec role=secondary
  view
    if rec.ready
      image "https://example.com/promo.jpg" fetchpriority="high"
"#,
            // Gated by a `match` on a role=secondary resource
            r#"shape Rec
  img: string

component App
  resource rec = fetchRec() as shape option<Rec> role=secondary
  view
    match rec
      case some(r)
        image r.img fetchpriority="high"
      case none
        text "empty"
"#,
        ];
        for src in cases {
            let errs = hero_refusals(src);
            assert_eq!(errs.len(), 1, "expected refusal for:\n{src}\ngot: {errs:?}");
        }
    }

    #[test]
    fn admits_fetchpriority_high_on_primary_hero_and_low_in_secondary() {
        let ok_primary = r#"shape Hero
  img: string

component App
  resource hero = fetchHero() as shape Hero role=primary
  view
    main
      image hero.img fetchpriority="high"
"#;
        assert!(hero_refusals(ok_primary).is_empty());

        let ok_low_in_aside = r#"component App
  view
    aside
      image "https://example.com/ad.jpg" fetchpriority="low"
"#;
        assert!(hero_refusals(ok_low_in_aside).is_empty());
    }

    #[test]
    fn warns_when_first_visible_non_lazy_image_is_in_secondary_context_on_build_or_cached() {
        let secondary_aside = r#"routes nav
  home "/" render=build

component App
  view
    column
      aside
        image "https://example.com/sidebar.jpg"
      main
        image "https://example.com/hero.jpg"
"#;
        let hits = hero_warnings(secondary_aside);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].message.contains("aside"), "{}", hits[0].message);

        let secondary_resource = r#"routes nav
  home "/" render=cached

shape Rec
  thumb: string

component App
  resource rec = fetchRec() as shape Rec role=secondary
  view
    column
      image rec.thumb
      image "https://example.com/hero.jpg"
"#;
        let hits = hero_warnings(secondary_resource);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(
            hits[0].message.contains("role=secondary"),
            "{}",
            hits[0].message
        );
    }

    #[test]
    fn silent_when_primary_hero_comes_first_secondary_is_lazy_non_static_or_accepted() {
        // Primary hero comes first; later <aside> image does not warn.
        let hero_first = r#"routes nav
  home "/" render=build

component App
  view
    column
      main
        image "https://example.com/hero.jpg"
      aside
        image "https://example.com/sidebar.jpg"
"#;
        assert!(hero_warnings(hero_first).is_empty());

        // Earlier <aside> image is explicitly lazy; primary hero follows.
        let lazy_aside = r#"routes nav
  home "/" render=cached

component App
  view
    column
      aside
        image "https://example.com/sidebar.jpg" loading="lazy"
      main
        image "https://example.com/hero.jpg"
"#;
        assert!(hero_warnings(lazy_aside).is_empty());

        // Earlier <dialog> is not visible on initial paint.
        let closed_dialog = r#"routes nav
  home "/" render=build

component App
  view
    column
      dialog
        image "https://example.com/modal.jpg"
      main
        image "https://example.com/hero.jpg"
"#;
        assert!(hero_warnings(closed_dialog).is_empty());

        // `render=request` only app does not warn.
        let request_only = r#"routes nav
  home "/" render=request

component App
  view
    aside
      image "https://example.com/sidebar.jpg"
"#;
        assert!(hero_warnings(request_only).is_empty());

        // Suppressed via `// exact-accept lower-lcp-secondary-resource`.
        let accepted = r#"routes nav
  home "/" render=build

component App
  view
    aside
      // exact-accept lower-lcp-secondary-resource
      image "https://example.com/sidebar.jpg"
"#;
        assert!(hero_warnings(accepted).is_empty());
    }
}

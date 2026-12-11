//! `lower-cached-route-varies-user-agent`: reading any of the six
//! `Vary: User-Agent` viewport fields (`width`, `height`, `pointer`, `hover`,
//! `anyPointer`, `anyHover`) from `exactViewport()` on a `render=cached` route
//! (or on the shared root reaching one).
//!
//! Because HTTP caches cannot split on viewport dimensions or input
//! capabilities without varying on `User-Agent`, reading these fields during a
//! cached server render fragments the CDN cache. Prefer CSS `@media` queries
//! (or fluid CSS units) so one cached HTML response serves every device, or
//! move the route to `render=request` when server HTML must branch on them.

use crate::LowerError;
use contract_checking::Checking;
use contract_syntax::{
    Attr, BinOp, Component, Expr, FnDecl, Owner, RouteDecl, Span, TemplatePart, UnOp,
};
use contract_types::Checked;
use std::collections::{BTreeMap, BTreeSet};

const ID: &str = "lower-cached-route-varies-user-agent";
const MAX_FN_DEPTH: u32 = 4;

/// The six `exactViewport()` fields that require `Vary: User-Agent` when read
/// during server rendering, paired with their CSS `@media` / fluid alternatives.
const VARY_UA_FIELDS: &[(&str, &str)] = &[
    (
        "width",
        "`@media (min-width: ...)` / `@media (max-width: ...)` or fluid CSS units (`vw`, `clamp()`)",
    ),
    (
        "height",
        "CSS viewport height units (`vh`, `dvh`, `svh`) or layout constraints",
    ),
    ("pointer", "`@media (pointer: fine)` / `@media (pointer: coarse)`"),
    ("hover", "`@media (hover: hover)` / `@media (hover: none)`"),
    (
        "anyPointer",
        "`@media (any-pointer: fine)` / `@media (any-pointer: coarse)`",
    ),
    (
        "anyHover",
        "`@media (any-hover: hover)` / `@media (any-hover: none)`",
    ),
];

fn field_alternative(field: &str) -> Option<&'static str> {
    VARY_UA_FIELDS
        .iter()
        .find(|(name, _)| *name == field)
        .map(|(_, alt)| *alt)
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
enum LocalOrigin {
    Viewport,
    Other,
}

struct Tracer<'a> {
    fns: &'a [FnDecl],
    /// Root/hoisted names holding an `exactViewport()` record.
    vp_vars: BTreeSet<String>,
    /// For each derive (or root state), the `Vary: User-Agent` `(field, span)`
    /// reads reachable through its expression.
    derive_reads: BTreeMap<String, Vec<(&'static str, Span)>>,
}

impl<'a> Tracer<'a> {
    fn new(root: &Component, fns: &'a [FnDecl]) -> Self {
        let mut vp_vars: BTreeSet<String> = root
            .resources
            .iter()
            .filter(|r| r.source == "exactViewport")
            .map(|r| r.name.clone())
            .collect();
        // Fixed point: derives and states aliasing an `exactViewport()` binding.
        for _ in 0..=root.derives.len() + root.states.len() {
            let before = vp_vars.len();
            for b in root.derives.iter().chain(&root.states) {
                if is_viewport_expr(&b.expr, &vp_vars, fns, &[], MAX_FN_DEPTH) {
                    vp_vars.insert(b.name.clone());
                }
            }
            if vp_vars.len() == before {
                break;
            }
        }
        let mut tracer = Self {
            fns,
            vp_vars,
            derive_reads: BTreeMap::new(),
        };
        // Fixed point: propagate `Vary: User-Agent` reads across derives.
        for _ in 0..=root.derives.len() {
            let mut changed = false;
            for d in &root.derives {
                let mut reads = Vec::new();
                tracer.collect_expr(&d.expr, &[], MAX_FN_DEPTH, &mut reads);
                dedup_reads(&mut reads);
                let entry = tracer.derive_reads.entry(d.name.clone()).or_default();
                if *entry != reads {
                    *entry = reads;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        tracer
    }

    fn is_viewport(&self, e: &Expr, locals: &[(String, LocalOrigin)], depth: u32) -> bool {
        is_viewport_expr(e, &self.vp_vars, self.fns, locals, depth)
    }

    fn is_viewport_option(&self, e: &Expr, locals: &[(String, LocalOrigin)], depth: u32) -> bool {
        match e {
            Expr::Some(inner, _) | Expr::Typed(inner, _, _) => {
                self.is_viewport(inner, locals, depth)
            }
            Expr::Ternary(_, y, n, _) => {
                self.is_viewport_option(y, locals, depth)
                    || self.is_viewport_option(n, locals, depth)
            }
            _ => false,
        }
    }

    fn collect_expr(
        &self,
        e: &Expr,
        locals: &[(String, LocalOrigin)],
        depth: u32,
        out: &mut Vec<(&'static str, Span)>,
    ) {
        match e {
            Expr::Number(..) | Expr::Str(..) | Expr::Bool(..) | Expr::None(_) => {}
            Expr::Ident(name, _) => {
                if locals.iter().any(|(l, _)| l == name) {
                    return;
                }
                if let Some(reads) = self.derive_reads.get(name) {
                    out.extend(reads.iter().copied());
                }
            }
            Expr::Member(inner, field, span) => {
                if let Some((canonical_field, _)) =
                    VARY_UA_FIELDS.iter().find(|(f, _)| *f == field.as_str())
                {
                    if self.is_viewport(inner, locals, depth) {
                        out.push((*canonical_field, *span));
                    }
                }
                self.collect_expr(inner, locals, depth, out);
            }
            Expr::Call(name, args, _) => {
                for a in args {
                    self.collect_expr(a, locals, depth, out);
                }
                if depth > 0 {
                    if let Some(f) = self.fns.iter().find(|f| &f.name == name) {
                        let callee_locals: Vec<(String, LocalOrigin)> = f
                            .params
                            .iter()
                            .zip(args)
                            .map(|(p, a)| {
                                let origin = if self.is_viewport(a, locals, depth) {
                                    LocalOrigin::Viewport
                                } else {
                                    LocalOrigin::Other
                                };
                                (p.name.clone(), origin)
                            })
                            .collect();
                        if callee_locals
                            .iter()
                            .any(|(_, o)| *o == LocalOrigin::Viewport)
                        {
                            self.collect_expr(&f.body, &callee_locals, depth - 1, out);
                        }
                    }
                }
            }
            Expr::NamedArg(_, inner, _)
            | Expr::Unary(_, inner, _)
            | Expr::Some(inner, _)
            | Expr::Typed(inner, _, _) => {
                self.collect_expr(inner, locals, depth, out);
            }
            Expr::Binary(_, a, b, _) => {
                self.collect_expr(a, locals, depth, out);
                self.collect_expr(b, locals, depth, out);
            }
            Expr::Ternary(cond, yes, no, _) => {
                self.collect_expr(cond, locals, depth, out);
                self.collect_expr(yes, locals, depth, out);
                self.collect_expr(no, locals, depth, out);
            }
            Expr::Template(parts, _) => {
                for part in parts {
                    if let TemplatePart::Expr(inner) = part {
                        self.collect_expr(inner, locals, depth, out);
                    }
                }
            }
            Expr::List(items, _) => {
                for item in items {
                    self.collect_expr(item, locals, depth, out);
                }
            }
            Expr::Let {
                name, value, body, ..
            } => {
                self.collect_expr(value, locals, depth, out);
                let mut inner = locals.to_vec();
                let origin = if self.is_viewport(value, locals, depth) {
                    LocalOrigin::Viewport
                } else {
                    LocalOrigin::Other
                };
                inner.push((name.clone(), origin));
                self.collect_expr(body, &inner, depth, out);
            }
            Expr::Match {
                subject,
                var,
                some,
                none,
                ..
            } => {
                self.collect_expr(subject, locals, depth, out);
                let mut inner = locals.to_vec();
                let origin = if self.is_viewport_option(subject, locals, depth) {
                    LocalOrigin::Viewport
                } else {
                    LocalOrigin::Other
                };
                inner.push((var.clone(), origin));
                self.collect_expr(some, &inner, depth, out);
                self.collect_expr(none, locals, depth, out);
            }
            Expr::Arrow { params, body, .. } => {
                let mut inner = locals.to_vec();
                for p in params {
                    inner.push((p.clone(), LocalOrigin::Other));
                }
                self.collect_expr(body, &inner, depth, out);
            }
        }
    }
}

fn is_viewport_expr(
    e: &Expr,
    vp_vars: &BTreeSet<String>,
    fns: &[FnDecl],
    locals: &[(String, LocalOrigin)],
    depth: u32,
) -> bool {
    match e {
        Expr::Ident(name, _) => match locals.iter().rev().find(|(l, _)| l == name) {
            Some((_, origin)) => *origin == LocalOrigin::Viewport,
            None => vp_vars.contains(name),
        },
        Expr::Typed(inner, _, _) | Expr::NamedArg(_, inner, _) => {
            is_viewport_expr(inner, vp_vars, fns, locals, depth)
        }
        Expr::Ternary(_, y, n, _) => {
            is_viewport_expr(y, vp_vars, fns, locals, depth)
                || is_viewport_expr(n, vp_vars, fns, locals, depth)
        }
        Expr::Let {
            name, value, body, ..
        } => {
            let mut inner = locals.to_vec();
            let origin = if is_viewport_expr(value, vp_vars, fns, locals, depth) {
                LocalOrigin::Viewport
            } else {
                LocalOrigin::Other
            };
            inner.push((name.clone(), origin));
            is_viewport_expr(body, vp_vars, fns, &inner, depth)
        }
        Expr::Call(name, args, _) if depth > 0 => {
            let Some(f) = fns.iter().find(|f| &f.name == name) else {
                return false;
            };
            let callee_locals: Vec<(String, LocalOrigin)> = f
                .params
                .iter()
                .zip(args)
                .map(|(p, a)| {
                    let origin = if is_viewport_expr(a, vp_vars, fns, locals, depth) {
                        LocalOrigin::Viewport
                    } else {
                        LocalOrigin::Other
                    };
                    (p.name.clone(), origin)
                })
                .collect();
            is_viewport_expr(&f.body, vp_vars, fns, &callee_locals, depth - 1)
        }
        _ => false,
    }
}

fn dedup_reads(reads: &mut Vec<(&'static str, Span)>) {
    let mut seen = BTreeSet::new();
    reads.retain(|(field, span)| seen.insert((*field, span.source_id, span.line, span.col)));
}

struct RouteContext<'a> {
    slot: &'a str,
    all_routes: BTreeSet<String>,
    cached_routes: BTreeSet<String>,
    /// For each route name, itself plus every descendant route in `routes.rows`.
    subtrees: BTreeMap<String, BTreeSet<String>>,
    /// Derives whose expression evaluates directly to the active route's name (`top(slot).name`).
    route_name_derives: BTreeSet<String>,
    /// Arm-owned state initializers and resource args/gates keyed by `(region_tag, arm)`.
    arm_exprs: BTreeMap<(u32, u8), Vec<&'a Expr>>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RouteNameKind {
    /// `top(slot).name` (or a derive equal to it): names the exact active route.
    TopExact,
    /// `entry.name` inside `for entry in stack(slot)`: may match an ancestor on the stack.
    StackEntry,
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

    /// Returns `(then_allowed, else_allowed)` route-name restrictions implied by `cond`.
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
                    (k, string_literal(b))
                } else if let Some(k) = self.route_name_kind(b, entry_vars) {
                    (k, string_literal(a))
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
                        // Other stack entries can still match when `entry.name != name`, so
                        // only the equality branch narrows the reachable routes.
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

fn string_literal(e: &Expr) -> Option<&str> {
    match e {
        Expr::Str(s, _) => Some(s.as_str()),
        Expr::Typed(inner, _, _) => string_literal(inner),
        _ => None,
    }
}

fn literal_attr<'a>(attrs: &'a [Attr], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .rev()
        .find(|a| a.name == name)
        .and_then(|a| string_literal(&a.value))
}

fn intersect_routes(current: &BTreeSet<String>, limit: Option<&BTreeSet<String>>) -> BTreeSet<String> {
    match limit {
        Some(allowed) => current.intersection(allowed).cloned().collect(),
        None => current.clone(),
    }
}

fn format_route_label(cached: &[&str]) -> String {
    match cached {
        [one] => format!("route `{one}`"),
        many => format!(
            "cached routes {}",
            many.iter()
                .map(|r| format!("`{r}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn record_reads(
    reads: &[(&'static str, Span)],
    active_routes: &BTreeSet<String>,
    cached_routes: &BTreeSet<String>,
    emitted: &mut BTreeSet<(u32, u32, u32, &'static str)>,
    out: &mut Vec<LowerError>,
) {
    if reads.is_empty() {
        return;
    }
    let reached: Vec<&str> = active_routes
        .iter()
        .filter(|r| cached_routes.contains(r.as_str()))
        .map(String::as_str)
        .collect();
    if reached.is_empty() {
        return;
    }
    let route_label = format_route_label(&reached);
    for &(field, span) in reads {
        if !emitted.insert((span.source_id, span.line, span.col, field)) {
            continue;
        }
        let alt = field_alternative(field).unwrap_or("CSS `@media` queries");
        out.push(LowerError {
            id: ID,
            message: format!(
                "{route_label} is `render=cached` and reads `exactViewport().{field}`: varying cached HTML on `{field}` forces `Vary: User-Agent` and fragments CDN caching. Prefer {alt}, change the route to `render=request`, or suppress with `// exact-accept {ID}`"
            ),
            span,
        });
    }
}

#[derive(Clone)]
struct WalkState {
    active_routes: BTreeSet<String>,
    in_nav_root: bool,
    locals: Vec<(String, LocalOrigin)>,
    entry_vars: BTreeSet<String>,
}

fn check_view(
    checked: &Checked<'_>,
    tracer: &Tracer<'_>,
    ctx: &RouteContext<'_>,
    all_routes: &BTreeSet<String>,
    emitted: &mut BTreeSet<(u32, u32, u32, &'static str)>,
    out: &mut Vec<LowerError>,
) {
    if all_routes.is_disjoint(&ctx.cached_routes) {
        return;
    }
    let check_expr = |e: &Expr,
                      routes: &BTreeSet<String>,
                      loc: &[(String, LocalOrigin)],
                      emitted: &mut BTreeSet<(u32, u32, u32, &'static str)>,
                      out: &mut Vec<LowerError>| {
        let mut reads = Vec::new();
        tracer.collect_expr(e, loc, MAX_FN_DEPTH, &mut reads);
        record_reads(&reads, routes, &ctx.cached_routes, emitted, out);
    };
    let checking = Checking::new(checked);
    let init = WalkState {
        active_routes: all_routes.clone(),
        in_nav_root: false,
        locals: Vec::new(),
        entry_vars: BTreeSet::new(),
    };
    for (visit, state) in
        checking
            .expanded()
            .structure()
            .walk_regions_with(init, |visit, state| {
                if state.active_routes.is_disjoint(&ctx.cached_routes) {
                    return [None, None];
                }
                if let Some((_, _, attrs)) = visit.element() {
                    let has_nav_key = attrs.iter().any(|a| a.name == "navigationKey");
                    let has_nav_back = attrs.iter().any(|a| a.name == "navigationBack");
                    let mut child_routes = state.active_routes.clone();
                    // A route element carries a literal `navigationKey` naming its route
                    // (never the navigation root, which carries `navigationBack`).
                    if state.in_nav_root && has_nav_key && !has_nav_back {
                        if let Some(key) = literal_attr(attrs, "navigationKey") {
                            if let Some(sub) = ctx.subtrees.get(key) {
                                child_routes = intersect_routes(&state.active_routes, Some(sub));
                            }
                        }
                    }
                    if child_routes.is_disjoint(&ctx.cached_routes) {
                        return [None, None];
                    }
                    return [
                        Some(WalkState {
                            active_routes: child_routes,
                            in_nav_root: state.in_nav_root || has_nav_key,
                            locals: state.locals.clone(),
                            entry_vars: state.entry_vars.clone(),
                        }),
                        None,
                    ];
                }
                if let Some(cond) = visit.condition() {
                    let (then_limit, else_limit) = ctx.narrow_cond(cond, &state.entry_vars);
                    let then_routes = intersect_routes(&state.active_routes, then_limit.as_ref());
                    let else_routes = intersect_routes(&state.active_routes, else_limit.as_ref());
                    let then_state = (!then_routes.is_disjoint(&ctx.cached_routes)).then(|| {
                        WalkState {
                            active_routes: then_routes,
                            in_nav_root: state.in_nav_root,
                            locals: state.locals.clone(),
                            entry_vars: state.entry_vars.clone(),
                        }
                    });
                    let else_state = (!else_routes.is_disjoint(&ctx.cached_routes)).then(|| {
                        WalkState {
                            active_routes: else_routes,
                            in_nav_root: state.in_nav_root,
                            locals: state.locals.clone(),
                            entry_vars: state.entry_vars.clone(),
                        }
                    });
                    return [then_state, else_state];
                }
                if let Some((_, var, index, list, _)) = visit.repetition() {
                    let mut inner_locals = state.locals.clone();
                    inner_locals.push((var.to_string(), LocalOrigin::Other));
                    if let Some(idx) = index {
                        inner_locals.push((idx.to_string(), LocalOrigin::Other));
                    }
                    let mut inner_entries = state.entry_vars.clone();
                    if ctx.is_router_entries_expr(list) {
                        inner_entries.insert(var.to_string());
                    }
                    return [
                        Some(WalkState {
                            active_routes: state.active_routes.clone(),
                            in_nav_root: state.in_nav_root,
                            locals: inner_locals,
                            entry_vars: inner_entries,
                        }),
                        None,
                    ];
                }
                if let Some((subject, var)) = visit.option_match() {
                    let mut some_locals = state.locals.clone();
                    let origin = if tracer.is_viewport_option(subject, &state.locals, MAX_FN_DEPTH)
                    {
                        LocalOrigin::Viewport
                    } else {
                        LocalOrigin::Other
                    };
                    some_locals.push((var.to_string(), origin));
                    return [
                        Some(WalkState {
                            active_routes: state.active_routes.clone(),
                            in_nav_root: state.in_nav_root,
                            locals: some_locals,
                            entry_vars: state.entry_vars.clone(),
                        }),
                        Some(state.clone()),
                    ];
                }
                if visit.component_use().is_some() {
                    return [Some(state.clone()), None];
                }
                [None, None]
            })
    {
        if state.active_routes.is_disjoint(&ctx.cached_routes) {
            continue;
        }
        if let Some((_, positional, attrs)) = visit.element() {
            let has_nav_key = attrs.iter().any(|a| a.name == "navigationKey");
            let has_nav_back = attrs.iter().any(|a| a.name == "navigationBack");
            let mut child_routes = state.active_routes.clone();
            if state.in_nav_root && has_nav_key && !has_nav_back {
                if let Some(key) = literal_attr(attrs, "navigationKey") {
                    if let Some(sub) = ctx.subtrees.get(key) {
                        child_routes = intersect_routes(&state.active_routes, Some(sub));
                    }
                }
            }
            if !child_routes.is_disjoint(&ctx.cached_routes) {
                for p in positional {
                    check_expr(p, &child_routes, &state.locals, emitted, out);
                }
                for a in attrs {
                    if matches!(
                        crate::tags::attr(&a.name),
                        Some(crate::tags::AttrTarget::Handler(_))
                    ) {
                        continue;
                    }
                    check_expr(&a.value, &child_routes, &state.locals, emitted, out);
                }
            }
        } else if let Some(cond) = visit.condition() {
            check_expr(cond, &state.active_routes, &state.locals, emitted, out);
            if let Some(tag) = visit.region() {
                let (then_limit, else_limit) = ctx.narrow_cond(cond, &state.entry_vars);
                let then_routes = intersect_routes(&state.active_routes, then_limit.as_ref());
                let else_routes = intersect_routes(&state.active_routes, else_limit.as_ref());
                if let Some(exprs) = ctx.arm_exprs.get(&(tag, 0)) {
                    for e in exprs {
                        check_expr(e, &then_routes, &state.locals, emitted, out);
                    }
                }
                if let Some(exprs) = ctx.arm_exprs.get(&(tag, 1)) {
                    for e in exprs {
                        check_expr(e, &else_routes, &state.locals, emitted, out);
                    }
                }
            }
        } else if let Some((tag, var, index, list, key)) = visit.repetition() {
            check_expr(list, &state.active_routes, &state.locals, emitted, out);
            let mut inner_locals = state.locals.clone();
            inner_locals.push((var.to_string(), LocalOrigin::Other));
            if let Some(idx) = index {
                inner_locals.push((idx.to_string(), LocalOrigin::Other));
            }
            check_expr(key, &state.active_routes, &inner_locals, emitted, out);
            if let Some(exprs) = ctx.arm_exprs.get(&(tag, 0)) {
                for e in exprs {
                    check_expr(e, &state.active_routes, &inner_locals, emitted, out);
                }
            }
        } else if let Some((subject, var)) = visit.option_match() {
            check_expr(subject, &state.active_routes, &state.locals, emitted, out);
            if let Some(tag) = visit.region() {
                let mut some_locals = state.locals.clone();
                let origin = if tracer.is_viewport_option(subject, &state.locals, MAX_FN_DEPTH) {
                    LocalOrigin::Viewport
                } else {
                    LocalOrigin::Other
                };
                some_locals.push((var.to_string(), origin));
                if let Some(exprs) = ctx.arm_exprs.get(&(tag, 0)) {
                    for e in exprs {
                        check_expr(e, &state.active_routes, &some_locals, emitted, out);
                    }
                }
                if let Some(exprs) = ctx.arm_exprs.get(&(tag, 1)) {
                    for e in exprs {
                        check_expr(e, &state.active_routes, &state.locals, emitted, out);
                    }
                }
            }
        } else if let Some((_, _, args)) = visit.component_use() {
            for a in args {
                check_expr(&a.value, &state.active_routes, &state.locals, emitted, out);
            }
        }
    }
}

/// Emit `lower-cached-route-varies-user-agent` when a `render=cached` route
/// (or shared root reaching one) reads any of the six `Vary: User-Agent`
/// fields of `exactViewport()`.
pub(super) fn check(checked: &Checked<'_>, out: &mut Vec<LowerError>) {
    let Some(routes) = &checked.file.routes else {
        return;
    };
    let mut cached_routes = BTreeSet::new();
    let mut all_routes = BTreeSet::new();
    for row in &routes.rows {
        all_routes.insert(row.name.clone());
        if route_render(row) == "cached" {
            cached_routes.insert(row.name.clone());
        }
    }
    if cached_routes.is_empty() {
        return;
    }
    let root = &checked.expanded.root;
    if !root.resources.iter().any(|r| r.source == "exactViewport") {
        return;
    }

    // Build route subtrees (each route plus any nested child routes in `routes.rows`).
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

    let mut route_name_derives = BTreeSet::new();
    let empty_entries = BTreeSet::new();
    let mut ctx = RouteContext {
        slot: &routes.slot,
        all_routes: all_routes.clone(),
        cached_routes,
        subtrees,
        route_name_derives: BTreeSet::new(),
        arm_exprs: BTreeMap::new(),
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

    let tracer = Tracer::new(root, &checked.file.fns);
    let mut emitted = BTreeSet::new();

    // Root-owned states and resources run for every route (including cached routes).
    // Arm-owned states and resources are checked when walking their owning region arm.
    for (i, s) in root.states.iter().enumerate() {
        match checked.expanded.owners.get(i).copied().unwrap_or(Owner::Root) {
            Owner::Root | Owner::Instance => {
                let mut reads = Vec::new();
                tracer.collect_expr(&s.expr, &[], MAX_FN_DEPTH, &mut reads);
                record_reads(&reads, &all_routes, &ctx.cached_routes, &mut emitted, out);
            }
            Owner::Arm { tag, arm } => {
                ctx.arm_exprs.entry((tag, arm)).or_default().push(&s.expr);
            }
        }
    }
    for (i, r) in root.resources.iter().enumerate() {
        let owner = checked
            .expanded
            .resource_owners
            .get(i)
            .copied()
            .unwrap_or(Owner::Root);
        let mut exprs: Vec<&Expr> = r.args.iter().collect();
        if let Some(g) = &r.gate {
            exprs.push(g);
        }
        if let Some(each) = &r.each {
            exprs.push(&each.list);
            if let Some(k) = &each.key {
                exprs.push(k);
            }
        }
        match owner {
            Owner::Root | Owner::Instance => {
                let mut reads = Vec::new();
                for e in exprs {
                    tracer.collect_expr(e, &[], MAX_FN_DEPTH, &mut reads);
                }
                record_reads(&reads, &all_routes, &ctx.cached_routes, &mut emitted, out);
            }
            Owner::Arm { tag, arm } => {
                ctx.arm_exprs.entry((tag, arm)).or_default().extend(exprs);
            }
        }
    }

    check_view(checked, &tracer, &ctx, &all_routes, &mut emitted, out);
}

#[cfg(test)]
mod tests {
    use super::ID;
    use crate::warnings::{warnings, WarningSelection};

    fn vary_warnings(src: &str) -> Vec<crate::LowerError> {
        let file = contract_syntax::parse(src).unwrap();
        let checked = contract_types::check(&file, crate::tags::style).unwrap();
        warnings(&checked, &WarningSelection::new(20, [src]))
            .into_iter()
            .filter(|w| w.id == ID)
            .collect()
    }

    #[test]
    fn warns_on_cached_route_reading_width_and_pointer_directly_via_derive_fn_and_props() {
        let direct = r#"routes nav
  home "/" render=cached

shape V
  width: number
  pointer: string

component App
  resource vp = exactViewport() as shape V
  derive isWide = vp.width >= 900
  view
    column
      text (isWide ? "wide" : "narrow")
      text (vp.pointer == "coarse" ? "touch" : "mouse")
"#;
        let hits = vary_warnings(direct);
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(hits[0].message.contains("`home`"), "{}", hits[0].message);
        assert!(hits[0].message.contains("width"), "{}", hits[0].message);
        assert!(hits[0].message.contains("@media"), "{}", hits[0].message);
        assert!(hits[1].message.contains("pointer"), "{}", hits[1].message);

        // Through a `fn` helper and component props (root `App` declared first).
        let through_fn_and_prop = r#"routes nav
  article "/" render=cached

shape V
  hover: string
  anyPointer: string

fn canHover(v: V): bool = v.hover == "hover"

component App
  resource vp = exactViewport() as shape V
  view
    column
      Badge(active=canHover(vp))
      PointerRead(vp=vp)

component Badge
  props
    active: bool
  view
    text (active ? "hover" : "tap")

component PointerRead
  props
    vp: V
  view
    text vp.anyPointer
"#;
        let hits = vary_warnings(through_fn_and_prop);
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(hits.iter().any(|h| h.message.contains("`article`") && h.message.contains("hover")), "{hits:?}");
        assert!(hits.iter().any(|h| h.message.contains("`article`") && h.message.contains("anyPointer")), "{hits:?}");
    }

    #[test]
    fn silent_on_non_ua_preferences_request_routes_and_exact_accept() {
        // Non-UA preferences (`prefersColorScheme`, `prefersContrast`, `prefersReducedMotion`) do not trigger.
        let prefs = r#"routes nav
  home "/" render=cached

shape V
  prefersColorScheme: string
  prefersContrast: string
  prefersReducedMotion: bool

component App
  resource vp = exactViewport() as shape V
  view
    column
      text vp.prefersColorScheme
      text vp.prefersContrast
      text (vp.prefersReducedMotion ? "reduced" : "full")
"#;
        assert!(vary_warnings(prefs).is_empty());

        // `render=request` route alone does not warn.
        let request_only = r#"routes nav
  home "/" render=request

shape V
  width: number

component App
  resource vp = exactViewport() as shape V
  view
    text (vp.width >= 900 ? "wide" : "narrow")
"#;
        assert!(vary_warnings(request_only).is_empty());

        // Mixed app: reading `vp.width` only inside the `render=request` branch does not warn.
        let mixed = r#"routes nav
  home "/" render=cached
  settings "/settings" render=request

shape V
  width: number

component App
  resource vp = exactViewport() as shape V
  view
    column
      if top(nav).name == "home"
        text "Static cached home"
      if top(nav).name == "settings"
        text (vp.width >= 900 ? "wide" : "narrow")
"#;
        assert!(vary_warnings(mixed).is_empty());

        // Suppressed via `// exact-accept lower-cached-route-varies-user-agent`.
        let accepted = r#"routes nav
  home "/" render=cached

shape V
  width: number

component App
  resource vp = exactViewport() as shape V
  view
    // exact-accept lower-cached-route-varies-user-agent
    text (vp.width >= 900 ? "wide" : "narrow")
"#;
        assert!(vary_warnings(accepted).is_empty());
    }
}

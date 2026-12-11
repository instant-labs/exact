//! A child's standalone check, with the action parameters it leaves untyped
//! typed as the expanded root types them. Standalone, a use (`B(run=pick)`)
//! hides what `B` passes to `run`; the expanded root reads `B`'s handlers
//! and calls inlined. So a child that hands an untyped action on (directly or
//! through its own `derive`) or receives a mounted literal prop is mounted
//! under a synthetic root of its own subtree, and checked once more with the
//! single-pass action parameter types that expansion gives it.

use super::{check_component, Expansion};
use crate::{ComponentTypes, Sink, Ty, TypeError, Types};
use contract_syntax::inline::calls::shown;
use contract_syntax::{Attr, Binding, Component, Expr, File, Node, Param, RoutesDecl};
use std::collections::{BTreeMap, BTreeSet};

/// Synthetic names in the wrapper root: names no author can write.
const ROOT: &str = "@root";
const ROUTER: &str = "@router";
const ABOVE: &str = "@above:";
const PROP: &str = "@prop:";

/// Apply seeded parameter types onto unannotated action parameters of `c`.
/// Called immediately before and after parameter inference in `check_component`
/// so a seeded check keeps exact single-pass parity with the root (LLP 1088 §9.2).
pub(super) fn apply_inferred(c: &Component, ct: &mut ComponentTypes, inferred: &[Vec<Ty>]) {
    if inferred.is_empty() {
        return;
    }
    for (ai, action) in c.actions.iter().enumerate() {
        let Some(seeded) = inferred.get(ai) else {
            continue;
        };
        for (i, param) in action.params.iter().enumerate() {
            if param.ty.is_none() {
                if let Some(ty) = seeded.get(i) {
                    ct.actions[ai][i] = ty.clone();
                }
            }
        }
    }
}

/// Check the component at `index`, a child, standalone.
pub(crate) fn check(
    file: &File,
    index: usize,
    types: &mut Types,
    sink: &mut Sink,
    deferred_infer: &mut Vec<TypeError>,
) -> ComponentTypes {
    let child = &file.components[index];
    let unannotated = (child.actions.iter().flat_map(|a| &a.params)).any(|p| p.ty.is_none());
    // What a second check of the child must not find the first one left.
    let before = sink.errors.len();
    let lengths = unannotated.then(|| types.shapes.length_reads());
    let standalone = check_component(child, types, &Expansion::default(), &[], sink);
    // A child that annotates every parameter has none to seed, and one
    // whose own handlers and calls type them all needs no subtree check.
    let Some(lengths) = lengths else {
        return standalone;
    };
    let untyped = |name: &str| {
        (child.actions.iter().zip(&standalone.actions))
            .any(|(a, params)| a.name == name && !params.iter().all(Ty::is_complete))
    };
    let has_untyped = child
        .actions
        .iter()
        .zip(&standalone.actions)
        .any(|(_, params)| !params.iter().all(Ty::is_complete));
    if !has_untyped {
        return standalone;
    }
    let literals = mounted_literals(file, index, types);
    if !hands_on_action(child, untyped) && literals.is_empty() {
        return standalone;
    }
    let Some((seed, promoted_failed)) = expanded_parameters(file, index, types, &literals) else {
        return standalone;
    };
    let result = if seed == standalone.actions {
        standalone
    } else {
        // From the seed, the child's own handlers and calls are held to the
        // single-pass types its subtree gives (`type-argument` at its own call),
        // and any parameter the subtree leaves untyped is refused at its declaration.
        sink.errors.truncate(before);
        types.shapes.set_length_reads(lengths);
        check_component(child, types, &Expansion::default(), &seed, sink)
    };
    if promoted_failed {
        // Where the promoted check hit another refusal, defer this child's
        // cascade `type-cannot-infer` on unannotated parameters so the real
        // refusal from siblings or the root is reported ahead of it.
        let param_spans: BTreeSet<_> = child
            .actions
            .iter()
            .flat_map(|a| &a.params)
            .filter(|p| p.ty.is_none())
            .map(|p| p.span)
            .collect();
        let mut kept = Vec::with_capacity(sink.errors.len());
        for (i, err) in sink.errors.drain(..).enumerate() {
            if i >= before && err.id == "type-cannot-infer" && param_spans.contains(&err.span) {
                deferred_infer.push(err);
            } else {
                kept.push(err);
            }
        }
        sink.errors = kept;
    }
    result
}

/// Every derive in `child` that transitively mentions a name in `reaching`.
fn reaching_derives<'a>(
    child: &'a Component,
    mut reaching: BTreeSet<&'a str>,
) -> BTreeSet<&'a str> {
    loop {
        let mut added = false;
        for d in &child.derives {
            if !reaching.contains(d.name.as_str()) && expr_mentions(&d.expr, &reaching) {
                reaching.insert(d.name.as_str());
                added = true;
            }
        }
        if !added {
            return reaching;
        }
    }
}

fn expr_mentions(expr: &Expr, names: &BTreeSet<&str>) -> bool {
    expr.walk()
        .any(|e| matches!(e, Expr::Ident(n, _) | Expr::Call(n, ..) if names.contains(n.as_str())))
}

/// Whether `child` hands an untyped action on to a used component or provider,
/// directly or through its own `derive`s (`derive forward = pick`, `B(run=forward)`).
fn hands_on_action(child: &Component, untyped: impl Fn(&str) -> bool) -> bool {
    let initial: BTreeSet<&str> = child
        .actions
        .iter()
        .map(|a| a.name.as_str())
        .filter(|name| untyped(name))
        .collect();
    if initial.is_empty() {
        return false;
    }
    let reaching = reaching_derives(child, initial);
    child
        .provides
        .iter()
        .chain(&child.exposes)
        .any(|p| expr_mentions(&p.expr, &reaching))
        || Node::walk(&child.view)
            .any(|n| matches!(n, Node::Use { args, .. } if args.iter().any(|a| expr_mentions(&a.value, &reaching))))
}

/// The types the expanded subtree check gives the parameters of the child's
/// own actions, mounting the child under a synthetic wrapper root so its own
/// derives, props, and provides expand as they do under the real root.
/// Returns `None` when the child's subtree reaches the app's root, whose calls
/// `Shapes::free_calls` does not hold. The second tuple element reports whether
/// the promoted check encountered a non-`type-cannot-infer` refusal.
fn expanded_parameters(
    file: &File,
    index: usize,
    types: &mut Types,
    literals: &BTreeMap<String, Expr>,
) -> Option<(Vec<Vec<Ty>>, bool)> {
    let child = &file.components[index];
    let reached = file.component_tree(index);
    if reached[0] {
        return None;
    }
    let below: Vec<&Component> = (file.components.iter().zip(&reached).enumerate())
        .filter(|(i, (_, reached))| *i != index && **reached)
        .map(|(_, (c, _))| c)
        .collect();
    let mut wrapper = Component {
        name: ROOT.into(),
        props: Vec::new(),
        injects: Vec::new(),
        provides: Vec::new(),
        exposes: Vec::new(),
        slot: false,
        states: Vec::new(),
        persist: Vec::new(),
        derives: Vec::new(),
        resources: Vec::new(),
        mutations: Vec::new(),
        actions: Vec::new(),
        tasks: Vec::new(),
        sequences: Vec::new(),
        tools: Vec::new(),
        view: Vec::new(),
        params: Default::default(),
        anatomy: Default::default(),
        members: Default::default(),
        span: child.span,
    };
    let mut use_args = Vec::with_capacity(child.props.len());
    for prop in &child.props {
        let value = if let Some(lit) = literals.get(&prop.name) {
            lit.clone()
        } else {
            let synth = format!("{PROP}{}", prop.name);
            wrapper.injects.push(Param {
                name: synth.clone(),
                ..prop.clone()
            });
            Expr::Ident(synth, prop.span)
        };
        use_args.push(Attr {
            name: prop.name.clone(),
            value,
            span: prop.span,
            written: true,
        });
    }
    // Every inject in the subtree not shadowed by a `provide` or slot `expose`
    // along the path from `child` reads from above `child`.
    for (name, declared) in escape_injects(file, index, types) {
        if let Some((_, inject)) = declared {
            let above = format!("{ABOVE}{name}");
            wrapper.provides.push(Binding {
                name: name.into(),
                expr: Expr::Ident(above.clone(), inject.span),
                span: inject.span,
            });
            wrapper.injects.push(Param {
                name: above,
                ..inject.clone()
            });
        }
    }
    wrapper
        .view
        .push(use_child(child.name.clone(), use_args, child.span));
    let promoted = File {
        components: std::iter::once(wrapper)
            .chain(std::iter::once(child.clone()))
            .chain(below.into_iter().cloned())
            .collect(),
        // The expander puts the router's slot at state 0, where the check of
        // an expanded root reads it: under a name no child can meet, since
        // only the app's root reads the router.
        routes: file.routes.as_ref().map(|routes| RoutesDecl {
            slot: ROUTER.into(),
            ..routes.clone()
        }),
        shapes: file.shapes.clone(),
        enums: file.enums.clone(),
        sums: file.sums.clone(),
        fns: file.fns.clone(),
        ..File::default()
    };
    let (expanded, expand_errors) =
        contract_syntax::expand_checked(&promoted, false, &BTreeSet::new());
    // Checked as the expanded root is: a literal compared with a value a use
    // substituted is the authored component's to judge. Its refusals are
    // dropped (where the child is mounted the expanded root makes them), and
    // so are its `.length` reads, which are of this expansion's values.
    let comparison = types.shapes.expanded_comparison.replace(Default::default());
    let lengths = std::mem::take(&mut types.shapes.lengths);
    let mut promoted_sink = Sink::default();
    let expanded_types = check_component(
        &expanded.root,
        types,
        &Expansion::of(&expanded),
        &[],
        &mut promoted_sink,
    );
    types.shapes.lengths = lengths;
    types.shapes.expanded_comparison = comparison;
    let promoted_failed = expand_errors.iter().any(|e| e.id != "syntax-inline-depth")
        || promoted_sink
            .errors
            .iter()
            .any(|e| e.id != "type-cannot-infer");
    let mut actions: Vec<Vec<Ty>> = child
        .actions
        .iter()
        .map(|a| vec![Ty::Unknown; a.params.len()])
        .collect();
    for (ai, action) in expanded.root.actions.iter().enumerate() {
        if expanded.action_instances.get(ai) != Some(&1) {
            continue;
        }
        let own = shown(&action.name);
        let Some(pos) = child.actions.iter().position(|a| a.name == own) else {
            continue;
        };
        let lifted = &expanded_types.actions[ai];
        let want = child.actions[pos].params.len();
        if lifted.len() >= want {
            actions[pos] = lifted[lifted.len() - want..].to_vec();
        }
    }
    Some((actions, promoted_failed))
}

fn use_child(name: String, args: Vec<Attr>, span: contract_syntax::Span) -> Node {
    Node::Use {
        name,
        args,
        children: vec![],
        span,
    }
}
/// Whether a value of type `sub` satisfies a declaration expecting `sup`.
fn is_subtype(sub: &Ty, sup: &Ty) -> bool {
    if sub == sup {
        return true;
    }
    match (sub, sup) {
        (Ty::Enum(_), Ty::String) => true,
        (Ty::Enum(a), Ty::Enum(b)) => a.values.iter().all(|v| b.values.contains(v)),
        (Ty::Option(a), Ty::Option(b)) | (Ty::List(a), Ty::List(b)) => is_subtype(a, b),
        _ => false,
    }
}

fn renders_slot_table(file: &File) -> Vec<bool> {
    file.components
        .iter()
        .map(|c| Node::walk(&c.view).any(|n| matches!(n, Node::Children { .. })))
        .collect()
}

/// Every reachable `Use` inside `comp`'s view, paired with the `provide` and
/// slot `expose` names active at that use site (skipping discarded slot fills).
fn uses_with_provides<'a>(
    comp: &'a Component,
    file: &'a File,
    by_name: &BTreeMap<&str, usize>,
    renders_slot: &[bool],
    provided: &BTreeSet<&'a str>,
) -> Vec<(usize, BTreeSet<&'a str>)> {
    Node::walk_with(&comp.view, provided.clone(), |node, scope| match node {
        Node::Use { name, .. } => {
            let Some(&ti) = by_name.get(name.as_str()).filter(|&&ti| renders_slot[ti]) else {
                return [None, None];
            };
            let fill = scope
                .iter()
                .copied()
                .chain(file.components[ti].exposes.iter().map(|b| b.name.as_str()))
                .collect();
            [Some(fill), None]
        }
        _ => [Some(scope.clone()), Some(scope.clone())],
    })
    .filter_map(|(node, scope)| match node {
        Node::Use { name, .. } => by_name.get(name.as_str()).map(|&ti| (ti, scope)),
        _ => None,
    })
    .collect()
}

/// Walk the component tree rooted at `index`, recording every `inject` that is
/// not answered by an enclosing `provide` or slot `expose` inside the subtree.
fn escape_injects<'a>(
    file: &'a File,
    index: usize,
    types: &Types,
) -> BTreeMap<&'a str, Option<(Ty, &'a Param)>> {
    let by_name: BTreeMap<&str, usize> = file
        .components
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.as_str(), i))
        .collect();
    let renders_slot = renders_slot_table(file);
    let mut above: BTreeMap<&'a str, Option<(Ty, &'a Param)>> = BTreeMap::new();
    let mut seen: BTreeSet<(usize, Vec<&'a str>)> = BTreeSet::new();
    let mut stack: Vec<usize> = Vec::new();

    #[allow(clippy::too_many_arguments)]
    fn visit_component<'a>(
        ci: usize,
        provided: &BTreeSet<&'a str>,
        file: &'a File,
        by_name: &BTreeMap<&str, usize>,
        renders_slot: &[bool],
        types: &Types,
        above: &mut BTreeMap<&'a str, Option<(Ty, &'a Param)>>,
        seen: &mut BTreeSet<(usize, Vec<&'a str>)>,
        stack: &mut Vec<usize>,
    ) {
        let key = (ci, provided.iter().copied().collect::<Vec<_>>());
        if !seen.insert(key) {
            return;
        }
        let comp = &file.components[ci];
        for inject in &comp.injects {
            if provided.contains(inject.name.as_str()) {
                continue;
            }
            let declared = inject
                .ty
                .as_ref()
                .and_then(|t| types.shapes.resolve(t).ok())
                .map(|ty| (ty, inject));
            above
                .entry(inject.name.as_str())
                .and_modify(|entry| {
                    let merged = match (entry.take(), declared.clone()) {
                        (Some((t1, p1)), Some((t2, p2))) => {
                            if is_subtype(&t1, &t2) {
                                Some((t1, p1))
                            } else if is_subtype(&t2, &t1) {
                                Some((t2, p2))
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    *entry = merged;
                })
                .or_insert(declared);
        }
        let mut next_provided = provided.clone();
        for b in &comp.provides {
            next_provided.insert(b.name.as_str());
        }
        stack.push(ci);
        for (ti, use_provided) in
            uses_with_provides(comp, file, by_name, renders_slot, &next_provided)
        {
            if ti > 0 && !stack.contains(&ti) {
                visit_component(
                    ti,
                    &use_provided,
                    file,
                    by_name,
                    renders_slot,
                    types,
                    above,
                    seen,
                    stack,
                );
            }
        }
        stack.pop();
    }

    visit_component(
        index,
        &BTreeSet::new(),
        file,
        &by_name,
        &renders_slot,
        types,
        &mut above,
        &mut seen,
        &mut stack,
    );
    above
}

/// Every reachable `Use` inside `comp`'s view (skipping discarded slot fills).
fn direct_uses<'a>(
    comp: &'a Component,
    by_name: &BTreeMap<&str, usize>,
    renders_slot: &[bool],
) -> Vec<(usize, &'a [Attr])> {
    Node::walk_with(&comp.view, (), |node, _| match node {
        Node::Use { name, .. } => {
            let keep = by_name
                .get(name.as_str())
                .is_some_and(|&ti| renders_slot[ti]);
            [keep.then_some(()), None]
        }
        _ => [Some(()), Some(())],
    })
    .filter_map(|(node, ())| match node {
        Node::Use { name, args, .. } => by_name.get(name.as_str()).map(|&ti| (ti, args.as_slice())),
        _ => None,
    })
    .collect()
}

/// Literal prop values that every mount of `target` from the root supplies
/// identically, restricted to scalar props whose declared type matches the
/// literal (so an `enum` prop never loses its finite type).
fn mounted_literals(file: &File, target: usize, types: &Types) -> BTreeMap<String, Expr> {
    let by_name: BTreeMap<&str, usize> = file
        .components
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.as_str(), i))
        .collect();
    let renders_slot = renders_slot_table(file);
    let mut mounts: Vec<BTreeMap<String, Expr>> = Vec::new();
    let mut stack: Vec<usize> = Vec::new();

    fn resolve_literal(
        expr: &Expr,
        env: &BTreeMap<String, Expr>,
        comp: &Component,
    ) -> Option<Expr> {
        match expr {
            Expr::Str(..) | Expr::Number(..) | Expr::Bool(..) => Some(expr.clone()),
            Expr::Ident(name, _) => {
                if let Some(lit) = env.get(name) {
                    return Some(lit.clone());
                }
                let derive = comp.derives.iter().find(|d| d.name == *name)?;
                match &derive.expr {
                    Expr::Str(..) | Expr::Number(..) | Expr::Bool(..) => Some(derive.expr.clone()),
                    Expr::Ident(inner, _) => env.get(inner).cloned(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn visit_mounts(
        ci: usize,
        env: &BTreeMap<String, Expr>,
        file: &File,
        by_name: &BTreeMap<&str, usize>,
        renders_slot: &[bool],
        target: usize,
        mounts: &mut Vec<BTreeMap<String, Expr>>,
        stack: &mut Vec<usize>,
    ) {
        let comp = &file.components[ci];
        stack.push(ci);
        for (ti, args) in direct_uses(comp, by_name, renders_slot) {
            let mut child_env = BTreeMap::new();
            for attr in args {
                if let Some(lit) = resolve_literal(&attr.value, env, comp) {
                    child_env.insert(attr.name.clone(), lit);
                }
            }
            if ti == target {
                mounts.push(child_env);
            } else if ti > 0 && !stack.contains(&ti) {
                visit_mounts(
                    ti,
                    &child_env,
                    file,
                    by_name,
                    renders_slot,
                    target,
                    mounts,
                    stack,
                );
            }
        }
        stack.pop();
    }

    if !file.components.is_empty() {
        visit_mounts(
            0,
            &BTreeMap::new(),
            file,
            &by_name,
            &renders_slot,
            target,
            &mut mounts,
            &mut stack,
        );
    }
    let Some(first) = mounts.first() else {
        return BTreeMap::new();
    };
    let same_literal = |a: &Expr, b: &Expr| match (a, b) {
        (Expr::Str(x, _), Expr::Str(y, _)) => x == y,
        (Expr::Number(x, _), Expr::Number(y, _)) => x.to_bits() == y.to_bits(),
        (Expr::Bool(x, _), Expr::Bool(y, _)) => x == y,
        _ => false,
    };
    let mut out = BTreeMap::new();
    for prop in &file.components[target].props {
        let Some(lit) = first.get(&prop.name) else {
            continue;
        };
        if !mounts[1..].iter().all(|m| {
            m.get(&prop.name)
                .is_some_and(|other| same_literal(lit, other))
        }) {
            continue;
        }
        let Some(ty) = prop.ty.as_ref().and_then(|t| types.shapes.resolve(t).ok()) else {
            continue;
        };
        let matches_scalar = matches!(
            (lit, &ty),
            (Expr::Str(..), Ty::String)
                | (Expr::Number(..), Ty::Number)
                | (Expr::Bool(..), Ty::Bool)
        );
        if matches_scalar {
            out.insert(prop.name.clone(), lit.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests;

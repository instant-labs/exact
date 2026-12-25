//! Slice-B closed-interface framed component admission and helpers (`LLP 1243.002` D1/D4).
//!
//! Extends compiled-once components beyond pure display when `ComponentTier::Frames` is active:
//! - local `state` slots owned by `def.arm` (`component_def_frames.slots`)
//! - local `action` bodies writing local slots
//! - action props with a known signature (`component_def_frames.action_props` + `component_use_actions`)
//! - nested `Node::Use` DAGs up to depth 16
//! - `slot` / `Node::Children` (`component_slots` + `component_use_frames.slot_arm`)
//! - interactive controls (`button`, `link`, `input`, `scroll`) and inline `Node::WithStyle`

use crate::components::component_inputs;
use contract_syntax::{Attr, Component, Expanded, Expr, Node, Span, Stmt};
use contract_types::{ComponentTypes, Ty};
use std::collections::{BTreeMap, BTreeSet};

/// Tags allowed inside a Slice-B framed component body.
/// Note: `scroll` is excluded because `scroll_bounds::check` inspects the caller's enclosing
/// layout (`parent_stacks`, `parent_bounded_column`), so a `scroll`-bearing component must stay
/// inline to match inline expansion (`scroll-root-under-row`).
const FRAMED_BODY_TAGS: &[&str] = &[
    "view", "column", "row", "text", "image", "hr", "progress", "button", "link", "input", "svg",
    "g", "path", "circle", "rect", "line", "polyline", "polygon",
];

/// Root tags allowed for a Slice-B framed component.
const FRAMED_ROOTS: &[&str] = &[
    "view", "column", "row", "text", "svg", "progress", "button", "link",
];

pub(crate) const SVG_INNER_TAGS: &[&str] =
    &["g", "path", "circle", "rect", "line", "polyline", "polygon"];

/// Attributes whose lowering depends on enclosing placement or document-root rules.
const FRAMED_PLACED_ATTRS: &[&str] = &[
    "-exact-menu-keys",
    "-exact-menu-remove",
    "contextTarget",
    "delete",
    "historyswipe",
    "listStyle",
    "navigate",
    "popover",
    "surface",
    "swipeLeading",
    "swipeTrailing",
    "wheel",
    "wrap-flow",
];

/// Lowering reads these roles only on the element itself. A tab, for example,
/// needs its enclosing tablist.
const FRAMED_ROLES: &[&str] = &[
    "img",
    "log",
    "none",
    "presentation",
    "progressbar",
    "region",
    "separator",
];

/// More roles that a web body may hold. Only a native grouped list reads its rows' roles.
const WEB_ROLES: &[&str] = &[
    "code",
    "emphasis",
    "heading",
    "list",
    "listitem",
    "paragraph",
    "status",
    "strong",
];

fn framed_placed(a: &Attr, web: bool) -> bool {
    if a.name == "role" {
        let own = |r: &str| FRAMED_ROLES.contains(&r) || web && WEB_ROLES.contains(&r);
        return !matches!(&a.value, Expr::Str(r, _) if own(r));
    }
    FRAMED_PLACED_ATTRS.contains(&a.name.as_str()) || a.name.starts_with("navigation")
}

pub(crate) fn native_look(a: &Attr) -> bool {
    a.name == "appearance" && matches!(&a.value, Expr::Str(s, _) if s == "auto")
}

/// Refuse an element whose lowering reads what surrounds the component. `classes` names the
/// classes that give a button the native look, or is `None` when no class can be shared.
/// `keyed` admits the tags of modules, and `web` what only a page's script can share.
fn framed_element(
    tag: &str,
    attrs: &[Attr],
    (in_svg, classes, keyed, web): (bool, Option<&BTreeSet<&str>>, bool, bool),
) -> Result<(), &'static str> {
    // Native buttons require the caller's popover or dialog context.
    let native = |a: &Attr| {
        native_look(a)
            || a.name == "class"
                && (a.value.walk()).any(|e| {
                    matches!(e, Expr::Ident(name, _)
                        if classes.is_some_and(|native| native.contains(name.as_str())))
                })
    };
    if tag == "button" && attrs.iter().any(native) {
        return Err("native-button");
    }
    if !(FRAMED_BODY_TAGS.contains(&tag) || (keyed && crate::is_module_tag(tag)))
        || (!in_svg && SVG_INNER_TAGS.contains(&tag))
        || (in_svg && tag != "svg" && !SVG_INNER_TAGS.contains(&tag))
    {
        return Err("disallowed-body-tag");
    }
    if attrs.iter().any(|a| {
        framed_placed(a, web)
            || (classes.is_none() && a.name == "class")
            || a.value.walk().any(
                |e| matches!(e, Expr::Ident(id, _) if id == contract_syntax::EXACT_RM_RESOURCE),
            )
    }) {
        return Err("placed-or-ambient-attr");
    }
    Ok(())
}

/// Attributes that hold an element's id.
const ID_ATTRS: &[&str] = &[
    "id",
    "aria-activedescendant",
    "aria-controls",
    "aria-describedby",
    "aria-labelledby",
    "commandfor",
    "interestfor",
    "popovertarget",
    "transformDragFor",
];

/// Tags that draw only words and images.
const WORD_TAGS: &[&str] = &["text", "p", "strong", "em", "image"];

/// What the place of a call must be for a web body: some of its lowering reads the parent.
#[derive(Clone, Copy)]
pub(crate) struct WebBody {
    /// It draws only text runs, so a paragraph can hold it.
    pub(crate) runs: bool,
    /// It draws only words and images, from which a link takes its default colour.
    pub(crate) words: bool,
    /// It calls another component outside its own elements, where the parent is the caller's.
    pub(crate) root_call: bool,
}

impl WebBody {
    /// The components that the wider rules of a page cover. One with an id keeps the native
    /// rules: a page proves a reference only when both of its elements are in one body.
    pub(crate) fn all(file: &contract_syntax::File) -> BTreeMap<&str, Self> {
        let (mut ids, mut drawings) = (BTreeSet::new(), BTreeSet::new());
        loop {
            let found = ids.len() + drawings.len();
            for c in &file.components {
                let nodes = || Node::walk(&c.view);
                let id = |ids: &BTreeSet<&str>, n: &Node| match n {
                    Node::Element { attrs, .. } => {
                        attrs.iter().any(|a| ID_ATTRS.contains(&a.name.as_str()))
                    }
                    Node::Use { name, .. } => ids.contains(name.as_str()),
                    Node::Children { .. } => ids.contains(c.name.as_str()),
                    _ => false,
                };
                // A body also holds the children that a call gives it.
                for n in nodes() {
                    if let Node::Use { name, children, .. } = n {
                        if Node::walk(children).any(|n| id(&ids, n)) {
                            ids.insert(name.as_str());
                        }
                    }
                }
                if nodes().any(|n| id(&ids, n)) {
                    ids.insert(c.name.as_str());
                }
                if nodes().any(|n| match n {
                    Node::Element { tag, .. } => !WORD_TAGS.contains(&tag.as_str()),
                    Node::Use { name, .. } => drawings.contains(name.as_str()),
                    _ => false,
                }) {
                    drawings.insert(c.name.as_str());
                }
            }
            if ids.len() + drawings.len() == found {
                break;
            }
        }
        (file.components.iter())
            .filter(|c| !ids.contains(c.name.as_str()))
            .map(|c| {
                (
                    c.name.as_str(),
                    Self::new(c, drawings.contains(c.name.as_str())),
                )
            })
            .collect()
    }

    fn new(c: &Component, drawings: bool) -> Self {
        // A run's Markdown reads its paragraph.
        let runs = Node::walk(&c.view).all(|n| match n {
            Node::Element { tag, attrs, .. } => {
                tag == "text" && !attrs.iter().any(|a| a.name == "markup")
            }
            Node::Use { .. } | Node::Children { .. } => false,
            _ => true,
        });
        let mut root = c.view.iter().collect::<Vec<_>>();
        let mut root_call = false;
        while let Some(n) = root.pop() {
            root_call |= matches!(n, Node::Use { .. });
            if !matches!(n, Node::Element { .. }) {
                root.extend(n.children());
            }
        }
        Self {
            runs,
            words: !drawings,
            root_call,
        }
    }
}

/// Whether a shared body can hold a copy of `c`: each element could be in a shared body of
/// its own, apart from a literal role other than `tabpanel`, whose element waits for its tab.
/// A `strong` or `em` run reads only its parent's tag, which the body holds.
pub(crate) fn copyable(c: &Component, classes: Option<&BTreeSet<&str>>, web: bool) -> bool {
    let in_svg = root_element_tag(&c.view) == Some("svg");
    Node::walk(&c.view).all(|n| match n {
        Node::Element { tag, attrs, .. } => {
            let role = |a: &&Attr| {
                a.name == "role" && matches!(&a.value, Expr::Str(r, _) if r != "tabpanel")
            };
            let attrs: Vec<Attr> = attrs.iter().filter(|a| !role(a)).cloned().collect();
            let tag = match tag.as_str() {
                "strong" | "em" => "text",
                tag => tag,
            };
            framed_element(tag, &attrs, (in_svg, classes, false, web)).is_ok()
        }
        Node::MatchArms { .. }
        | Node::Empty(_)
        | Node::Section { .. }
        | Node::Slot { .. }
        | Node::Hole(_) => false,
        _ => true,
    })
}

/// Return whether the body needs a frame and which action props need a
/// zero-argument binding at each retained use.
pub(crate) fn framed_candidate<'a>(
    c: &'a Component,
    ct: &ComponentTypes,
    classes: Option<&BTreeSet<&str>>,
    (keyed, strict, web): (bool, bool, bool),
) -> Result<(bool, BTreeSet<&'a str>), &'static str> {
    if ct.actions.iter().any(|params| Ty::list_action(params))
        || ct
            .props
            .iter()
            .filter_map(action_prop_params)
            .any(Ty::list_action)
    {
        return Err("needs-list-row");
    }
    let mut untyped = BTreeSet::new();
    let mut action_props = BTreeMap::new();
    for (p, ty) in component_inputs(c).zip(&ct.props) {
        if matches!(ty, Ty::Action(None)) {
            untyped.insert(p.name.as_str());
        }
        if let Some(params) = action_prop_params(ty) {
            action_props.insert(p.name.as_str(), params.len());
        }
    }
    let props_ok = ct.props.iter().all(Ty::is_complete)
        && (untyped.is_empty() || called_without_arguments(c, &untyped));
    let states_ok =
        ct.slots.iter().all(Ty::is_complete) && c.states.iter().all(|s| !c.persists(&s.name));
    let derives_ok = ct.derives.iter().all(Ty::is_complete);
    let actions_ok = ct
        .actions
        .iter()
        .all(|params| params.iter().all(Ty::is_complete))
        && c.actions.iter().all(|a| {
            a.effects()
                .iter()
                .all(|e| c.states.iter().any(|s| s.name == e.target))
                && framed_statements(&a.body, &action_props)
        });
    if !(props_ok && states_ok && derives_ok && actions_ok) {
        return Err("incomplete-types-or-impure-action");
    }
    // View root check (single element, optionally wrapped in `Node::WithStyle`). A page's
    // script can also share a body with several roots or none.
    let root_tag = root_element_tag(&c.view);
    if root_tag.is_none() && (!web || c.view.is_empty()) {
        return Err("disallowed-view-root");
    }
    let in_svg = root_tag == Some("svg");
    let mut saw_framed_feature = root_tag.is_none()
        || !c.states.is_empty()
        || !c.actions.is_empty()
        || !action_props.is_empty();

    for n in Node::walk(&c.view) {
        match n {
            // Native vectors are drawn as the app is built, so a condition or a loop needs the
            // caller's values. A page draws the elements, and a loop is one template.
            Node::When { .. } | Node::Match { .. } if in_svg => return Err("conditional-svg"),
            Node::Each { .. } if in_svg && !web => return Err("conditional-svg"),
            Node::Each { .. } if in_svg => saw_framed_feature = true,
            Node::Element { tag, attrs, .. } => {
                saw_framed_feature |= matches!(tag.as_str(), "button" | "link" | "input");
                framed_element(tag, attrs, (in_svg, classes, keyed, web))?;
            }
            // The caller lowers `children` without the body's `with style`.
            Node::WithStyle { body, .. }
                if strict
                    && Node::walk(body)
                        .any(|n| matches!(n, Node::Children { .. } | Node::Slot { .. })) =>
            {
                return Err("styled-children")
            }
            Node::Use { children, .. } if Node::has_local_id_calls(children) => {
                return Err("slot-local-id")
            }
            Node::Use { .. } | Node::Children { .. } | Node::WithStyle { .. } => {
                saw_framed_feature = true;
            }
            Node::MatchArms { .. }
            | Node::Empty(_)
            | Node::Section { .. }
            | Node::Slot { .. }
            | Node::Hole(_) => return Err("disallowed-body-node"),
            _ => {}
        }
    }
    Ok((saw_framed_feature, untyped))
}

fn root_element_tag(view: &[Node]) -> Option<&str> {
    if view.len() != 1 {
        return None;
    }
    match &view[0] {
        Node::Element { tag, .. }
            if FRAMED_ROOTS.contains(&tag.as_str()) || crate::is_module_tag(tag) =>
        {
            Some(tag.as_str())
        }
        Node::WithStyle { body, .. } => root_element_tag(body),
        _ => None,
    }
}

/// A bare `action` can share the signature of `action()` only after
/// admission checks both the body and the caller's bound arguments.
pub(crate) fn action_prop_params(ty: &Ty) -> Option<&[Ty]> {
    match ty {
        Ty::Action(Some(params)) => Some(params),
        Ty::Action(None) => Some(&[]),
        _ => None,
    }
}

/// Statement calls already have their arity checked by `framed_statements`.
/// Elsewhere a bare action may only name a handler that can take no arguments.
fn called_without_arguments(c: &Component, untyped: &BTreeSet<&str>) -> bool {
    let mut reads = BTreeSet::new();
    for s in &c.states {
        collect_expr_idents(&s.expr, &mut reads);
    }
    for d in &c.derives {
        collect_expr_idents(&d.expr, &mut reads);
    }
    for a in &c.actions {
        collect_stmt_idents(&a.body, &mut reads);
    }
    for node in Node::walk(&c.view) {
        if let Node::Element {
            positional, attrs, ..
        } = node
        {
            for e in positional {
                collect_expr_idents(e, &mut reads);
            }
            for attr in attrs {
                if contract_analyze::is_handler(&attr.name, &attr.value)
                    && contract_analyze::handler_accepts(&attr.name, 0, &[])
                    && matches!(split_action_arg(&attr.value), Some((_, [])))
                {
                    continue;
                }
                collect_expr_idents(&attr.value, &mut reads);
            }
        } else {
            for e in node.exprs() {
                collect_expr_idents(e, &mut reads);
            }
        }
    }
    reads.is_disjoint(untyped)
}

fn framed_statements(stmts: &[Stmt], action_props: &BTreeMap<&str, usize>) -> bool {
    let allowed = |s: &[Stmt]| framed_statements(s, action_props);
    stmts.iter().all(|s| match s {
        Stmt::Assign { .. } | Stmt::Let { .. } => true,
        Stmt::Command { name, args, .. } => match name.as_str() {
            // Bare focus() brings a window forward and blur() acts on the active field.
            "blur" | "focus" | "selectText" => args.len() == 1,
            "setSelectionRange" => matches!(args.len(), 3 | 4),
            name => {
                !contract_syntax::HOST_COMMANDS.contains(&name)
                    && action_props.get(name) == Some(&args.len())
            }
        },
        Stmt::If {
            then, otherwise, ..
        } => allowed(then) && allowed(otherwise),
        Stmt::Match { some, none, .. } => allowed(&some.1) && allowed(none),
        Stmt::MatchArms { arms, .. } => arms.iter().all(|a| allowed(&a.body)),
        _ => false,
    })
}

/// Whether `c` has any `Node::Children` slot yield site.
pub(crate) fn has_children_slot(c: &Component) -> bool {
    Node::walk(&c.view).any(|n| matches!(n, Node::Children { .. }))
}

/// Collect all `Node::Use` target component names referenced directly inside `c`'s view.
pub(crate) fn direct_use_targets(c: &Component) -> Vec<&str> {
    let mut out = Vec::new();
    for n in Node::walk(&c.view) {
        if let Node::Use { name, .. } = n {
            out.push(name.as_str());
        }
    }
    out
}

/// A shared body passes the enclosing condition on to its own calls.
pub(crate) fn grouped_calls<'a>(
    root: &'a Component,
    components: &BTreeMap<&'a str, (usize, &'a Component)>,
    native: bool,
) -> BTreeSet<&'a str> {
    use crate::fieldset;

    // Shared definitions form an acyclic graph of depth at most 16. Visit
    // every nested call even when the caller itself already needs the input.
    fn visit<'a>(
        nodes: &'a [Node],
        components: &BTreeMap<&'a str, (usize, &'a Component)>,
        native: bool,
        reads: &mut BTreeMap<&'a str, bool>,
    ) -> bool {
        let mut needed = false;
        for n in Node::walk(nodes) {
            match n {
                Node::Element { .. } => needed |= fieldset::may_read_group(n, native),
                Node::Use { name, .. } => {
                    let Some((_, c)) = components.get(name.as_str()) else {
                        continue;
                    };
                    let needs = reads.get(name.as_str()).copied().unwrap_or_else(|| {
                        let child = visit(&c.view, components, native, reads);
                        reads.insert(name, child);
                        child
                    });
                    needed |= needs;
                }
                _ => {}
            }
        }
        needed
    }

    let mut reads = BTreeMap::new();
    for n in Node::walk(&root.view) {
        let Node::Element {
            tag,
            attrs,
            children,
            ..
        } = n
        else {
            continue;
        };
        if tag == "fieldset" && attrs.iter().any(|a| a.name == "disabled") {
            for (child, grouped) in fieldset::grouped(children, true) {
                if grouped {
                    visit(std::slice::from_ref(child), components, native, &mut reads);
                }
            }
        }
    }
    reads
        .into_iter()
        .filter_map(|(name, used)| used.then_some(name))
        .collect()
}

/// Filter `keep` to a valid acyclic DAG of depth <= 16.
///
/// A kept component may reference either:
/// - another component in `keep` with no injects to resolve at the caller, or
/// - a stateless, pure-display, slot-free component NOT in `keep` (e.g., a conditional `<svg>`
///   icon like `Icon`), which `expand_selective_sites` selectively inlines into the kept
///   component's body before lowering.
///   `copied` names the ones whose inputs and elements lower alike there.
pub(crate) fn prune_nested_dag(
    file: &contract_syntax::File,
    keep: &mut BTreeSet<String>,
    copied: &BTreeSet<&str>,
) {
    let by_name: BTreeMap<&str, &Component> = file
        .components
        .iter()
        .skip(1)
        .map(|c| (c.name.as_str(), c))
        .collect();
    let inlineable_pure_child = |name: &str| -> bool {
        let Some(&c) = by_name.get(name) else {
            return false;
        };
        c.states.is_empty()
            && c.actions.is_empty()
            && c.resources.is_empty()
            && c.mutations.is_empty()
            && c.tasks.is_empty()
            && c.sequences.is_empty()
            && c.tools.is_empty()
            && c.provides.is_empty()
            && c.exposes.is_empty()
            && c.injects.is_empty()
            && c.params.list.is_empty()
            && c.anatomy.is_empty()
            && direct_use_targets(c).is_empty()
            && !has_children_slot(c)
            && copied.contains(name)
    };
    // 1. Fixpoint: drop any component whose body contains a `Node::Use` that is neither in `keep`
    //    nor a self-contained stateless helper safe to inline into the def body.
    loop {
        let mut drop_list = Vec::new();
        for name in keep.iter() {
            let Some(&c) = by_name.get(name.as_str()) else {
                drop_list.push(name.clone());
                continue;
            };
            let bad_use = Node::walk(&c.view).any(|n| match n {
                Node::Use {
                    name: target, args, ..
                } => {
                    // Only expansion at the caller can bind the child's nearest provider.
                    if keep.contains(target) {
                        return by_name
                            .get(target.as_str())
                            .is_some_and(|child| !child.injects.is_empty());
                    }
                    has_children_slot(c)
                        || !inlineable_pure_child(target)
                        || by_name.get(target.as_str()).is_some_and(|child| {
                            crate::components_svg_tint::has_inline_unproved_svg_tint(child, args)
                        })
                }
                _ => false,
            });
            if bad_use {
                drop_list.push(name.clone());
            }
        }
        if drop_list.is_empty() {
            break;
        }
        for name in drop_list {
            keep.remove(&name);
        }
    }
    // 2. Drop cycles or DAG chains deeper than 16.
    let names: Vec<String> = keep.iter().cloned().collect();
    let mut color: BTreeMap<&str, u8> = BTreeMap::new();
    let mut depth: BTreeMap<&str, usize> = BTreeMap::new();
    let mut bad = BTreeSet::new();
    fn visit<'a>(
        u: &'a str,
        by_name: &BTreeMap<&'a str, &'a Component>,
        keep: &BTreeSet<String>,
        color: &mut BTreeMap<&'a str, u8>,
        depth: &mut BTreeMap<&'a str, usize>,
        bad: &mut BTreeSet<String>,
    ) -> Option<usize> {
        match color.get(u).copied().unwrap_or(0) {
            1 => {
                bad.insert(u.to_owned());
                return None;
            }
            2 => return depth.get(u).copied(),
            _ => {}
        }
        color.insert(u, 1);
        let mut best = 1usize;
        if let Some(&c) = by_name.get(u) {
            for v in direct_use_targets(c) {
                if !keep.contains(v) {
                    continue;
                }
                match visit(v, by_name, keep, color, depth, bad) {
                    Some(d) if d + 1 <= 16 => best = best.max(d + 1),
                    _ => {
                        bad.insert(u.to_owned());
                        color.insert(u, 2);
                        return None;
                    }
                }
            }
        }
        color.insert(u, 2);
        depth.insert(u, best);
        Some(best)
    }
    for name in &names {
        let _ = visit(
            name.as_str(),
            &by_name,
            keep,
            &mut color,
            &mut depth,
            &mut bad,
        );
    }
    if !bad.is_empty() {
        for name in bad {
            keep.remove(&name);
        }
        // Re-prune dependents of dropped nodes.
        prune_nested_dag(file, keep, copied);
    }
}

/// Resolve an action-prop argument expression (`actionName` or `actionName(arg0, arg1, ...)`)
/// into `(action_name, curried_arg_exprs)`.
pub(crate) fn split_action_arg(expr: &Expr) -> Option<(&str, &[Expr])> {
    match expr {
        Expr::Ident(name, _) => Some((name.as_str(), &[])),
        Expr::Call(name, args, _) => Some((name.as_str(), args.as_slice())),
        _ => None,
    }
}

/// Collect identifiers read by `c`'s states, derives, actions, and view (including action-prop
/// references inside handler attributes) so `component_reads` retains every needed prop and derive.
pub(crate) fn extra_framed_reads<'a>(
    c: &'a Component,
    web_target: bool,
    names: &mut BTreeSet<&'a str>,
) {
    for s in &c.states {
        collect_expr_idents(&s.expr, names);
    }
    for a in &c.actions {
        collect_stmt_idents(&a.body, names);
    }
    // A task's gate, key and delay run in the instance's frame (`component_def_timers`).
    for t in &c.tasks {
        for e in [t.gate.as_ref(), t.key.as_ref(), Some(&t.timer.0)]
            .into_iter()
            .flatten()
        {
            collect_expr_idents(e, names);
        }
    }
    // Handler attributes on elements (e.g. `press=open(card.handle)`) and `Node::Use` args.
    // Use `attribute_values` so style-name references like `class=unused` are never misread
    // as value-prop reads (`a_class_name_is_not_a_read_of_the_same_named_prop`).
    for n in Node::walk(&c.view) {
        match n {
            Node::Element { tag, attrs, .. } => {
                for a in attrs {
                    if !web_target && crate::dataset::custom(tag, &a.name) {
                        continue;
                    }
                    for value in contract_syntax::inline::attribute_values(a) {
                        collect_expr_idents(value, names);
                    }
                    if contract_analyze::is_handler(&a.name, &a.value) {
                        collect_expr_idents(&a.value, names);
                    }
                }
            }
            Node::Use { args, .. } => {
                for a in args {
                    collect_expr_idents(&a.value, names);
                }
            }
            Node::WithStyle { attrs, .. } => {
                for a in attrs {
                    for value in contract_syntax::inline::attribute_values(a) {
                        collect_expr_idents(value, names);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether an expression of `c` has the identifier `name`.
pub(crate) fn mentions(c: &Component, name: &str) -> bool {
    let mut names = BTreeSet::new();
    extra_framed_reads(c, true, &mut names);
    let view = Node::walk(&c.view).flat_map(Node::exprs);
    (view.chain(c.derives.iter().map(|d| &d.expr)))
        .for_each(|e| collect_expr_idents(e, &mut names));
    names.contains(name)
}

fn collect_expr_idents<'a>(e: &'a Expr, names: &mut BTreeSet<&'a str>) {
    for node in e.walk() {
        match node {
            Expr::Ident(n, _) => {
                names.insert(n.as_str());
            }
            Expr::Call(n, _, _) => {
                names.insert(n.as_str());
            }
            _ => {}
        }
    }
}

fn collect_stmt_idents<'a>(stmts: &'a [Stmt], names: &mut BTreeSet<&'a str>) {
    for s in stmts {
        match s {
            Stmt::Assign { expr, .. } | Stmt::Let { expr, .. } => {
                collect_expr_idents(expr, names);
            }
            Stmt::Command { args, .. } => {
                for arg in args {
                    collect_expr_idents(arg, names);
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                collect_expr_idents(cond, names);
                collect_stmt_idents(then, names);
                collect_stmt_idents(otherwise, names);
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                collect_expr_idents(subject, names);
                collect_stmt_idents(&some.1, names);
                collect_stmt_idents(none, names);
            }
            Stmt::MatchArms { subject, arms, .. } => {
                collect_expr_idents(subject, names);
                for arm in arms {
                    collect_stmt_idents(&arm.body, names);
                }
            }
            _ => {}
        }
    }
}

/// Count reachable calls without expanding slot fills. A keyed call and its
/// descendants can need frames even when the file contains only one call.
pub(crate) fn reachable_component_uses(
    file: &contract_syntax::File,
) -> (BTreeMap<&str, usize>, BTreeSet<&str>) {
    let by_name: BTreeMap<&str, &Component> = file
        .components
        .iter()
        .map(|c| (c.name.as_str(), c))
        .collect();
    let mut visited = BTreeSet::new();
    let mut stack: Vec<&str> = file
        .components
        .first()
        .map(|c| vec![c.name.as_str()])
        .unwrap_or_default();
    if let Some(routes) = &file.routes {
        stack.extend(routes.components().map(|(name, _)| name));
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut pending = Vec::new();
    while let Some(name) = stack.pop() {
        if !visited.insert(name) {
            continue;
        }
        let Some(&c) = by_name.get(name) else {
            continue;
        };
        for target in direct_use_targets(c) {
            *counts.entry(target).or_default() += 1;
            stack.push(target);
        }
        for node in Node::walk(&c.view).filter(|n| n.is_keyed_use()) {
            for child in Node::walk(std::slice::from_ref(node)) {
                if let Node::Use { name, .. } = child {
                    pending.push(name.as_str());
                }
            }
        }
    }
    let mut keyed = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if keyed.insert(name) {
            if let Some(c) = by_name.get(name) {
                pending.extend(direct_use_targets(c));
            }
        }
    }
    (counts, keyed)
}

/// Link each selectively inlined use to the same child of the same checked
/// instance. Retaining a use can remove a whole subtree from the traversal.
fn checked_instances(full: &Expanded, selected: &Expanded) -> Vec<Option<usize>> {
    fn children(ex: &Expanded) -> Vec<BTreeMap<(&str, Option<Span>), Vec<usize>>> {
        let mut children =
            vec![BTreeMap::<(&str, Option<Span>), Vec<usize>>::new(); ex.instances.len()];
        for (i, site) in ex.instances.iter().enumerate().skip(1) {
            if let Some(parent) = site.parent {
                children[parent as usize]
                    .entry((&site.component, site.span))
                    .or_default()
                    .push(i);
            }
        }
        children
    }

    let checked = children(full);
    let remaining = children(selected);
    let mut corresponding = vec![None; selected.instances.len()];
    corresponding[0] = Some(0);
    for (parent, children) in remaining.iter().enumerate() {
        let Some(checked_parent) = corresponding[parent] else {
            continue;
        };
        for (component, siblings) in children {
            let Some(original) = checked[checked_parent].get(component) else {
                continue;
            };
            if siblings.len() == original.len() {
                for (&child, &other) in siblings.iter().zip(original) {
                    corresponding[child] = Some(other);
                }
            }
        }
    }
    corresponding
}

pub(crate) fn has_lifted(ex: &Expanded) -> bool {
    ex.state_instances.last().is_some_and(|&i| i != 0)
        || ex.action_instances.last().is_some_and(|&i| i != 0)
        || !ex.requests.is_empty()
        || ex.root.resources.iter().any(|r| r.name.contains('#'))
}

/// A lifted declaration's numeric suffix belongs to one expansion. Its
/// checked type belongs to the declaring instance and the written name.
pub(crate) fn project_types(
    full: &Expanded,
    types: &contract_types::Types,
    selected: &Expanded,
) -> Result<Option<contract_types::Types>, ()> {
    if !has_lifted(full) && !has_lifted(selected) {
        return Ok(None);
    }
    let instances = checked_instances(full, selected);
    type Row<'a> = (&'a str, Span, u32);
    fn key((name, span, _): Row<'_>, owner: usize) -> (&str, Span, usize) {
        let name = name
            .rsplit_once('#')
            .and_then(|(base, suffix)| suffix.parse::<u32>().ok().map(|_| base))
            .unwrap_or(name);
        (name, span, owner)
    }
    fn indices<'a, T: PartialEq>(
        types: &[T],
        full: impl Iterator<Item = Row<'a>>,
        selected: impl Iterator<Item = Row<'a>>,
        instances: &[Option<usize>],
    ) -> Option<Vec<usize>> {
        let mut by_id = BTreeMap::new();
        for (i, row) in full.enumerate() {
            let entry = by_id.entry(key(row, row.2 as usize)).or_insert(Some(i));
            // Route-list resources belong to the root and can repeat one source
            // declaration. A shared key is usable only if every type agrees.
            if entry.is_some_and(|j| types[i] != types[j]) {
                *entry = None;
            }
        }
        selected
            .map(|row| *by_id.get(&key(row, instances[row.2 as usize]?))?)
            .collect()
    }
    fn states(ex: &Expanded) -> impl Iterator<Item = Row<'_>> {
        ex.root
            .states
            .iter()
            .zip(&ex.state_instances)
            .map(|(b, &i)| (b.name.as_str(), b.span, i))
    }
    fn actions(ex: &Expanded) -> impl Iterator<Item = Row<'_>> {
        ex.root
            .actions
            .iter()
            .zip(&ex.action_instances)
            .map(|(a, &i)| (a.name.as_str(), a.span, i))
    }
    fn resources(ex: &Expanded) -> impl Iterator<Item = Row<'_>> {
        ex.root.resources.iter().map(|r| {
            (
                r.name.as_str(),
                r.span,
                ex.requests.get(&r.name).map_or(0, |p| p.1),
            )
        })
    }
    fn mutations(ex: &Expanded) -> impl Iterator<Item = Row<'_>> {
        ex.root.mutations.iter().map(|m| {
            (
                m.name.as_str(),
                m.span,
                ex.requests.get(&m.name).map_or(0, |p| p.1),
            )
        })
    }
    let root = &types.components[0];
    let slots = indices(&root.slots, states(full), states(selected), &instances).ok_or(())?;
    let action_ids =
        indices(&root.actions, actions(full), actions(selected), &instances).ok_or(())?;
    let request_ids = indices(
        &root.resources,
        resources(full),
        resources(selected),
        &instances,
    )
    .ok_or(())?;
    let mutation_ids = indices(
        &root.mutations,
        mutations(full),
        mutations(selected),
        &instances,
    )
    .ok_or(())?;
    if action_ids
        .iter()
        .zip(&selected.root.actions)
        .any(|(&i, a)| root.actions[i].len() != a.params.len())
    {
        return Err(());
    }
    let pick = |items: &[Ty], ids: &[usize]| ids.iter().map(|&i| items[i].clone()).collect();
    let kept_order = |ids: &[usize], n: usize| ids.iter().copied().eq(0..n);
    if kept_order(&slots, root.slots.len())
        && kept_order(&action_ids, root.actions.len())
        && kept_order(&request_ids, root.resources.len())
        && kept_order(&mutation_ids, root.mutations.len())
    {
        return Ok(None);
    }
    let mut projected = types.clone();
    let target = &mut projected.components[0];
    target.slots = pick(&root.slots, &slots);
    target.actions = action_ids
        .into_iter()
        .map(|i| root.actions[i].clone())
        .collect();
    target.resources = pick(&root.resources, &request_ids);
    target.mutations = pick(&root.mutations, &mutation_ids);
    Ok(Some(projected))
}

/// Whether `value` on a `PropSyntax::Symbol` prop (`image(src)` / `tipImage`) is guaranteed
/// to stay non-literal even after inlining (e.g., `card.image` from a shape prop), so
/// `symbols::roles` never rewrites it to a literal role alias (`"symbol:gear"` -> `"symbol:settings"`).
pub(crate) fn is_non_literal_symbol_expr(
    value: &Expr,
    props: &BTreeMap<&str, &Ty>,
    derives: &BTreeMap<&str, &Expr>,
) -> bool {
    match value {
        // Record field read (e.g. `card.image`) or indexed read on a prop/local is never a
        // literal `Expr::Str` or constant `Expr::Template` after substitution.
        Expr::Member(base, _, _) => {
            matches!(base.as_ref(), Expr::Ident(name, _) if props.contains_key(name.as_str()) && !derives.contains_key(name.as_str()))
        }
        _ => false,
    }
}

/// Whether every prop/derive referenced by a `StyleSyntax::Sides` attribute (`border-radius=radius`,
/// `padding=pad`) is strictly `Ty::Number` (no string/template multi-value splitting possible).
pub(crate) fn is_numeric_only_sides_expr(
    value: &Expr,
    props: &BTreeMap<&str, &Ty>,
    read_names: &BTreeSet<&str>,
) -> bool {
    let no_strings = !value
        .walk()
        .any(|e| matches!(e, Expr::Str(..) | Expr::Template(..)));
    no_strings
        && !read_names.is_empty()
        && read_names
            .iter()
            .all(|name| props.get(name).is_some_and(|ty| **ty == Ty::Number))
}

pub(crate) fn style_results(value: &Expr) -> impl Iterator<Item = &Expr> {
    scoped_style_results(value).map(|(result, _)| result)
}

/// Only the result arms supply a style value. Keep their local bindings
/// separate from props and derives with the same name.
fn scoped_style_results(value: &Expr) -> impl Iterator<Item = (&Expr, Vec<&str>)> {
    let mut pending = vec![(value, Vec::new())];
    std::iter::from_fn(move || {
        while let Some((value, mut bound)) = pending.pop() {
            match value {
                Expr::Ternary(_, yes, no, _) => {
                    pending.push((no, bound.clone()));
                    pending.push((yes, bound));
                }
                Expr::Match {
                    var, some, none, ..
                } => {
                    pending.push((none, bound.clone()));
                    bound.push(var.as_str());
                    pending.push((some, bound));
                }
                Expr::Let { name, body, .. } => {
                    bound.push(name.as_str());
                    pending.push((body, bound));
                }
                _ => return Some((value, bound)),
            }
        }
        None
    })
}

pub(crate) fn style_prop_reads<'a>(
    value: &'a Expr,
    derives: &BTreeMap<&str, &'a Expr>,
) -> Option<BTreeSet<&'a str>> {
    let mut names = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        for (result, bound) in scoped_style_results(value) {
            for operand in result.walk() {
                let Expr::Ident(name, _) = operand else {
                    continue;
                };
                // A matched payload can carry a caller's string. Web publication
                // needs the call to resolve its possible colors.
                if bound.contains(&name.as_str()) {
                    return None;
                }
                if let Some(&derive) = derives.get(name.as_str()) {
                    if seen.insert(name.as_str()) {
                        pending.push(derive);
                    }
                } else {
                    names.insert(name.as_str());
                }
            }
        }
    }
    Some(names)
}

pub(crate) fn bundled_family(
    file: &contract_syntax::File,
    family_tokens: &BTreeMap<String, Vec<String>>,
    attrs: &[Attr],
) -> bool {
    let class = if attrs.iter().any(|attr| attr.name == "font-family") {
        None
    } else {
        let style = |name: &str| {
            file.styles
                .iter()
                .rfind(|style| style.name == name)
                .map(|style| style.attrs.as_slice())
        };
        match crate::class::rows(attrs, &style, &[]) {
            Ok(class) => class,
            Err(_) => return true,
        }
    };
    let attrs = class.as_ref().map_or(attrs, |(_, rows)| rows.as_slice());
    if attrs
        .iter()
        .find(|attr| attr.name == "font-family")
        .is_some_and(|family| !crate::Lowerer::literal_family_arms(&family.value))
    {
        return true;
    }
    crate::fonts::font_uses(
        attrs,
        |name| {
            family_tokens
                .get(name.trim())
                .cloned()
                .map(|stacks| (exact_forma::Kind::Family, stacks))
        },
        |name| {
            file.fonts
                .iter()
                .any(|font| font.name.eq_ignore_ascii_case(name))
                .then_some(())
        },
    )
    .map_or(true, |fonts| !fonts.is_empty())
}

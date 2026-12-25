//! Direct string tints on static SVG components (LLP 1243.002 D4).
//! Expanded style checks validate each color. Admission also needs a finite
//! set of strings so web factories can format every alternative at build time.

use contract_syntax::{Attr, Component, Expr, Node};
use contract_types::Ty;
use exact_kernel_style::StyleId;
use std::collections::{BTreeMap, BTreeSet};

/// Each `fn`'s body by its name.
pub(crate) type Fns<'a> = Option<&'a BTreeMap<&'a str, &'a Expr>>;

/// The SVG viewport may resize, but the vector compiler bakes the shapes
/// and inherited paint metrics before it has access to caller arguments.
pub(crate) fn is_self_contained_svg_component(c: &Component) -> bool {
    let [Node::Element {
        tag,
        attrs,
        children,
        ..
    }] = c.view.as_slice()
    else {
        return false;
    };
    let fixed = |a: &Attr| {
        a.name == "color" || matches!(a.value, Expr::Str(..) | Expr::Number(..) | Expr::Bool(..))
    };
    c.states.is_empty()
        && c.actions.is_empty()
        && tag == "svg"
        && attrs
            .iter()
            .all(|a| matches!(a.name.as_str(), "width" | "height") || fixed(a))
        && Node::walk(children).all(|node| match node {
            Node::Element { tag, attrs, .. } => {
                crate::components_frames::SVG_INNER_TAGS.contains(&tag.as_str())
                    && attrs.iter().all(fixed)
            }
            _ => false,
        })
}

/// Styles of a box or a text that a page's script can pick from a table of the callers' strings.
/// No other lowering reads their literal values.
const WEB_TINTS: &[StyleId] = &[
    StyleId::TextColor,
    StyleId::BackgroundColor,
    StyleId::ColumnGap,
    StyleId::RowGap,
];

/// Only a direct read preserves the caller's validated string unchanged.
pub(crate) fn direct_svg_tint_prop<'a>(
    (node_tag, web): (&str, bool),
    a: &'a Attr,
    rows: &[StyleId],
    props: &BTreeMap<&str, &Ty>,
    derives: &BTreeMap<&str, &Expr>,
) -> Option<&'a str> {
    let svg = node_tag == "svg" || crate::components_frames::SVG_INNER_TAGS.contains(&node_tag);
    let tint = match (svg, rows) {
        (true, [StyleId::TextColor]) => a.name == "color" && matches!(node_tag, "svg" | "path"),
        (false, [row]) => web && WEB_TINTS.contains(row),
        _ => false,
    };
    if !tint {
        return None;
    }
    let Expr::Ident(prop_name, _) = strip_typed(&a.value) else {
        return None;
    };
    if derives.contains_key(prop_name.as_str()) {
        return None;
    }
    props
        .get(prop_name.as_str())
        .is_some_and(|ty| matches!(**ty, Ty::String))
        .then_some(prop_name.as_str())
}

/// Strip transparent `Expr::Typed` wrappers inserted by `ascribe_use_args`.
fn strip_typed(mut e: &Expr) -> &Expr {
    while let Expr::Typed(inner, ..) = e {
        e = inner;
    }
    e
}

/// Whether a caller's tint argument expression is proved to evaluate exclusively to static
/// color string leaves (literal hex, design token, `light-dark(...)`, `currentColor`, role,
/// or conditional branches over them) with no unrewritten composite `var(...)` call.
/// `fns`, which only a page's script supplies, names the bodies whose results also count.
pub(crate) fn proved_tint_expr(expr: &Expr, fns: Fns<'_>) -> bool {
    let mut called = BTreeSet::new();
    let mut pending = vec![expr];
    while let Some(cur) = pending.pop() {
        match strip_typed(cur) {
            Expr::Ternary(_, yes, no, _)
            | Expr::Match {
                some: yes,
                none: no,
                ..
            } => {
                pending.push(no);
                pending.push(yes);
            }
            Expr::Let { body, .. } => pending.push(body),
            Expr::Call(name, ..) => {
                let Some((name, body)) = fns.and_then(|fns| fns.get_key_value(name.as_str()))
                else {
                    return false;
                };
                if called.insert(*name) {
                    pending.push(body);
                }
            }
            Expr::Str(text, _) => {
                // Unrewritten composite `var(--...)` (e.g. `light-dark(var(--brand), #fff)`)
                // relies on `var_tokens::carry` over expanded element attributes; keep that
                // call site inline so token rewriting and fallback warnings stay identical.
                if text
                    .as_bytes()
                    .windows(4)
                    .any(|w| w.eq_ignore_ascii_case(b"var("))
                {
                    return false;
                }
            }
            _ => return false,
        }
    }
    true
}

/// Whether all admitted SVG tint props of `name` have proved caller argument expressions in `args`.
pub(crate) fn use_tint_proved(
    name: &str,
    args: &[Attr],
    svg_tint_props: &BTreeMap<String, BTreeSet<String>>,
    fns: Fns<'_>,
) -> bool {
    let Some(required) = svg_tint_props.get(name) else {
        return true;
    };
    required.iter().all(|prop| {
        args.iter()
            .find(|a| a.name == *prop)
            .is_some_and(|a| proved_tint_expr(&a.value, fns))
    })
}

/// Whether inlining a non-compiled self-contained `<svg>` child into a compiled parent body
/// would introduce a non-proved `color=<prop>` binding inside that parent.
pub(crate) fn has_inline_unproved_svg_tint(target: &Component, args: &[Attr]) -> bool {
    if !is_self_contained_svg_component(target) {
        return false;
    }
    let prop_names: BTreeSet<&str> = target.props.iter().map(|p| p.name.as_str()).collect();
    Node::walk(&target.view).any(|node| {
        let Node::Element { tag, attrs, .. } = node else {
            return false;
        };
        if !matches!(tag.as_str(), "svg" | "path") {
            return false;
        }
        attrs.iter().any(|a| {
            a.name == "color"
                && matches!(strip_typed(&a.value), Expr::Ident(p, _) if prop_names.contains(p.as_str())
                    && !args
                        .iter()
                        .find(|arg| arg.name == *p)
                        .is_some_and(|arg| proved_tint_expr(&arg.value, None)))
        })
    })
}

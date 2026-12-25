//! Admission and selective site-retention fixpoint for compiled-once components
//! (`LLP 1191` S4a, `LLP 1243.002` D4).

use crate::components::{
    component_inputs, component_reads, reads_resource, ContextKey, SiteContexts,
};
use crate::components_frames::{
    bundled_family, style_prop_reads, style_results, WebBody, SVG_INNER_TAGS,
};
use crate::components_svg_tint::{proved_tint_expr, Fns};
use contract_syntax::{is_scroll_document, Attr, Component, Expr, Node, Span, VisitSpans};
#[cfg(test)]
use contract_types::Checked;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::mem::discriminant;

/// Keep uses inline when lowering depends on an ancestor or a label needs the title text.
/// Note: `button` and `list` are checked per-element below (bare `button` with
/// `appearance="none"` and non-cell `list` with `listStyle="none"` do not taint
/// pure-display bodies; `LLP 1243.002` D4).
const BAD_TAGS: &[&str] = &[
    "canvas", "dialog", "dl", "g", "label", "ol", "option", "p", "select", "svg", "table", "text",
    "time", "tr", "ul",
];
/// The element tags a compiled body may hold. Their lowering reads `parent_tag` only for
/// a paragraph, `select`, table or SVG parent, which [`PLAIN`] and [`BAD_TAGS`] exclude.
/// Self-contained `<svg>` subtrees manage `svg_depth` internally and are admitted when
/// rooted at `svg` (`LLP 1243.002` D4).
const BODY_TAGS: &[&str] = &[
    "view", "column", "row", "text", "image", "hr", "progress", "svg", "g", "path", "circle",
    "rect", "line", "polyline", "polygon",
];
/// A use can share a body under these parents. Section containers lower to
/// a `view` whose semantic tag leaves child lowering unchanged.
const PLAIN: &[&str] = &[
    "view", "column", "row", "button", "main", "header", "section", "nav", "article", "aside",
    "footer", "fieldset", "legend",
];
/// What a body's root may be: its own lowering then reads `parent_tag` only to ask
/// whether it is a paragraph, which no use under a [`PLAIN`] container is in.
const ROOTS: &[&str] = &["view", "column", "row", "text", "svg", "progress"];
/// Attributes whose lowering reads an ancestor, a sibling or the document root.
const PLACED_ATTRS: &[&str] = &[
    "-exact-menu-keys",
    "-exact-menu-remove",
    "contextTarget",
    "delete",
    "historyswipe",
    "listStyle",
    "navigate",
    "popover",
    "role",
    "surface",
    "swipeLeading",
    "swipeTrailing",
    "wrap-flow",
];
/// Nested unsettled derive reads a compiled body may add: the VM nests 64
/// (`runner/src/vm.rs`), and a caller's argument may already be
/// [`crate::sharing::MAX_SHARED_DEPTH`] deep.
const DERIVE_DEPTH: usize = 64 - crate::sharing::MAX_SHARED_DEPTH - 1;

/// Whether an attribute's lowering reads its place, or binds an event.
fn placed(a: &Attr) -> bool {
    PLACED_ATTRS.contains(&a.name.as_str())
        || a.name.starts_with("navigation")
        || contract_analyze::is_handler(&a.name, &a.value)
}

/// Whether a declaration's own view can be lowered once, away from its uses. `classes`:
/// whether a `class` may appear, which holds when no style brings a [`placed`] row.
fn display_only(c: &Component, classes: bool) -> bool {
    let Some(root_tag) = c.view.first().and_then(|root| {
        (c.view.len() == 1)
            .then(|| match root {
                Node::Element { tag, .. } if ROOTS.contains(&tag.as_str()) => Some(tag.as_str()),
                _ => None,
            })
            .flatten()
    }) else {
        return false;
    };
    let in_svg = root_tag == "svg";
    Node::walk(&c.view).all(|n| match n {
        Node::Element { tag, attrs, .. } => {
            BODY_TAGS.contains(&tag.as_str())
                && (in_svg || !SVG_INNER_TAGS.contains(&tag.as_str()))
                && (!in_svg || tag == "svg" || SVG_INNER_TAGS.contains(&tag.as_str()))
                && attrs.iter().all(|a| {
                    a.name != "a11y-merge"
                        && !placed(a)
                        && (classes || a.name != "class")
                        && !a.value.walk().any(|e| {
                            matches!(e, Expr::Ident(id, _) if id == contract_syntax::EXACT_RM_RESOURCE)
                        })
                })
        }
        // Build-time SVG vector baking (`exact-vector`) requires constant geometry and branch
        // selection; keep `<svg>` components with conditional children inlined so literal call
        // arguments fold before vector lowering.
        Node::When { .. } | Node::Match { .. } | Node::Each { .. } if in_svg => false,
        Node::Use { .. }
        | Node::Children { .. }
        | Node::WithStyle { .. }
        | Node::MatchArms { .. }
        | Node::Empty(_)
        | Node::Section { .. }
        | Node::Slot { .. }
        | Node::Hole(_) => false,
        _ => true,
    })
}

/// Each candidate's style attribute, by its place and name: its component, its rows, and whether
/// it is a shorthand, whose only admission check is a colour chosen by the system's scheme.
/// The sizes that calls give an element share the place of its `style`.
type StyleRows<'a> = BTreeMap<
    (contract_syntax::Span, &'a str),
    (&'a str, &'static [exact_kernel_style::StyleId], bool),
>;

/// The design's family tokens, folded only when a shared component's font needs them.
type FamilyTokens<'f> = dyn Fn() -> &'f BTreeMap<String, Vec<String>> + 'f;

#[derive(Default)]
struct SharedInputs<'a> {
    styles: StyleRows<'a>,
    tint_props: BTreeSet<&'a str>,
    hidden_prop: bool,
    /// A size reads its number through another prop, such as a field of a record.
    number_within: bool,
}

/// Whether AppKit decides from the caller's action to show the menu of a text in `c`.
fn text_menu_needs_caller(
    c: &Component,
    types: &contract_types::ComponentTypes,
    styles: &BTreeMap<&str, &[Attr]>,
) -> bool {
    let action = |ty| matches!(ty, &contract_types::Ty::Action(_));
    types.props.iter().any(action)
        && Node::walk(&c.view).any(|n| {
            let Node::Element { tag, attrs, .. } = n else {
                return false;
            };
            if tag != "text" || !attrs.iter().any(|a| a.name == "contextmenu") {
                return false;
            }
            let style = |name: &str| styles.get(name).copied();
            let Ok(class) = crate::class::rows(attrs, &style, &[]) else {
                return true;
            };
            let rows = class.as_ref().map_or(&[][..], |(_, rows)| rows.as_slice());
            attrs.iter().chain(rows).any(|row| {
                row.name == "user-select" && !matches!(&row.value, Expr::Str(s, _) if s == "none")
            })
        })
}

fn shared_inputs<'a>(
    c: &'a Component,
    types: &contract_types::ComponentTypes,
    all: &contract_types::Types,
    file: &contract_syntax::File,
    family_tokens: &FamilyTokens<'_>,
    (keep_ids, strict, fns): (bool, bool, Fns<'_>),
    styles: &BTreeMap<&str, &[Attr]>,
) -> Option<SharedInputs<'a>> {
    use crate::{
        tags::{self, AttrTarget},
        values::{self, PropSyntax},
    };
    use contract_types::Ty;
    if text_menu_needs_caller(c, types, styles) {
        return None;
    }
    let mut inputs = SharedInputs::default();
    let props: BTreeMap<_, _> = component_inputs(c)
        .zip(&types.props)
        .map(|(p, ty)| (p.name.as_str(), ty))
        .collect();
    let derives: BTreeMap<_, _> = c
        .derives
        .iter()
        .map(|d| (d.name.as_str(), &d.expr))
        .collect();
    let scope = std::cell::OnceCell::new();

    for node in Node::walk(&c.view) {
        // The rows of `with style` land on elements, so they pass the same check.
        let (tag, positional, attrs): (&str, &[Expr], &[Attr]) = match node {
            Node::Element {
                tag,
                positional,
                attrs,
                ..
            } => (tag, positional, attrs),
            Node::WithStyle { attrs, .. } if strict => ("", &[], attrs),
            _ => continue,
        };
        let reads_input = |value: &Expr| value.walk().any(|e| matches!(e, Expr::Ident(..)));
        if positional.first().is_some_and(|value| {
            tags::tag(tag)
                .and_then(|tag| tag.positional)
                .is_some_and(|prop| match values::prop_syntax(tag, prop) {
                    PropSyntax::Value => false,
                    PropSyntax::Symbol => !crate::components_frames::is_non_literal_symbol_expr(
                        value, &props, &derives,
                    ),
                    _ => true,
                })
                && reads_input(value)
        }) {
            return None;
        }
        for a in attrs {
            // The web publisher counts literal targets after substituting the caller's props.
            // A shared declaration would hide repeated IDs from that check.
            if keep_ids && a.name == "id" {
                return None;
            }
            if matches!(
                a.value,
                Expr::Str(..) | Expr::Number(..) | Expr::Bool(..) | Expr::None(..)
            ) {
                continue;
            }
            let name = if let Some((state, row)) = contract_syntax::state::state_of(&a.name) {
                if crate::states::literal_rows(state) && reads_input(&a.value) {
                    return None;
                }
                row
            } else {
                &a.name
            };
            let literal = tags::requires_authored_value(name)
                || matches!(name, "a11y-merge" | "-exact-safe-area-extend" | "accept")
                || (name == "type" && !contract_syntax::text_input_type(&a.value));
            if literal && reads_input(&a.value) {
                return None;
            }
            let Some(target) = tags::attr(name) else {
                continue;
            };
            // On the web, a `fn` that picks one of its own literals gives the same choice to every
            // call, and a loop's variable is never the caller's literal.
            let operands = || {
                style_results(&a.value)
                    .filter(|result| fns.is_none() || !proved_tint_expr(result, fns))
                    .flat_map(Expr::walk)
            };
            let own = |name: &str| {
                fns.is_none() || props.contains_key(name) || derives.contains_key(name)
            };
            match target {
                AttrTarget::Prop(prop) | AttrTarget::InvertedBoolProp(prop) => {
                    let syntax = values::prop_syntax(name, prop);
                    if syntax == PropSyntax::Value
                        || !operands().any(|e| matches!(e, Expr::Ident(id, _) if own(id)))
                    {
                        continue;
                    }
                    match syntax {
                        PropSyntax::AriaBool => {}
                        PropSyntax::AriaWords(_, words) if values::aria_takes_bool(words) => {}
                        _ => return None,
                    }
                    // A constant derive can inline to a string that needs checking or rewriting.
                    let reads = style_prop_reads(&a.value, &derives)?;
                    if reads.is_empty()
                        || !reads
                            .iter()
                            .all(|id| matches!(props.get(id), Some(Ty::Bool)))
                    {
                        return None;
                    }
                    // Label extraction skips a literal aria-hidden=true after substitution.
                    if name == "aria-hidden" && matches!(a.value, Expr::Ident(..)) {
                        inputs.hidden_prop = true;
                    }
                    continue;
                }
                AttrTarget::Styles(_) | AttrTarget::Flex | AttrTarget::Shorthand => {}
                _ => continue,
            }
            let syntax = values::style_syntax(&target);
            if (syntax != values::StyleSyntax::Value || !props.is_empty())
                && operands().any(|e| matches!(e, Expr::Ident(..)))
            {
                let read = style_prop_reads(&a.value, &derives);
                if syntax != values::StyleSyntax::Value
                    && !(syntax == values::StyleSyntax::Sides
                        && read.as_ref().is_some_and(|read| {
                            crate::components_frames::is_numeric_only_sides_expr(
                                &a.value, &props, read,
                            )
                        }))
                {
                    return None;
                }
                let is_number = || {
                    let scope = scope.get_or_init(|| all.component_scope(c, types));
                    contract_types::infer(&a.value, scope, &all.shapes) == Ok(Ty::Number)
                };
                let number_props = read.as_ref().is_some_and(|read| {
                    let mut types = read.iter().filter_map(|name| props.get(name));
                    types.all(|ty| **ty == Ty::Number)
                });
                if !number_props {
                    if is_number() {
                        inputs.number_within = true;
                    } else if let (AttrTarget::Styles(rows), Some(_)) = (&target, read) {
                        let prop = crate::components_svg_tint::direct_svg_tint_prop(
                            (tag, fns.is_some()),
                            a,
                            rows,
                            &props,
                            &derives,
                        )?;
                        inputs.tint_props.insert(prop);
                    } else {
                        return None;
                    }
                }
            }
            if let AttrTarget::Styles(rows) = target {
                // Inline lowering resolves the element's family, including a class's
                // family, before validating literal weights and styles.
                use exact_kernel_style::StyleId;
                if !file.fonts.is_empty()
                    && rows
                        .iter()
                        .any(|row| matches!(row, StyleId::FontWeight | StyleId::FontStyle))
                    && bundled_family(file, family_tokens(), attrs)
                {
                    return None;
                }
                inputs
                    .styles
                    .insert((a.span, a.name.as_str()), (&c.name, rows, false));
            }
            // Inline lowering checks each part of a shorthand chosen by a branch; a branch on
            // the system's scheme is refused there as it is for a longhand colour.
            if let (AttrTarget::Shorthand, Expr::Ternary(..)) = (target, &a.value) {
                let rows = crate::shorthands::rows(name);
                if values::scheme_colours(rows) {
                    inputs
                        .styles
                        .insert((a.span, a.name.as_str()), (&c.name, rows, true));
                }
            }
        }
    }
    if inputs.hidden_prop && crate::a11y_merge::needs_pass(&c.view) {
        return None;
    }
    // Only a native target bakes its drawings.
    if !inputs.tint_props.is_empty()
        && fns.is_none()
        && !crate::components_svg_tint::is_self_contained_svg_component(c)
    {
        return None;
    }
    Some(inputs)
}

/// Keep literals and bare names out of the expression cache.
#[derive(PartialEq, Eq, Hash)]
enum StyleLeaf<'a> {
    Number(u64),
    String(&'a str),
    Bool(bool),
    Ident(&'a str),
}

fn normalize_lifted_idents<'a>(value: &mut Expr, lifted: &mut impl FnMut(&str) -> Option<&'a str>) {
    if let Expr::Ident(name, _) = value {
        if let Some(first) = lifted(name) {
            first.clone_into(name);
        }
    } else {
        for child in value.operands_mut() {
            normalize_lifted_idents(child, lifted);
        }
    }
}

/// Group expansions by their literals and names. Only equal expressions
/// share a check, even when different patterns fall in the same bucket.
fn style_bucket(value: &Expr) -> u64 {
    let mut hash = DefaultHasher::new();
    for e in value.walk() {
        discriminant(e).hash(&mut hash);
        match e {
            Expr::Number(n, _) => n.to_bits().hash(&mut hash),
            Expr::Bool(b, _) => b.hash(&mut hash),
            Expr::Str(s, _) | Expr::Ident(s, _) | Expr::Call(s, ..) | Expr::Member(_, s, _) => {
                s.hash(&mut hash)
            }
            Expr::Binary(op, ..) => discriminant(op).hash(&mut hash),
            Expr::Unary(op, ..) => discriminant(op).hash(&mut hash),
            _ => {}
        }
    }
    hash.finish()
}

/// Put a plain colour for each design colour inside a colour function.
fn plain_colours(value: &mut Expr, colours: &BTreeSet<&str>) {
    if let Expr::Str(text, _) = value {
        if text.contains('(') {
            let word = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
            *text = text
                .split_inclusive(|c| !word(c))
                .map(|part| match part.trim_end_matches(|c| !word(c)) {
                    name if colours.contains(name) => part.replace(name, "transparent"),
                    _ => part.to_owned(),
                })
                .collect();
        }
    } else {
        for child in value.operands_mut() {
            plain_colours(child, colours);
        }
    }
}

fn expanded_style_refusals<'a>(
    file: &'a contract_syntax::File,
    types: &contract_types::Types,
    expanded: &contract_syntax::Expanded,
    (candidates, web): (&StyleRows<'a>, Option<&Web<'_>>),
    folding: impl FnOnce() -> Option<&'a exact_forma::Folding>,
    #[cfg(test)] work: &mut AdmissionWork,
) -> BTreeSet<&'a str> {
    let mut refused = BTreeSet::new();
    if candidates.is_empty() {
        return refused;
    }
    #[cfg(test)]
    {
        work.walks += 1;
    }
    // Lowering declares these with the design, after admission: bind this file's own
    // profiles, axes and tokens, never what an earlier compile on this thread left.
    let _profiles = exact_kernel_style::style::profiled::declarations(
        file.color_profiles.iter().filter_map(|p| {
            let descriptor = |name: &str| {
                p.attrs
                    .iter()
                    .find_map(|a| match (&a.value, a.name == name) {
                        (Expr::Str(value, _), true) if !value.is_empty() => Some(value.as_str()),
                        _ => None,
                    })
            };
            let intent = descriptor("rendering-intent").unwrap_or("relative-colorimetric");
            Some((p.name.as_str(), descriptor("src")?, intent))
        }),
    );
    let mut cx = crate::cx::LowerCx::default();
    crate::theme::bind_axes(&mut cx, file);
    let folding = folding();
    let (_theme, _) = crate::theme::lint_scope_folded(&mut cx, file, folding);
    let colours: BTreeSet<&str> = (folding.filter(|_| web.is_some()).iter())
        .flat_map(|folding| &folding.tokens)
        .filter(|token| token.kind == exact_forma::Kind::Color)
        .map(|token| token.name.as_str())
        .collect();
    let root = &expanded.root;
    let scope = types.component_scope(root, &types.components[0]);
    // Use one representative name per typed declaration. A view binder or
    // another component's declaration can have the same written name.
    let has_lifted = crate::components_frames::has_lifted(expanded);
    let mut first_names = HashMap::new();
    let mut lifted = |name: &str| {
        use contract_types::Ref;
        if !has_lifted || !name.contains('#') {
            return None;
        }
        let (binding, ty) = scope.lookup(name)?;
        let (name, span) = match binding {
            Ref::Slot(i) => {
                let state = &root.states[i as usize];
                (&state.name, state.span)
            }
            Ref::Resource(i) => {
                let resource = &root.resources[i as usize];
                (&resource.name, resource.span)
            }
            Ref::Mutation(i) => {
                let mutation = &root.mutations[i as usize];
                (&mutation.name, mutation.span)
            }
            _ => return None,
        };
        let (first, first_ty) = first_names.entry(span).or_insert((name, ty));
        (*first_ty == ty).then_some(first.as_str())
    };
    let mut leaves = HashSet::new();
    let mut expressions: HashMap<(Span, &str, u64), Vec<Expr>> = HashMap::new();
    for node in Node::walk(&root.view) {
        #[cfg(test)]
        {
            work.nodes += 1;
        }
        let (Node::Element { attrs, .. } | Node::WithStyle { attrs, .. }) = node else {
            continue;
        };
        for a in attrs {
            let attr = a.name.as_str();
            let Some(&(name, rows, shorthand)) = candidates.get(&(a.span, attr)) else {
                continue;
            };
            if refused.contains(name) {
                continue;
            }
            let leaf = match &a.value {
                Expr::Number(n, _) => Some(StyleLeaf::Number(n.to_bits())),
                Expr::Str(s, _) => Some(StyleLeaf::String(s)),
                Expr::Bool(b, _) => Some(StyleLeaf::Bool(*b)),
                Expr::Ident(id, _) => Some(StyleLeaf::Ident(lifted(id).unwrap_or(id))),
                _ => None,
            };
            if let Some(leaf) = leaf {
                if !leaves.insert((a.span, attr, leaf)) {
                    continue;
                }
            } else {
                let mut value = a.value.clone();
                value.visit_spans(&mut |span| *span = Span::default());
                if has_lifted {
                    normalize_lifted_idents(&mut value, &mut lifted);
                }
                let seen = expressions
                    .entry((a.span, attr, style_bucket(&value)))
                    .or_default();
                #[cfg(test)]
                {
                    work.style_probes += seen.len();
                }
                if seen.contains(&value) {
                    continue;
                }
                seen.push(value);
            }
            #[cfg(test)]
            {
                work.style_checks += 1;
            }
            let fails = if shorthand {
                crate::values::scheme_colour(a, rows).is_err()
            } else {
                let ty = contract_types::infer(&a.value, &scope, &types.shapes)
                    .unwrap_or(contract_types::Ty::Unknown);
                // Lowering declares an expression over the design's colours as one more colour,
                // and refuses a wrong one itself. Check the rest with a plain colour for each.
                let mut plain;
                let a = if web.is_none_or(|web| web.fns(name).is_none()) {
                    a
                } else {
                    plain = a.clone();
                    plain_colours(&mut plain.value, &colours);
                    &plain
                };
                crate::values::check_style_value(&cx, a, rows, &ty, &[], &scope, &types.shapes)
                    .is_err()
            };
            if fails {
                refused.insert(name);
            }
        }
    }
    refused
}

#[cfg(test)]
#[derive(Default, Debug, PartialEq, Eq)]
pub(crate) struct AdmissionWork {
    pub(crate) walks: usize,
    pub(crate) nodes: usize,
    /// Folds of the design admission made.
    pub(crate) foldings: usize,
    /// Expanded style values admission checked.
    pub(crate) style_checks: usize,
    /// Prior values in the buckets searched by admission.
    pub(crate) style_probes: usize,
}

/// The deepest chain of unsettled derive reads a use of `c` starts, a prop read one more.
fn derive_depth(c: &Component) -> usize {
    if c.derives.is_empty() {
        return 1;
    }
    let index: BTreeMap<_, _> = (c.derives.iter().enumerate())
        .map(|(i, d)| (d.name.as_str(), i))
        .collect();
    let props: BTreeSet<_> = component_inputs(c).map(|p| p.name.as_str()).collect();
    let mut depth = vec![0usize; c.derives.len()];
    for i in component_reads(c, true).1 {
        let (mut most, mut operands) = (0, vec![&c.derives[i].expr]);
        while let Some(e) = operands.pop() {
            if let Expr::Ident(n, _) | Expr::Call(n, _, _) = e {
                match index.get(n.as_str()) {
                    Some(&d) if d != i => most = most.max(depth[d]),
                    _ if props.contains(n.as_str()) => most = most.max(1),
                    _ => {}
                }
            }
            operands.extend(e.operands());
        }
        depth[i] = most + 1;
    }
    depth.into_iter().max().unwrap_or(0).max(1)
}

/// Whether an element's `class=` or own attributes set `name` to literal `value`.
fn attr_is_literal(
    attrs: &[Attr],
    styles: &BTreeMap<&str, &[Attr]>,
    name: &str,
    expected: &str,
) -> bool {
    if let Some(a) = attrs.iter().rev().find(|a| a.name == name) {
        return matches!(&a.value, Expr::Str(s, _) if s == expected);
    }
    let Some(Expr::Ident(class_name, _)) =
        attrs.iter().find(|a| a.name == "class").map(|a| &a.value)
    else {
        return false;
    };
    styles
        .get(class_name.as_str())
        .and_then(|rows| rows.iter().rev().find(|a| a.name == name))
        .is_some_and(|a| matches!(&a.value, Expr::Str(s, _) if s == expected))
}

/// Whether a call's children hold the page's own scroll. The boxes around that scroller decide
/// whether the window can scroll it, so the call stays inline and the plan has them all.
fn holds_page(children: &[Node]) -> bool {
    Node::walk(children).any(|n| {
        let Node::Element {
            tag,
            positional,
            attrs,
            ..
        } = n
        else {
            return false;
        };
        positional.iter().any(|word| is_scroll_document(tag, word))
            || attrs
                .iter()
                .any(|a| a.name == "document" && !matches!(a.value, Expr::Bool(false, _)))
    })
}

/// The nearest element around a call.
#[derive(Clone, Copy, PartialEq)]
enum Around {
    Plain,
    Paragraph,
    Link,
    Other,
}

/// What a page's script can share beyond the native rules.
struct Web<'a> {
    bodies: BTreeMap<&'a str, WebBody>,
    fns: BTreeMap<&'a str, &'a Expr>,
}

impl Web<'_> {
    /// The `fn`s to read for component `name`, or `None` where it keeps the native rules.
    fn fns(&self, name: &str) -> Fns<'_> {
        self.bodies.contains_key(name).then_some(&self.fns)
    }
}

type UseContexts<'a> = BTreeMap<&'a str, Vec<(Span, Option<ContextKey>, Option<&'static str>)>>;

/// Each retained use site's context in an expanded view: `Some(ContextKey)` when its
/// nearest element is a [`PLAIN`] container with no tainting ancestor and the
/// caller supplies suitable SVG tints and action bindings. `root` is what holds the view.
fn use_contexts<'a>(
    (caller, root): (&'a Component, Around),
    task_frames: &BTreeMap<String, Span>,
    styles: &BTreeMap<&str, &[Attr]>,
    svg_tint_props: &BTreeMap<String, BTreeSet<String>>,
    untyped_actions: &BTreeMap<&str, BTreeSet<&str>>,
    (web, strict): (Option<&Web<'_>>, bool),
) -> UseContexts<'a> {
    let scoped = |v: &Expr| matches!(v, Expr::Str(r, _) if r == "alertdialog");
    let mut out = UseContexts::new();
    // A press may supply a MouseEvent even with no explicit arguments.
    // Check each binding after expansion resolves injects and captures.
    let actions = std::cell::OnceCell::new();
    let fully_bound = |name: &str, args: &[Attr]| {
        let Some(props) = untyped_actions.get(name) else {
            return true;
        };
        let index = actions.get_or_init(|| {
            crate::root_names::first(caller.actions.iter().map(|a| a.name.as_str()))
        });
        props.iter().all(|prop| {
            args.iter()
                .find(|a| a.name == *prop)
                .and_then(|a| crate::components_frames::split_action_arg(&a.value))
                .is_some_and(|(target, bound)| {
                    index
                        .get(target)
                        .is_some_and(|&i| caller.actions[i].params.len() == bound.len())
                })
        })
    };
    let shares = |name: &str, around, pop: bool| {
        let Some(body) = web.and_then(|web| web.bodies.get(name)) else {
            return around == Around::Plain;
        };
        // A call at the body's root would be the popover's own child.
        !(pop && body.root_call)
            && match around {
                Around::Plain => true,
                Around::Paragraph => body.runs && !pop,
                Around::Link => !body.words,
                Around::Other => false,
            }
    };
    // (node, nearest element, nearest element popover, under a11y-merge, bad ancestor, styled virtual cell)
    let mut stack: Vec<_> = (caller.view.iter().rev())
        .map(|n| (n, root, false, false, false, false))
        .collect();
    while let Some((n, around, pop, merged, bad, cell)) = stack.pop() {
        let (around, pop, merged, bad, cell) = match n {
            Node::Use {
                name,
                args,
                children,
                span,
            } => {
                let fns = web.and_then(|web| web.fns(name));
                let tint_ok =
                    crate::components_svg_tint::use_tint_proved(name, args, svg_tint_props, fns);
                let (context, bad_kind) = if !fully_bound(name, args) {
                    (None, Some("unproved_action"))
                } else if !tint_ok {
                    (None, Some("unproved_tint"))
                } else if holds_page(children) {
                    (None, Some("page_scroll"))
                } else if shares(name, around, pop)
                    && !bad
                    && (!cell || task_frames.contains_key(name))
                {
                    (
                        Some(ContextKey {
                            popover_child: pop,
                            a11y_merged: merged,
                            run: around == Around::Paragraph,
                        }),
                        None,
                    )
                } else {
                    (None, Some("tainted"))
                };
                out.entry(name.as_str())
                    .or_default()
                    .push((*span, context, bad_kind));
                // Also inspect uses inside slot fill children.
                if !children.is_empty() {
                    stack.extend(
                        children
                            .iter()
                            .rev()
                            .map(|c| (c, around, pop, merged, bad, cell)),
                    );
                }
                continue;
            }
            Node::WithStyle { .. } => (around, pop, merged, bad || strict, cell),
            Node::Element { tag, attrs, .. } => {
                let bad_button =
                    tag == "button" && !attr_is_literal(attrs, styles, "appearance", "none");
                let styled_list =
                    tag == "list" && !attr_is_literal(attrs, styles, "listStyle", "none");
                let virtual_cell = styled_list && crate::collection::is_virtual_list(tag, attrs);
                let a11y_merge = attrs
                    .iter()
                    .any(|a| a.name == "a11y-merge" && matches!(a.value, Expr::Bool(true, _)));
                let bad_a11y_merge = attrs
                    .iter()
                    .any(|a| a.name == "a11y-merge" && !matches!(a.value, Expr::Bool(..)));
                let around = match tag.as_str() {
                    "text" | "p" if web.is_some() => Around::Paragraph,
                    "link" if web.is_some() => Around::Link,
                    tag if PLAIN.contains(&tag) && !bad_button => Around::Plain,
                    _ => Around::Other,
                };
                (
                    around,
                    contract_syntax::inline::is_popover(attrs),
                    merged || a11y_merge,
                    bad || BAD_TAGS.contains(&tag.as_str()) && around != Around::Paragraph
                        || bad_button
                        || (styled_list && !virtual_cell)
                        || bad_a11y_merge
                        || attrs.iter().any(|a| a.name == "role" && scoped(&a.value)),
                    cell || virtual_cell,
                )
            }
            _ => (around, pop, merged, bad, cell),
        };
        for kids in n.child_lists().into_iter().rev() {
            stack.extend(
                kids.iter()
                    .rev()
                    .map(|c| (c, around, pop, merged, bad, cell)),
            );
        }
    }
    out
}

#[derive(Debug, PartialEq)]
enum SiteStep<'a> {
    Ready,
    Filter,
    Inline {
        names: BTreeSet<&'a str>,
        nested: bool,
    },
}

fn site_step<'a>(
    contexts: &UseContexts<'a>,
    body_sites: Vec<(&str, Span, Option<ContextKey>, &'a str)>,
    allowed: Option<&SiteContexts>,
    sites: &SiteContexts,
) -> SiteStep<'a> {
    let covered = |name: &str, span, ctx: Option<ContextKey>| {
        ctx.is_some_and(|c| sites.get(&(name.to_owned(), span, c.popover_child)) == Some(&c))
    };
    // A nested call needs its caller's context. Reconsider the child after
    // expanding the parent, which may expose other shareable calls.
    let mut uncovered = BTreeSet::new();
    for (name, span, ctx, owner) in body_sites {
        if !covered(name, span, ctx) {
            uncovered.insert(owner);
        }
    }
    if !uncovered.is_empty() {
        return SiteStep::Inline {
            names: uncovered,
            nested: true,
        };
    }
    for (&name, list) in contexts {
        if list.iter().any(|&(span, ctx, _)| !covered(name, span, ctx)) {
            if uncovered.is_empty() && allowed != Some(sites) {
                return SiteStep::Filter;
            }
            uncovered.insert(name);
        }
    }
    if uncovered.is_empty() {
        SiteStep::Ready
    } else {
        SiteStep::Inline {
            names: uncovered,
            nested: false,
        }
    }
}

#[test]
fn a_stalled_site_filter_inlines_only_the_uncovered_component() {
    let ctx = ContextKey::default();
    let span = Span::point(1, 1);
    let other = Span::point(2, 1);
    let mut contexts = UseContexts::from([
        ("Card", vec![(span, Some(ctx), None)]),
        ("Label", vec![(other, Some(ctx), None)]),
    ]);
    let retained = SiteContexts::from([
        (("Card".into(), span, false), ctx),
        (("Label".into(), other, false), ctx),
    ]);
    assert_eq!(
        site_step(&contexts, vec![], None, &retained),
        SiteStep::Ready
    );
    // Model an expansion that left a tainted call in the tree even after filtering.
    contexts
        .get_mut("Card")
        .unwrap()
        .push((Span::point(3, 1), None, Some("tainted")));
    assert_eq!(
        site_step(&contexts, vec![], None, &retained),
        SiteStep::Filter
    );
    assert_eq!(
        site_step(&contexts, vec![], Some(&retained), &retained),
        SiteStep::Inline {
            names: ["Card"].into(),
            nested: false
        }
    );
}

pub(crate) struct Prepared {
    pub(crate) types: Option<contract_types::Types>,
    pub(crate) expanded: contract_syntax::Expanded,
    pub(crate) called: Vec<Component>,
    pub(crate) defs: BTreeMap<(String, ContextKey), ()>,
    pub(crate) site_contexts: SiteContexts,
    pub(crate) a11y_templates: BTreeMap<String, Option<Expr>>,
}

/// Select pure display components with two or more uses reachable from the entry,
/// retaining every `(component, ContextKey)` variant with `>= 2` uses (capped at 2
/// variants per component) while selectively inlining singleton or tainted uses.
/// `None` keeps the whole file on inline expansion.
#[cfg(test)]
pub(crate) fn prepare(
    checked: &Checked<'_>,
    capture_callers: bool,
    work: &mut AdmissionWork,
) -> Option<Prepared> {
    prepare_with_expanded_tier(
        checked.file,
        &checked.types,
        &checked.expanded,
        capture_callers,
        (false, false),
        None,
        work,
    )
}

fn needs_expanded_ids(file: &contract_syntax::File, expanded: &contract_syntax::Expanded) -> bool {
    // Scan the expanded view only for commands with a literal target.
    let duplicates = std::cell::LazyCell::new(|| {
        let mut seen = HashSet::new();
        let mut repeated = HashSet::new();
        for node in Node::walk(&expanded.root.view) {
            let Node::Element { attrs, .. } = node else {
                continue;
            };
            for a in attrs {
                if let ("id", Expr::Str(id, _)) = (a.name.as_str(), &a.value) {
                    if !seen.insert(id) {
                        repeated.insert(id);
                    }
                }
            }
        }
        repeated
    });
    file.components.iter().flat_map(|c| &c.actions).any(|a| {
        contract_syntax::inline::any_command(&a.body, &|name, args| {
            matches!(name, "focus" | "selectText" | "scrollIntoView")
                && matches!(args.first(), Some(Expr::Str(id, _))
                    if !expanded.unexpanded.is_empty() || duplicates.contains(id))
        })
    })
}

pub(crate) fn prepare_with_expanded_tier(
    file: &contract_syntax::File,
    types: &contract_types::Types,
    expanded: &contract_syntax::Expanded,
    capture_callers: bool,
    (allow_frames, web): (bool, bool),
    mut census: Option<&mut crate::FramingCensus>,
    #[cfg(test)] work: &mut AdmissionWork,
) -> Option<Prepared> {
    // Without the checks that `keep_keyed_calls` leaves out, a shared body can lose a style or
    // a native look of its caller.
    let strict = !allow_frames || !file.vnext().is_some_and(|v| v.keep_keyed_calls);
    let anchored = |c: &Component| {
        Node::walk(&c.view).any(|n| {
            matches!(n, Node::Element { attrs, .. } if attrs.iter().any(|a| a.name == "contextTarget"))
        })
    };
    if file.components.len() <= 1 || file.components.iter().any(anchored) {
        if let Some(cs) = census.as_deref_mut() {
            cs.reject_all_unset("has-context-target");
        }
        return None;
    }
    let mut use_counts = BTreeMap::<&str, usize>::new();
    for instance in expanded.instances.iter().skip(1) {
        *use_counts.entry(&instance.component).or_default() += 1;
    }
    let keyed = if allow_frames {
        let (counts, targets) = crate::components_frames::reachable_component_uses(file);
        for (name, count) in counts {
            let entry = use_counts.entry(name).or_default();
            *entry = (*entry).max(count);
        }
        targets
    } else {
        BTreeSet::new()
    };
    let single_use = |name: &str| {
        allow_frames
            && (keyed.contains(name)
                || expanded.task_frames.contains_key(name)
                || expanded.unexpanded.contains(name))
    };
    let keeps_task = |c: &Component| {
        let mut kept = expanded.framed_tasks.iter();
        kept.any(|task| c.tasks.iter().any(|t| t.span == task.span))
    };
    let mut inline_edits = HashSet::new();
    for (action, &instance) in expanded.root.actions.iter().zip(&expanded.action_instances) {
        if instance != 0 && contract_syntax::inline::calls::joins_record_edits(action) {
            inline_edits.insert(&expanded.instances[instance as usize].component);
        }
    }
    let keep_ids = needs_expanded_ids(file, expanded);
    // The classes that give a button the native look, or `None` when some class is placed.
    let native = file
        .styles
        .iter()
        .filter(|s| strict && s.attrs.iter().any(crate::components_frames::native_look));
    let native: BTreeSet<&str> = native.map(|s| s.name.as_str()).collect();
    let classes = (!file.styles.iter().any(|s| s.attrs.iter().any(placed))).then_some(&native);
    let style_map: BTreeMap<&str, &[Attr]> = file
        .styles
        .iter()
        .map(|s| (s.name.as_str(), s.attrs.as_slice()))
        .collect();
    let web = web.then(|| Web {
        bodies: WebBody::all(file),
        fns: file
            .fns
            .iter()
            .map(|f| (f.name.as_str(), &f.body))
            .collect(),
    });
    let web = web.as_ref();
    let fns = |c: &Component| web.and_then(|web| web.fns(&c.name));
    // Folded once, and only when a candidate's font or style rows need the design.
    let folded = std::cell::OnceCell::new();
    #[cfg(test)]
    let foldings = std::cell::Cell::new(0);
    let folding = || {
        folded
            .get_or_init(|| {
                #[cfg(test)]
                foldings.set(foldings.get() + 1);
                crate::theme::lint_folding(file)
            })
            .as_ref()
    };
    let families = std::cell::OnceCell::new();
    let family_tokens = || {
        families.get_or_init(|| {
            folding()
                .into_iter()
                .flat_map(|folding| &folding.tokens)
                .filter(|token| token.kind == exact_forma::Kind::Family)
                .map(|token| {
                    let stacks = token.values.iter().map(|value| value.css()).collect();
                    (token.name.clone(), stacks)
                })
                .collect()
        })
    };
    let page_roots = contract_types::page_roots(file, types);
    let mut keep = BTreeSet::new();
    let mut no_label_template = BTreeSet::new();
    let mut candidates = BTreeMap::new();
    let mut untyped_actions = BTreeMap::new();
    let mut svg_tint_props: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (ci, c) in file.components.iter().enumerate().skip(1) {
        let min_count = if single_use(&c.name) { 1 } else { 2 };
        let count = use_counts.get(c.name.as_str()).copied().unwrap_or(0);
        if count < min_count {
            if let Some(cs) = census.as_deref_mut() {
                cs.reject(&c.name, if count == 0 { "unused" } else { "single-use" });
            }
            continue;
        }
        let Some(ct) = types.components.get(ci) else {
            if let Some(cs) = census.as_deref_mut() {
                cs.reject(&c.name, "missing-types");
            }
            continue;
        };
        // Both tiers can read facts that expansion hoists to the root.
        let shareable = c
            .resources
            .iter()
            .all(contract_syntax::inline::reads_device)
            && c.mutations.is_empty()
            && c.sequences.is_empty()
            && c.tools.is_empty()
            && c.provides.is_empty()
            && c.exposes.is_empty()
            && c.params.list.is_empty()
            && c.anatomy.is_empty();
        let stateless = c.states.is_empty() && c.actions.is_empty();
        let typed = (ct.props.iter())
            .all(|t| !matches!(t, contract_types::Ty::Action(_)) && t.is_complete())
            && ct.derives.iter().all(contract_types::Ty::is_complete);
        let candidate = if page_roots.contains(c.name.as_str()) && !single_use(&c.name) {
            Err("page-root")
        } else if !allow_frames && (!shareable || !stateless) {
            Err("has-state-action-or-host-decls")
        } else if !shareable {
            Err("has-host-or-ambient-decls")
        } else if !c.tasks.is_empty() && !c.supports_frame_tasks(keeps_task(c)) {
            Err("task-needs-inline-owner")
        } else if stateless && typed && display_only(c, classes.is_some()) {
            Ok((false, BTreeSet::new()))
        } else if inline_edits.contains(&c.name) {
            Err("shared-record-edit")
        } else if allow_frames {
            crate::components_frames::framed_candidate(
                c,
                ct,
                classes,
                (keyed.contains(c.name.as_str()), strict, fns(c).is_some()),
            )
        } else if !typed {
            Err("incomplete-or-action-prop-types")
        } else {
            Err("non-display-view")
        };
        let admission = candidate.and_then(|(framed, untyped)| {
            if derive_depth(c) > DERIVE_DEPTH {
                return Err("derive-depth-exceeded");
            }
            // A negative size stops a shared page as it starts, and an expanded page ignores
            // it. Admission can refuse a constant one only if the prop is the number.
            let inputs = shared_inputs(
                c,
                ct,
                types,
                file,
                &family_tokens,
                (keep_ids, strict, fns(c)),
                &style_map,
            )
            .filter(|inputs| !inputs.number_within)
            .ok_or("literal-input")?;
            Ok((framed, untyped, inputs))
        });
        match admission {
            Ok((framed, untyped, mut inputs)) => {
                if !untyped.is_empty() {
                    untyped_actions.insert(c.name.as_str(), untyped);
                }
                keep.insert(c.name.clone());
                if framed || inputs.hidden_prop {
                    no_label_template.insert(c.name.as_str());
                }
                if !inputs.tint_props.is_empty() {
                    svg_tint_props.insert(
                        c.name.clone(),
                        inputs.tint_props.into_iter().map(str::to_owned).collect(),
                    );
                }
                candidates.append(&mut inputs.styles);
            }
            Err(reason) => {
                if let Some(cs) = census.as_deref_mut() {
                    cs.reject(&c.name, reason);
                }
            }
        }
    }
    // A shared body can hold a copy of a child that is not shared. The copy lowers without
    // the caller's values, so its inputs pass the same check.
    let mut copied = BTreeSet::new();
    if allow_frames && strict {
        let kept = file.components.iter().filter(|c| keep.contains(&c.name));
        let held: BTreeSet<&str> = kept
            .flat_map(crate::components_frames::direct_use_targets)
            .collect();
        for (c, ct) in file.components.iter().zip(&types.components).skip(1) {
            // Only the root owns the router, which a component that a route names can read.
            if !held.contains(c.name.as_str())
                || types.shapes.route_components.contains(&c.name)
                    && file
                        .routes
                        .as_ref()
                        .is_some_and(|r| crate::components_frames::mentions(c, &r.slot))
                || !crate::components_frames::copyable(c, classes, fns(c).is_some())
            {
                continue;
            }
            if let Some(mut inputs) = shared_inputs(
                c,
                ct,
                types,
                file,
                &family_tokens,
                (keep_ids, strict, fns(c)),
                &style_map,
            ) {
                // The body's label would include text that the caller's value hides.
                if !inputs.hidden_prop {
                    copied.insert(c.name.as_str());
                    candidates.append(&mut inputs.styles);
                }
            }
        }
    }
    for refused in expanded_style_refusals(
        file,
        types,
        expanded,
        (&candidates, web),
        folding,
        #[cfg(test)]
        work,
    ) {
        copied.remove(refused);
        if keep.remove(refused) {
            if let Some(cs) = census.as_deref_mut() {
                cs.drop_candidate(refused, "expanded-style-refusal");
            }
        }
    }
    if !strict {
        // A wheel veto depends on the caller's action, even through a wrapper.
        let wheel = |a: &Attr| a.name == "wheel";
        let wheel = |n: &Node| matches!(n, Node::Element { attrs, .. } if attrs.iter().any(wheel));
        let bodies = file.components.iter().zip(&types.components);
        let plain = bodies.filter(|(c, ct)| {
            !Node::walk(&c.view).any(wheel) && !text_menu_needs_caller(c, ct, &style_map)
        });
        copied = plain.map(|(c, _)| c.name.as_str()).collect();
    }
    if allow_frames {
        let before = census.is_some().then(|| keep.clone());
        crate::components_frames::prune_nested_dag(file, &mut keep, &copied);
        if let Some(before) = before {
            crate::components_census::record_pruned(
                census.as_deref_mut(),
                &before,
                &keep,
                "nested-dag-pruned",
            );
        }
    }
    #[cfg(test)]
    {
        work.foldings += foldings.get();
    }
    if keep.is_empty() {
        return None;
    }
    // Precompute derive-hygienic a11y-merge templates for candidates so uses under
    // `a11y-merge=true` can compile once when extraction succeeds cleanly.
    let mut a11y_templates: BTreeMap<String, Option<Expr>> = BTreeMap::new();
    for c in file.components.iter().skip(1) {
        if !keep.contains(&c.name) || no_label_template.contains(c.name.as_str()) {
            continue;
        }
        if let Ok(tmpl) = crate::a11y_merge::component_template(file, c) {
            // The caller that builds the merged label cannot see a child's resource names.
            if !tmpl.as_ref().is_some_and(|e| reads_resource(c, e)) {
                a11y_templates.insert(c.name.clone(), tmpl);
            }
        }
    }
    // Selective per-use-site retention (`LLP 1243.002` D4):
    // Retain every `(name, ContextKey)` variant with `>= min_uses` (capped at 2 variants per
    // component) while selectively inlining singleton, tainted, or unproved-tint sites.
    let mut allowed_sites: Option<SiteContexts> = None;
    loop {
        if keep.is_empty() {
            return None;
        }
        let retain = |name: &str, span, popover| {
            allowed_sites
                .as_ref()
                .is_none_or(|sites| sites.contains_key(&(name.to_owned(), span, popover)))
        };
        let (ex, called, errors) = contract_syntax::inline::expand_selective_sites(
            file,
            &keep,
            Some(&retain),
            capture_callers,
            expanded,
        );
        // Collect use contexts from the expanded root AND from kept component bodies (for nested DAG uses).
        let mut contexts = use_contexts(
            (&ex.root, Around::Other),
            &expanded.task_frames,
            &style_map,
            &svg_tint_props,
            &untyped_actions,
            (web, strict),
        );
        let mut body_called: BTreeSet<&str> = BTreeSet::new();
        let mut body_sites = Vec::new();
        if allow_frames {
            for c in called.iter().skip(1) {
                if keep.contains(&c.name) {
                    // A call at the root of a web body has the parent of the body's own calls.
                    let root = fns(c).map_or(Around::Other, |_| Around::Plain);
                    let body_ctxs = use_contexts(
                        (c, root),
                        &expanded.task_frames,
                        &style_map,
                        &svg_tint_props,
                        &untyped_actions,
                        (web, strict),
                    );
                    for (name, list) in body_ctxs {
                        body_called.insert(name);
                        for &(sp, ctx, _) in &list {
                            body_sites.push((name, sp, ctx, c.name.as_str()));
                        }
                        let own = contexts.entry(name).or_default();
                        own.extend(list);
                    }
                }
            }
        }
        let mut next_keep = BTreeSet::new();
        let mut defs = BTreeMap::new();
        let mut site_contexts = SiteContexts::new();
        for name in &keep {
            let all = contexts.get(name.as_str()).map_or(&[][..], Vec::as_slice);
            if allowed_sites.is_none() {
                if let Some(cs) = census.as_deref_mut() {
                    cs.set_contexts(name, all);
                }
            }
            let has_a11y_tmpl = a11y_templates.contains_key(name);
            let mut by_ctx: BTreeMap<ContextKey, Vec<Span>> = BTreeMap::new();
            for &(span, ctx, _) in all {
                let Some(ctx) = ctx else {
                    continue;
                };
                if ctx.a11y_merged && !has_a11y_tmpl {
                    continue;
                }
                by_ctx.entry(ctx).or_default().push(span);
            }
            let had_valid_ctx = !by_ctx.is_empty();
            let min_uses = if single_use(name) || body_called.contains(name.as_str()) {
                1
            } else {
                2
            };
            let mut groups: Vec<(ContextKey, Vec<Span>)> = by_ctx
                .into_iter()
                .filter(|(_, spans)| spans.len() >= min_uses)
                .collect();
            groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
            groups.truncate(2);
            if groups.is_empty() {
                if let Some(cs) = census.as_deref_mut() {
                    cs.drop_candidate(
                        name,
                        crate::components_census::site_drop_reason(all, had_valid_ctx, false),
                    );
                }
                continue;
            }
            // A tainted occurrence, or one call that is a run in some places or has an
            // inconsistent accessibility merge, forces the entire span inline. Popover variants
            // can be retained separately.
            let mode = |c: ContextKey| (c.a11y_merged, c.run);
            let mut span_ctx: BTreeMap<Span, Option<(bool, bool)>> = BTreeMap::new();
            for &(span, ctx, _) in all {
                let mode = ctx.map(mode);
                span_ctx
                    .entry(span)
                    .and_modify(|prev| {
                        if *prev != mode {
                            *prev = None;
                        }
                    })
                    .or_insert(mode);
            }
            let mut kept_any = false;
            for (ctx, spans) in groups {
                let clean: Vec<Span> = spans
                    .into_iter()
                    .filter(|sp| span_ctx.get(sp).copied().flatten() == Some(mode(ctx)))
                    .collect();
                if clean.len() < min_uses {
                    continue;
                }
                kept_any = true;
                defs.insert((name.clone(), ctx), ());
                for sp in clean {
                    site_contexts.insert((name.clone(), sp, ctx.popover_child), ctx);
                }
            }
            if kept_any {
                next_keep.insert(name.clone());
            } else if let Some(cs) = census.as_deref_mut() {
                cs.drop_candidate(
                    name,
                    crate::components_census::site_drop_reason(all, had_valid_ctx, true),
                );
            }
        }
        if allow_frames {
            let before = census.is_some().then(|| next_keep.clone());
            crate::components_frames::prune_nested_dag(file, &mut next_keep, &copied);
            if let Some(before) = before {
                crate::components_census::record_pruned(
                    census.as_deref_mut(),
                    &before,
                    &next_keep,
                    "nested-dag-pruned",
                );
            }
        }
        if next_keep != keep {
            keep = next_keep;
            allowed_sites = None;
            continue;
        }
        match site_step(
            &contexts,
            body_sites,
            allowed_sites.as_ref(),
            &site_contexts,
        ) {
            SiteStep::Ready => {}
            SiteStep::Filter => {
                allowed_sites = Some(site_contexts);
                continue;
            }
            SiteStep::Inline { names, nested } => {
                next_keep.retain(|name| !names.contains(name.as_str()));
                if allow_frames {
                    crate::components_frames::prune_nested_dag(file, &mut next_keep, &copied);
                }
                let dropped = keep.difference(&next_keep);
                if keep.len() == next_keep.len()
                    || dropped
                        .clone()
                        .any(|name| expanded.unexpanded.contains(name))
                {
                    if let Some(cs) = census.as_deref_mut() {
                        cs.reject_all_unset(if nested {
                            "uncovered-body-site-fallback"
                        } else {
                            "site-fixpoint-fallback"
                        });
                    }
                    return None;
                }
                if let Some(cs) = census.as_deref_mut() {
                    for name in dropped {
                        let why = if !names.contains(name.as_str()) {
                            "nested-dag-pruned"
                        } else if nested {
                            "nested-parent-uncovered-body-site"
                        } else {
                            "site-fixpoint-fallback"
                        };
                        cs.drop_candidate(name, why);
                    }
                }
                keep = next_keep;
                allowed_sites = None;
                continue;
            }
        }
        let full = &expanded.root;
        let same = errors.is_empty()
            && (allow_frames
                || (ex.root.states.len() == full.states.len()
                    && ex.root.actions.len() == full.actions.len()));
        if !same || defs.is_empty() {
            if let Some(cs) = census.as_deref_mut() {
                cs.reject_all_unset("expansion-mismatch-fallback");
            }
            return None;
        }
        let Ok(types) = crate::components_frames::project_types(expanded, types, &ex) else {
            if let Some(cs) = census.as_deref_mut() {
                cs.reject_all_unset("type-projection-fallback");
            }
            return None;
        };
        return Some(Prepared {
            types,
            expanded: ex,
            called,
            defs,
            site_contexts,
            a11y_templates,
        });
    }
}

//! Static rows → the live host's element parts, and the names a dynamic
//! binding writes at run time.
//!
//! Every node site of the plan becomes a view of one kernel tree (regions
//! flattened: every arm's children under the region's parent node), with
//! its literal bindings applied through the runner's own bridge
//! (`exact_runner::bridge`). `exact_web::host::template::parts` then gives
//! the tag, props and CSS the live host would compute. A computed binding or
//! a refused SVG length is left out and emitted as an effect instead.

use exact_kernel::{
    Kernel, NodeType, Op, PropId, PropKind, PropValue, StyleCodec, StyleId, ViewId,
};
use exact_plan::{BindingKind, Opcode, Plan};
use exact_runner::vm::instructions;
use exact_web::host::template::{self, Parts};

mod bound;
mod cache;
#[cfg(test)]
use cache::style_binding_error;
pub(crate) mod owner_rows;
pub(crate) use bound::binding_literal;
pub use bound::bound_tokens;

/// A canvas's literal bitmap size (LLP 1056 D6 r3) and getContext settings
/// (LLP 1100 D12a) as the attributes canvas2d.js reads, as the runner reads
/// the node's props. A computed one is bound instead (`canvas_setting`).
pub fn canvas_bitmap(
    plan: &Plan,
    row: &exact_plan::NodesRow,
) -> Result<Vec<(String, String)>, String> {
    let mut attrs = Vec::new();
    for b in row.bindings.iter().map(|b| plan.binding(b)) {
        let Some(name) = canvas_setting(&b) else {
            continue;
        };
        let value = match literal(plan, plan.code(b.expr)) {
            Some(exact_plan::Value::Number(n)) => Some((n.max(0.0) as u32).to_string()),
            Some(v) if name.starts_with("data-color") => v.as_str().map(str::to_string),
            _ => None,
        };
        attrs.extend(value.map(|value| (name.into(), value)));
    }
    Ok(attrs)
}

/// The attribute canvas2d.js reads for a canvas's bitmap size or getContext
/// setting, if the binding is one.
pub fn canvas_setting(b: &exact_plan::BindingsRow) -> Option<&'static str> {
    match b.id {
        _ if b.kind != BindingKind::Prop => None,
        id if id == PropId::BitmapWidth as u16 => Some("data-bitmap-width"),
        id if id == PropId::BitmapHeight as u16 => Some("data-bitmap-height"),
        id if id == PropId::ColorSpace as u16 => Some("data-color-space"),
        id if id == PropId::ColorType as u16 => Some("data-color-type"),
        _ => None,
    }
}

/// A literal binding's value, if the code is one push and `Return`.
pub fn literal(plan: &Plan, code: &[u8]) -> Option<exact_plan::Value> {
    let code = plan.read_code(code).0;
    let mut it = instructions(code);
    let a = it.next()?.ok()?;
    let r = it.next()?.ok()?;
    if it.next().is_some() || r.op != Opcode::Return {
        return None;
    }
    match a.op {
        Opcode::Number => Some(exact_plan::Value::Number(a.number)),
        Opcode::Bool => Some(exact_plan::Value::Bool(a.args[0] != 0)),
        Opcode::Str => Some(exact_plan::Value::str(
            plan.str(exact_plan::StrId(a.args[0] as u32)),
        )),
        _ => None,
    }
}

/// Whether a binding's code pushes a string `used` accepts: what it can be,
/// as runner/src/uses.rs asks it.
pub fn can_be(plan: &Plan, code: &[u8], used: &dyn Fn(&str) -> bool) -> bool {
    exact_runner::vm::transitive_instructions(plan, code).any(|i| {
        i.is_ok_and(|i| i.op == Opcode::Str && used(plan.str(exact_plan::StrId(i.args[0] as u32))))
    })
}

/// Props whose presence decides the element's tag: a dynamic one is given a
/// sample value when the tag is computed (the live host fixes the tag from
/// the value at creation; the JS target from its presence). A `progress`'s
/// `value` is one: with it HTML's `<progress>` bar, without it the drawn
/// ring (LLP 1116 D8).
fn decides_tag(plan: &Plan, node: &exact_plan::NodesRow, p: PropId) -> bool {
    matches!(
        p,
        PropId::Href | PropId::PanelHref | PropId::SemanticTag | PropId::Start | PropId::End
    ) || p == PropId::Value
        && node.bindings.iter().any(|b| {
            let row = plan.binding(b);
            row.kind == BindingKind::Prop
                && row.id == PropId::Type as u16
                && literal(plan, plan.code(row.expr))
                    .is_some_and(|v| v.as_str() == Some("progress"))
        })
}

fn sample(kind: PropKind) -> PropValue {
    match kind {
        PropKind::Str => PropValue::Str("x".into()),
        PropKind::Bool => PropValue::Bool(true),
        PropKind::Int => PropValue::Int(1),
        PropKind::Float => PropValue::Float(1.0),
    }
}

/// The plan's element children of each node: node sites, with region arms
/// flattened into their parent.
pub fn element_children(plan: &Plan, sites: &crate::emit::Sites) -> Vec<Vec<u32>> {
    let mut out = vec![Vec::new(); plan.nodes.len()];
    fn flatten(
        plan: &Plan,
        sites: &crate::emit::Sites,
        list: &[crate::emit::Site],
        into: &mut Vec<u32>,
    ) {
        for s in list {
            match s {
                crate::emit::Site::Node(n) => into.push(*n),
                crate::emit::Site::Region(r) => {
                    for arm in plan.regions[*r as usize].arms.iter() {
                        flatten(plan, sites, sites.of_arm(arm.0), into);
                    }
                }
            }
        }
    }
    for (i, list) in out.iter_mut().enumerate() {
        flatten(plan, sites, sites.of_node(i as u32), list);
    }
    out
}

/// The static tree as the kernel holds it: every site a view (`site + 1`)
/// with its literal rows and props, under its element parent with every
/// region's arms flattened in; with each node's element children. Its
/// rows are what the parts are made from, and what the inspect table
/// (inspect.rs) reads. An SVG element's DOM id is named for its view here,
/// which a served document follows (`exact_web` `NodeTables::view`).
pub fn static_tree(
    plan: &Plan,
    sites: &crate::emit::Sites,
) -> Result<(Kernel, Vec<Vec<u32>>), String> {
    let built = cache::build_static_tree(plan, sites)?;
    Ok((built.kernel, built.tree))
}

/// Every node's parts, by node index (`None` for a head, which is no element).
#[cfg(test)]
pub fn project(
    plan: &Plan,
    sites: &crate::emit::Sites,
    warnings: &mut Vec<String>,
) -> Result<Vec<Option<Parts>>, String> {
    project_with_media(plan, sites, warnings).map(|(parts, _, _)| parts)
}

pub(crate) fn project_with_media(
    plan: &Plan,
    sites: &crate::emit::Sites,
    warnings: &mut Vec<String>,
) -> Result<
    (
        Vec<Option<Parts>>,
        crate::paint::MediaPaintMap,
        crate::emit::svg_refs::RepeatedSvg,
    ),
    String,
> {
    let built = cache::build_static_tree(plan, sites)?;
    let (kernel, tree, style_ids, looks_ids, dyn_style, dyn_non_text, bound_press_all) = (
        built.kernel,
        built.tree,
        built.style_ids,
        built.looks_ids,
        built.dyn_style,
        built.dyn_non_text,
        built.bound_press,
    );
    let view = |i: usize| -> ViewId { i as u32 + 1 };
    let mut parts_cache =
        cache::PartsCache::new(&kernel, &tree, sites.root, &style_ids, &looks_ids);
    // A text folds into its box's content (LLP 1007.001) only when the
    // template holds all of it: no bound row or prop but its text, no
    // handler, and not a repeated row (copies would join one block). A box
    // with a bound row keeps its text too: the row may make it lay out
    // other than a block, and so does a button whose parent has one (its
    // height may come to be the parent's).
    let mut repeated = vec![false; plan.nodes.len()];
    for i in each_rows(plan, sites) {
        repeated[i] = true;
    }
    let parents = {
        let mut p = vec![None; plan.nodes.len()];
        for (i, c) in tree.iter().enumerate() {
            for c in c {
                p[*c as usize] = Some(i);
            }
        }
        p
    };
    let may_fold: Vec<bool> = (0..plan.nodes.len())
        .map(|i| {
            plan.nodes.get(i).unwrap().handlers.len == 0
                && !repeated[i]
                && !dyn_non_text[i]
                && parents[i].is_some_and(|p| {
                    let button = NodeType::from_wire(plan.nodes.get(p).unwrap().node_type)
                        == Some(NodeType::Pressable);
                    !dyn_style[p] && !(button && parents[p].is_none_or(|g| dyn_style[g]))
                })
        })
        .collect();
    let mut out = Vec::with_capacity(plan.nodes.len());
    for (i, node) in plan.nodes.iter().enumerate() {
        if NodeType::from_wire(node.node_type) == Some(NodeType::Head) {
            out.push(None);
            continue;
        }
        let child_may_fold = matches!(tree[i].as_slice(), [c] if may_fold[*c as usize]);
        let bound_press = bound_press_all[i];
        let mut parts = parts_cache
            .parts_with(
                &kernel,
                plan,
                i,
                view(i),
                &tree,
                &parents,
                may_fold[i],
                child_may_fold,
                bound_press,
            )
            .ok_or("a view the kernel lost")?;
        // Remove lowering's implied `link` role so a link with no/empty/refused `href`
        // and no authored `role` carries no `role="link"` (LLP 1115.000 D3.5 / #2782).
        exact_web::host::strip_implied_link_role(
            plan,
            Some(exact_plan::NodesId(i as u32)),
            &mut parts.props,
        );
        // Keep an authored `role="link"` statically when host role projection
        // (`dialog` for modal routes, `button` for reorder grips) could otherwise
        // claim the element while its `href` is valid or bound (#2782).
        if crate::emit::commands::keeps_link_role(plan, &node, &parts)
            && crate::emit::commands::authored_literal_link_role(plan, &node)
        {
            parts.props.insert("role".into(), "link".into());
        }
        // Warn when a literal `href` is refused by the web host (#2782).
        if parts.tag == "a" {
            for b in node.bindings.iter().map(|b| plan.binding(b)) {
                if b.kind == BindingKind::Prop && b.id == PropId::Href as u16 {
                    if let Some(h) = literal(plan, plan.code(b.expr))
                        .as_ref()
                        .and_then(|v| v.as_str())
                    {
                        if !h.is_empty() && !exact_web::host::document::navigable_any(h) {
                            warnings.push(format!(
                                "node {i}: link href {h:?} refused by the web host: only http, https, mailto and tel navigate"
                            ));
                        } else if exact_web::host::document::scheme_dependent_navigable(h) {
                            parts.props.remove("href");
                            if crate::emit::commands::authored_literal_link_role(plan, &node)
                                && !crate::emit::commands::projects_host_role(plan, &node)
                            {
                                parts.props.remove("role");
                            }
                        }
                    }
                }
            }
        }
        let node_ref = kernel.node(view(i)).ok_or("a view the kernel lost")?;
        bound::popover_position(
            plan,
            &node,
            node_ref.style.written.has(StyleId::PositionType),
            &mut parts.css,
        );
        crate::media::populate(plan, i, node_ref, bound_press, &mut parts)?;
        if node_ref.style.rare.animation_trigger == exact_kernel::AnimationTrigger::None {
            parts
                .props
                .insert("data-exact-animation-trigger".into(), "none".into());
        }
        if let Some(writes) = exact_runner::press_writes_router(plan, exact_plan::NodesId(i as u32))
        {
            parts
                .props
                .insert("data-exact-router-press".into(), writes.to_string());
        }
        // A sampled prop decided the tag; its value is the effect's. A drag's
        // `url` and `files` are bound, whatever their value.
        for b in node.bindings.iter() {
            let row = plan.binding(b);
            if row.kind == BindingKind::Prop
                && (literal(plan, plan.code(row.expr)).is_none()
                    || crate::emit::admitted_on_the_page(row.id))
            {
                if let Some(prop) = PropId::from_wire(row.id).filter(|p| {
                    *p != PropId::PanelHref
                        && (decides_tag(plan, &node, *p)
                            || crate::emit::admitted_on_the_page(row.id))
                }) {
                    if let Ok(name) = prop_name(NodeType::from_wire(node.node_type).unwrap(), prop)
                    {
                        parts.props.remove(&name);
                    }
                }
            }
        }
        crate::emit::commands::authored_link(plan, &node, kernel.node(view(i)), &mut parts);
        // `element.rs` sets style-derived marks from static styles. When the
        // corresponding style row is dynamically bound, its runtime binding owns
        // the mark instead (`rows_marks.rs`) so adoption never sets and clears it.
        let has_dyn_style = |check: fn(StyleId) -> bool| {
            node.bindings.iter().map(|b| plan.binding(b)).any(|b| {
                b.kind == BindingKind::Style
                    && StyleId::from_bit(b.id as u32).is_some_and(check)
                    && binding_literal(plan, &b).is_none()
            })
        };
        if has_dyn_style(|id| id == StyleId::Display) {
            parts.props.remove("data-exact-hidden");
        }
        if has_dyn_style(|id| id == StyleId::PositionType) {
            parts.props.remove("data-exact-fixed");
        }
        if has_dyn_style(|id| {
            matches!(
                id,
                StyleId::HitSlopTop
                    | StyleId::HitSlopRight
                    | StyleId::HitSlopBottom
                    | StyleId::HitSlopLeft
            )
        }) && !parts.css.contains("--exact-hit-slop-")
        {
            parts.props.remove("data-exact-hit-slop");
        }
        let dyn_press = has_dyn_style(|id| {
            matches!(
                id,
                StyleId::PressScale
                    | StyleId::PressTranslate
                    | StyleId::PressOpacity
                    | StyleId::PressOpacityTo
                    | StyleId::PressBackgroundColor
                    | StyleId::PressColor
            )
        }) || (parts.css.contains("--exact-translate-composes:1")
            && has_dyn_style(|id| id == StyleId::Translate));
        if dyn_press {
            parts.props.remove("data-exact-press");
        }
        if has_dyn_style(|id| id == StyleId::AnimationTimeline) {
            parts.props.remove("data-exact-timeline");
            parts.props.remove("data-exact-clock");
        }
        if has_dyn_style(|id| id == StyleId::Animation) {
            parts.props.remove("data-exact-anim-state");
        }
        if has_dyn_style(|id| id == StyleId::DragTimeline) {
            parts.props.remove("data-exact-drag-timeline");
        }
        if has_dyn_style(|id| id == StyleId::ScrollTimelineName) {
            parts.props.remove("data-exact-scroll-timeline");
        }
        if has_dyn_style(|id| id == StyleId::ViewTimelineName) {
            parts.props.remove("data-exact-view-timeline");
        }
        if has_dyn_style(|id| id == StyleId::LayoutTransition) {
            parts.props.remove("data-exact-layout-transition");
        }
        if has_dyn_style(|id| id == StyleId::ExitAnimation) {
            parts.props.remove("data-exact-exit-animation");
        }
        if has_dyn_style(|id| id == StyleId::Fit) {
            parts.props.remove("data-exact-fit");
        }
        if has_dyn_style(|id| id == StyleId::SymbolEffect) {
            parts.props.remove("data-exact-symbol-effect");
        }
        // Only keep template SVG reference targets for literal rows; a dynamic binding
        // resolves its own target at runtime (`Sr` / `Pr`).
        if !parts.svg_refs.is_empty() {
            parts.svg_refs.retain(|(ref_row, _, _)| {
                !node
                    .bindings
                    .iter()
                    .map(|b| plan.binding(b))
                    .any(|b| match *ref_row {
                        0 => {
                            b.kind == BindingKind::Prop
                                && b.id == PropId::Href as u16
                                && literal(plan, plan.code(b.expr)).is_none()
                        }
                        r => {
                            b.kind == BindingKind::Style
                                && b.id + 1 == r
                                && binding_literal(plan, &b).is_none()
                        }
                    })
            });
        }
        for (row, reason) in &parts.skipped {
            let form = StyleId::from_name(row).and_then(|id| owner_rows::warning(i, id));
            warnings.push(form.unwrap_or_else(|| {
                format!("node {i}: style row {row} skipped by the web host: {reason}")
            }));
        }
        out.push(Some(parts));
    }
    let progress: Vec<_> = out
        .iter()
        .map(|p| {
            p.as_ref()
                .is_some_and(|p| p.props.contains_key("data-exact-progress"))
        })
        .collect();
    // A canvas keeps its width as a progress does, but in any parent (`sized.rs`).
    let canvas: Vec<_> = out
        .iter()
        .map(|p| p.as_ref().is_some_and(|p| p.tag == "canvas"))
        .collect();
    let sized: Vec<_> = (0..out.len()).map(|i| progress[i] || canvas[i]).collect();
    let alt = crate::sized::alternates(&sized, &parents);
    // Arms and each copies share templates. Only candidacy is static;
    // paint.js decides isolation from the actual instance's descendants.
    let mut media_paint = std::collections::BTreeMap::new();
    for (i, parts) in out.iter_mut().enumerate() {
        let Some(parts) = parts else { continue };
        let node = kernel.node(view(i)).expect("template node");
        let node_facts = node.facts();
        crate::paint::attributes(&node_facts, &mut parts.props);
        if let Some(mp) = crate::paint::media_facts(plan, i, &node_facts) {
            media_paint.insert(i as u32, mp);
        }
        // The immediate parent's live display and alignment; bound ones write the same properties
        // through `style_row`. Regions inherit them from their actual element parent without a
        // DOM scan.
        if tree[i].iter().any(|c| sized[*c as usize]) {
            crate::sized::parent_css(&node, alt[i], &mut parts.css);
        }
        if sized[i] {
            let reads_alt = parents[i].is_some_and(|p| alt[p]);
            crate::sized::own_css(&node, canvas[i], reads_alt, &mut parts.css);
        }
    }
    let repeated_svg =
        crate::emit::svg_refs::RepeatedSvg::detect_and_strip(plan, &kernel, &mut out);
    Ok((out, media_paint, repeated_svg))
}

/// Every `for` row's roots, through any region at its top.
fn each_rows(plan: &Plan, sites: &crate::emit::Sites) -> Vec<usize> {
    fn roots(
        plan: &Plan,
        sites: &crate::emit::Sites,
        list: &[crate::emit::Site],
        into: &mut Vec<usize>,
    ) {
        for s in list {
            match s {
                crate::emit::Site::Node(i) => into.push(*i as usize),
                crate::emit::Site::Region(r) => {
                    for arm in plan.regions[*r as usize].arms.iter() {
                        roots(plan, sites, sites.of_arm(arm.0), into);
                    }
                }
            }
        }
    }
    let mut rows = Vec::new();
    for region in plan
        .regions
        .iter()
        .filter(|r| r.kind == exact_plan::RegionKind::Each)
    {
        for arm in region.arms.iter() {
            roots(plan, sites, sites.of_arm(arm.0), &mut rows);
        }
    }
    rows
}

/// The DOM prop name the live host gives `prop` on a node of `node_type`,
/// found by projecting a lone node with and without a sample value.
pub fn prop_name(node_type: NodeType, prop: PropId) -> Result<String, String> {
    if prop == PropId::PanelHref {
        return Err(format!(
            "prop {} has no DOM name on {}",
            prop.name(),
            node_type.name()
        ));
    }
    let keys = |with: bool| -> Result<Vec<String>, String> {
        let mut k = template::kernel();
        let id: ViewId = 1;
        let mut ops = vec![Op::CreateView { id, node_type }, Op::AttachRoot { id }];
        if with {
            ops.push(Op::SetProp {
                id,
                prop,
                value: sample(prop.kind()),
            });
        }
        k.apply(0, 1, &ops).map_err(|e| format!("{e:?}"))?;
        // The plan only matters for fonts, which a lone node has none of.
        let plan = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1)
            .finish()
            .map_err(|e| e.to_string())?;
        Ok(template::parts(&k, &plan, id)
            .ok_or("lost view")?
            .props
            .keys()
            .cloned()
            .collect())
    };
    let before = keys(false)?;
    let after = keys(true)?;
    after
        .into_iter()
        .find(|k| !before.contains(k))
        .ok_or_else(|| {
            format!(
                "prop {} has no DOM name on {}",
                prop.name(),
                node_type.name()
            )
        })
}

/// What a dynamic style row writes: one declaration or more, each a CSS
/// property, the unit a number takes, and, for a few, a JavaScript function
/// of the value that gives the declaration's (`null` writes none).
pub struct Write {
    pub name: String,
    pub unit: String,
    pub map: Option<&'static str>,
}

mod colors;
pub use colors::color_map;
#[cfg(test)]
use colors::SYSTEM_COLOR_MAP;

/// A bound row whose code can push a metric's name (LLP 1115.002 D6: a
/// sheet the compiler wrote, choosing between two by a flag) reads each as
/// its value in the neutral column this build draws, which is what
/// the kernel reads a literal one as: a number, the row's own CSS text, or
/// nothing where the look has no row (`null`: the row unset). `None` when
/// the code names none.
pub fn metric_map(plan: &Plan, code: &[u8]) -> Option<String> {
    use exact_kernel::style::metrics::{column, named, value};
    let mut pairs: Vec<String> = Vec::new();
    for i in exact_runner::vm::transitive_instructions(plan, code).flatten() {
        if i.op != Opcode::Str {
            continue;
        }
        let name = plan.str(exact_plan::StrId(i.args[0] as u32));
        // A length ramp the code names itself (LLP 1137): its length at CSS's `medium`.
        if let Some(rem) = ramp_rem(name) {
            let pair = format!("{}:{}", serde_json::json!(name), serde_json::json!(rem));
            if !pairs.contains(&pair) {
                pairs.push(pair);
            }
            continue;
        }
        let Some(metric) = named(name) else { continue };
        let web = match value(metric, column()) {
            exact_kernel::MetricValue::Number(n) => serde_json::json!(n),
            exact_kernel::MetricValue::Text("unset") => serde_json::Value::Null,
            exact_kernel::MetricValue::Text(t) => {
                serde_json::json!(ramp_rem(t).unwrap_or_else(|| t.to_string()))
            }
            // A `length` row's, which no sheet names.
            exact_kernel::MetricValue::Em(_) | exact_kernel::MetricValue::Rem(_) => continue,
        };
        let pair = format!("{}:{web}", serde_json::json!(name));
        if !pairs.contains(&pair) {
            pairs.push(pair);
        }
    }
    (!pairs.is_empty()).then(|| {
        format!(
            "(M=>v=>typeof v===\"string\"&&Object.hasOwn(M,v)?M[v]:v)({{{}}})",
            pairs.join(",")
        )
    })
}

/// A length ramp's text (LLP 1137) as the JS target writes it: its length at
/// CSS's `medium` in `rem`, as a literal one is (`exact_web::css`).
fn ramp_rem(text: &str) -> Option<String> {
    use exact_kernel::style::relative::{named_length, Unit, MEDIUM};
    let unit @ Unit::Ramp(_) = named_length(text)? else {
        return None;
    };
    Some(format!(
        "{}rem",
        exact_web::css::num(
            unit.basis(MEDIUM, MEDIUM, 1.0, &exact_kernel::Env::default()) / MEDIUM
        )
    ))
}

/// The shared sampler for CSS transitions and press tracks.
pub(super) fn transition_spring() -> String {
    include_str!("../transition-spring.js").into()
}

fn spring_entries(sampler: &str) -> String {
    use exact_motion::Property;
    let mut properties: std::collections::BTreeMap<_, Vec<&str>> =
        Property::transitionable_properties()
            .map(|p| {
                (
                    p.name(),
                    if p.springs() {
                        vec![]
                    } else {
                        vec![p.css_name()]
                    },
                )
            })
            .collect();
    properties.insert("border-color", vec!["border-color"]);
    properties.insert("all", vec![]);
    let all: Vec<_> = Property::transitionable_properties()
        .filter(|p| !p.springs())
        .map(|p| {
            if p == Property::BorderTopColor {
                "border-color"
            } else {
                p.css_name()
            }
        })
        .filter(|n| !n.starts_with("border-") || *n == "border-color")
        .collect();
    include_str!("../transition-spring-entry.js")
        .replace("SAMPLER", sampler)
        .replace("ALL_PROPERTIES", &serde_json::to_string(&all).unwrap())
        .replace("PROPERTIES", &serde_json::to_string(&properties).unwrap())
}

/// Map computed CSS transitions, filtering private rows and lowering springs (LLP 1081 D5).
pub(super) fn transition_entries(sampler: &str) -> String {
    let spring = spring_entries(sampler);
    format!("v=>{{const spring={spring};return v.replace(/\\/\\*[\\s\\S]*?\\*\\//g,\" \").split(/,(?![^(]*\\))/).map(t=>t.trim().replace(/[A-Z]+/g,c=>c.toLowerCase())).filter(t=>t&&!/(^|\\s)(--exact-\\S*|tint-color|exit-animation|layout-transition|press-scale|drag-timeline|symbol-rendering|symbol-palette|symbol-value|symbol-effect|press-haptic|content-transition|scroll-edge-effect|hover-effect|smart-invert|animation-trigger)(?=\\s|$)/i.test(t)).flatMap(t=>/spring\\(/i.test(t)?spring(t):[t]).map(t=>t.replace(/(^|\\s)-exact-tint-color(?=\\s|$)/i,\"$1--exact-tint\"))}}")
}

mod lengths;
pub use lengths::{length_value, TEXT_STYLE_MAP, TEXT_STYLE_ROWS, TEXT_STYLE_TABLE};

/// The custom property a bound `font` shorthand writes its style's
/// `font-weight` or `line-height` to when that longhand is bound as well
/// (LLP 1115.000 D12.2): the longhand's binding falls back on it.
pub fn style_fallback(name: &str) -> String {
    format!("--exact-style-{name}")
}

/// A row's value `none` (or the keyword `auto`/`normal`) writes nothing, as
/// css.rs writes no declaration for the row's empty value.
const NONE: &str = "v=>v==null||/^\\s*none\\s*$/i.test(v)?null:v";

/// `animation-timeline` as CSS's own row where a name may be a drag's: `none`,
/// `scroll()` and `view()` (css.rs).
pub(super) const ANONYMOUS_TIMELINE: &str =
    "v=>v!=null&&/^\\s*(?:none\\s*$|(?:scroll|view)\\()/i.test(v)?v:null";

/// `animation-range` as CSS's own row (validated without double-journaling;
/// `--exact-animation-range` journals invalid values once).
pub(super) fn animation_range_css() -> &'static str {
    &ANIMATION_RANGE_SILENT
}

/// Per-entry authored `animation-play-state` from an `animation` shorthand,
/// recorded only when at least one entry has a standalone `paused` token so
/// `motion-glue.js` and the unsupported-browser fallback preserve pauses.
pub(super) const AUTHORED_PLAY_STATE: &str =
    "v=>{if(v==null)return null;const s=v.replace(/\\([^()]*\\)/g,\"\").split(\",\").map(e=>/(?:^|[\\t\\n\\f\\r ])(running|paused)(?:$|[\\t\\n\\f\\r ])/i.exec(e)?.[1]?.toLowerCase()===\"paused\"?\"paused\":\"running\");return s.includes(\"paused\")?s.join(\",\"):null}";

/// A name's consumer is paused for the drag code; `scroll()`, `view()`, `none`,
/// `auto`, `unset` and clocks leave an authored `animation-play-state`
/// untouched (browsers without `animation-timeline` cancel `--exact-css-timeline`
/// or pause `--exact-animation-timeline: none` in index.html).
pub(super) const TIMELINE_PLAY_STATE: &str =
    "v=>v==null||/^\\s*(unset|auto|none|(-exact-)?clock\\([\\s\\S]*\\)|(scroll|view)\\([\\s\\S]*\\))?\\s*$/i.test(v)?null:\"paused\"";

/// A bound corner's map: a list (white space outside parentheses, or a
/// `/`) is the elliptical radius no row holds, refused whole with the
/// journal line rt.js `css` writes for a value a row does not take, as the
/// kernel refuses it (LLP 1001 §1); one value is the row's. `say` is rt.js's.
pub fn corner_list(id: StyleId) -> String {
    format!(
        r#"v=>{{if(typeof v!=="string")return v;let t=v;while(t!==(t=t.replace(/\([^()]*\)/g,"()")));return /\S[ \t\n\r\f]+\S|\//.test(t.trim())?(say(`unset {}: ${{JSON.stringify(v)}} is not a value it takes`),"unset"):v}}"#,
        css_property(id)
    )
}

use bound::{
    invalid_unset, ANIMATION_RANGE_MAP, ANIMATION_RANGE_SILENT, CORNER_MAP, CURSOR_MAP,
    OUTLINE_STYLE_MAP, POSITION_AREA_MAP, SCHEME_MAP, Z_INDEX_MAP,
};
// Match the kernel's basic-shape subset for computed values too: the browser
// also accepts relative units and calculations that the native parser refuses.
const BASIC_CLIP: &str = r#"v=>{
 if(typeof v!=="string")return false;
 const m=v.trim().toLowerCase().match(/^(polygon|inset|circle|ellipse)\(([^()]*)\)$/);
 if(!m)return false;
 const tokens=s=>s.trim()?s.trim().split(/[ \t\r\n\f]+/):[];
 const length=s=>{const m=s?.match(/^([+-]?(?:[0-9]*\.)?[0-9]+(?:e[+-]?[0-9]+)?)(px|%)?$/);return !!m&&Number.isFinite(Math.fround(+m[1]))&&(!!m[2]||+m[1]===0)};
 const positive=s=>length(s)&&parseFloat(s)>=0;
 const radius=s=>s==='closest-side'||s==='farthest-side'||positive(s);
 const axis=(s,a,b)=>s==='center'||s===a||s===b||length(s);
 const position=p=>p.length===1?(axis(p[0],'left','right')||p[0]==='top'||p[0]==='bottom'):p.length===2?((p[0]==='top'||p[0]==='bottom'||p[1]==='left'||p[1]==='right')?['top','bottom','center'].includes(p[0])&&['left','right','center'].includes(p[1]):axis(p[0],'left','right')&&axis(p[1],'top','bottom')):false;
 const [_,kind,body]=m;
 if(kind==='polygon'){const parts=body.split(',');if(['nonzero','evenodd'].includes(parts[0].trim()))parts.shift();return parts.length>0&&parts.every(p=>{const t=tokens(p);return t.length===2&&t.every(length)})}
 if(kind==='inset'){const parts=body.split(/[ \t\r\n\f]+round[ \t\r\n\f]+/);if(parts.length>2)return false;const edges=tokens(parts[0]);if(edges.length<1||edges.length>4||!edges.every(length))return false;if(parts.length===1)return true;const radii=parts[1].split('/');return radii.length<=2&&radii.every(r=>{const t=tokens(r);return t.length>=1&&t.length<=4&&t.every(positive)})}
 const t=tokens(body),at=t.indexOf('at'),r=at<0?t:t.slice(0,at);
 return (r.length===0||r.length===(kind==='circle'?1:2)&&r.every(radius))&&(at<0||position(t.slice(at+1)));
}"#;
static CLIP_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    format!(
        r#"v=>v==null||/^\s*(unset\s*$|none\s*$|path\(|url\()/i.test(v)||({BASIC_CLIP})(v)?v:{}"#,
        invalid_unset("clip-path")
    )
});

/// A bound control size's two properties, as css.rs writes a literal one's
/// (`css/control_size.rs`): each size's value, then any other value's.
static CONTROL_SIZE_MAPS: std::sync::LazyLock<[String; 2]> = std::sync::LazyLock::new(|| {
    use exact_web::css::control_size::{font_size, touch_floor};
    let map = |value: fn(&str) -> Option<String>| {
        let js = |s| value(s).map_or("null".into(), |v| format!("{v:?}"));
        let sizes = StyleId::ControlSize.enum_names();
        let pairs: Vec<_> = sizes.iter().map(|s| format!("{s}:{}", js(s))).collect();
        let (p, d) = (pairs.join(","), js(""));
        format!(r#"v=>v==null?v:/^\s*(unset)?\s*$/i.test(v)?"initial":({{{p}}})[v]??{d}"#)
    };
    [
        map(|s| Some(font_size(s))),
        map(|s| touch_floor(s).map(Into::into)),
    ]
});

static OBJECT_POSITION_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    r#"v=>typeof v!=='string'?v:/^\s*(unset|initial)?\s*$/i.test(v)?'50% 50%':v"#.into()
});

static TINT_MAP: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    let mut initial = String::new();
    exact_kernel::gradient::color_css(
        &mut initial,
        exact_kernel::StyleProps::default()
            .tint_color
            .expect("schema initial tint color"),
    );
    format!(r#"v=>v==null?v:/^\s*(unset)?\s*$/i.test(v)?{initial:?}:v"#)
});

fn one(name: impl Into<String>, unit: impl Into<String>) -> Vec<Write> {
    vec![Write {
        name: name.into(),
        unit: unit.into(),
        map: None,
    }]
}

/// A blank's declarations come from the wasm serializer, including companion properties.
pub(super) fn clear_css(id: StyleId, press: bool, has_press: bool) -> String {
    use StyleId::{PressOpacity, PressScale, PressTransition, Transition};
    let mut style = exact_kernel::StyleProps::default();
    style.written.set(id);
    if let Some((row, val)) = match (id, press, has_press) {
        (i, true, _) if i != PressScale => Some((PressScale, 0.9)),
        (Transition | PressTransition, _, true) => Some((PressOpacity, 0.5)),
        _ => None,
    } {
        let v = exact_kernel::StyleValue::Number(val);
        style.set_dynamic(row, &v).expect("a press row");
    }
    exact_web::css::css_text(&style, &[]).0
}

/// The value a clear's declarations (`clear_css`) give the write of
/// `property`: the stroke shorthand takes its longhands' `unset`, and a bare
/// button's copy of its padding (sides.rs) the padding's, as button_css.rs
/// `face` copies the clear.
pub(super) fn cleared<'a>(clear_css: &'a str, property: &str) -> Option<&'a str> {
    let property = property
        .strip_prefix("--exact-")
        .filter(|p| p.starts_with("padding-"))
        .unwrap_or(property);
    clear_css
        .split(';')
        .filter_map(|d| d.split_once(':'))
        .find(|(p, _)| {
            *p == property
                || property == "-webkit-text-stroke" && p.starts_with("-webkit-text-stroke-")
        })
        .map(|(_, v)| v)
}

/// A dynamic style row's writes (see [`style_row`]), with what css.rs
/// writes beside a row that is not one declaration of its own: the
/// timeline rows' custom properties (LLP 1057.003 D2, D4), which the drag
/// code reads, and a paused play state under a bound `animation-timeline`.
/// `timeline` says the node has an `animation-timeline` row, so a dynamic
/// `animation` (whose shorthand resets the play state) is paused again;
pub fn style_writes(id: u16, timeline: bool, written: bool) -> Result<Vec<Write>, String> {
    let row = StyleId::from_bit(id as u32).ok_or("unknown style row")?;
    let with = |name: &str, map: &'static str| Write {
        name: name.into(),
        unit: String::new(),
        map: Some(map),
    };
    Ok(match row {
        // A mode boundary's tuple: its rows are set in it (LLP 1121 D7).
        StyleId::Mode => Vec::new(),
        StyleId::FontSize => vec![Write {
            name: "font-size".into(),
            unit: "px".into(),
            map: Some(TEXT_STYLE_MAP.as_str()),
        }],
        StyleId::ControlSize => vec![
            with("--exact-control-font-size", &CONTROL_SIZE_MAPS[0]),
            with("--exact-touch-floor", &CONTROL_SIZE_MAPS[1]),
        ],
        StyleId::TintColor => vec![with("--exact-tint", &TINT_MAP)],
        StyleId::ObjectPosition => vec![
            with("--exact-object-position", &OBJECT_POSITION_MAP),
            with("object-position", "v=>v==null?v:'var(--exact-object-position,50% 50%)'"),
        ],
        // The rendered page has this fallback before the browser reads the computed fit.
        StyleId::ObjectFit => vec![
            with("object-fit", "v=>v"),
            with(
                "--exact-tint-size",
                concat!(
                    "v=>v==null?v:({fill:'100% 100%',contain:'contain',cover:'cover',none:'auto',",
                    "'scale-down':'var(--exact-tint-fit,contain)'})[String(v).trim().toLowerCase()]??'100% 100%'",
                ),
            ),
        ],
        StyleId::PlaceholderColor => vec![with("--exact-placeholder-color", "v=>v==null?v:/^\\s*(unset)?\\s*$/i.test(v)?'initial':v")],
        StyleId::BackdropColor => vec![with("--exact-backdrop-color", "v=>v==null?v:/^\\s*(unset)?\\s*$/i.test(v)?'initial':v")],
        // A capsule's ends are half-circles, so it takes no curve (index.html).
        StyleId::ControlCornerStyle => vec![
            with("--exact-control-radius", "v=>v==null?v:v==='capsule'?'calc(infinity * 1px)':'revert'"),
            with("--exact-control-curve", "v=>v==null?v:v==='capsule'?'round':'initial'"),
        ],
        StyleId::ColumnGap | StyleId::RowGap => {
            let column = row == StyleId::ColumnGap;
            let mut writes = one(if column { "column-gap" } else { "row-gap" }, "px");
            writes.extend(one(if column { "--exact-button-column-gap" } else { "--exact-button-row-gap" }, "px"));
            writes.push(with(if column { "--exact-button-column-space" } else { "--exact-button-row-space" }, r#"v=>v==null?v:'""'"#));
            writes
        }
        StyleId::FlexDirection => vec![
            with("flex-direction", "v=>v"),
            with("--exact-button-leading-areas", r#"v=>v==null?v:v.startsWith('column')?'"image" "space" "title"':'"image space title"'"#),
            with("--exact-button-trailing-areas", r#"v=>v==null?v:v.startsWith('column')?'"title" "space" "image"':'"title space image"'"#),
            with("--exact-button-leading-subtitle-areas", r#"v=>v==null?v:v.startsWith('column')?'"image" "space" "title" "subtitle"':'"image space title" "image space subtitle"'"#),
            with("--exact-button-trailing-subtitle-areas", r#"v=>v==null?v:v.startsWith('column')?'"title" "subtitle" "space" "image"':'"title space image" "subtitle space image"'"#),
            with("--exact-button-space-width", "v=>v==null?v:v.startsWith('column')?'0px':'var(--exact-button-column-gap,auto)'"),
            with("--exact-button-space-height", "v=>v==null?v:v.startsWith('column')?'var(--exact-button-row-gap,1em)':'0px'"),
            with("--exact-button-columns", "v=>v==null?v:v.startsWith('column')?'minmax(var(--exact-button-title-min,min-content),auto)':'auto auto minmax(var(--exact-button-title-min,min-content),auto)'"),
            with("--exact-button-space", "v=>v==null?v:v.startsWith('column')?'var(--exact-button-row-space)':'var(--exact-button-column-space)'"),
            with("--exact-button-stacked", "v=>v==null?v:v.startsWith('column')?'1':null"),
        ],
        // @ref LLP 1116 D1 — a native button's title truncates only when the
        // author keeps it to one line (exact_web's button_css.rs `rows`).
        StyleId::WhiteSpace => {
            let (name, unit) = style_row(id, written)?;
            let mut writes = one(name, unit);
            writes.push(with("--exact-button-title-min", "v=>v==null?v:/^\\s*(nowrap|pre)\\s*$/i.test(v)?'0px':null"));
            writes
        }
        StyleId::TextAlign => vec![with("text-align", "v=>v"), with("--exact-button-align", "v=>v==null?v:({left:'start',start:'start',right:'end',end:'end'})[v]??'center'")],
        StyleId::Cursor => vec![with("cursor", &CURSOR_MAP)],
        StyleId::OutlineStyle => vec![with("outline-style", &OUTLINE_STYLE_MAP)],
        StyleId::TextDecorationColor => vec![with(
            "text-decoration-color",
            r#"v=>v==null?v:/^\s*(?:currentcolor|unset)?\s*$/i.test(String(v))?"var(--exact-decoration-current,currentcolor)":v"#,
        )],
        StyleId::ZIndex => vec![with("z-index", &Z_INDEX_MAP)],
        // @ref LLP 1055 D5/D7 — the browser runs it; its `@keyframes` are in
        // the stylesheet (emit.rs), under the author's names.
        StyleId::Animation if timeline => vec![
            with("animation", NONE),
            with(
                "animation-play-state",
                "v=>v==null||/^\\s*none\\s*$/i.test(v)?null:\"paused\"",
            ),
        ],
        // @ref LLP 1077 §5 — Apple's affordances: no declaration on the web
        // (its forms are declared in LLP 1001).
        StyleId::SymbolRendering
        | StyleId::TintAdjustment
        | StyleId::SymbolPalette
        | StyleId::SymbolValue
        | StyleId::SymbolEffect
        | StyleId::ContentTransition
        | StyleId::HoverEffect
        | StyleId::SmartInvert
        | StyleId::LiftShape
        | StyleId::LiftBackground => vec![],
        // @ref LLP 1123 D17 — no browser counterpart, as on the web host (`owner_rows`); rows.rs warns
        id if owner_rows::unwritten(id) => vec![],
        // @ref LLP 1055 D13 — tree.js `css` gives the list's hold rule this value as an attribute.
        StyleId::AnimationTrigger => vec![with(
            "--exact-animation-trigger",
            "v=>v===\"none\"?\"none\":\"view\"",
        )],
        StyleId::Animation => vec![with("animation", NONE)],
        // @ref LLP 1069.011 D8 — and the custom property a native button reads.
        // The accent role must inherit, never write a self-reference.
        StyleId::AccentColor => vec![
            with("accent-color", "v=>v"),
            with("--exact-accent", "v=>v==null||typeof v===\"string\"&&v.trim()===\"var(--exact-accent, AccentColor)\"?null:/^\\s*auto\\s*$/i.test(v)?\"AccentColor\":typeof v===\"string\"&&v.trim()===\"var(--exact-accent-text, AccentColorText)\"?\"AccentColorText\":v"),
            with("--exact-accent-said", "v=>typeof v===\"string\"&&/^\\s*auto\\s*$/i.test(v)?\"var(--exact-accent-design)\":null"),
        ],
        StyleId::PositionArea => vec![with("position-area", &POSITION_AREA_MAP)],
        StyleId::PositionTryFallbacks => vec![with(
            "position-try-fallbacks",
            r#"v=>v==null||/^\s*none\s*$/i.test(v)||String(v).split(",").every(a=>{const w=a.replace(/[A-Z]/g,c=>c.toLowerCase()).split(/[\t\n\f\r ]+/).filter(Boolean);return w.length>0&&new Set(w).size===w.length&&w.every(t=>/^flip-(?:block|inline|start)$/.test(t))})?v:"invalid""#,
        )],
        StyleId::DragTimeline => vec![with("--exact-drag-timeline", NONE)],
        // @ref LLP 1055.002 — `-exact-clock(Name)` is css.rs's clock property and
        // leaves the play state alone; a drag timeline pauses.
        // @ref LLP 1057.003 D5 — `scroll()` and `view()` as CSS's own row
        // too, which the browser runs; a name the glue resolves (css.rs).
        StyleId::AnimationTimeline => vec![
            with(
                "--exact-animation-timeline",
                "v=>v==null||/^\\s*(unset|auto|(-exact-)?clock\\([\\s\\S]*\\))?\\s*$/i.test(v)?null:/^\\s*none\\s*$/i.test(v)?\"none\":v",
            ),
            with("animation-timeline", ANONYMOUS_TIMELINE),
            with(
                "--exact-css-timeline",
                "v=>v!=null&&/^\\s*(?:scroll|view)\\(/i.test(v)?\"1\":null",
            ),
            with(
                "--exact-animation-clock",
                "v=>v==null?v:/^\\s*-exact-clock\\(\\s*([^)\\s]+)\\s*\\)\\s*$/i.exec(v)?.[1]??null",
            ),
            with(
                "animation-play-state",
                TIMELINE_PLAY_STATE,
            ),
        ],
        StyleId::AnimationRange => vec![
            with("--exact-animation-range", &ANIMATION_RANGE_MAP),
            with("animation-range", &ANIMATION_RANGE_SILENT),
        ],
        StyleId::ScrollTimelineName => vec![
            with("scroll-timeline-name", NONE),
            with("--exact-scroll-timeline", NONE),
        ],
        StyleId::ViewTimelineName => vec![
            with("view-timeline-name", NONE),
            with("--exact-view-timeline", NONE),
        ],
        StyleId::TimelineScope => vec![
            with("timeline-scope", NONE),
            with("--exact-timeline-scope", NONE),
        ],
        // @ref LLP 1123 D5 — a node's custom properties, which tree.js `css`
        // writes one declaration at a time
        StyleId::SafeAreaProperties => vec![with("--", "v=>v")],
        StyleId::GridTemplateColumns | StyleId::GridTemplateRows => vec![with(
            &css_property(row),
            "v=>gridValue(\"tracks\",v)",
        )],
        StyleId::GridColumn | StyleId::GridRow => vec![with(
            &css_property(row),
            "v=>gridValue(\"placement\",v)",
        )],
        StyleId::GridAutoFlow => vec![with(
            "grid-auto-flow",
            "v=>gridValue(\"flow\",v)",
        )],
        StyleId::JustifyItems => vec![with(
            "justify-items",
            "v=>gridValue(\"justify\",v)",
        )],
        // CSS shapes and paths are drawn by the browser.
        StyleId::ClipPath => vec![with(
            "clip-path",
            &CLIP_MAP,
        )],
        // @ref LLP 1077 D1 — Apple's curve as the web's stand-in. A bound
        // radius is not rescaled here, as css.rs scales a static one: a
        // dynamic `-exact-continuous` reaches less far on the web.
        // @ref LLP 1034 §8 — `light` and `dark`; a bound `normal` follows
        // the surrounding scheme (an explicit clear), as the kernel unsets
        // it; anything else is no value it takes.
        StyleId::ColorScheme => vec![with(
            "color-scheme",
            &SCHEME_MAP,
        )],
        StyleId::TextWrapStyle => one("text-wrap-style", ""),
        // @ref LLP 1019 D12 — css.rs writes Firefox's Mac spelling too.
        StyleId::FontSmoothing => vec![
            Write { name: "-webkit-font-smoothing".into(), unit: String::new(), map: None },
            with("-moz-osx-font-smoothing", "v=>v==null?v:v==\"antialiased\"?\"grayscale\":\"auto\""),
        ],
        StyleId::BoxDecorationBreak => vec![
            Write { name: "-webkit-box-decoration-break".into(), unit: String::new(), map: None },
            Write { name: "box-decoration-break".into(), unit: String::new(), map: None },
        ],
        // A row's word to CSS's two (host/web/src/css.rs `text_box_edge`).
        StyleId::TextBoxEdge => vec![with(
            "text-box-edge",
            "v=>v==null?v:({cap:\"cap text\",ex:\"ex text\"})[v]??v.replace(\"-alphabetic\",\" alphabetic\")",
        )],
        StyleId::CornerShape => vec![with(
            "corner-shape",
            &CORNER_MAP,
        )],
        // A bound colour unsets the theme's scheme text for its subtree, as
        // a literal one does (roles.rs `scheme_color`); a value that unsets
        // the row (StyleValue::text_unsets) authors none.
        StyleId::TextColor if exact_kernel::style::roles::overridden_canvas_text() => {
            let (name, unit) = style_row(id, written)?;
            let mut writes = one(name, unit);
            writes.push(with("--exact-scheme-color", r"v=>v==null||/^\s*(unset|inherit|currentcolor)?\s*$/i.test(v)?null:'initial'"));
            writes
        }
        _ => {
            let (name, unit) = style_row(id, written)?;
            one(name, unit)
        }
    })
}

/// A dynamic style row's CSS property and the unit a number takes, read
/// from the web host's own `css_text` for a sample value (`7` → `7px`,
/// `7deg` or `7`), so the unit rule is css.rs's, not a copy. Text values
/// (enums, `auto`, `N%`, colours as `#rrggbb[aa]`, and the rows whose
/// grammar is CSS's own: `clip-path`, `shape-outside`, SVG paint, dashes,
/// filters, transform origins, gradients) are written as the author wrote
/// them; the browser parses them as the kernel does. Rows that are not one
/// declaration each are refused, never guessed. `written` is whether the
/// binding's author wrote the row: a side only the sheet binds is named as
/// css.rs names it, its logical side.
pub fn style_row(id: u16, written: bool) -> Result<(String, String), String> {
    let row = StyleId::from_bit(id as u32).ok_or("unknown style row")?;
    if row == StyleId::TranslateVelocity {
        return Ok(("--exact-translate-velocity".into(), String::new()));
    }
    // Both pairs are one CSS declaration, written as the author wrote them.
    if matches!(row, StyleId::Translate | StyleId::Scale) {
        return Ok((css_property(row), String::new()));
    }
    // `line-height` is CSS's own (kernel `LineHeight::css`): a number is a
    // multiple of the font size, unitless; a length is written with its unit;
    // `aspect-ratio` too (kernel `Ratio::css`): a number is `n / 1`.
    if row == StyleId::LineHeight || row == StyleId::AspectRatio {
        return Ok((css_property(row), String::new()));
    }
    // These codecs parse CSS text in the kernel. `style_writes` lets Chrome
    // parse the same authored text after excluding Taffy's declared gaps.
    if matches!(row.codec(), StyleCodec::Tracks | StyleCodec::Placement) {
        return Ok((css_property(row), String::new()));
    }
    // css.rs `declared`: each of these is its value's own CSS text, in the
    // author's grammar. Not an SVG `transform` (SVG's syntax, which the
    // kernel restates as CSS's) or a marker (a reference, see emit.rs).
    if matches!(
        row.codec(),
        StyleCodec::PositionTryFallbacks
            | StyleCodec::ClipPath
            | StyleCodec::ShapeOutside
            | StyleCodec::Paint
            | StyleCodec::DashArray
            | StyleCodec::TransformOrigin
            | StyleCodec::ObjectPosition
            | StyleCodec::PaintOrder
            | StyleCodec::Filter
            | StyleCodec::BackgroundImage
            | StyleCodec::MaskImage
            | StyleCodec::BackdropFilter
            | StyleCodec::BoxShadow
            | StyleCodec::TextShadow
            | StyleCodec::FontVariations
            | StyleCodec::FontFeatures
            | StyleCodec::CornerShape
    ) {
        return Ok((css_property(row), String::new()));
    }
    if !matches!(
        row.codec(),
        StyleCodec::Dimension
            | StyleCodec::Enum
            | StyleCodec::ColorValue
            | StyleCodec::KeywordColor
            | StyleCodec::TextDecorationThickness
            | StyleCodec::F32
            | StyleCodec::U8
            | StyleCodec::U16
            | StyleCodec::U32
            | StyleCodec::I32
            | StyleCodec::AutoI32
    ) || matches!(
        row,
        StyleId::FontFamily
            | StyleId::LineClamp
            | StyleId::PressScale
            | StyleId::FontVariantNumeric
            | StyleId::FontVariantLigatures
            // One `vertical-align`, a keyword or a length (LLP 1011.002 D3).
            | StyleId::VerticalAlign
            | StyleId::BaselineShift
    ) {
        return Err(format!(
            "a dynamic `{}` ({:?}) is not one declaration; not in the JS target",
            row.name(),
            row.codec()
        ));
    }
    let sample = |v: exact_kernel::StyleValue| {
        let mut p = exact_kernel::StyleProps::default();
        p.set_dynamic(row, &v).ok()?;
        // Said as its binding says who wrote it: a side its author wrote
        // stays that side right to left; one only the sheet binds (a grouped
        // row's inset beside a conditional symbol) is css.rs's logical one
        // and mirrors (`inline_side`, d19cfb141a).
        if written {
            p.written.set(row);
        }
        let (text, _) = exact_web::css::css_text(&p, &[]);
        // Not the theme's reset an authored colour writes beside itself.
        let declaration = text
            .split(';')
            .find(|d| !d.starts_with("--exact-scheme-color:"))?;
        let (name, value) = declaration.split_once(':')?;
        Some((name.to_string(), value.to_string()))
    };
    if let Some((name, value)) = sample(exact_kernel::StyleValue::Number(7.0)) {
        if let Some(unit) = value.strip_prefix('7') {
            return Ok((name, unit.to_string()));
        }
    }
    let name = sample(exact_kernel::StyleValue::Text("#000000".into()))
        .map(|(n, _)| n)
        .unwrap_or_else(|| css_property(row));
    Ok((name, String::new()))
}

/// `host/web/src/css.rs` `property`: the row's name with `-` for `_`, but
/// for the few spelled there.
pub(crate) fn css_property(id: StyleId) -> String {
    let name = match id {
        StyleId::TextColor => return "color".into(),
        StyleId::TintColor => return "--exact-tint".into(),
        // @ref LLP 1104 D3 — css.rs's `spell_property`.
        StyleId::PlaceholderColor => return "--exact-placeholder-color".into(),
        StyleId::BackdropColor => return "--exact-backdrop-color".into(),
        StyleId::BackdropPartFilter => return "--exact-backdrop-filter".into(),
        StyleId::GlassTint => return "--exact-glass-tint".into(),
        StyleId::PositionType => return "position".into(),
        StyleId::BackdropFilter => return "backdrop-filter".into(),
        StyleId::SvgMask => return "mask".into(),
        StyleId::TextStrokeWidth => return "-webkit-text-stroke-width".into(),
        StyleId::TextStrokeColor => return "-webkit-text-stroke-color".into(),
        StyleId::FontSmoothing => return "-webkit-font-smoothing".into(),
        StyleId::AnchorTop => return "top".into(),
        StyleId::AnchorBottom => return "bottom".into(),
        id => id.name(),
    };
    for (prefix, suffix) in [
        ("border_radius_", "-radius"),
        ("border_width_", "-width"),
        ("border_style_", "-style"),
        ("border_color_", "-color"),
    ] {
        if let Some(side) = name.strip_prefix(prefix) {
            return format!("border-{}{suffix}", side.replace('_', "-"));
        }
    }
    name.replace('_', "-")
}

/// A dynamic `font-family`'s declaration for each of the plan's stacks, by
/// index (the value a binding gives), as css.rs writes it with the host's
/// family names (`host/web/src/host/fonts.rs` `font_names`).
pub fn font_family_table(plan: &Plan) -> Vec<String> {
    let names = exact_web::css::font_family_names(plan);
    (0..names.len())
        .map(|i| {
            let mut p = exact_kernel::StyleProps::default();
            let _ = p.set_dynamic(
                StyleId::FontFamily,
                &exact_kernel::StyleValue::Number(i as f64),
            );
            let (text, _) = exact_web::css::css_text(&p, &names);
            text.trim_end_matches(';')
                .split_once(':')
                .map_or(String::new(), |(_, v)| v.to_string())
        })
        .collect()
}

/// A marker row's CSS property (css.rs `property`).
pub fn style_marker(id: StyleId) -> (String, String) {
    (css_property(id), String::new())
}

/// The other side of a padding, margin or inset pair (css.rs `inline_side`).
pub(crate) fn other_side(id: StyleId) -> Option<StyleId> {
    Some(match id {
        StyleId::PaddingLeft => StyleId::PaddingRight,
        StyleId::PaddingRight => StyleId::PaddingLeft,
        StyleId::MarginLeft => StyleId::MarginRight,
        StyleId::MarginRight => StyleId::MarginLeft,
        StyleId::Left => StyleId::Right,
        StyleId::Right => StyleId::Left,
        _ => return None,
    })
}

/// Right to left, a side its author binds keeps the sheet's other side
/// physical in the class (`static_tree`) while it is declared. Absent, neither
/// side is the author's and the sheet's pair mirrors, as the kernel's
/// `inline_relative` has it: inline logical sides, which outrank the class's
/// physical ones, say the pair as css.rs would. The writes for the bound side
/// `id`, given its class's `css`; none when the sheet sets no other side.
pub(crate) fn unset_mirrors(
    id: StyleId,
    css: &str,
    absent: &str,
) -> Vec<(String, String, Option<String>)> {
    let sheet = |row: StyleId| {
        let name = format!("{}:", css_property(row));
        css.split(';')
            .find_map(|d| d.strip_prefix(name.as_str()).map(str::to_string))
    };
    let Some(theirs) = other_side(id).and_then(sheet) else {
        return Vec::new();
    };
    let own = sheet(id).unwrap_or_else(|| {
        if matches!(id, StyleId::Left | StyleId::Right) {
            "auto".into()
        } else {
            "0px".into()
        }
    });
    let left = matches!(
        id,
        StyleId::PaddingLeft | StyleId::MarginLeft | StyleId::Left
    );
    let (start, end) = if left { (own, theirs) } else { (theirs, own) };
    let side = match id {
        StyleId::PaddingLeft | StyleId::PaddingRight => "padding",
        StyleId::MarginLeft | StyleId::MarginRight => "margin",
        _ => "inset",
    };
    [("start", start), ("end", end)]
        .into_iter()
        .map(|(edge, value)| {
            let map = format!("v=>{absent}?{value:?}:null");
            (format!("{side}-inline-{edge}"), String::new(), Some(map))
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;

/// Map a bound transition to CSS, including the base properties of a composed scale or translation.
pub(super) fn transition_map(entries: &str, press: bool, shift: bool) -> String {
    if !press && !shift {
        return format!(r#"v=>v==null?v:({entries})(v).join(",")||"none""#);
    }
    let names: Vec<_> = [(press, "scale"), (shift, "translate")]
        .into_iter()
        .filter_map(|(yes, name)| yes.then_some(name))
        .collect();
    format!(
        r#"v=>{{if(v==null)return v;const p=({entries})(v);let o=[...p];for(const n of {}){{const bases=n==='scale'?['--exact-scale','--exact-scale-y']:['--exact-translate-x','--exact-translate-y','--exact-translate-z'],m=p.filter(t=>new RegExp('^('+n+'|all)(\\s|$)').test(t)).pop();o=o.map(t=>t.replace(new RegExp('^'+n+'(?=\\s)'),bases[0]));if(m)o.push(n+' 0s',...bases.map(base=>m.replace(new RegExp('^('+n+'|all)'),base)));}}return o.join(',')||'none'}}"#,
        serde_json::to_string(&names).unwrap()
    )
}

/// The live offset and its CSS axes; `none` removes the composition selector.
pub(crate) fn press_translation_writes(parts: &str) -> Vec<(String, String, Option<String>)> {
    let mut writes = vec![(
        "--exact-press-translate".into(),
        String::new(),
        Some(format!(
            "v=>{{const p={parts}(v);return p?p.join(' '):null}}"
        )),
    )];
    for (i, axis) in ["x", "y"].iter().enumerate() {
        writes.push((
            format!("--exact-press-{axis}"),
            String::new(),
            Some(format!("v=>{parts}(v)?.[{i}]??'0px'")),
        ));
    }
    writes
}

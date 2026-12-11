//! The plan's tables → one ES module.
//! Module shape:
//! slots `s_i = sig(init)`, settled derives `d_i = memo(body)`, resources
//! `r_i = res(source, args, compiled value, compiled args)`, actions
//! `a_i = act(body)` (writes land at commit, as the VM's `StoreSlot`
//! collects them), then the view as nested statements: a node is `h(…)` with
//! its static class, a dynamic binding is an effect, a region is
//! `when`/`match`/`each` over closures that build an arm or a row. Timers
//! last. Everything reactive is lazy, so declaration order is free.

use crate::code::{self, Scope, Uses};
use crate::{style, svg_lengths};
use exact_kernel::{NodeType, PropId};
use exact_plan::{BindingKind, EventKind, NodesId, Plan};
use exact_web::host::template::{omits_empty, Parts};
use std::collections::HashMap;
use std::fmt::Write as _;

#[path = "actions.rs"]
mod actions;
#[path = "answers.rs"]
mod answers;
#[path = "commands.rs"]
pub(crate) mod commands;
#[path = "each.rs"]
mod each;
#[path = "input.rs"]
mod input;
#[path = "list_options.rs"]
mod list_options;
#[path = "list_text.rs"]
mod list_text;
#[path = "lower.rs"]
pub(crate) mod lower;
#[path = "markdown.rs"]
mod markdown;
#[path = "motion.rs"]
mod motion;
#[path = "mount_templates.rs"]
mod mount_templates;
#[path = "mutations.rs"]
mod mutations;
#[path = "named_records.rs"]
mod named_records;
#[path = "navigation.rs"]
mod navigation;
#[path = "svg_refs.rs"]
pub(crate) mod svg_refs;
#[path = "templates.rs"]
mod templates;
#[cfg(test)]
pub(crate) use input::ALL as INPUT;
#[cfg(test)]
pub(crate) use navigation::ALL as NAVIGATION;
#[path = "pages.rs"]
mod pages;
#[path = "regions.rs"]
mod regions;
#[path = "resources.rs"]
mod resources;
#[path = "rows.rs"]
mod rows;
#[path = "said.rs"]
pub(crate) mod said;
#[path = "sides.rs"]
mod sides;
#[path = "sites.rs"]
mod sites;
#[path = "static_subtree.rs"]
mod static_subtree;
#[path = "surfaces.rs"]
mod surfaces;
#[path = "timers.rs"]
mod timers;
#[path = "trapped.rs"]
mod trapped;
#[path = "type_descriptors.rs"]
mod type_descriptors;
#[path = "viewport.rs"]
mod viewport;
use regions::root_slot;
pub use sites::{Site, Sites};
use type_descriptors::type_code;
pub use type_descriptors::value_js;
pub(crate) use type_descriptors::{
    surface_type_json, type_code_numeric, type_code_wire, type_json,
};

pub struct Output {
    pub js: String,
    /// Whether a node is a dialog, an alertdialog, a menu or a popover (the
    /// page adds prompt-glue.js, alert-message.js and menu-rows.js).
    pub dialogs: bool,
    /// The navigation behaviours the plan cannot use (`navigation::unused`).
    pub navigation: Vec<&'static str>,
    /// The input piece's behaviours the plan cannot use (`input::unused`).
    pub input: Vec<&'static str>,
    pub paint: String,
    pub names: String,
    /// Build routes as JSON: locations (including the not-found page), or
    /// enumeration records with the route's name, pattern, source and arguments.
    pub pages: String,
    /// Whether a reader needs `markdown.wasm` for Markdown or atoms.
    pub markdown: bool,
    /// The Canvas 2D surfaces nodes name (the page loads their engine,
    /// `canvas2d.js`, and the data module draws them).
    pub canvas2d: std::collections::BTreeSet<String>,
    /// Whether the plan uses motion (the page fetches `motion.wasm`).
    pub motion: bool,
    /// Whether a textarea needs `markup-editor.wasm`.
    pub editor: bool,
    /// Whether a node has a `wrap-flow` row (`textflow.wasm`).
    pub flow: bool,
    /// The declared faces' preloads, for the page's head.
    pub preloads: String,
    pub css: String,
    pub nodes: String,
    pub viewport: Option<String>,
    pub warnings: Vec<String>,
}

struct Em<'a> {
    plan: &'a Plan,
    sites: &'a Sites,
    /// What its rows and arms ask of the whole plan, each answered once.
    answers: answers::Answers<'a>,
    parts: Vec<Option<Parts>>,
    uses: Uses,
    out: String,
    mount_templates: templates::Templates,
    next_local_element: Option<u32>,
    repeated_nodes: Vec<sites::MountShape>,
    slice_nodes: Vec<bool>,
    /// Maximal HTML-only static subtrees emitted via `st()` (`static_subtree.rs`).
    static_subtrees: Vec<bool>,
    /// Content-addressed `s_<hash>` ids allocated for `st()` payloads (`id -> html`).
    static_ids: HashMap<String, String>,
    /// Deferred nodes, which keep their own names (`e<node>`) in a shared mount function.
    deferred_nodes: Vec<bool>,
    /// Content-addressed static classes `(name, css)`: `c_<hash8>` for regular
    /// `#exact-root#exact-root` rules and `ci_<hash8>` for inline `<symbol>` rules.
    classes: Vec<(String, String)>,
    /// Each distinct set of state looks (LLP 1121 D8), `data-exact-looks` index plus one.
    looks: Vec<Vec<(u8, String)>>,
    /// Deduplicated width media rule sets (LLP 1048.003 D3), `data-exact-media` index plus one.
    media_rules: crate::media::Table,
    /// Per-node active `@media` paint-fact overrides for `paint.js` (`Pm`).
    media_paint: crate::paint::MediaPaintMap,
    nodes: crate::node_table::Table,
    /// Whether a node's own style holds a pressed paint (`input::unused`).
    press_paint: bool,
    /// Regular CSS text to allocated `c_<hash>` class name.
    class_ids: HashMap<String, String>,
    /// Allocated class name (`c_*` / `ci_*`) to CSS text for collision detection.
    used_names: HashMap<String, String>,
    looks_at: HashMap<Vec<(u8, String)>, usize>,
    /// The root node's class name, whose background the page's canvas takes (canvas.rs).
    root_class: Option<String>,

    paint: bool,
    warnings: Vec<String>,
    row_actions: std::collections::BTreeSet<usize>,
    action_owned_derives: std::collections::BTreeSet<usize>,
    markdown: bool,
    dialogs: bool,
    canvas2d: std::collections::BTreeSet<String>,
    motion: bool,
    editor: bool,
    flow: bool,
    /// Whether a virtualized list is in the plan (`list.js` is imported).
    list: bool,
    /// Whether an ordinary scroller takes `scrollFollowEnd` (`follow.js` is imported).
    follow: bool,
    /// Whether a scroller is zoomable (`zoom.js` is imported, LLP 1057.001.000 §5).
    zoom: bool,
    /// Whether a `video` or `audio` is in the plan (`media.js` is installed).
    media: bool,
    /// Whether the plan says `portal`: its boxes carry `data-exact-view` for portal.js's D3 checks.
    portals: bool,
    /// Whether a route declares its own entrance or exit (shared.js plays it).
    route_parts: bool,
    /// What the plan's images ask of the page's image modules.
    symbols: crate::symbols::Use,
    /// Possible height and transform owners whose motion values must be observed.
    heights: std::collections::BTreeSet<u32>,
    transforms: std::collections::BTreeSet<u32>,
    /// Whether a node can declare a drag timeline (`rows::drag_timelines`).
    drag_timelines: bool,
    /// The `@keyframes` that animate `scale` (a pressed node plays their `-exact-press` copies).
    press_keyframes: Vec<String>,
    /// Whether a dynamic row or SVG href can reference a rewritten id (`data-exact-id`, `Sr`/`Pr`).
    refs: bool,
    repeated_svg: svg_refs::RepeatedSvg,
    use_targets: crate::svg_use::UseTargets,
    /// A development build's `data-site`, each element's plan node (LLP 1012.001.000 D6).
    site_attrs: bool,
    /// The JS dev loop's state checkpoint. Ordinary builds emit none of it.
    dev_reload: bool,
    /// The tab panels whose contents wait for their first selection
    /// (`exact_runner::instance::panel_sites`; tabs.js).
    panels: Vec<exact_plan::NodesId>,
    /// Route containers deferred while covered on `render=build` (LLP 1038).
    routes: Vec<exact_plan::NodesId>,
    /// Arms on the instance path of a child resource or task (LLP 1035.005.004 D8).
    path_arms: Vec<bool>,
    /// Per-node and per-arm `sharedElement` arrival summaries (`motion.rs`).
    shared: motion::SharedPlan,
    baked: Option<&'a contract::web_bake::BakedAnswers>,
    aria_numbers: Vec<(PropId, Option<String>)>,
}

#[cfg(test)]
pub fn emit(plan: &Plan, site_attrs: bool, dev_reload: bool) -> Result<Output, String> {
    emit_with_answers(plan, site_attrs, dev_reload, None)
}
pub fn emit_with_answers(
    plan: &Plan,
    site_attrs: bool,
    dev_reload: bool,
    baked: Option<&contract::web_bake::BakedAnswers>,
) -> Result<Output, String> {
    // Emitting parses the plan's CSS; decoded plans bypass the compiler, which links every grammar.
    exact_kernel::style::link_all();
    let _every = crate::modes::every_for(plan, dev_reload); // LLP 1013.002 §8; LLP 1121 stage 4
    let _live = exact_kernel::style::roles::live_properties(dev_reload); // stage 5
    let _roles = exact_runner::bridge::set_role_overrides(plan); // LLP 1095 D4
    let fonts = crate::faces::fonts(plan)?;
    let sites = Sites::new(plan)?;
    let mut warnings = Vec::new();
    let mut modes = crate::modes::Modes::new(plan);
    let (mut parts, media_paint, repeated_svg) = match modes.as_mut() {
        Some(m) => m.project(plan, &sites, &mut warnings)?,
        None => style::project_with_media(plan, &sites, &mut warnings)?,
    };
    crate::media::mark(plan, &mut parts);
    let paint = crate::paint::needed(plan, &parts);
    debug_assert!(paint || media_paint.is_empty());
    // A look's colour needs rules for the boundaries below only where one
    // takes a colour (`data-x-b` without its colour bit; an accent-only part
    // sets every bit).
    let boundaries = (parts.iter().flatten()).any(|p| {
        (p.props.get("data-x-b"))
            .is_some_and(|own| own.parse::<u32>().is_ok_and(|own| own & 1 == 0))
    });
    if !paint {
        for p in parts.iter_mut().flatten() {
            let bits: u32 = p.props.remove("data-exact-f").unwrap().parse().unwrap();
            if bits & 128 != 0 && bits & 2 == 0 {
                p.css.push_str("isolation:isolate;");
                p.props.insert("data-exact-policy".into(), String::new());
            }
        }
    }
    let links = commands::links(plan, &parts);
    let iframes = commands::iframes(&parts);
    let lists = commands::lists(plan);
    let button_fills = commands::button_fills(plan, &parts);
    // A navigation root (an element with `navigationBack`) is projected
    // with a router or without one, as the web host projects every batch.
    let roots = plan.router.is_some() || commands::has_prop(plan, PropId::NavigationBack);
    // Page scrolling (document-scroll.js) links where the plan can have a page
    // scroller: a `scroll document`, or a root, whose projection offers a
    // route's scroller (LLP 1047.002 D1).
    let document_scroll = roots || commands::has_prop(plan, PropId::ScrollDocument);
    let use_targets = crate::svg_use::UseTargets::new(plan);
    let deferred = sites::deferred_nodes(plan, &sites);
    let mut em = Em {
        plan,
        sites: &sites,
        answers: answers::Answers::new(plan, &sites),
        shared: motion::SharedPlan::new(plan, &sites, &parts),
        parts,
        uses: Uses::default(),
        out: String::new(),
        mount_templates: Default::default(),
        next_local_element: None,
        repeated_nodes: {
            let mut shapes = sites::repeated_nodes(plan, &sites);
            for (shape, holds) in shapes.iter_mut().zip(&deferred.holders) {
                if *holds {
                    *shape = sites::MountShape::default();
                }
            }
            shapes
        },
        slice_nodes: Vec::new(),
        static_subtrees: Vec::new(),
        static_ids: HashMap::new(),
        deferred_nodes: deferred.nodes,
        classes: Vec::new(),
        looks: Vec::new(),
        media_rules: Default::default(),
        media_paint,
        nodes: Default::default(),
        press_paint: false,
        class_ids: HashMap::new(),
        used_names: HashMap::new(),
        looks_at: HashMap::new(),
        root_class: None,
        paint,
        warnings,
        row_actions: Default::default(),
        action_owned_derives: regions::action_owned_derives(plan),
        markdown: false,
        dialogs: false,
        canvas2d: Default::default(),
        motion: false,
        editor: false,
        flow: false,
        list: false,
        follow: false,
        zoom: false,
        media: false,
        portals: exact_runner::uses::portals(plan),
        route_parts: false,
        symbols: Default::default(),
        heights: Default::default(),
        transforms: Default::default(),
        drag_timelines: crate::timelines::drag_timelines(plan),
        press_keyframes: rows::press_keyframes(plan),
        refs: use_targets.can_refer(plan),
        repeated_svg,
        use_targets,
        site_attrs,
        dev_reload,
        panels: exact_runner::instance::tabs::panel_sites(plan),
        routes: navigation::deferred_route_sites(plan),
        path_arms: sites::instance_paths(plan),
        baked,
        aria_numbers: said::plan_aria_numbers(plan),
    };
    em.heights = em.drag_targets(PropId::HeightDragFor);
    em.transforms = em.drag_targets(PropId::TransformDragFor);
    em.init_slice_nodes();
    for (slice, deferred) in em.slice_nodes.iter_mut().zip(&em.deferred_nodes) {
        if *deferred {
            *slice = false;
        }
    }
    em.init_static_subtrees();
    let top = Scope::default();
    let mut body = String::new();
    let viewport_ahead = viewport::fit(&mut em, sites.root as usize, &mut body);
    // The route table, and the router slot filled from the location before
    // any initializer (LLP 1038 D5).
    if let Some(slot) = plan.router {
        let (routes, launch, here) = (
            em.uses.rt("routes"),
            em.uses.rt("launch"),
            em.uses.rt("launchLocation"),
        );
        let row = plan.slot(slot);
        let signal = if dev_reload {
            format!(
                "$devSig({},{launch}({here}()),{},{},1)",
                serde_json::to_string(plan.str(row.name)).unwrap(),
                serde_json::to_string(&type_code(plan, row.ty)).unwrap(),
                type_json(plan, row.ty)
            )
        } else {
            format!("{}({launch}({here}()))", em.uses.rt("sig"))
        };
        let _ = write!(
            body,
            "{routes}({});const s_{}={signal};",
            navigation::routes_args(plan),
            slot.0
        );
    }
    // Localized strings (LLP 1060): select the launch locale before any
    // initializer, which may call `t`; `language` publishes it after mount.
    if let Some(slot) = plan.locale {
        let tables: Vec<String> = plan
            .locales
            .iter()
            .map(|row| {
                let texts: Vec<String> = plan.texts[row.texts.start as usize..]
                    [..row.texts.len as usize]
                    .iter()
                    .map(|t| {
                        format!(
                            "{}:{}",
                            serde_json::to_string(plan.str(t.key)).unwrap(),
                            serde_json::to_string(plan.str(t.text)).unwrap()
                        )
                    })
                    .collect();
                format!(
                    "[{},{},{{{}}}]",
                    serde_json::to_string(plan.str(row.name)).unwrap(),
                    row.rtl as u8,
                    texts.join(",")
                )
            })
            .collect();
        let locale = em.uses.rt("locale");
        let strings = em.uses.rt("strings");
        let row = plan.slot(slot);
        let signal = if dev_reload {
            format!(
                "$devSig({},{locale}(),\"s\",{})",
                serde_json::to_string(plan.str(row.name)).unwrap(),
                type_json(plan, row.ty)
            )
        } else {
            format!("{}({locale}(),\"s\")", em.uses.rt("sig"))
        };
        let _ = write!(
            body,
            "{strings}([{}]);const s_{}={signal};",
            tables.join(","),
            slot.0
        );
        commands::locale_slot(plan, &mut body, slot.0);
        commands::format_slot(plan, &mut body, slot.0);
    }
    // Slots, in order: an initializer reads only earlier slots.
    for (i, r) in plan.slots.iter().enumerate() {
        if r.owner.is_some()
            || r.late
            || plan.router == Some(exact_plan::SlotsId(i as u32))
            || plan.locale == Some(exact_plan::SlotsId(i as u32))
            || plan.format == Some(exact_plan::SlotsId(i as u32))
        {
            continue; // an owned slot lives on its instance; a late one, the router, locale and format elsewhere
        }
        root_slot(plan, i, &top, dev_reload, &mut em.uses, &mut body)?;
    }
    body.push_str(&em.declare_derives(&top, site_attrs)?);
    // The reserved sources facts.js, midi.js and transport.js answer, their declared fields filled by name:
    // installed before any resource, since the boot's settlement asks them (the runner answers them itself).
    let facts = crate::facts::reserved(plan, &mut body, viewport_ahead)?;
    let midi = timers::midi(&mut em, &mut body)?;
    let transport = timers::transport(&mut em, &mut body)?;
    for (i, r) in plan.resources.iter().enumerate() {
        // A child's resource is made with each instance of its arm, and a
        // late one after the late slots it reads (LLP 1035.005.004 D1, D2).
        if r.owner.is_some() {
            let owned = em.uses.rt("owned");
            let _ = write!(
                body,
                "const r_{i}={owned}({});",
                serde_json::to_string(plan.str(r.name)).unwrap()
            );
            continue;
        }
        if r.late {
            continue;
        }
        body.push_str(&resources::declaration(
            plan,
            i,
            &top,
            dev_reload,
            em.baked,
            &mut em.uses,
        )?);
    }
    // A child's mutation used outside every region answers into a late
    // slot: declared after it (LLP 1035.005.004 D6).
    let (late_mutations, early_mutations): (Vec<usize>, Vec<usize>) = (0..plan.mutations.len())
        .partition(|&i| plan.slots[plan.mutations[i].slot.0 as usize].late);
    for i in early_mutations {
        body.push_str(&mutations::declaration(plan, i, &mut em.uses));
    }
    // A child's state used outside every region: declared after the
    // root's derives and resources and before the child's resources and
    // mutations, which name it, and started as the boot's commit starts
    // (rt.js `startLate`, LLP 1017 P4c).
    for (i, r) in plan.slots.iter().enumerate() {
        if r.late {
            root_slot(plan, i, &top, dev_reload, &mut em.uses, &mut body)?;
        }
    }
    // A child's resource used outside every region reads those slots.
    for (i, _) in plan.resources.iter().enumerate().filter(|(_, r)| r.late) {
        body.push_str(&resources::declaration(
            plan,
            i,
            &top,
            dev_reload,
            em.baked,
            &mut em.uses,
        )?);
    }
    for i in late_mutations {
        body.push_str(&mutations::declaration(plan, i, &mut em.uses));
    }
    // Dense root input bit indices matching `exact_runner::instance::Deps` so overlap-guarded
    // lazy adoption can check commit write masks in O(1) without adopting disjoint subtrees.
    let has_lazy_boundaries = !plan.regions.is_empty() || em.slice_nodes.iter().any(|&s| s);
    if has_lazy_boundaries {
        let mut next_bit = 0usize;
        for (i, s) in plan.slots.iter().enumerate() {
            if s.owner.is_none() {
                if plan.format != Some(exact_plan::SlotsId(i as u32)) || plan.locale.is_some() {
                    let _ = write!(body, "s_{i}.n.bit={next_bit};");
                }
                next_bit += 1;
            }
        }
        for (i, r) in plan.resources.iter().enumerate() {
            if r.owner.is_none() {
                let _ = write!(body, "r_{i}.r.bit={next_bit};");
                next_bit += 1;
            }
        }
        for (i, m) in plan.mutations.iter().enumerate() {
            if m.owner.is_none() {
                let _ = write!(body, "m_{i}.bit={next_bit};");
                next_bit += 1;
            }
        }
        let now = em.uses.rt("Now");
        let _ = write!(body, "{now}.bit={next_bit};");
    }
    em.declare_actions(&mut body)?;
    for i in 0..plan.mutations.len() {
        body.push_str(&mutations::root_then(plan, i, &top, &mut em.uses)?);
    }
    em.out.clear();
    em.template_scope(true, |em| em.mount_node(sites.root, "$R", &top))?;
    let view = crate::hoist::lift(&std::mem::take(&mut em.out), crate::hoist::MIN)?;
    // Sort static classes lexicographically by content-addressed name so CSS and
    // companion tables (`modes`, `symbols`, `roles`) are order-independent.
    em.classes.sort_by(|a, b| a.0.cmp(&b.0));
    if let Some(m) = &modes {
        if crate::modes::runtime(plan) {
            body.push_str(&m.js(plan, &em.classes));
        }
    }
    // Symbols (symbols.js, or image-source.js ahead of it): a bound source
    // picks its role, or an icon token (LLP 1121 D10), from the plan's own table.
    let sheet = crate::symbols::Sheet::new(&em.classes, &em.media_rules);
    let symbols = em.symbols.link(plan, &sheet);
    body.push_str(symbols.as_ref().map_or("", |s| &s.1));
    if paint {
        let painting = em.uses.rt("usePaint");
        let _ = write!(body, "{painting}($paint());");
    }
    em.presence_bindings(&mut body);
    if em.media {
        let media = em.uses.rt("useMedia");
        let _ = write!(body, "{media}($media());");
    }
    if links {
        let use_links = em.uses.rt("useLinks");
        let _ = write!(body, "{use_links}($links());");
    }
    // The host commands the actions name, each commands.js's export imported
    // by that name (commands.rs).
    let commands = commands::linked(&em.uses);
    if !commands.is_empty() {
        let use_commands = em.uses.rt("useCommands");
        body.push_str(&commands::install(&use_commands, &commands));
    }
    if plan.timers.iter().any(|t| t.owner.is_some()) {
        let owned = em.uses.rt("ownedTasks");
        let _ = write!(body, "{owned}();");
    }
    if document_scroll {
        body.push_str("$installDocumentScroll();");
    }
    let mount = em.uses.rt("mount");
    let mut after = String::new();
    // A plan whose actions read geometry fetches the page's reader after
    // first paint, as the wasm host does for an artifact that imports it.
    if [
        "x_frame",
        "x_measure",
        "x_rangeFrame",
        "x_scrollMetrics",
        "x_elementFromPoint",
        "x_elementsFromPoint",
    ]
    .iter()
    .any(|name| em.uses.names.contains(*name))
    {
        let geo = em.uses.rt("geo");
        let _ = write!(after, "{geo}();");
    }
    if let Some(slot) = plan.locale {
        let language = em.uses.rt("language");
        let _ = write!(after, "{language}(s_{});", slot.0);
    }
    // @ref LLP 1013.001 D2 — a route's own entrance or exit plays through
    // shared.js, which loads with the presence piece after first paint: a
    // plan with one links it and asks at boot, since the route that declares
    // it is seldom mounted then, and its first push would otherwise cut.
    // `startViewTransition()` plays through shared.js too, so an action that
    // names it does the same.
    if em.route_parts || commands.iter().any(|c| c == "startViewTransition") {
        let (shared, load) = (em.uses.rt("useShared"), em.uses.rt("pr"));
        let _ = write!(after, "{shared}();{load}();");
    }
    if let Some(slot) = plan.router {
        let router = em.uses.rt("router");
        let _ = write!(after, "{router}(s_{},$navigation);", slot.0);
    } else if roots {
        let project = em.uses.rt("navigationRoots");
        let _ = write!(after, "{project}($navigation);");
    }
    let list = |p: &str, n: usize| {
        (0..n)
            .map(|i| format!("{p}_{i}"))
            .collect::<Vec<_>>()
            .join(",")
    };
    let _ = write!(
        after,
        "const $state=[[{}],[{}],[{}]];",
        plan.slots
            .iter()
            .enumerate()
            .filter(|(_, r)| r.owner.is_none())
            .map(|(i, _)| format!("s_{i}"))
            .collect::<Vec<_>>()
            .join(","),
        plan.derives
            .iter()
            .enumerate()
            .filter(|(_, r)| !r.unsettled)
            .map(|(i, _)| format!("d_{i}"))
            .collect::<Vec<_>>()
            .join(","),
        list("r", plan.resources.len())
    );
    if (plan.mutations.iter()).any(|m| m.mode == exact_plan::MutationMode::Queue) {
        let queues = em.uses.rt("queues");
        let _ = write!(after, "{queues}($state);");
    }
    timers::timers(&mut em, &mut after)?;
    timers::sequences(&mut em, &mut after)?;
    let root_canvas = em
        .root_class
        .as_deref()
        .and_then(|name| {
            em.classes
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, css)| crate::canvas::rule(css))
        })
        .unwrap_or_default();
    if !root_canvas.is_empty() {
        let _ = write!(after, "{}();", em.uses.rt("syncThemeColor"));
    }
    let defer_boot = resources::baked_has_else(plan, em.baked);
    if defer_boot {
        let _ = write!(
            body,
            "return {mount}($R=>{{{view}}},()=>{{{after}return $state}},$defer);"
        );
    } else {
        let _ = write!(body, "{mount}($R=>{{{view}}});{after}return $state");
    }
    if motion::has_clip_keyframes(plan) {
        let _ = write!(body, "{}();", em.uses.rt("clipPrecedence"));
    }
    let root = em.parts[sites.root as usize].as_ref();
    let viewport = root.and_then(viewport::meta);
    viewport::bound(plan, sites.root)?;
    // The sources' parameter types, then `|` and the answer's type, for a
    // data module that needs values encoded by type (records and lists are
    // both arrays here).
    let mut sources = Vec::new();
    for r in plan.sources.iter() {
        let params: Vec<String> = r
            .params
            .iter()
            .map(|p| type_code_wire(plan, plan.source_params[p.0 as usize].ty))
            .collect();
        sources.push(format!(
            "{}:{}",
            serde_json::to_string(plan.str(r.name)).unwrap(),
            serde_json::to_string(&format!(
                "{}|{}",
                params.concat(),
                type_code_wire(plan, r.ty)
            ))
            .unwrap()
        ));
    }
    let names = |v: Vec<&str>| serde_json::to_string(&v).unwrap();
    let types = |v: Vec<exact_plan::TypesId>| {
        format!(
            "[{}]",
            v.into_iter()
                .map(|t| type_json(plan, t))
                .collect::<Vec<_>>()
                .join(",")
        )
    };
    let names_js = format!(
        "export default[{},{},{}];export const types=[{},{},{}];\n",
        names(
            plan.slots
                .iter()
                .filter(|r| r.owner.is_none())
                .map(|r| plan.str(r.name))
                .collect()
        ),
        names(
            plan.derives
                .iter()
                .filter(|r| !r.unsettled)
                .map(|r| plan.str(r.name))
                .collect()
        ),
        names(plan.resources.iter().map(|r| plan.str(r.name)).collect()),
        types(
            plan.slots
                .iter()
                .filter(|r| r.owner.is_none())
                .map(|r| r.ty)
                .collect()
        ),
        types(
            plan.derives
                .iter()
                .filter(|r| !r.unsettled)
                .map(|r| r.ty)
                .collect()
        ),
        types(plan.resources.iter().map(|r| r.ty).collect())
    );
    // Each source's parameter and result types, by field name, for a
    // TypeScript module (records are objects there). An `answersWidget` module
    // source (LLP 1126.005 D4) carries a third element mapping each reader's
    // resource name to its single-request answer type.
    let source_types: Vec<String> = plan
        .sources
        .iter()
        .map(|r| {
            let source_name = plan.str(r.name);
            let params: Vec<String> = r
                .params
                .iter()
                .map(|p| type_json(plan, plan.source_params[p.0 as usize].ty))
                .collect();
            let readers = plan
                .module_named(source_name)
                .and_then(|m| {
                    serde_json::from_str::<serde_json::Value>(plan.str(m.substitute))
                        .ok()
                        .and_then(|sub| exact_runner::runner::source_answer_readers(plan, m, &sub))
                })
                .map(|iter| {
                    iter.map(|(name, answer_ty)| {
                        format!(
                            "[{}]:{}",
                            serde_json::to_string(name).unwrap(),
                            type_descriptors::surface_type_json(plan, answer_ty),
                        )
                    })
                    .collect::<Vec<_>>()
                })
                .filter(|entries| !entries.is_empty())
                .map(|entries| format!(",{{{}}}", entries.join(",")))
                .unwrap_or_default();
            format!(
                "{}:[[{}],{}{readers}]",
                serde_json::to_string(source_name).unwrap(),
                params.join(","),
                type_json(plan, r.ty)
            )
        })
        .collect();
    let persisted: [Vec<&str>; 2] = [
        plan.slots
            .iter()
            .filter(|s| s.persist == exact_plan::PersistScope::App)
            .map(|s| plan.str(s.name))
            .collect(),
        plan.slots
            .iter()
            .filter(|s| s.persist == exact_plan::PersistScope::Window)
            .map(|s| plan.str(s.name))
            .collect(),
    ];
    let names_js = format!(
        "{names_js}export const sourceTypes={{{}}};export const pages=[{}];export const viewportMedia={};export const activation={};export const markdownPaths={};export const choosesScheme={};export const persisted={};export const commitTraps={};export const offersTools={};\n",
        source_types.join(","),
        pages::route_policies(plan),
        crate::facts::viewport_media(plan),
        crate::facts::activation(plan),
        markdown::paths_json(&em.uses.markdown_paths),
        commands.iter().any(|name| name == "setScheme"),
        serde_json::to_string(&persisted).unwrap(),
        em.uses.commit_trap,
        exact_runner::activation::offers_tools(plan)
    );
    let action_names = em.action_names();
    let baked_reader = resources::baked_has_reader(plan, em.baked);
    debug_assert!(!baked_reader || each::readers(plan));
    let baked_fn = resources::baked_helper(plan, em.baked, &mut em.uses);
    let imports: Vec<String> = em.uses.names.iter().cloned().collect();
    let commands_import = commands::import(&commands);
    // What many sites share, built once (LLP 1071 §7, generated code at
    // scale): after `sources`, which build.mjs reads as the first match.
    let consts = format!(
        "{baked_fn}{}",
        em.uses
            .consts
            .iter()
            .map(|(n, v)| format!("const {n}={v};\n"))
            .collect::<String>()
    );
    // What data can give its elements (`style::bound_tokens`), which
    // writers.mjs counts.
    let bound = crate::style::bound_tokens(plan);
    let consts = if bound.is_empty() {
        consts
    } else {
        format!(
            "export const boundTokens={};\n{consts}",
            serde_json::to_string(&bound).unwrap()
        )
    };
    let (fetch_import, prepare, prepared) = crate::facts::prepared_sources(plan);
    let fns_js = crate::fns::declarations(&em.uses);
    let js = format!(
        "// Generated by exact-web-js from the app's plan. Do not edit.\nimport{{{}}}from\"./rt.js\";{}{}{}{}{fetch_import}\nexport const sources={{{}}};export const wait={};{consts}{prepare}export default function({}){{{prepared}{fns_js}{action_names}{body}}}\n",
        imports.join(","),
        rows::text_style::extra_imports(&em.uses),
        if roots { "import{navigation as $navigation}from\"./navigation.js\";" } else { "" },
        if dev_reload { "import{devResource as $devRes,devSignal as $devSig,devLate as $devLate}from\"./checkpoint.js\";" } else { "" },
        // Loaded pieces, imported only where the plan uses them.
        [
            (!commands.is_empty(), commands_import.as_str()),
            (paint, "import{paintUse as $paint}from\"./paint.js\";"),
            (em.list, "import{vl as $vl,load as $loadLists}from\"./list.js\";"),
            (
                each::readers(plan),
                if baked_reader {
                    "import{reader as $reader,secretsOpened as $opened}from\"./store-reader.js\";"
                } else {
                    "import{reader as $reader}from\"./store-reader.js\";"
                },
            ),
            (em.follow, "import\"./follow.js\";"),
            (em.zoom, "import{zoom as $zoom}from\"./zoom.js\";"),
            (em.media, "import{mediaUse as $media}from\"./media.js\";"),
            (em.portals, "import{portal as $portal,claim as $claim}from\"./portal.js\";"),
            (links, "import{linkUse as $links}from\"./links.js\";"),
            (document_scroll, "import{installDocumentScroll as $installDocumentScroll}from\"./document-scroll.js\";"),
            (iframes, "import\"./iframes.js\";"),
            (lists, "import\"./list-items.js\";"),
            (button_fills, "import\"./button-fill.js\";"),
            (midi, "import{midi as $midi}from\"./midi.js\";"),
            (transport, "import{sequence as $sequence,transport as $transport}from\"./transport.js\";"),
            (!facts.is_empty(), facts.as_str()),
            (symbols.is_some(), symbols.as_ref().map_or("", |s| s.0.as_str())),
            (modes.is_some() && crate::modes::runtime(plan), "import{modes as $modes,Sx}from\"./modes.js\";"),
            (em.uses.commands.contains("@forget"), "import{forget as $forget}from\"./persist.js\";"),
            (plan.slots.iter().any(|s| s.is_persisted()), "import{stored as $stored,keep as $keep}from\"./persist.js\";"),
            (exact_runner::uses::chooses_locale(plan), "import{localeSlot as $localeSlot,setLocale as $setLocale}from\"./chosen.js\";"),
            (plan.format.is_some(), "import{formats as $formats,formatSlot as $formatSlot}from\"./format-locale.js\";"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, i)| *i)
        .collect::<String>(),
        sources.join(","),
        // A resource with no compiled value (or a web-baked `else` row whose
        // arguments vary outside baked static routes and locales): wait for Wasm.
        resources::else_wait_js(plan, em.baked),
        if defer_boot { "$defer" } else { "" }
    );
    // Canvas text names a declared family by its declared name (LLP 1056 D8).
    let js = if !em.canvas2d.is_empty() && !fonts.aliases.is_empty() {
        format!(
            "{js}(globalThis.exact??={{}}).fontAliases={};\n",
            fonts.aliases
        )
    } else {
        js
    };
    let mut css = fonts.css.clone();
    surfaces::color_observer_css(&mut css, plan);
    // @ref LLP 1095 D4 — the theme's reach into the host's own sheet.
    css.push_str(&(exact_kernel::style::roles::theme_css() + &crate::base_scale::css(plan)));
    css.push_str("#exact-root#exact-root{");
    for (name, c) in &em.classes {
        if !em.use_targets.is_inline_class(name) {
            let _ = write!(css, ".{name}{{{c}}}");
        }
    }
    css.push('}');
    em.use_targets.write_classes(&mut css, &em.classes);
    css.push_str(&root_canvas);
    css.push_str(&em.media_rules.css(&em.use_targets));
    for (i, looks) in em.looks.iter().enumerate() {
        let at = format!("[data-exact-looks=\"{}\"]", i + 1);
        css.push_str(&exact_web::host::template::look_rules(&at, looks));
        // A boundary below that its colour reaches says so (modes.js `data-x-lc`).
        if boundaries {
            css.push_str(&exact_web::host::template::look_colour_below(
                &at,
                looks,
                exact_web::host::template::look_marks(i + 1),
            ));
        }
    }
    // The classes that set a scheme read the theme's text on it.
    css.push_str(&exact_kernel::style::roles::scheme_classes(&em.classes));
    css.push_str(&modes.as_ref().map_or(String::new(), |m| m.css(plan)));
    // The plan's `@keyframes` (LLP 1055 D5, D7), as the document's head
    // carries them: the browser runs `animation` rows.
    motion::keyframes_css(plan, &mut css);
    Ok(Output {
        js,
        paint: crate::paint::runtime(plan),
        css,
        nodes: em
            .nodes
            .json(plan, em.media_rules.node_ids(), em.site_attrs),
        names: names_js,
        pages: pages::build_pages(plan),
        markdown: em.markdown,
        dialogs: em.dialogs,
        navigation: navigation::unused(&em, roots),
        input: input::unused(&em),
        canvas2d: em.canvas2d,
        motion: em.motion,
        editor: em.editor,
        flow: em.flow,
        preloads: fonts.preloads,
        viewport,
        warnings: crate::style::owner_rows::collapse(em.warnings),
    })
}

impl Em<'_> {
    fn class(&mut self, css: &str) -> String {
        if let Some(name) = self.class_ids.get(css) {
            return name.clone();
        }
        let name = crate::class_hash::alloc_class_name(css, false, &mut self.used_names);
        self.classes.push((name.clone(), css.to_string()));
        self.class_ids.insert(css.to_string(), name.clone());
        name
    }

    fn children(&mut self, list: &[Site], parent: &str, scope: &Scope) -> Result<(), String> {
        for s in list.iter().copied() {
            match s {
                Site::Node(n) => self.mount_node(n, parent, scope)?,
                Site::Region(r) => self.region(r, parent, scope)?,
            }
        }
        Ok(())
    }

    fn node(&mut self, i: u32, parent: &str, scope: &Scope) -> Result<Option<String>, String> {
        if self
            .static_subtrees
            .get(i as usize)
            .copied()
            .unwrap_or(false)
        {
            self.emit_static_subtree(i, parent)?;
            return Ok(None);
        }
        let plan = self.plan;
        let row = &plan.node(NodesId(i));
        let node_type = NodeType::from_wire(row.node_type).ok_or("unknown node type")?;

        if node_type == NodeType::Head {
            let mut fields = Vec::new();
            for b in row.bindings.iter() {
                let b = plan.binding(b);
                let prop = PropId::from_wire(b.id).ok_or("unknown prop")?;
                match style::literal(plan, plan.code(b.expr)) {
                    Some(text @ exact_plan::str_value!()) => fields.push(format!(
                        "{}:{}",
                        serde_json::to_string(prop.name()).unwrap(),
                        serde_json::to_string(text.text()).unwrap()
                    )),
                    _ => {
                        let f = self.bound(i, parent, &b, scope)?;
                        fields.push(format!(
                            "{}:{f}",
                            serde_json::to_string(prop.name()).unwrap()
                        ));
                    }
                }
            }
            let hd = self.uses.rt("hd");
            let _ = write!(self.out, "{hd}({parent},{{{}}});", fields.join(","));
            return Ok(None);
        }
        let parts = self.take_parts(i)?;
        // The events whose action a field or control checks against its `value` (events.js `filterInput`).
        let mut filtered: &[EventKind] = &[];
        // `filterInput`'s third argument, which says the node is such a control.
        let mut control = "";
        let virtualized = self.virtualized(i)?;
        // A view body built when first needed (`defer`): emitted as an `lv` closure whose body a
        // production build extracts into its own module (`defer-split.mjs`).
        let mut deferred: Option<String> = None;
        for b in row.bindings.iter().map(|b| plan.binding(b)) {
            if b.kind == BindingKind::Prop && b.id == PropId::Defer as u16 {
                match style::literal(plan, plan.code(b.expr)) {
                    Some(when @ exact_plan::str_value!()) => {
                        deferred = Some(when.text().to_string())
                    }
                    _ => {
                        return Err(format!(
                            "node {i}: a dynamic `defer` is not in the JS target"
                        ))
                    }
                }
            }
        }
        let element = if parts.tag == "canvas" {
            "div"
        } else {
            parts.tag.as_str()
        };
        if element == "img" {
            self.symbols.image(self.image_piece(i, &parts));
        }
        let keep_role = if element == "button" && exact_web::host::is_authored_link_node(plan, row)
        {
            Some("button")
        } else if commands::keeps_link_role(plan, row, &parts) {
            Some("link")
        } else {
            None
        };
        let (mut attrs, content, extra) = rows::attributes(element, &parts.props, keep_role);
        attrs.retain(|(k, _)| k != "data-portal");
        if self.portals && matches!(node_type, NodeType::View | NodeType::SvgForeignObject) {
            attrs.push(("data-exact-view".into(), String::new()));
        }
        crate::symbols::path_in_source(&mut attrs);
        let (repeated_img, defer_src) = rows::image_hints(plan, element, NodesId(i), &mut attrs);
        let mut css = parts.css.clone();
        css.push_str(&extra);
        if !self.drag_timelines {
            crate::timelines::css_timelines(&mut css);
        }
        // @ref LLP 1063 — `-exact-layout-transition` and `-exact-exit-animation` are custom
        // properties the web host's presence-glue.js reads from the element's
        // own declaration: inline, as the live host writes every row, not
        // the class (a class's custom property would be inherited).
        let presence = rows::presence_decls(&mut css, &parts.media);
        // Press feedback, a press haptic, or a native button's highlight: the input piece shows it,
        // and gives a radio group its arrow keys and one Tab stop (LLP 1116.004 D5.2), and a
        // tablist and a menu theirs (LLP 1115.000 D4.5).
        if commands::dialog_glue(plan, &parts.tag, &attrs, NodesId(i)) {
            self.dialogs = true;
        }
        let press_paint = [
            "--exact-press-opacity:",
            "--exact-press-opacity-to:",
            "--exact-press-background-color:",
            "--exact-press-color:",
        ]
        .iter()
        .any(|p| presence.contains(p));
        self.press_paint |= press_paint;
        if press_paint
            || presence.contains("--exact-press:")
            || presence.contains("--exact-press-haptic:")
            || presence.contains("--exact-press-translate:")
            || !parts.looks.is_empty()
            || answers::property(plan, i, PropId::AccessibilityKeyShortcuts).is_some()
            || answers::role_can(plan, i, &["radiogroup", "tablist", "menu"])
            || attrs
                .iter()
                .any(|a| a.0 == "data-button-style" || a.0 == "aria-keyshortcuts")
        {
            let press = self.uses.rt("pressFeedback");
            let _ = write!(self.out, "{press}();");
        }
        self.clocks_in(&presence);
        self.after_updates_in(&presence);
        if element == "a" {
            attrs.push(("data-view".into(), String::new()));
        }
        // Its state looks, by the rules the sheet carries for their set.
        if !parts.looks.is_empty() {
            let at = match self.looks_at.get(&parts.looks) {
                Some(at) => *at,
                None => {
                    self.looks.push(parts.looks.clone());
                    self.looks_at
                        .insert(parts.looks.clone(), self.looks.len() - 1);
                    self.looks.len() - 1
                }
            };
            attrs.push(("data-exact-looks".into(), (at + 1).to_string()));
        }
        let media_id = self
            .media_rules
            .intern(i, &parts.media, i == self.sites.root);
        if let Some(id) = media_id {
            attrs.push(("data-exact-media".into(), id.to_string()));
        }
        if let Some(id) = self.exact_id(i) {
            attrs.push(("data-exact-id".into(), id));
        }
        attrs.extend(
            self.dev_reload
                .then(|| ("data-carry-type".into(), format!("{node_type:?}"))),
        );
        let kinds: Vec<EventKind> = row.handlers.iter().map(|h| plan.handler(h).event).collect();
        if !kinds.is_empty() {
            attrs.push((
                "data-exact-on".into(),
                kinds.iter().map(|k| k.name()).collect::<Vec<_>>().join(" "),
            ));
        }
        // An authored `tabindex` is explicit and wins, a negative one included
        // (LLP 1088 D7.3). When `tabindex` is bound, defer the default `"0"` to
        // `P`'s fallback so neither SSR nor takeover writes `"0"` before it.
        let binds_tabindex = crate::events::binds_tabindex(plan, row);
        let default_tab_stop =
            exact_web::host::template::tab_stop(element, i == self.sites.root, &kinds)
                || (binds_tabindex && attrs.iter().any(|(k, v)| k == "tabindex" && v == "0"));
        if binds_tabindex {
            attrs.retain(|(k, _)| k != "tabindex");
        } else if default_tab_stop && !attrs.iter().any(|(k, _)| k == "tabindex") {
            attrs.push(("tabindex".into(), "0".into()));
        }
        let class = self.static_style(i, &css, &presence, media_id, &mut attrs);
        if parts.tag == "canvas" {
            attrs.extend(style::canvas_bitmap(plan, row)?);
        }
        self.nodes
            .record(i, class.as_deref(), &attrs, &parts.svg_refs);
        let attrs_js = self.attrs_js(i, &attrs, scope);
        let text = content
            .map(|t| scope.operand(serde_json::to_string(&t).unwrap()))
            .unwrap_or("0".into());
        let status_owner = self.answers.status_owner(i);
        // @ref LLP 1075.003 §3.7 — a tab's contents are made when it is first
        // selected: a virtualized list's rows as well.
        let panel = self.panels.binary_search(&exact_plan::NodesId(i)).is_ok();
        let route = !panel && self.routes.binary_search(&exact_plan::NodesId(i)).is_ok();
        // Keep a unique element name for dev-reload lazy containers so inner `v0`
        // declarations do not shadow the `tp`/`rc` carry parameter.
        let e = match &mut self.next_local_element {
            Some(next)
                if !status_owner
                    && !((panel || route) && self.dev_reload)
                    && !self.deferred_nodes[i as usize] =>
            {
                let name = format!("v{next}");
                *next += 1;
                name
            }
            _ => format!("e{i}"),
        };
        let class_expr = class
            .as_deref()
            .map_or_else(|| "0".to_string(), |c| serde_json::to_string(c).unwrap());
        let style_class = scope.operand(class_expr);
        let mut heading = [None, None];
        if node_type == NodeType::Text
            && matches!(element, "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
            && answers::role_can(plan, i, &["heading"])
        {
            for (k, b) in row.bindings.iter().map(|b| plan.binding(b)).enumerate() {
                if b.kind != BindingKind::Prop {
                    continue;
                }
                let (slot, name) = match PropId::from_wire(b.id) {
                    Some(PropId::AccessibilityRole) => (0, "Role"),
                    Some(PropId::AccessibilityHeadingLevel) => (1, "Level"),
                    _ => continue,
                };
                if style::literal(plan, plan.code(b.expr)).is_some() {
                    continue;
                }
                // A trap belongs to this binding instance even before it has a DOM element.
                let f = self.binding_value(i, "{}", &b, scope, true)?;
                let f = self.counted(i, &e, k, scope, f);
                let read = format!("{e}{name}");
                let memo = self.uses.rt("bindingMemo");
                let _ = write!(self.out, "const {read}={memo}({f});");
                heading[slot] = Some((k, read));
            }
        }
        // @ref LLP 1013.002 D7 — adopting, a mover's declaration claims its served element first.
        let bears = regions::bears_portal(plan, exact_plan::NodesId(i));
        let parent = &match bears {
            true => format!("$claim({parent},{})", self.site_number(scope, i)),
            false => parent.to_owned(),
        };
        if heading.iter().any(Option::is_some) {
            let [role, level] = heading
                .each_ref()
                .map(|row| row.as_ref().map_or("0", |(_, read)| read.as_str()));
            let make = self.uses.rt("headingText");
            let _ = write!(
                self.out,
                "const {e}={make}({parent},{style_class},{attrs_js},{text},{role},{level});"
            );
        } else {
            let h = self.uses.rt(
                if node_type == NodeType::Svg || node_type.is_svg_element() {
                    "hs"
                } else {
                    "h"
                },
            );
            let _ = write!(
                self.out,
                "const {e}={h}({parent},\"{element}\",{style_class},{attrs_js},{text});"
            );
        }
        self.emit_repeated_svg_id(i, &e);
        self.control_site(scope, i, &e);
        self.mark_split(i, &e, scope);
        // Its children go in the zoom's layer.
        let zoomable = exact_runner::uses::zoomable(plan, NodesId(i));
        let parent_of_children = if zoomable {
            self.zoom = true;
            let zoom = format!("z{e}");
            let _ = write!(self.out, "const {zoom}=$zoom({e});");
            zoom
        } else {
            e.clone()
        };
        if let Some(register) = self.presence_registration(i, &presence) {
            self.route_parts |=
                presence.contains("--exact-view-transition-") || self.binds_route_part(i);
            let register = self.uses.rt(register);
            let _ = write!(self.out, "{register}({e});");
        }
        self.element_extras(i, node_type, &parts.tag, &e, &attrs, &parts.props);
        if self.paint {
            if let Some(mp) = self.media_paint.get(&i) {
                let pm = self.uses.rt("Pm");
                self.out.push_str(&mp.emit_js(&pm, &e));
            }
        }
        if !virtualized {
            self.end_follow(i, &e, parts.props.get("scrollFollowEnd"));
        }
        self.surface(i, &e, scope)?;
        self.media |= element == "video" || element == "audio";
        if (element == "video" || element == "audio")
            && parts.props.get("muted").map(String::as_str) == Some("true")
        {
            let _ = write!(self.out, "{e}.muted=!0;");
        }
        // A literal `checked` is the model's as a bound one is (rt.js `P`): the
        // box keeps it when clicked, and the agent tree reports it.
        if let (true, Some(v)) = (element == "input", parts.props.get("checked")) {
            let v = if v == "true" { "!0" } else { "!1" };
            let _ = write!(self.out, "{e}.checked={e}.$checked={v};");
        }
        // A text with Markdown or atoms builds its pieces (LLP 1045 D3).
        let markdown = node_type == NodeType::Text
            && row.bindings.iter().any(|b| {
                let b = plan.binding(b);
                b.kind == BindingKind::Prop
                    && (b.id == PropId::Atoms as u16
                        || b.id == PropId::Markup as u16
                            && matches!(style::literal(plan, plan.code(b.expr)), Some(v) if v.as_str() == Some("markdown")))
            });
        if markdown {
            self.markdown = true;
        }
        self.editor(i, element, &e)?;
        let (lowers, mut seen) = (
            self.lower_candidate(i, &parts, element, !kinds.is_empty(), markdown),
            Vec::new(),
        );
        for (k, b) in rows::source_after_tint(plan, node_type, row.bindings.iter()) {
            let b = plan.binding(b);
            if self.named_record(i, &b, &e, scope)? {
                continue;
            }
            // @ref LLP 1013.002 D6 — placement is portal.js's, after each flush.
            if b.kind == BindingKind::Prop && b.id == PropId::Portal as u16 {
                let (f, site) = (self.bound(i, &e, &b, scope)?, self.site_number(scope, i));
                let _ = write!(self.out, "$portal({e},{f},{site});");
                continue;
            }
            // tvOS's focus guide and a panel link's URL have no DOM property,
            // whether literal or bound (`PanelHref` only supplies the static
            // default `tabindex="0"` when unauthored, and its panel command
            // owns activation).
            if b.kind == BindingKind::Prop
                && matches!(
                    PropId::from_wire(b.id),
                    Some(PropId::FocusGuide | PropId::PanelHref)
                )
            {
                continue;
            }
            // Nor have the system bars (LLP 1105 D7), UIKit's glass and menu props, a tip (LLP 1035.006.000 D4)
            // or the iOS pad's Done button (LLP 1116.003 D7).
            // A zoomable scroller's zoom is zoom.js's; no other scroller has one.
            if b.kind == BindingKind::Prop && b.id == PropId::ScrollZoom as u16 {
                if zoomable {
                    let f = self
                        .bound(i, &e, &b, scope)
                        .map_err(|x| format!("node {i}: {x}"))?;
                    let p = self.uses.rt("P");
                    let _ = write!(self.out, "{p}({e},\"scrollZoom\",{f});");
                }
                continue;
            }
            if b.kind == BindingKind::Prop && rows::native_only_prop(b.id) {
                continue;
            }
            let admitted = b.kind == BindingKind::Prop && admitted_on_the_page(b.id);
            let repeated_style =
                b.kind == BindingKind::Style && self.repeated_svg.has_style_ref(i, b.id);
            if let Some(v) = style::binding_literal(plan, &b).filter(|_| !admitted) {
                if self.skip_literal_binding(i, &b, &v, &e, markdown, defer_src) {
                    continue;
                }
            }
            let at = self.out.len();
            let f = if let Some((_, read)) = heading.iter().flatten().find(|(index, _)| *index == k)
            {
                self.status_read(i, &e, &b, scope, read.clone())
            } else {
                let f = self
                    .bound(i, &e, &b, scope)
                    .map_err(|x| format!("node {i}: {x}"))?;
                self.counted(i, &e, k, scope, f)
            };
            if !repeated_style {
                self.paint_binding(i, node_type, &b, &e, &f);
            }
            match b.kind {
                BindingKind::Prop if markdown && b.id == PropId::Text as u16 => {
                    self.markdown(i, &e, &f, plan.code(b.expr))
                }
                BindingKind::Prop if b.id == PropId::Value as u16 && input::text_field(&parts) => {
                    if self.field_value(i, b.expr, &e, &f) {
                        filtered = &[EventKind::Input];
                    }
                }
                BindingKind::Prop
                    if b.id == PropId::Value as u16 && self.acted_control(i, &parts) =>
                {
                    filtered = &[EventKind::Input, EventKind::Change];
                    control = ",1";
                    let value = self.uses.rt("controlValue");
                    let _ = write!(self.out, "{value}({e},{f});");
                }
                BindingKind::Prop if b.id == PropId::Dataset as u16 => self.dataset(&e, &f),
                BindingKind::Prop if self.canvas_setting(&b, &e, &f) => {}
                BindingKind::Prop => {
                    let prop = PropId::from_wire(b.id).ok_or("unknown prop")?;
                    let name = style::prop_name(node_type, prop)?;
                    // The plan stores editable; HTML exposes the inverse, readonly.
                    // `glassGroup`'s reserved `-1` is `auto` (LLP 1053.000.000.000 D3).
                    let f = if prop == PropId::AccessibilityKeyShortcuts {
                        format!("()=>{}({e},({f})())", self.uses.rt("shortcutProp"))
                    } else if prop == PropId::AccessibilityRoleDescription {
                        format!("()=>{{const v=({f})();return typeof v===\"string\"&&v.trim()===\"\"?null:v}}")
                    } else if prop == PropId::Editable {
                        format!("()=>{{const v=({f})();return v==null?v:!v}}")
                    } else if prop == PropId::GlassGroup {
                        format!("()=>{{const v=({f})();return v===-1?\"auto\":v}}")
                    } else if let Some(value) = svg_lengths::binding(&mut self.uses, prop, &f, &e) {
                        value
                    } else if matches!(prop, PropId::Wakelock | PropId::Orientationlock) {
                        // The value as computed, which wakelock.js and orientationlock.js journal.
                        let k = ["wake", "orient"][usize::from(prop == PropId::Orientationlock)];
                        format!("()=>{{const v=({f})();{e}.${k}=v;return v}}")
                    } else {
                        f.clone()
                    };
                    let is_link = prop == PropId::Href && commands::link_role(plan, row, &parts);
                    let p = self
                        .uses
                        .rt(self.use_targets.prop_helper(node_type, prop, is_link));
                    self.nodes.prop(i, prop);
                    let fallback = match prop {
                        PropId::TabIndex if default_tab_stop => ",\"0\"",
                        PropId::Decoding if repeated_img => ",\"lazy\"",
                        _ => commands::role_fallback(plan, row, &parts, prop).unwrap_or(
                            if omits_empty(prop, node_type) {
                                ",1"
                            } else {
                                ""
                            },
                        ),
                    };
                    let _ = write!(
                        self.out,
                        "{p}({e},{},{f}{fallback});",
                        serde_json::to_string(&name).unwrap()
                    );
                    // A bound context menu popover (LLP 1021 §5.1): read at the event.
                    if prop == PropId::ContextPopover {
                        let _ = write!(self.out, "{}({e});", self.uses.rt("cp"));
                    }
                }
                BindingKind::Style => self.style_row(i, &b, &parts, &e, &f, scope)?,
            }
            let raw = (lowers && b.kind == BindingKind::Style).then(|| self.out[at..].to_string());
            // Include dependencies added by lowering, such as a text row's shorthand.
            if let Some(m) = self.mount_templates.field_mask(scope, &self.out[at..]) {
                let (fm, stmt) = (self.uses.rt("fm"), self.out.split_off(at));
                let _ = write!(self.out, "{fm}({m},()=>{{{stmt}}});");
            }
            let end = self.out.len();
            seen.extend(raw.map(|raw| lower::Seen { b, f, raw, at, end }));
        }
        if !seen.is_empty() {
            self.lower(i, &e, class.as_deref(), &parts, scope, seen)?;
        }
        self.motion_node(i, &e, scope)?;
        if self.reorder_handle(i) {
            self.motion = true;
            let on = self.uses.rt("onReorder");
            let _ = write!(self.out, "{on}({e});");
        }
        self.wrap_flow(i, &e, scope)?;
        let edges = self.node_handlers(
            i,
            &row,
            node_type,
            &e,
            virtualized,
            filtered,
            control,
            scope,
        )?;
        if panel || route {
            let wrap = self.uses.rt(if panel { "tp" } else { "rc" });
            let _ = write!(self.out, "{wrap}({e},{e}=>{{");
        }
        if let Some(when) = &deferred {
            let lv = self.uses.rt("lv");
            let _ = write!(
                self.out,
                "{lv}({e},{},()=>{{",
                serde_json::to_string(when).unwrap()
            );
        }
        // A deferred body takes its own template scope when no outer binder is open, and acts as
        // a hoist top so arms inside it lift to its closure start rather than out of its module.
        let body = self.out.len();
        let mut slot = None;
        self.status_scope(
            i,
            &e,
            status_owner,
            (panel || route) && self.dev_reload
                || deferred.is_some()
                    && self.mount_templates.scope_depth == self.mount_templates.declaration_depth(),
            scope,
            |em, sc, same_scope| {
                if virtualized {
                    em.collection_children(i, &e, sc, &edges)
                } else {
                    slot = em.mount_children(i, &parent_of_children, sc, same_scope)?;
                    Ok(())
                }
            },
        )?;
        if deferred.is_some() {
            let built = self.out.split_off(body);
            self.out.push_str(&crate::hoist::top(&built));
            let _ = write!(self.out, "}},{i});");
        }
        self.live_time(i, element, &e, scope)?;
        if panel || route {
            if let Some(sh) = self.shared_node_js(i, scope) {
                let _ = write!(self.out, "}},{sh});");
            } else {
                self.out.push_str("});");
            }
        }
        Ok(slot)
    }
}

pub use navigation::admitted_on_the_page;

#[cfg(test)]
mod tests {
    use exact_plan::Value;
    use exact_runner::{DataError, DataSource, Runner};
    use exact_web::document::{project_for_js_with, project_tree, Writing};

    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
    }


    /// EXACT: a route that lists its links (`links=`) carries the values in
    /// its row of the route table, after its external policy and fallback,
    /// written in the route or as the body of a `fn` with no parameters, an
    /// empty list included; a route with no list keeps the row it had
    /// (router.js `routes`, `follows`).
    #[test]
    fn a_route_that_lists_its_links_carries_them_in_its_row() {
        let emit = |source: &str| super::emit(&contract::compile(source).unwrap(), false, false).unwrap().js;
        let app = "\ncomponent Root\n  view\n    text \"a\"\n";
        let written = emit(&format!(
            "routes nav\n  home \"/\"\n  item \"/items/:id\" links=[\"ai\", \"com\"]\n  doc \"/docs/:page\"\n{app}"
        ));
        assert!(
            written.contains(
                "([[\"home\",\"/\",-1,0,0],[\"item\",\"/items/:id\",-1,0,0,0,-1,[\"ai\",\"com\"]],[\"doc\",\"/docs/:page\",-1,0,0]])"
            ),
            "{written}"
        );
        let named = emit(&format!(
            "fn ids(): string[] = [\"ai\", \"com\"]\n\nroutes nav\n  home \"/\"\n  item \"/items/:id\" links=ids()\n{app}"
        ));
        assert!(named.contains("[\"item\",\"/items/:id\",-1,0,0,0,-1,[\"ai\",\"com\"]]"), "{named}");
        let none = emit(&format!("routes nav\n  home \"/\"\n  item \"/items/:id\" links=[]\n{app}"));
        assert!(none.contains("[\"item\",\"/items/:id\",-1,0,0,0,-1,[]]"), "{none}");
    }

    /// EXACT: `links=` lists one parameter's values as strings the compiler
    /// reads as written: a route with no parameter or with two, a list that
    /// holds another value, a `fn` whose body is no written list and a call
    /// of anything else are each refused.
    #[test]
    fn a_routes_links_are_one_parameters_written_strings() {
        let refused = |routes: &str| {
            contract::compile(&format!(
                "fn ids(): string[] = [\"ai\"].filter(v => v != \"\")\n\nroutes nav\n  home \"/\"\n{routes}\ncomponent Root\n  view\n    text \"a\"\n"
            ))
            .unwrap_err()
            .to_string()
        };
        let one = "`links=` lists the values of one parameter";
        let error = refused("  about \"/about\" links=[\"ai\"]\n");
        assert!(error.contains(one) && error.contains("route `about` has 0"), "{error}");
        let error = refused("  pair \"/items/:id/:part\" links=[\"ai\"]\n");
        assert!(error.contains(one) && error.contains("route `pair` has 2"), "{error}");
        let written = "`links=` is a list of strings the compiler reads as written";
        for value in ["[\"ai\", 1]", "ids()", "missing()", "\"ai\""] {
            let error = refused(&format!("  item \"/items/:id\" links={value}\n"));
            assert!(error.contains(written) && error.contains("route `item`"), "{value}: {error}");
        }
    }
    /// A page's `rem` and `em` lengths and text styles are written without a
    /// kernel as a kernel writes them: each `em` against the font size the
    /// kernel resolves around it (`em` font sizes nested in a `rem` one, a
    /// symbol's box drawn at the font size it inherits, an `em` under a text
    /// style). Where the fold holds no font size, a native control's, or for
    /// a viewport length, it refuses.
    #[test]
    fn a_document_writes_rem_and_em_as_a_kernel_resolves_them() {
        exact_web::link(exact_web_capabilities::ALL);
        let documents = |source: &str| {
            let plan = contract::compile(source).unwrap();
            let mut runner = Runner::boot(
                plan,
                NoData,
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let kernel = project_for_js_with(&runner, "/", None).unwrap().root;
            let direct = runner.document_tree().map(|tree| {
                project_tree(&tree, &runner, Writing::at("/"))
                    .unwrap()
                    .0
                    .root
            });
            (kernel, direct.map_err(|e| e.to_string()))
        };
        let page = concat!(
            "component App\n  view\n",
            "    column testId=\"outer\" font-size=\"1.25rem\" padding=\"0.5em\"\n",
            "      column testId=\"inner\" font-size=\"0.75em\" margin-top=\"1.5em\" row-gap=\"2rem\"\n",
            "        text testId=\"deep\" \"deep\" font-size=\"1.5em\" letter-spacing=\"0.1em\" line-height=\"1.25em\"\n",
            "        image \"symbol:star\" testId=\"star\"\n",
            "      text testId=\"title\" \"title\" font-size=\"-exact-title1\" padding-top=\"0.5em\"\n",
        );
        let (kernel, direct) = documents(page);
        // 1.25rem is 20 px and 0.75em of it 15, at which a drawn symbol's
        // box is 18 (`symbol-scale`); unresolved, the box would be 14.4.
        assert!(kernel.contains("width='18'"), "{kernel}");
        assert_eq!(direct.as_deref(), Ok(kernel.as_str()));
        for (refused, why) in [
            (page.replace("\"1.25rem\"", "\"2vw\""), "a viewport length"),
            (
                page.replace(
                    "        image",
                    "        button \"Go\" padding-left=\"0.5em\"\n        image",
                ),
                "a native control's font",
            ),
        ] {
            let (_, direct) = documents(&refused);
            assert!(
                direct.as_ref().is_err_and(|e| e.contains(why)),
                "{direct:?}"
            );
        }
    }
}

#[cfg(test)]
mod head_render_tests {
    use exact_plan::Value;
    use exact_runner::{DataError, DataSource, Runner};
    use exact_web::document::{project_for_js_with, Site};

    struct NoData;
    impl DataSource for NoData {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
    }

    /// The head's tags a crawler and a share sheet read, in order: each
    /// description, robots, Open Graph and Twitter tag, and the canonical and
    /// alternate links.
    fn crawled(head: &str) -> Vec<&str> {
        let read = [
            "<meta name=\"description\"",
            "<meta name=\"robots\"",
            "<meta property=\"og:",
            "<meta name=\"twitter:",
            "<link rel=\"canonical\"",
            "<link rel=\"alternate\"",
        ];
        let mut tags = Vec::new();
        let mut rest = head;
        while let Some(at) = rest.find('<') {
            let end = rest[at..].find('>').map_or(rest.len(), |end| at + end + 1);
            let tag = &rest[at..end];
            if read.iter().any(|start| tag.starts_with(start)) {
                tags.push(tag);
            }
            rest = &rest[end..];
        }
        tags
    }

    /// The render host writes each page's head as head-render.json says, which
    /// the JS render is held to as well (head-moves.test.mjs), so the two
    /// renderers write one head: a head's `url` is its og:url, and each of its
    /// `languages` an alternate link; a head with neither writes its
    /// canonical as og:url and no alternates; a page with no head, the app's
    /// name and none of the head's own tags.
    #[test]
    fn the_render_hosts_head_is_the_fixtures() {
        exact_web::link(exact_web_capabilities::ALL);
        let fixture: serde_json::Value =
            serde_json::from_str(include_str!("../head-render.json")).unwrap();
        let plan = contract::compile(fixture["app"].as_str().unwrap()).unwrap();
        let name = fixture["name"].as_str().unwrap();
        let pages = fixture["pages"].as_object().unwrap();
        assert_eq!(pages.len(), 4);
        for (path, tags) in pages {
            let runner = Runner::boot(
                plan.clone(),
                NoData,
                exact_kernel::Kernel::with_monospace(),
                Default::default(),
                path,
            )
            .unwrap();
            let site = Site {
                name,
                ..Default::default()
            };
            let document = project_for_js_with(&runner, path, None).unwrap();
            let head = document.page_head(runner.plan(), &site, path).unwrap();
            let want: Vec<&str> = tags
                .as_array()
                .unwrap()
                .iter()
                .map(|tag| tag.as_str().unwrap())
                .collect();
            assert_eq!(crawled(&head), want, "{path}: {head}");
        }
    }

    /// A literal `languages` names each language once, in any case; a
    /// computed one keeps the first (the fixture's list).
    #[test]
    fn a_literal_languages_names_each_language_once() {
        let error = contract::compile(concat!(
            "component App\n  view\n    column\n",
            "      head languages=\"de https://example.com/de DE https://example.com/at\"\n",
        ))
        .unwrap_err()
        .to_string();
        assert!(error.contains("`languages` names `DE` twice"), "{error}");
        assert!(contract::compile(concat!(
            "component App\n  view\n    column\n",
            "      head languages=\"de https://example.com/de en https://example.com/\"\n",
        ))
        .is_ok());
    }
}

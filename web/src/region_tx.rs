//! Single-session transactional route-template splitting, validation-safe derive pruning,
//! and constant-derive folding.
use crate::control_emission::{optional, pick};
use crate::projection::nodes::LiveRows;
use crate::resource::js_value;
use crate::{
    active,
    census::Census,
    chunk_api,
    native_route::SplitOutcome,
    plan::Plan,
    regions, resource,
    route_loading::{holding, PANES, READER, ROUTE_TESTS, SURFACE, WEIGHT, WINDOW_MODE},
    routes, tab_keys,
};
use exact_core_engine::DevStyleSnapshot;
use exact_plan::{EventKind, Opcode};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const TX_BOOT_MARK: &str = "/*tx.region.boot*/";
pub(crate) const TX_VAL_MARK: &str = "/*tx.region.val*/";

// The row writer reserves these sites before range and focus specialization.
// Record their distances from the loader so edits to the view cannot move them.
#[derive(Clone, Copy, Default)]
pub(crate) struct Writer {
    make: Option<usize>,
    paint: Option<usize>,
}

impl Writer {
    pub const MAKE: &str = "/*<tx.svg>*/";
    pub const PAINT: &str = "/*<tx.art>*/";

    pub fn record(js: &mut String) -> Self {
        let mut take = |slot: &str| {
            let at = js.find(slot)?;
            js.replace_range(at..at + slot.len(), "");
            Some(at)
        };
        Self {
            make: take(Self::MAKE),
            paint: take(Self::PAINT),
        }
    }

    pub fn relative_to(&mut self, end: usize) {
        self.make = self.make.map(|at| end - at);
        self.paint = self.paint.map(|at| end - at);
    }

    fn install(self, html: &mut String, end: usize) -> Result<(), String> {
        let paint = self.paint.ok_or("Missing deferred symbol writer")?;
        html.insert_str(end - paint, "else if(row.paint)row.paint(node);");
        if let Some(make) = self.make {
            html.insert_str(end - make, "row.make?.()??");
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct TxDoc {
    pub url: String,
    pub file: String,
    pub route_name: String,
    /// A key script stands beside the session.
    pub has_inline_tabs: bool,
    /// The key script moves focus or closes menus, which a sleeping page cannot do.
    pub moves_focus: bool,
    pub has_reactive_each: bool,
    pub has_cold_handlers: bool,
}

impl TxDoc {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run_splits(
        plan: &Plan,
        literal_regions: bool,
        tx_split: bool,
        routes: &[(String, String)],
        region_links: &BTreeMap<String, Vec<String>>,
        region_scripts: &BTreeMap<String, regions::Document>,
        tx_docs: &[Self],
        data_activations: &BTreeMap<String, std::ops::Range<usize>>,
        all_tabs: &crate::tab_keys::Selection,
        tabs_by_document: &mut BTreeMap<String, tab_keys::Script>,
        document_files: &mut BTreeSet<String>,
        files: &mut BTreeMap<String, Vec<u8>>,
        census: &mut Census,
        import_map: &mut crate::chunk_api::ImportMap,
    ) -> Result<crate::native_route::SplitOutcome, Box<exact_diag::Diagnostic>> {
        use crate::diagnostic::{self, refusal};
        let err = |msg: &'static str| move |why| refusal(diagnostic::STATIC, why, msg);
        let mut split = crate::native_route::SplitOutcome::default();
        if census.split_regions {
            split = regions::split(
                plan,
                literal_regions,
                routes,
                region_links,
                region_scripts,
                files,
                census,
                import_map,
            )
            .map_err(err("Restore the region emission boundary"))?;
            if let Some(script) = all_tabs.script {
                tabs_by_document
                    .extend(split.shells.iter().map(|(_, file)| (file.clone(), script)));
            }
            document_files.extend(split.shells.iter().map(|(_, file)| file.clone()));
        } else if tx_split && !tx_docs.is_empty() && census.refusals.is_empty() {
            // A refused projection has no activation script for the splitter to read.
            split = split_tx(plan, routes, tx_docs, files, census, import_map, all_tabs)
                .map_err(err("Restore the transactional region split boundary"))?;
        }
        if census.data_regions {
            split = regions::data_split::split(
                plan,
                routes,
                data_activations,
                files,
                census,
                import_map,
            )
            .map_err(err("Restore the data split boundary"))?;
        }
        Ok(split)
    }
}

/// Whether `plan` qualifies for single-session transactional route-template splitting.
///
/// Refuses plans with guards, redirects, tabbed/split/windowed/drawn/visit-state routers,
/// or any non-link action (button, timer, mutation handler, module event, tool, sequence)
/// that writes the router slot or invokes a router navigation verb, guaranteeing that every
/// route transition enters exclusively through the async-aware `<a href>` or History handler.
pub(crate) fn check_eligible(
    plan: &Plan,
    options: &crate::Build,
    census: &Census,
    snapshot: bool,
    literal_regions: bool,
    request_regions: bool,
) -> bool {
    !(plan.router.is_none()
        || plan.routes.len() < 2
        || options.development
        || options.fragment.is_some()
        || census.embed.is_some()
        || snapshot
        || census.edit_only
        || literal_regions
        || request_regions
        || holds_mark(plan))
        && blockers(plan).is_empty()
}

/// An app's own text can hold a marker the split replaces.
fn holds_mark(plan: &Plan) -> bool {
    let marks = [TX_BOOT_MARK, TX_VAL_MARK, crate::tx_opt::TX_COLD_NAV_MARK];
    plan.strings
        .iter()
        .any(|s| marks.iter().any(|mark| s.contains(mark)))
}

/// Whether the split's weight is all that keeps an unsplit app off it. The split opens a route
/// without a parent as a tab, and the router opens it on the first root, so an app with such a
/// route gets no waiver. Neither does one whose visit the split cannot see.
pub(crate) fn only_weight(plan: &Plan) -> bool {
    !(holds_mark(plan) || routes::loose_root(plan) || relays_move(plan))
        && blockers(plan) == [WEIGHT]
}

/// Every rule of the plan's own that keeps it off this splitter. The weight is measured only
/// when nothing else blocks.
pub(crate) fn blockers(plan: &Plan) -> Vec<&'static str> {
    let Some(router) = plan.router.filter(|_| plan.routes.len() >= 2) else {
        return vec![ROUTE_TESTS];
    };
    let mut rules = holding([
        (plan.facts.replies.enabled(), READER),
        (routes::split::selected(plan), PANES),
        (plan.facts.drawings.enabled(), SURFACE),
        (crate::window_mode::enabled(plan), WINDOW_MODE),
        (!plan.route_guards.is_empty(), "The routes table has guards"),
        (!plan.redirects.is_empty(), "The routes table has redirects"),
        (
            plan.slots.iter().any(|s| s.owner.is_some()),
            "A route keeps state of its own",
        ),
        (
            !routes::stateful(plan) || !routes::input(plan),
            "No link or navigate handler moves between the routes",
        ),
        (
            regions::guarded_frames(plan),
            "A route's container is inside a conditional",
        ),
        (!regions::has_multi_route_guards(plan), ROUTE_TESTS),
        (
            moves_without_a_link(plan, router),
            "An action other than a link changes the route",
        ),
    ]);
    if rules.is_empty() && !worth_splitting(plan) {
        rules.push(WEIGHT);
    }
    rules
}

/// Whether a component's own action calls one that its caller passes, in an app whose actions
/// change the route. `action_targets` does not follow that call, so the split would take a press
/// that fetches no module.
pub(crate) fn relays_move(plan: &Plan) -> bool {
    let bodies = || plan.actions.iter().map(|action| action.body).collect();
    plan.any_instruction(bodies(), |op| op.op == Opcode::CallActionProp)
        && (plan.any_instruction(bodies(), |op| regions::changes_router(plan, op))
            || plan.actions.iter().any(|action| {
                let mut writes = action.writes.iter();
                writes.any(|w| Some(plan.write(w).slot) == plan.router)
            }))
}

fn moves_without_a_link(plan: &Plan, router: exact_plan::SlotsId) -> bool {
    let mut actions = Vec::new();
    for h in &plan.handlers {
        if h.event != EventKind::Navigate {
            actions.push(h.action);
        } else if !regions::forwards_link(plan, h) {
            return true;
        }
    }
    actions.extend(plan.timers.iter().map(|t| t.action));
    actions.extend(plan.mutation_actions());
    actions.extend(plan.external_actions());
    plan.action_targets(actions).into_iter().any(|id| {
        let action = plan.action(id);
        action.writes.iter().any(|w| plan.write(w).slot == router)
            || plan.any_instruction(vec![action.body], |op| regions::changes_router(plan, op))
    })
}

fn worth_splitting(plan: &Plan) -> bool {
    #[derive(Default)]
    struct Weight {
        rows: usize,
        bytes: usize,
        derives: BTreeSet<usize>,
    }

    fn bytes(plan: &Plan, code: exact_plan::Code, mut seen: Option<&mut BTreeSet<usize>>) -> usize {
        let mut size = code.len as usize;
        for op in active::walk(plan, vec![code]) {
            if op.op == Opcode::Str {
                size += plan.str(exact_plan::StrId(op.args[0] as u32)).len();
            } else if op.op == Opcode::LoadDerive {
                let id = op.args[0] as usize;
                // The walk includes transitive reads. Charge each body once per guard.
                if seen.as_mut().is_some_and(|ids| ids.insert(id)) {
                    size += bytes(plan, plan.derives[id].body, None);
                }
            }
        }
        size
    }

    // Children share their parent's arm. Charge a site to every enclosing route guard.
    let mut guards: BTreeMap<u32, Weight> = regions::route_guard_regions(plan)
        .into_iter()
        .map(|id| (id, Weight::default()))
        .collect();
    for node in plan.nodes.iter() {
        for (_, region) in plan.arm_path(node.arm) {
            if let Some(weight) = guards.get_mut(&region.0) {
                weight.rows += 1 + node.bindings.len as usize + node.handlers.len as usize;
                for binding in crate::plan::bindings(plan, &node) {
                    weight.bytes += bytes(plan, binding.expr, Some(&mut weight.derives));
                }
            }
        }
    }
    for row in &plan.regions {
        for (_, region) in plan.arm_path(row.arm) {
            if let Some(weight) = guards.get_mut(&region.0) {
                for code in [row.subject, row.key] {
                    weight.bytes += bytes(plan, code, Some(&mut weight.derives));
                }
            }
        }
    }
    // The loader and integrity hashes cost about 500 compressed bytes per cold document.
    let rows = guards.values().map(|w| w.rows);
    rows.clone().sum::<usize>() - rows.max().unwrap_or_default() >= 80
        || guards.values().any(|w| w.bytes >= 1200)
}

/// Fold large literals and computed results that save space over their dependencies.
pub(crate) fn constant_derives(
    plan: &Plan,
    runner: &DevStyleSnapshot,
) -> crate::plan::ConstantDerives {
    use Opcode::{LoadBound, LoadItem, LoadParam};
    let mut pure = Vec::new();
    let mut lengths = vec![0usize; plan.derives.len()];
    'derive: for (i, d) in plan.derives.iter().enumerate() {
        if d.owner.is_some() || d.unsettled || crate::derive::validation_candidate(plan, d.body) {
            continue;
        }
        let mut deps = BTreeSet::new();
        for ins in active::walk(plan, vec![d.body]) {
            if crate::tx_opt::needs_live_input(&ins)
                || matches!(ins.op, LoadParam | LoadItem | LoadBound)
            {
                continue 'derive;
            }
            if ins.op == Opcode::LoadDerive && ins.args[0] as usize != i {
                deps.insert(ins.args[0] as usize);
            }
        }
        if let Some(lit) = runner.derive(plan.str(d.name)).as_ref().and_then(js_value) {
            lengths[i] = lit.len();
            pure.push((i as u32, deps, lit));
        }
    }
    let mut folded = BTreeMap::new();
    for (id, deps, lit) in pure {
        let dep_bytes: usize = deps.iter().filter_map(|&dep| lengths.get(dep)).sum();
        if (deps.is_empty() && lit.len() >= 512) || lit.len() + 32 < dep_bytes {
            folded.insert(id, lit);
        }
    }
    crate::tx_opt::prune_constant_record_fields(plan, runner, &mut folded);
    crate::plan::ConstantDerives::new(folded)
}

/// Build shared SRI-verified sibling route template ES modules and patch every
/// single-session transactional cold document with its import map & lazy loader.
fn split_tx(
    plan: &Plan,
    documents: &[(String, String)],
    tx_docs: &[TxDoc],
    files: &mut BTreeMap<String, Vec<u8>>,
    census: &mut Census,
    import_map: &mut chunk_api::ImportMap,
    all_tabs: &tab_keys::Selection,
) -> Result<SplitOutcome, String> {
    let mut outcome = SplitOutcome::default();

    // 1. Collect one concrete sample URL per declared route.
    let samples = regions::samples(plan, documents);
    let defer_nav = tx_docs
        .iter()
        .all(|doc| census.boots[&doc.file].nav.is_some());

    // 2. Intersect top-level session bindings across all cold transactional documents so
    // shared template modules reference only names present in every cold session.
    let shared = tx_docs
        .iter()
        .map(|doc| census.boots[&doc.file].rows)
        .reduce(LiveRows::common)
        .unwrap_or_default();
    let mut common_bound: Option<BTreeSet<String>> = None;
    let mut any_written: BTreeSet<String> = BTreeSet::new();
    let mut seen_route_shapes: BTreeSet<(&str, bool, bool, bool)> = BTreeSet::new();
    for doc in tx_docs {
        if !seen_route_shapes.insert((
            doc.route_name.as_str(),
            doc.has_inline_tabs,
            doc.has_reactive_each,
            doc.has_cold_handlers,
        )) {
            continue;
        }
        let html = std::str::from_utf8(files.get(&doc.file).ok_or("Missing tx document")?)
            .map_err(|e| e.to_string())?;
        let script = extract_tx_script(html)?;
        let probe = script
            .replacen(
                TX_BOOT_MARK,
                "let regionViews,regionLoads,regionNavSeq,regionLoad,regionContext,regionEnsureCss,regionValidators,regionRegisterValidators,regionRegisterMutations,regionUrlMap,regionNavPath,loadNav;",
                1,
            )
            .replacen(crate::tx_opt::TX_COLD_NAV_MARK, "{}", 1);
        let wrapped = format!("function _s(){{{probe}}}");
        let (bound, written) = chunk_api::session_names(&wrapped)?;
        any_written.extend(written);
        common_bound = Some(match common_bound {
            None => bound,
            Some(prev) => prev.intersection(&bound).cloned().collect(),
        });
    }
    if defer_nav {
        const NAV_WRITTEN: &[&str] = &[
            "nav",
            "published",
            "traversing",
            "publishing",
            "record",
            "writing",
            "routeMove",
            "routeHref",
            "routeCommitFn",
            "regionNavSeq",
        ];
        any_written.extend(NAV_WRITTEN.iter().map(|&s| s.to_owned()));
    }
    let common_bound = common_bound.unwrap_or_default();
    let canonical_session = build_canonical_session(&common_bound, &any_written);
    crate::bindings::select_graph(plan);
    let scoped = crate::bindings::scoped(plan);
    // Scopes retire rows that leave the page and keep covered panes mounted.
    // Without scopes a returning page can reuse a row with missing children.
    let expire = optional(!scoped, || {
        let mut js = pick(
            common_bound.contains("bindingCache"),
            "bindingCache.clear();",
        )
        .to_owned();
        // Keep a covered pane's children until it is visible. Its next
        // version must differ so the full template supplies all labels.
        if common_bound.contains("regionCache") {
            js.push_str("for(const e of regionCache.values())e.inputs=[Symbol()];");
        }
        js
    });

    // 3. Emit one template expression per route (including proved static routes so live
    // sessions can SPA-navigate into them with live root state intact).
    let instances = scoped || routes::expanded(plan);
    let flat = !plan.regions.is_empty();
    let reached_len = resource::slots(plan).len();

    let mut any_hoisted_mutations = false;
    let mut any_dynamic_validators = false;
    let mut artwork = BTreeSet::new();
    let mut raw_templates = BTreeMap::new();
    // Check only nodes with a binding or handler missing from the initial documents.
    let mut unshown: Vec<_> = plan
        .nodes
        .iter()
        .filter(|node| crate::census::sites(node).any(|key| !census.emitted.contains_key(&key)))
        .collect();
    for (route_row, sample) in plan.routes.iter().zip(samples) {
        let name = plan.str(route_row.name).to_string();
        let Some((sample_url, _)) = sample else {
            // A route without a sample could select any remaining site.
            unshown.clear();
            continue;
        };
        let runner = plan.boot(sample_url).map_err(|d| d.message)?;
        let arms = regions::selection(plan, &runner);
        let tabs = tab_keys::select_arms(plan, arms.clone());
        let mut selected_plan = plan.route_selection(false);
        selected_plan.facts.route_arms = Some(arms);
        selected_plan.facts.tx_split = true;
        selected_plan.facts.release_single_session = true;
        selected_plan.facts.tab_keys = tabs.for_script(all_tabs.script);
        crate::bindings::share_graph(plan, &selected_plan);
        selected_plan.facts.flat_view.set(flat);
        selected_plan.facts.tx_constant_derives = constant_derives(&selected_plan, &runner);
        selected_plan
            .facts
            .length_stops
            .get_or_init(|| census.length_stops.clone());

        let mut local = census.region_template();
        local.defer_art = !shared.has_artwork();
        local.member_tables = Some(String::new());
        local.css_sheet = std::mem::take(&mut census.css_sheet);
        local.css_sheet_used = Some(BTreeSet::new());

        let emitted = (|| -> Result<String, String> {
            let shapes = selected_plan
                .facts
                .shapes
                .get_or_init(|| crate::shapes::Shapes::select(&selected_plan, &mut local));
            let view_expr = resource::view(&selected_plan, None, None, &mut local, instances)?;
            if !local.refusals.is_empty() {
                return Err(format!("Route {name} template: {:?}", local.refusals));
            }
            // Register validators absent from any cold document before allowing a commit.
            let mut reg_vals = Vec::new();
            for vid in crate::derive::route_validators(&selected_plan) {
                if !common_bound.contains(&format!("d{vid}")) {
                    crate::derive::call(&selected_plan, vid, &crate::expr::Scope::default())?;
                    reg_vals.push(format!("()=>d{vid}('')"));
                }
            }
            any_dynamic_validators |= !reg_vals.is_empty();
            let val_install = optional(!reg_vals.is_empty(), || {
                format!("regionRegisterValidators([{}]);", reg_vals.join(","))
            });
            let mut_install = crate::tx_opt::emit_sibling_mutation_registration(
                &selected_plan,
                &mut local,
                &common_bound,
            )?;
            any_hoisted_mutations |= !mut_install.is_empty();
            let rows = selected_plan.facts.live_rows.take();
            if rows.has_artwork() {
                artwork.insert(name.clone());
            }
            let mut helpers = rows.helpers(plan, shared, local.defer_art);
            let facts = &selected_plan.facts;
            if facts.expr_finite.get() && !common_bound.contains("finite") {
                crate::expr::Helper::Finite.require(&selected_plan);
            }
            helpers.push_str(
                &facts
                    .expr_helpers
                    .get()
                    .script(&selected_plan, false, false)?,
            );
            let derives: String = facts
                .derive_functions
                .borrow()
                .values()
                .map(String::as_str)
                .collect();
            let view_code = shapes.runtime(reached_len, true) + &local.view_functions.take();
            let row_tables = crate::markup::row::tables(&mut local);
            let tables = local.member_tables.as_deref().unwrap_or_default();
            let css_pairs = local
                .css_sheet
                .rules_pairs(local.css_sheet_used.as_ref().unwrap());
            let css_install = optional(!css_pairs.is_empty(), || {
                format!(
                    "regionEnsureCss({});",
                    serde_json::to_string(&css_pairs).unwrap()
                )
            });
            let rules = crate::projection::props::install_rules(&selected_plan);
            let login = crate::control::submit::split_guard(&selected_plan);
            let tab_install = tabs
                .script
                .and(all_tabs.script)
                .map(tab_keys::idempotent_inline_install)
                .unwrap_or_default();
            Ok(format!("(()=>{{{css_install}{rules}{tab_install}{login}{tables}{row_tables}{helpers}{derives}{val_install}{mut_install}{view_code}return ()=>({view_expr});}})()"))
        })();
        census.css_sheet = std::mem::take(&mut local.css_sheet);
        unshown.retain(|node| !regions::emitted_node(&selected_plan, node));
        for (key, classes) in local.emitted {
            census.emitted.entry(key).or_default().extend(classes);
        }
        raw_templates.insert(name, emitted?);
    }
    for node in unshown {
        census.unshown(&node);
    }

    const NAV_MODULE_KEY: &str = "__tx_nav__";
    if defer_nav {
        let mut router = plan.route_selection(false);
        router.facts.tx_split = true;
        let module = crate::tx_opt::build_nav_module(&router)?;
        raw_templates.insert(NAV_MODULE_KEY.to_owned(), module);
    }

    // 4. Close every template (plus optional deferred nav module) over the common session
    // context and hash into regions/<hash>.js.
    let (mut closed_modules, context_literal) =
        chunk_api::close_templates(&raw_templates, &canonical_session)?;
    const SESSION_HELPERS: &[&str] = &[
        "$art",
        "$symbolRow",
        "$symbolSource",
        "$image",
        "$media",
        "$href",
        "$mcss",
        "finite",
        "kept",
        "derived",
        "region",
        "each",
        "windowEach",
        "controlRow",
        "controlEditor",
        "controlPublish",
        "regionEnsureCss",
        "regionRegisterValidators",
        "regionRegisterMutations",
        "act",
        "routeHref",
        "routeLink",
        "routeMove",
        "routePaint",
        "routeRevision",
    ];
    for (name, module_source) in &closed_modules {
        let missing = chunk_api::missing_session_helpers(module_source, SESSION_HELPERS)?;
        if !missing.is_empty() {
            return Err(format!("Split route {name} calls session helper(s) {missing:?} absent from a cold document"));
        }
    }
    let mut store_mod = |src| regions::chunk(files, src);
    let nav_path = closed_modules.remove(NAV_MODULE_KEY).map(&mut store_mod);
    let url_map_json = optional(defer_nav, || crate::tx_opt::literal_url_map_json(plan));
    let template_paths: BTreeMap<_, _> = closed_modules
        .into_iter()
        .map(|(name, src)| (name, store_mod(src)))
        .collect();
    let loader = crate::tx_wake::inline_loader();
    let nav_shim = nav_path.as_deref().map_or_else(String::new, |np| {
        format!(
            "const regionUrlMap={url_map_json},regionNavPath={};\
const loadNav=()=>navMod?Promise.resolve(navMod):(navLoad??=loadRegion(regionNavPath).then(m=>(navMod=m.default(regionContext()))).catch(e=>{{navLoad=null;throw e;}}));",
            resource::quote(np)
        )
    });
    let (val_decl, val_repl) = if any_dynamic_validators {
        (
            ",regionValidators=[];function regionRegisterValidators(list){for(const fn of list)if(!regionValidators.includes(fn))regionValidators.push(fn);}",
            "for(const v of regionValidators)v('');",
        )
    } else {
        (";", "")
    };
    let mut_decl = pick(any_hoisted_mutations, "function regionRegisterMutations(srcs,muts){for(const[s,req]of srcs)if(!sources[s])sources[s]=req;for(const[m,dec,th]of muts)if(!mutations[m].decode){mutations[m].decode=dec;mutations[m].then=th;}}");
    type RouteMeta = (String, BTreeMap<String, String>, Option<regions::Map>);
    let mut route_meta: std::collections::HashMap<(&str, bool), RouteMeta> = Default::default();
    let cold_start = format!("const tasks=[];if(!coldReady&&name!==coldRoute){{if(!regionLoads.has(coldRoute)){{const cp=regionPaths[coldRoute];if(cp)regionLoads.set(coldRoute,loadRegion(cp).then(m=>{{const f=m.default(regionContext());regionViews.set(coldRoute,f);coldReady=true;{expire}return f;}}).finally(()=>regionLoads.delete(coldRoute)));}}if(regionLoads.has(coldRoute))tasks.push(regionLoads.get(coldRoute));}}if(!regionViews.has(name)){{");
    let mut entries = BTreeMap::new();
    for doc in tx_docs {
        let html = std::str::from_utf8(files.get(&doc.file).ok_or("Missing tx document")?)
            .map_err(|e| e.to_string())?;
        let boot = census
            .boots
            .get_mut(&doc.file)
            .ok_or("Missing transaction boot")?;
        let doc_has_keep = boot.rows.kept;
        let (paths_json, base_integrity, base_map) = route_meta
            .entry((doc.route_name.as_str(), doc_has_keep))
            .or_insert_with(|| {
                let (mut sibling_paths, mut integrity) = (BTreeMap::new(), BTreeMap::new());
                // A kept subtree needs its own template on first departure for offline Back.
                for (route_name, path) in &template_paths {
                    if doc_has_keep || route_name != &doc.route_name {
                        sibling_paths.insert(route_name.as_str(), path.as_str());
                        integrity.insert(format!("/{path}"), regions::sri_of(path));
                    }
                }
                if let Some(np) = &nav_path {
                    integrity.insert(format!("/{np}"), regions::sri_of(np));
                }
                let paths = crate::sanitize::escape_inline_script(
                    &serde_json::to_string(&sibling_paths).unwrap(),
                );
                let map = regions::Map::for_integrity(&integrity);
                (paths, integrity, map)
            });
        let css_json = serde_json::to_string(&extract_inlined_classes(html)).unwrap();
        let route_lit = resource::quote(&doc.route_name);
        let tabs_flag = pick(doc.has_inline_tabs, "r._exactTabs=1;");
        let load = "if(!regionLoads.has(name)){const p=regionPaths[name];if(!p)return Promise.reject(Error('Unknown region: '+name));regionLoads.set(name,loadRegion(p).then(m=>{const f=m.default(regionContext());regionViews.set(name,f);return f;}).finally(()=>regionLoads.delete(name)));}";
        let cold = optional(doc_has_keep, || format!("const coldRoute={route_lit};"));
        let ready = pick(doc_has_keep, "coldReady=false,");
        let (start, end) = if doc_has_keep {
            (cold_start.as_str(),
             "tasks.push(regionLoads.get(name));}return tasks.length?Promise.all(tasks):undefined;")
        } else {
            (
                "if(regionViews.has(name))return;",
                "return regionLoads.get(name);",
            )
        };
        let load_fn = format!("{cold}let {ready}regionNavSeq=0,regionScope;const regionContext=()=>regionScope??={context_literal};{nav_shim}function regionLoad(name){{{start}{load}{end}}}");
        let mut boot_shim = format!(
            "{tabs_flag}const regionPaths={paths_json},regionCss=new Set({css_json}){val_decl}{mut_decl}\
function regionEnsureCss(rows){{let a='';for(const[k,v]of rows)if(!regionCss.has(k)){{regionCss.add(k);a+='.'+k+'{{'+v+'}}';}}if(a){{const s=document.createElement('style');s.textContent=a;document.head.appendChild(s);}}}}\
{loader}"
        );
        let suffix = format!(
            "const regionViews=new Map([[{route_lit},coldView]]),regionLoads=new Map();\
{load_fn}"
        );
        boot_shim.push_str(&suffix);
        *boot.split.as_mut().ok_or("Missing region boot offset")? += suffix.len();
        let init_expr = defer_nav
            .then(|| crate::tx_opt::cold_nav_init(plan, &doc.route_name, &doc.url, boot))
            .transpose()?;
        let end = html
            .find(TX_BOOT_MARK)
            .ok_or("Missing transaction loader")?;
        if html[end + TX_BOOT_MARK.len()..].contains(TX_BOOT_MARK) {
            return Err(format!("Duplicate tx boot marker in {}", doc.file));
        }
        let mut html = std::borrow::Cow::Borrowed(html);
        if !boot.rows.has_artwork()
            && artwork
                .iter()
                .any(|name| doc_has_keep || name != &doc.route_name)
        {
            boot.writer.install(html.to_mut(), end)?;
        }
        if let Some(expr) = &init_expr {
            boot.nav_len = expr.len();
            boot.session_len += expr.len() - crate::tx_opt::TX_COLD_NAV_MARK.len();
        }
        boot.extend_tail_removal(boot_shim.len() - TX_BOOT_MARK.len());
        let pairs = [
            (TX_BOOT_MARK, boot_shim.as_str()),
            (TX_VAL_MARK, val_repl),
            (
                crate::tx_opt::TX_COLD_NAV_MARK,
                init_expr.as_deref().unwrap_or(""),
            ),
        ];
        let mut patched = crate::mutation::replace_many(
            &html,
            &pairs[..2 + usize::from(init_expr.is_some())],
            false,
        )
        .ok_or("Missing transaction loader")?;
        let (mut boot_module, mut deferred_map) = (None, None);
        // A page the author did not list keeps its script inline, as it was before the
        // weight was waived (LLP 1177.022.000 D4).
        let deferred = if census.weight_waived {
            None
        } else {
            crate::tx_wake::maybe_defer_boot(plan, boot, doc, &patched, base_integrity, files)?
        };
        if let Some(deferred) = deferred {
            boot.cold = false;
            patched = deferred.html;
            deferred_map = regions::Map::for_integrity(&deferred.integrity);
            boot_module = Some(deferred.boot_path);
        }
        if let Some(map) = deferred_map.as_ref().or(base_map.as_ref()) {
            // Keep the import map outside the children that the cold view adopts.
            let insert_at = patched
                .rfind("</head>")
                .or_else(|| patched.rfind("<script>(()=>{"))
                .ok_or_else(|| format!("Missing </head> or inline script in {}", doc.file))?;
            patched.insert_str(insert_at, &map.markup);
            map.attach(import_map, &doc.file, insert_at);
        }
        files.insert(doc.file.clone(), patched.into_bytes());
        outcome.scripted.push(doc.file.clone());
        if let Some(tpl) = template_paths.get(&doc.route_name) {
            let mut entry = serde_json::json!({
                "template": format!("/{tpl}"),
                "route": doc.route_name,
                "single_session": true,
            });
            if let Some(bp) = boot_module {
                entry["boot"] = format!("/{bp}").into();
            }
            entries.insert(doc.file.clone(), entry);
        }
    }

    outcome.verified_template_modules = true;
    let mut manifest = regions::manifest(plan, &template_paths, entries);
    manifest["single_session"] = true.into();
    census.regions = Some(manifest);
    Ok(outcome)
}

fn extract_tx_script(html: &str) -> Result<&str, String> {
    let mark = html
        .find(TX_BOOT_MARK)
        .ok_or("Missing tx boot marker in cold document")?;
    let start = html[..mark]
        .rfind("<script>(()=>{")
        .ok_or("Missing inline script opener before tx boot marker")?
        + "<script>(()=>{".len();
    let end = mark
        + html[mark..]
            .find("})();</script>")
            .ok_or("Missing inline script closer after tx boot marker")?;
    Ok(&html[start..end])
}

fn build_canonical_session(bound: &BTreeSet<String>, written: &BTreeSet<String>) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(16 + bound.len() * 16);
    out.push_str("function _s(){");
    for name in bound {
        let _ = if written.contains(name) {
            write!(out, "let {name}=0;{name}=1;")
        } else {
            write!(out, "const {name}=0;")
        };
    }
    out.push('}');
    out
}

/// Extract `.e<id>{` class names already emitted in the cold document's `<style>` block.
fn extract_inlined_classes(html: &str) -> Vec<&str> {
    let Some(css) = html
        .split_once("<style>")
        .and_then(|(_, rest)| rest.split_once("</style>"))
        .map(|(css, _)| css)
    else {
        return Vec::new();
    };
    let (bytes, mut out, mut i) = (css.as_bytes(), Vec::new(), 0);
    while i < bytes.len() {
        if bytes[i] == b'.' && bytes.get(i + 1) == Some(&b'e') {
            let mut j = i + 2;
            while j < bytes.len() && bytes[j].is_ascii_alphanumeric() {
                j += 1;
            }
            if bytes.get(j) == Some(&b'{') && j > i + 2 {
                out.push(&css[i + 1..j]);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
#[path = "region_tx_tests.rs"]
mod tests;

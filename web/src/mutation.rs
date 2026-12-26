//! Transactional mutation lowering, compared with the runner (LLP 1172.011 E10).
use crate::control_emission::{choose, optional, pick};
use crate::events::Template;
use crate::plan::Plan;
use crate::tx_patch::First;
use crate::{
    census::Census,
    projection::Page,
    resource::{quote, slots, sources, view},
    window_mode,
};
use exact_plan::{Opcode, TypeKind};
type Checked<T> = Result<T, String>;

// Plain HTTP on a LAN lacks randomUUID. Route and request IDs are opaque strings.
pub(crate) const PREVIEW_ID: &str =
    "(crypto.randomUUID?.()??crypto.getRandomValues(new Uint32Array(4)).join('-'))";

const COLD_TRANSPORT_MIN_VIEW_ROWS: usize = 1200;
/// The end of an activation that its route loader resumes, from the pauses on. The loader owns
/// them: it calls `prepare` with the length of a slice until that gives it the first turn. It keeps
/// capturing presses until it calls that one.
const RESUME: &str = "turn.boot=[];let bootRows;const prepare=ms=>{if(bootRows===undefined){";
const RETURN: &str = "if(document.currentScript)prepare()();else return prepare;";
/// The end of an activation, which a listener goes before, as `RETURN` returns; and when a link's
/// listener leaves the link to the browser, as the page has not started.
pub(crate) fn tail(script: &str, startup: bool) -> (&str, &'static str) {
    let end = "})();</script>";
    let returns = script
        .strip_suffix(end)
        .is_some_and(|body| body.ends_with(RETURN));
    match script.rfind(RESUME).filter(|_| returns) {
        Some(at) => (&script[at..], "turn.boot||"),
        None => (end, pick(startup, "adoption||")),
    }
}
pub(crate) const BIND_STYLE: &str =
    "if(name==='style'){hostBindStyle(node,row.attrs['data-site'],value);continue;}";

pub(crate) fn large_view(shell: &Plan) -> bool {
    shell.nodes.len()
        + shell.regions.len()
        + shell.arms.len()
        + shell
            .bindings
            .iter()
            .filter(|b| !crate::projection::props::hatch(b))
            .count()
        >= COLD_TRANSPORT_MIN_VIEW_ROWS
}

pub(crate) fn script(
    plan: &Plan,
    page: &mut Page,
    census: &mut Census,
    development: bool,
    authored: Option<&Plan>,
) -> Checked<()> {
    use crate::active::events;
    use exact_plan::EventKind as E;
    crate::commands::share_dialog_copies(plan, authored)?;
    plan.facts
        .length_stops
        .get_or_init(|| census.length_stops.clone());
    let plan_hover = events::hover(authored.unwrap_or(plan));
    let popovers = crate::commands::popovers(authored.unwrap_or(plan), census.fragment.is_some());
    let cold = plan.facts.cold_region.is_some();
    let detached = census.literal_regions && !census.split_regions;
    let kinds = if cold {
        crate::regions::handlers(plan)
    } else {
        events::kinds(plan)
    };
    let hover = kinds.contains(&E::Hover);
    let retire = (if cold { hover } else { plan_hover })
        || events::picture_lifecycle(&kinds)
        || kinds.contains(&E::Beforeunload)
        || kinds.contains(&E::Resize)
        || kinds.contains(&E::Pointerdown);
    let platform = crate::resource::sources::platforms(plan);
    let no_requests =
        plan.fetches.is_empty() && plan.resources.is_empty() && plan.mutations.is_empty();
    if let Some(why) = crate::admission::auth::refusal(plan, census, true) {
        return Err(why.into());
    }
    let deferred_local = census.split_regions && !cold && no_requests;
    let commands = crate::commands::selected(plan);
    // A change of locale replaces only text the page already holds, so its turn settles here.
    let local = selection::local(
        plan,
        development,
        cold,
        no_requests,
        deferred_local,
        plan_hover,
    ) || commands.locale
        && !crate::commands::browser(plan)
        && no_requests
        && plan.timers.is_empty()
        && !cold;
    if census.split_regions && local {
        local_request_rows(plan)?;
    }
    if !development
        && plan.router.is_some()
        && !crate::routes::stateful(plan)
        && !platform
        && !local
    {
        return Err("mutation routes".into());
    }
    let (mut reply_source, app_mutations) = host::mutation_sends(plan)?;
    // The page and the route files of a split run in one session, so they take the app's decisions.
    let app = (plan.facts.tx_split || census.region_template).then(|| plan.selection());
    let cap_plan = app.as_ref().unwrap_or(plan);
    crate::bindings::select_graph(cap_plan);
    crate::bindings::share_graph(cap_plan, plan);
    let instances = selection::instances(plan, cap_plan, authored);
    let instance_slots = crate::routes::InstanceSlots::select(plan, development, instances)?;
    let flat = selection::flat(plan, census, cold);
    plan.facts.flat_view.set(flat);
    let reached = slots(plan);
    if let Some(continuation) = authored.filter(|original| original.facts.cold_region.is_some()) {
        if reached != slots(continuation) {
            return Err("Cold entry and continuation have different slot layouts".into());
        }
    }
    let emitted_start = census.emitted_handlers;
    let mut controls = crate::control::Hooks::for_plan(
        authored.unwrap_or(plan),
        plan,
        retire,
        census.fragment.is_some(),
    );
    controls.continuation = census.split_regions;
    controls.presses = page.cold.ordered();
    controls.cold_ime = page.cold.reader;
    controls.persisted_text = page.cold.persisted_text;
    if !census.split_regions && !plan.facts.tx_split {
        controls.fresh_only(page.cold_control.is_some(), page.cold);
    }
    controls.adopt_discrete = page.cold.discrete && !controls.activates_early();
    use crate::regions::Edit;
    let mut js = String::with_capacity(4096);
    js.push_str(crate::expr::SCRIPT_START);
    const ROOT: &str = "const r=document.currentScript.parentElement;";
    // The shared data runtime removes its script and passes the root to the activation.
    let data_module = census.data_regions && !cold;
    let module_url = data_module
        || plan
            .facts
            .cold_region
            .as_ref()
            .is_some_and(|cold| cold.module_url);
    if census.split_regions {
        page.region_edits
            .push(Edit::at(js.len(), ROOT, String::new()));
    }
    let remove = if data_module {
        ""
    } else if module_url {
        js.push_str("const r=regionScript.parentElement;");
        "regionScript.remove();"
    } else if let Some(id) = &census.fragment {
        let root = crate::embed_build::fragment_root(id);
        js.push_str(&format!("const r={root};"));
        "document.currentScript?.remove();"
    } else {
        js.push_str(ROOT);
        "document.currentScript.remove();"
    };
    if let Some(drag) = crate::height_drag::selected(plan) {
        page.drag_style = drag.style()?;
        drag.script(&mut js);
    }
    let launch = !page.request_head.sources.is_empty();
    let routed = crate::routes::activated(plan, development);
    let standalone =
        routed && local && !development && selection::standalone(authored.unwrap_or(plan), census);
    if standalone {
        js.push_str(&crate::routes::codec::opening(plan));
        js.push_str(&crate::routes::opening_address());
    }
    let routed = routed && !standalone;
    let route_blur = routed && crate::active::departing_field(plan);
    plan.facts.route_blur.set(route_blur);
    controls.route_blur = route_blur;
    let kept_windows = if routed {
        crate::list_window::kept_ports(
            cap_plan,
            crate::resource::repeat_keys_qualified(plan, instances, census.session_selection),
        )
    } else {
        None
    };
    // Count the authored view before launch sharing and mode-specific lowering.
    let shell = authored.unwrap_or(plan);
    let startup = routed && page.initial_read && !platform && large_view(shell);
    if launch {
        js.push_str(&crate::routes::requests::attach_launch(startup));
        js.push_if(development, "r.routeRequestWork=launch.work;");
    }
    js.push_str(&page.cold.activation());
    let restore_controls = startup && controls.restores_at_startup();
    controls.startup_restore = restore_controls;
    let bootstrap = controls.bootstrap(startup, page.cold.actions() && page.cold.choice_reader)?;
    if census.split_regions && !controls.retire().is_empty() {
        page.region_edits.push(Edit::template(
            js.len(),
            &bootstrap,
            "r.addEventListener('input',controlObserve,true);",
            "regionListen(r,'input',controlObserve,true);",
        )?);
    }
    if census.split_regions && controls.change {
        page.region_edits.push(Edit::template(
            js.len(), &bootstrap, "const controlOffers=r._controlOffers??=new Set();",
            "const controlOffers=r._controlOffers??new Set();regionSetup.push(()=>{r._controlOffers??=controlOffers;});",
        )?);
    }
    js.push_str(&bootstrap);
    let shape_start = js.len();
    let shapes = plan
        .facts
        .shapes
        .get_or_init(|| crate::shapes::Shapes::select(plan, census));
    let remove_script = page.cold.actions() || crate::projection::nodes::controlled(plan);
    if remove_script {
        if census.split_regions {
            page.region_edits
                .push(Edit::at(js.len(), remove, String::new()));
        }
        js.push_str(remove);
    }
    if development {
        js.push_str("const $work={derives:{},bindings:0,writes:0,parses:0,turns:0,leafWork:0");
        js.push_if(platform, ",rowVisits:0,patchRows:0,domScans:0");
        js.push_str("};r.turnWork=$work;");
    }
    let maximum_start = js.len();
    if let Some(cold) = &plan.facts.cold_region {
        js.push_str(&cold.prelude);
    }
    let delivery = !cold && !local;
    let kept_indices = (delivery && !development)
        .then(|| crate::web_keep::eligible_indices(plan, census))
        .unwrap_or_default();
    let has_kept = !kept_indices.is_empty();
    // A tab panel can contain a stack of visits without its own Back action.
    let tabpanel = crate::output::plan_has_tabpanel(plan);
    let panes =
        crate::routes::joined(plan) && (tabpanel || crate::resource::outlet_key(plan).is_some());
    if routed {
        let split_active = crate::routes::split::active(plan, census);
        let cover = crate::output::covering_script_if(
            plan,
            panes
                && !page.covered
                && census.embed.is_none()
                && !split_active
                && !plan.facts.route_options.external_script,
        );
        if census.split_regions && !cover.is_empty() {
            page.region_edits.push(Edit::covering(js.len(), &cover));
        }
        js.push_str(&cover);
        // Split documents share one navigation module and must agree on when to load it.
        let defer_nav =
            plan.facts.tx_split && crate::tx_opt::defer_nav_eligible(cap_plan, census, startup);
        if data_module && plan.facts.route_options.client_shell {
            census.shell_codec = Some(crate::regions::data_split::shell_codec(
                plan, launch, &mut js,
            ));
        } else if !launch && !census.region_template && !defer_nav {
            if census.shared_region_url {
                page.region_edits.push(Edit::route_url(js.len()));
            } else {
                js.push_str(&crate::routes::prelude(plan, true, split_active));
            }
        }
        plan.facts.embed_non_doc.set(
            census
                .embed
                .as_ref()
                .is_some_and(|e| e.history != crate::route_embed::HistoryMode::Document),
        );
        js.push_if(route_blur, "const routeBlur={};");
        let build_session = |deferred_local, has_continuation| {
            let options = crate::routes::Session {
                deferred_local,
                has_continuation,
                startup: startup && !has_continuation,
                data_module,
                kept_windows: kept_windows.unwrap_or_default(),
                hydrate: has_kept,
            };
            crate::routes::session(plan, options)
        };
        let full_session = build_session(local, false)?;
        let session = if defer_nav {
            crate::tx_opt::cold_nav_core(plan, &full_session)?
        } else {
            full_session
        };
        if census.split_regions {
            let continuation = build_session(deferred_local, true)?;
            page.region_edits
                .push(Edit::at(js.len(), &session, continuation));
        }
        page.boot.session = js.len() - crate::expr::SCRIPT_START.len();
        page.boot.session_len = session.len();
        if defer_nav {
            page.boot.nav = Some(
                session
                    .find(crate::tx_opt::TX_COLD_NAV_MARK)
                    .ok_or("Missing cold navigation initializer")?,
            );
        }
        js.push_str(&session);
    }
    let texts = crate::texts::runtime(plan, census)?;
    if census.split_regions && crate::texts::loads(plan) {
        (page.region_edits).extend(crate::texts::continued(&texts, js.len()));
    }
    js.push_str(&texts);
    let persisted_slots = crate::web_persist::eligible_slots(plan, census, &reached);
    if !persisted_slots.is_empty() {
        js.push_str(&crate::web_persist::runtime(
            plan,
            &persisted_slots,
            census.settings.as_ref(),
            census.app_id.as_deref(),
        )?);
    }
    let adoption_inputs =
        crate::viewport_list::select(plan, !persisted_slots.is_empty(), page.window_baked);
    let mut published = String::new();
    let initial = js.len();
    for (i, id) in reached.iter().enumerate() {
        census.record(format!("slot {id}"), "script");
        let init = crate::resource::sources::initial(plan, *id, census);
        if !persisted_slots.is_empty() && adoption_inputs.defaults.contains(id) {
            write!(published, "s{i}={init};").unwrap();
        }
        let init = crate::web_persist::wrap_init(&persisted_slots, i, init);
        let declaration = format!("let s{i}={init};");
        if census.split_regions {
            page.region_edits.push(Edit::at(
                js.len(),
                &declaration,
                format!(
                    "let s{i}=Object.hasOwn(regionState.slots,{i})?regionState.slots[{i}]:{init};"
                ),
            ));
        }
        js.push_str(&declaration);
    }
    let initializers = crate::resource::sources::root_initializers(plan, census);
    let late = initializers.is_some();
    if let Some(initializers) = initializers {
        js.push_str(&initializers);
    }
    let mut early_equality = js[initial..].contains("equal(");
    use std::fmt::Write;
    for pre in ["const read=()=>[", "],restore=v=>{["] {
        js.push_str(pre);
        for s in 0..reached.len() {
            let _ = write!(js, "{}s{s}", if s > 0 { "," } else { "" });
        }
    }
    js.push_str("]=v}");
    if !plan.mutations.is_empty() {
        js.push_str(",writes=[");
        for (i, id) in reached.iter().enumerate() {
            let p = plan
                .mutations
                .iter()
                .position(|m| m.slot.0 == *id)
                .map_or(-1, |i| i as isize);
            let _ = write!(js, "{}{p}", if i > 0 { "," } else { "" });
        }
        js.push(']');
    }
    js.push(';');
    let handlers = !plan.mutation_failures.is_empty();
    let preparation_failures = (handlers || sources::queued(plan))
        && plan.fetches.iter().any(|f| {
            !f.headers.is_empty() || plan.str(f.origin) == exact_plan::Plan::SERVING_ORIGIN
        });
    if crate::resource::sources::extended(plan) {
        let mut helpers = crate::resource::sources::helpers(plan);
        if preparation_failures {
            helpers.patch(
                "would have a line break');",
                "would have a line break',{cause:'error'});",
            )?;
        }
        js.push_str(&helpers);
    }
    let write_start = js.len();
    js.push_str(crate::tx_opt::apply_write(plan, development));
    let write_span = write_start..js.len();
    let direct = routed && !launch && crate::routes::requests::scalar_reads(plan);
    reply_source |= crate::tx_opt::emit_source_tables(
        plan,
        development,
        &reached,
        page,
        census,
        &mut js,
        direct,
    )?;
    js.push_str("];const k='';");
    if crate::routes::joined(plan) {
        js.push_str("const items=[];");
        js.push_if(crate::expr::indexed(plan), "const indices=[];");
    }
    let guards = routed && !plan.route_guards.is_empty();
    if guards {
        let checks = crate::routes::emit_guards(plan, &reached)?;
        early_equality |= !startup && checks.contains("equal(");
        js.push_str(&checks);
    }
    let f = &plan.facts;
    for flag in [
        &f.view_each,
        &f.range_selection,
        &f.fixed_text_range,
        &f.range_prior,
        &f.filtered_text,
        &f.filtered_rows,
        &f.covered_regions,
        &f.member_collection,
        &f.member_version,
        &f.visit_resource_inputs,
    ] {
        flag.set(false);
    }
    f.fixed_buttons.set(None);
    f.compared_rows.borrow_mut().clear();
    f.display_rows.borrow_mut().clear();
    let head_helpers = f.expr_helpers.take();
    census.mode_children = false;
    census.list_windows = Default::default();
    let focus = crate::commands::selected(plan).focus;
    let variable_address = f.variable_address;
    let cold_writer = !platform && !focus && !retire && (!restore_controls || controls.ordinary);
    f.keeps_static
        .set(!variable_address && cold_writer && crate::tx_opt::keeps_static(plan, census));
    let view = view(plan, None, None, census, instances);
    if plan.facts.tx_split {
        census.list_windows.include_siblings(plan, cap_plan);
    }
    page.view_helpers = f.expr_helpers.get();
    f.expr_helpers.set(head_helpers.union(page.view_helpers));
    // The opening document also patches rows from sibling route modules.
    if (f.tx_split || census.split_regions) && crate::expr::dataset::has_custom_properties(cap_plan)
    {
        crate::expr::Helper::Custom.require(plan);
    }
    // A split page's continuation takes over lists that the first script has already filled.
    let continued = census.split_regions && census.list_windows.enabled();
    let adopt_windows = page.window_baked || continued;
    let component_keys = !census.emitted_component_defs.is_empty();
    census.emitted_component_defs.clear();
    let view_functions = census.view_functions.take();
    let mut view = view?;
    let direct_ranges = plan.facts.range_selection.get()
        || plan.facts.fixed_text_range.get()
        || plan.facts.fixed_buttons.get().is_some()
        || plan.facts.filtered_text.get();
    let ranges_only = if f.tx_split {
        instances && crate::resource::range_rows::split_ranges_only(cap_plan)
    } else {
        direct_ranges
    };
    let root_only = direct_ranges
        && ranges_only
        && (no_requests || crate::resource::sources::subscription_only(plan))
        && crate::resource::range_rows::root_cache(plan);
    let instances = instances && !root_only;
    let paths = instances.then(|| instance_slots.paths(plan, development));
    // A nested blur can replace mounted owners even on a route with no covered regions.
    let journal = plan.facts.covered_regions.get()
        || route_blur && instances && plan.facts.binding_graph.get();
    plan.facts.cache_journal.set(journal);
    if route_blur && !journal {
        js.push_script(&crate::bindings::field_runtime(plan, false));
    }
    let scoped = crate::bindings::scoped(plan) && !root_only;
    let mut head = std::mem::take(&mut js);
    let transport = crate::routes::requests::Transport {
        startup,
        eager: page.request_head.eager,
        development,
        after_history: routed && crate::routes::defers_until_stamp(plan, data_module),
        keyed: crate::resource::sources::keyed(plan),
        mutations: !plan.mutations.is_empty(),
        direct,
        app_mutations,
        account: crate::admission::auth::declared(plan),
        modules: !plan.modules.is_empty(),
    };
    if transport.mutations {
        stages::mutation_tables(plan, &mut js);
    }
    let (range_validation, mut derive_validation, boot_validation) = if f.derive_cache.get() {
        crate::derive::validation(plan)?
    } else {
        Default::default()
    };
    derive_validation.push_if(
        plan.facts.tx_split && !plan.derives.is_empty(),
        crate::region_tx::TX_VAL_MARK,
    );
    js.push_str(&range_validation);
    // The resident browser helper reads the cause on the host wire.
    let reply_cause = development && census.session_selection && reply_source;
    let read_only = crate::resource::sources::read_only(plan);
    let writes = delivery && !read_only;
    let runtime = if cold {
        include_str!("region-turn.js").to_owned()
    } else {
        let mut template = host::page_request_template(plan, writes, development || routed);
        if paths.as_ref().is_some_and(|paths| paths.cache) {
            // Reentry suspends the outer table until the nested turn accepts or refuses.
            template.after("function turn(body){", "const p=paths;try{paths={};")?;
            template.after("return verdict;/*}delivery*/", "}finally{paths=p}")?;
        }
        if delivery && (handlers || preparation_failures) {
            let refresh = !plan.resources.is_empty();
            host::failure_actions(&mut template, handlers, preparation_failures, refresh)?;
        }
        if !plan.conditional_mutations().is_empty() {
            host::mutation_owners(&mut template, preparation_failures)?;
        }
        if development && !crate::admission::auth::declared(plan) {
            template.patch("crypto.randomUUID()", PREVIEW_ID)?;
        }
        let template = crate::admission::auth::reply_fields(plan, &template)?;
        let template = reply_recovery(&template, reply_source, reply_cause)?;
        let template = crate::resource::request_mount(&template, plan)?;
        let template = crate::commands::turn_template(plan, &template, popovers)?;
        let template = crate::web_persist::wire_commit(!persisted_slots.is_empty(), &template)?;
        let template = checkpoint(
            &template,
            local,
            late,
            (instances && instance_slots.snapshot(plan)).then_some(&instance_slots),
        )?;
        let template = plan.facts.replies.transport(template, launch)?;
        let runtime = transaction_with_requests(
            &template,
            local,
            launch,
            transport,
            crate::resource::sources::extended(plan),
            has_kept,
            plan.facts
                .drawings
                .enabled()
                .then(|| crate::drawing::runtime(&plan.facts.drawings))
                .as_deref()
                .map(|runtime| (runtime, crate::viewport_list::enabled(plan))),
        )?;
        crate::admission::auth::runtime(plan, census.web_auth.as_ref(), runtime)?
    };
    let runtime = crate::bindings::cache_turn(plan, &runtime, instances, data_module)?;
    let shaped = plan
        .view_nodes()
        .any(|(site, _)| shapes.site(site).is_some());
    let offsets = crate::projection::props::offsets(plan);
    let mut adopt_site = stages::adopted_row(
        plan,
        page,
        census,
        &mut js,
        &controls,
        adoption_inputs,
        (shaped, offsets, focus, restore_controls, development),
    );
    let viewport_lists = crate::viewport_list::enabled(plan);
    let mode_sheet = census.fragment.is_some()
        && (!census.mode_css.is_empty() || crate::tint::enabled(plan))
        && !viewport_lists;
    let ordered = root_only
        && plan.facts.fixed_buttons.get().is_none()
        && !mode_sheet
        && (!platform || plan.regions.len() == 1 && plan.facts.fixed_text_range.get());
    let cold_rows = !development
        && !variable_address
        && !ordered
        && !mode_sheet
        && !plan.facts.range_selection.get()
        && !(routed && crate::routes::split::active(plan, census))
        && crate::tx_opt::cold_rows(plan, census);
    let cold_patch = cold_rows
        && cold_writer
        && !viewport_lists
        && crate::tx_opt::cold_patch_eligible(plan, census);
    let first = cold_patch.then(|| First::new(plan, &mut page.boot, [routed, has_kept, guards]));
    if plan.facts.live_rows.borrow().kept && !cold_patch {
        return Err("A static subtree has no row, and this page's patch needs every row".into());
    }
    page.boot.cold = cold_patch
        && !module_url
        && !census.split_regions
        && !shapes.selected()
        && page.drag_style.is_empty();
    page.boot.early_actions = page.cold.actions();
    // Deferred activation can open a different history entry before adoption.
    let fast_adopt = cold_rows && viewport_lists && !startup;
    let cooperative = fast_adopt && platform && data_module;
    census.cooperative_boot |= cooperative;
    let exits = !plan.facts.motion.exits.is_empty();
    const RECORD_EXIT: &str = "if(row.exit)(parent._exits??=new Map).set(node,row.exit);";
    // The projected spans belong to the editor and have no authored child rows.
    let mut descend = String::from(pick(adopt_windows, "&&row.windowPitch===undefined"));
    descend.push_if(f.replies.atoms, "&&!row.atoms");
    let mut adoption = if cold_patch {
        String::new()
    } else if variable_address {
        let body = optional(!adopt_site.is_empty(), || {
            let flatten = pick(viewport_lists, "rows=viewportFlatten(rows);");
            format!("{flatten}const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));for(const row of rows){{const node=old.get(row.key);if(!node)continue;{adopt_site}if(row.children{descend})adopt(node,row.children);}}")
        });
        format!("function adopt(parent,rows){{{body}}}")
    } else if fast_adopt {
        // A matching passive row can skip the first patch entirely.
        adopt_site.push_if(exits, RECORD_EXIT);
        let sites = [
            ("adopt-site", adopt_site.as_str()),
            ("slice", pick(cooperative, crate::start_slices::STOP)),
            ("taken", pick(cooperative, crate::start_slices::PART)),
        ];
        let adopt = crate::control_emission::parts(crate::viewport_list::COLD, &sites)?;
        crate::viewport_list::DRAWN_FOR.to_owned() + &adopt
    } else {
        // Document metadata has no cold child in the keyed pane.
        let head = pick(crate::head::enabled(plan), "if(parent.children.length!==rows.length)rows=rows.filter(row=>!row.attrs?.['data-head']);");
        // The fragment's stylesheet and scripts are siblings of its rows.
        let filter_root = startup || census.fragment.is_some();
        let rows = crate::viewport_list::adopt_rows(plan, development, filter_root);
        let drawn_for = pick(
            crate::viewport_list::by_site(plan),
            crate::viewport_list::DRAWN_FOR,
        );
        format!("{drawn_for}function adopt(parent,rows){{{head}{rows}node.dataset.k=row.key;{adopt_site}if(row.children{descend})adopt(node,row.children);}});}}")
    };
    if f.replies.atoms {
        // Adoption finds the element of a row before the development host checks its tag.
        let mismatch = "node.localName!==row.tag";
        if adoption.contains(mismatch) {
            adoption.after(mismatch, "&&!(row.atoms&&node._styled)")?;
        }
        let same = "node.localName===row.tag";
        if adoption.contains(same) {
            adoption.patch(same, "(node.localName===row.tag||row.atoms&&node._styled)")?;
        }
    }
    let mut runtime = crate::control_emission::parts(&runtime, &[("adoption", &adoption)])?;
    if routed {
        let keep_rows = local && !deferred_local || transport.after_history;
        runtime = route_turn(plan, runtime, local, keep_rows)?;
    }
    crate::texts::prepare(plan, &mut runtime)?;
    let split = routed && !plan.route_splits.is_empty();
    let finite = pick(
        crate::resource::guarded(plan, None) || plan.facts.expr_finite.get(),
        include_str!("finite.js"),
    );
    let guarded_turn = host::guarded_turn(plan);
    let mut pairs = vec![
        ("/*finite*/", finite),
        (
            "/*split-push.save*/",
            pick(split, "splitPush:routeSplitPush,"),
        ),
        (
            "/*split-push.restore*/",
            pick(split, "routeSplitPush=saved.splitPush;"),
        ),
        ("/*route.prepare*/", ""),
    ];
    let hooks = guarded_turn.iter();
    pairs.extend(hooks.map(|(hook, code)| (*hook, code.as_str())));
    let mut runtime = host::replace_many(&runtime, &pairs, false).unwrap_or(runtime);
    let locals = instances
        && !cold_patch
        && (page.cold.actions() || page.cold.reader)
        && adoption_inputs.locals;
    if locals {
        crate::viewport_list::undo_early(&mut runtime)?;
    }
    let window_pins = census.mode_children && crate::window_mode::managed_pins(plan);
    let runtime = crate::window_mode::turn(plan, runtime, window_pins)?;
    let runtime = crate::leaf_updates::turn(plan, runtime)?;
    // Direct selection handlers write through to the live slots. A draft would overwrite them.
    let draft = root_only
        && !plan.facts.range_selection.get()
        && crate::resource::transactional(plan)
        && local
        && no_requests
        && !cold
        && !routed
        && !census.split_regions
        && plan.timers.is_empty()
        && !plan_hover
        && range_validation.is_empty();
    let runtime = if draft {
        head.replace_range(write_span, "");
        host::draft(&runtime)?
    } else {
        runtime
    };

    let runtime = events::replace_once(&runtime, "/*turn.validate*/", &derive_validation)?;
    let mut runtime = host::trim(plan, runtime, development, local)?;
    // The cache journal and route publication already guard unrelated turns.
    let focus_loss = events::focus_loss(&kinds);
    let patch_guard = !journal
        && !route_blur
        && (focus_loss
            || f.modules.has_views()
            || kinds
                .iter()
                .any(|k| matches!(k, E::Focus | E::Focusin | E::Toggle | E::Close))
            || kinds.contains(&E::Change) && crate::active::departing_field(plan));
    let dialog = crate::commands::transactional(plan);
    if cooperative {
        runtime.after(
            "function turn(body){",
            "if(turn.boot){turn.boot.push(body);return 'Deferred';}",
        )?;
    }
    if patch_guard {
        // Dialog staging already owns its focus events and discards them on refusal.
        let idle = pick(dialog, "&&!dialogBusy");
        runtime.after(
            "function turn(body){",
            &format!("if(patching{idle}){{queueMicrotask(()=>turn(body));return;}}"),
        )?;
    }
    let blur = retire && focus_loss;
    if !commands.locale {
        crate::texts::commit(plan, &mut runtime)?;
    }
    runtime = events::retirement_turn(runtime, hover, blur, dialog)?;
    runtime = crate::commands::scheme_turn(plan, runtime, census.scheme_cookie.as_ref())?;
    runtime = crate::number_rows::wire(plan, runtime, true)?;
    if delivery {
        runtime = sources::wire(plan, runtime, &instance_slots, late, development)?;
        runtime = crate::live_reads::wire(plan, runtime)?;
        if has_kept {
            runtime = crate::web_keep::template(plan, runtime)?;
        }
        sources::attach_pointers(plan, &mut runtime);
    } else if viewport_lists {
        crate::viewport_list::journal(plan, &mut runtime)?;
    }
    if cooperative {
        runtime.after(
            "function platformSample(first=false){platformFrame=null;",
            "if(turn.boot)return;",
        )?;
    }
    runtime = crate::commands::wire(plan, runtime, development, popovers, data_module)?;
    runtime = crate::world::wire(plan, runtime)?;
    runtime = crate::media::wire(plan, runtime)?;
    if viewport_lists && !platform {
        runtime.patch(
            "addEventListener('pagehide',event=>{if(event.persisted)return;hidden=true;",
            concat!(
                "function retireRows(event){if(event.persisted||hidden)return;hidden=true;",
                "removeEventListener('pagehide',retireRows);",
                "r.removeEventListener('exact-retire',retireRows);"
            ),
        )?;
        runtime.patch(
            "verdict='Accepted';});",
            concat!(
                "verdict='Accepted';}addEventListener('pagehide',retireRows);",
                "r.addEventListener('exact-retire',retireRows);"
            ),
        )?;
    }
    runtime = crate::admission::clock::wire(
        plan,
        runtime,
        writes,
        census.split_regions && !cold,
        transport.after_history,
        events::sights_join(plan, &kinds),
    )?;
    if (f.binding_graph.get() || f.replies.atoms) && (!delivery || plan.resource_pages.is_empty()) {
        if flat && f.binding_graph.get() {
            js.push_str("const cacheEqual=(a,b)=>Object.is(a,b)||(Array.isArray(a)&&Array.isArray(b)&&shapeSameInputs(a,b));");
        } else {
            js.push_str(crate::bindings::EQUALITY);
        }
    }
    // Register derives read only by stream callbacks before selecting the caches to retire.
    let callbacks = crate::live_replies::stream_callbacks(plan, census);
    if f.binding_graph.get() {
        let bindings =
            crate::shapes::kept(plan, crate::bindings::runtime(scoped)?, scoped, root_only)?;
        let bindings = crate::bindings::cache_runtime(
            plan,
            bindings,
            census.split_regions || plan.facts.tx_split,
            instances && !cold,
        )?;
        let mut bindings = crate::leaf_updates::runtime(plan, bindings)?;
        if cooperative {
            bindings = crate::start_slices::wire(&bindings)?;
        }
        if viewport_lists {
            js.push_str(&crate::viewport_list::rollback(&bindings)?);
        } else {
            js.push_str(&bindings);
        }
        runtime = crate::bindings::rollback(&runtime, plan.facts.cold_region.is_some())?;
    } else if viewport_lists {
        return Err("Retained viewport rows need a binding cache for rollback".into());
    }
    runtime = crate::app_data::esm::wire(plan, runtime, delivery)?;
    if has_kept {
        runtime.insert_str(
            0,
            &crate::web_keep::runtime(plan, &kept_indices, cold_patch),
        );
    }
    if delivery && !plan.resource_pages.is_empty() {
        runtime = gates::order_page_gates(plan, routed.then_some(&mut head), runtime)?;
    }
    let mut calls = crate::app_data::esm::runtime(plan);
    let holds = cooperative
        && !calls.is_empty()
        && crate::admission::clock::enabled(plan)
        && crate::start_answers::wire(&mut runtime, &mut calls)?;
    crate::derive::turn_pass(plan, &mut runtime)?;
    js.push_str(&calls);
    js.push_str(&crate::world::runtime(plan, development));
    js.push_str(&crate::modules::runtime(plan, census));
    js.push_str(&crate::motion::runtime(plan));
    js.push_str(&crate::media::runtime(plan, page.cold));
    js.push_str(crate::wall_time::elements(plan));
    crate::live_replies::emit(plan, &callbacks, &mut js);
    // Timers and stream callbacks can be the only callers of a field command.
    let commands = crate::commands::selected(plan);
    if commands.fields {
        runtime.patch(
            "/*field-command*/",
            pick(
                commands.field_command.get(),
                include_str!("field-command.js"),
            ),
        )?;
    }
    let has_derives = !plan.facts.derive_functions.borrow().is_empty()
        || (plan.facts.tx_split && !plan.derives.is_empty());
    // A derive can run before the transaction body. Define its helpers beside it.
    // The first values and guards run before that body, so they need it with the first definitions.
    let equality = pick(
        (has_derives || !cold && !early_equality) && crate::expr::Helper::Equal.needed(plan),
        crate::derive::equality(),
    );
    if !cold {
        runtime =
            events::replace_once(&runtime, "/*turn.equality*/", pick(!has_derives, equality))?;
    }
    let mut definitions = String::new();
    if has_derives {
        definitions.push_str(equality);
        definitions.push_str(&crate::derive::runtime(scoped, journal, root_only)?);
        definitions.push_str(&crate::derive::steady_runtime(plan, scoped, root_only)?);
        plan.facts
            .derive_functions
            .borrow()
            .values()
            .for_each(|b| definitions.push_str(b));
    } else if runtime.contains("function $current(") {
        definitions.push_str(crate::derive::STEADY);
    }
    js.push_str(&runtime);
    let omit_dead_each = !development
        && !plan
            .regions
            .iter()
            .any(|r| r.kind == exact_plan::RegionKind::Each);
    let needs_each = plan.facts.view_each.get() || plan.facts.filtered_text.get();
    if needs_each || !cold && !ranges_only && !omit_dead_each {
        let each = crate::resource::RUNTIME
            .lines()
            .find(|s| s.starts_with("function each("))
            .ok_or("Restore the keyed row runtime")?;
        let named =
            flat && (needs_each || plan.facts.tx_split || crate::viewport_list::enabled(plan));
        js.push_str(&crate::resource::each_runtime(plan, each, named)?);
        js.push('\n');
    }
    js.push_if(mode_sheet, crate::bindings::MODE_SHEET);
    let count_platform = development && platform;
    let count_scans = count_platform && !viewport_lists;
    let pins = match (census.mode_children, window_pins) {
        (false, _) => "",
        (true, true) => "if(row.pins||row.mode)pinChildren(node,row);",
        (true, false) => "if(row.pins)pinChildren(node,row);",
    };
    // A retained row must use the same event table as the continuation.
    let retained_events =
        census.list_windows.enabled() && kinds.iter().copied().any(events::extended);
    let multi = if cold && !plan_hover && !retained_events {
        census.events_multiple
    } else {
        plan.multiple_handlers()
    };
    let drawing = plan.facts.drawings.enabled();
    let remove_tree = format!(
        "{}{}{}{}",
        pick(census.list_windows.enabled(), "windowDropTree(node);"),
        pick(window_pins, "dropPins(node);"),
        pick(retire, "retireEvents(node);"),
        crate::media::retire_surface_hooks(plan),
    );
    let mut row_hooks = controls.rows(&remove_tree);
    if exits {
        if cold_patch {
            // Positional adoption mounts passive rows without recording them.
            row_hooks.mount = RECORD_EXIT;
        } else {
            row_hooks.record.push_str(RECORD_EXIT);
        }
    }
    row_hooks.stable_focus = crate::active::focus_placement(plan) || variable_address;
    // A managed field stops accepting events at controlDrop. Deliver its blur
    // before retirement when the patch owns focus loss.
    if patch_guard && row_hooks.control_drop && !retire && focus_loss {
        row_hooks.listeners.after(
            "function controlDrop(n){",
            "const a=r.getRootNode().activeElement;if(a?._control&&n.contains(a))a.blur();",
        )?;
    }
    let range_retire = optional(
        crate::viewport_list::enabled(plan) && !row_hooks.retire.is_empty(),
        || std::mem::replace(&mut row_hooks.retire, "viewportRetire(node);".into()),
    );
    if offsets {
        row_hooks
            .attrs
            .insert_str(0, "if(name==='scrollLeft'||name==='scrollTop')continue;");
        row_hooks.record.push_str("scrollOffsets(node,row.attrs);");
    }
    row_hooks.window_rows = census.list_windows.enabled();
    row_hooks.window_items = census.list_windows.patch_items;
    row_hooks.window_reach = census.list_windows.reach;
    row_hooks.window_measured_reach = (
        census.list_windows.measured_reach,
        census.list_windows.measured_end,
    );
    row_hooks.window_scroll = census.list_windows.scroll;
    row_hooks.window_margin = (census.list_windows.edge_margin, census.list_windows.margin);
    row_hooks.contained_reach =
        !row_hooks.window_reach || crate::list_window::unwindowed_reach(plan);
    controls.select_inputs(plan, &mut row_hooks);
    row_hooks.retain_events = crate::viewport_list::retain_events(plan)
        && !(development && crate::window_mode::bare(plan).is_some());
    if development {
        row_hooks.attrs.insert_str(0, BIND_STYLE);
    }
    // The first patch adopts these rows, so it gives each recorded press its action.
    row_hooks.record += &optional(cold_patch, || page.cold.bind_action(plan, shaped));
    if drawing {
        row_hooks
            .record
            .push_str("if(row.draw){if(fresh)node.hidden=true;drawBatch.push([node,row.draw]);}");
    }
    crate::focus::wire_rows(plan, &mut row_hooks);
    crate::media::push_row_hooks(plan, &mut row_hooks);
    row_hooks.owing = fast_adopt;
    row_hooks.after_patch = crate::head::patch_end(authored.unwrap_or(plan), census);
    if routed && crate::route_scroll::enabled(plan) {
        crate::route_scroll::wire_mount(&mut row_hooks);
    }
    let split = routed && crate::routes::split::active(plan, census);
    let media = plan.facts.media.enabled();
    if split || media {
        row_hooks.after_patch =
            crate::media::after_patch(!row_hooks.after_patch.is_empty(), split, media);
    }
    let routes = if census.split_regions {
        &mut head
    } else {
        &mut js
    };
    if routed {
        routes.push_str(&crate::route_window::runtime(plan, census, data_module));
    }
    let (guard, mut inert) = panes
        .then(|| crate::output::inert_patch(plan, controls.change, split))
        .unwrap_or_default();
    if split {
        row_hooks.record.push_str("routeSplitRemember(node,row);");
        let runtime = crate::routes::split::runtime_for(
            plan,
            development,
            controls.change,
            census.embed.is_some(),
            census.app_id.as_deref(),
        );
        if census.split_regions {
            page.region_edits.push(Edit::template(
                routes.len(),
                &runtime,
                "routeSplitMedia.addEventListener(",
                "regionListen(routeSplitMedia,",
            )?);
        }
        routes.push_str(&runtime);
        inert = format!("if(!row.split){{{inert}}}");
    }
    crate::bindings::attribute_steps(plan, &mut row_hooks.attrs, guard, census.sdui_document);
    row_hooks.settle_cancelled_input = !routed;
    row_hooks.artwork = crate::projection::nodes::split_artwork(plan);
    row_hooks.layout_pan = events::layout_pan(plan);
    row_hooks.fieldset = plan.session_fieldset(census);
    row_hooks.source_selection = events::selects_source(plan);
    row_hooks.root_capture = events::root_capture(plan);
    row_hooks.modal_keys = events::modal_keys(authored.unwrap_or(plan));
    row_hooks.press_keys = crate::press_keys::selected(cap_plan);
    row_hooks.focus_path = plan.shared_focus_path();
    row_hooks.client_shell = plan.facts.route_options.client_shell;
    row_hooks.menu_pointer = plan.view_handlers().any(|h| events::menu_record(plan, &h));
    row_hooks.character = plan.names_character();
    row_hooks.route_blur = route_blur;
    row_hooks.early_media = page.cold.sent();
    // A lone input handler normally uses the control writer, which skips files.
    row_hooks.file_input = !multi
        && plan.facts.modules.file_input
        && kinds.contains(&E::Input)
        && plan.view_nodes().any(|(site, node)| {
            node.handlers.len == 1
                && events::handles(plan, &node, E::Input)
                && crate::modules::is_file_input(plan, site, &node)
        });
    row_hooks.unbound_multi_input = !routed
        && multi
        && plan.view_nodes().any(|(_, node)| {
            node.node_type == exact_kernel_style::NodeType::TextInput as u8
                && events::handles(plan, &node, E::Input)
                && !crate::projection::nodes::supplies_value(plan, &node)
        });
    let (mut event_helpers, mut dom) = events::row_wire(
        &kinds,
        cold,
        multi,
        row_hooks.row_input && (!cold || census.input),
        &row_hooks,
        &inert,
        routed,
    )?;
    if development && crate::window_mode::bare(plan).is_some() {
        dom.patch("node.onclick=row.press?node._door:null;", "if(row.press&&!node._modePress)node.addEventListener('click',node._modePress=node._door);")?;
    }
    if census.split_regions && kinds.contains(&E::Submit) {
        stages::continued_submit(page, &mut head, &mut event_helpers)?;
    }
    dom = event_helpers + &dom;
    if plan.facts.binding_graph.get() || mode_sheet {
        dom = crate::bindings::dom(&dom, mode_sheet, pins, count_scans, row_hooks.placement())?;
    }
    stages::retained_rows(plan, &mut dom, &row_hooks, split, retire)?;
    dom = crate::viewport_list::dom(plan, dom, &range_retire)?;
    if !ordered {
        dom = crate::viewport_list::preserve(
            plan,
            dom,
            &row_hooks.retire,
            census.list_windows.enabled(),
        )?;
    }
    if count_platform {
        dom.after("for(const row of rows){", "$work.patchRows++;")?;
    }
    if cold_patch {
        dom = crate::tx_patch::wire_cold_patch(
            dom,
            crate::head::enabled(authored.unwrap_or(plan)),
            (routed && (!omit_dead_each || !plan.component_uses.is_empty())).then(|| {
                let guard = crate::tx_patch::repeated_key_guard(plan);
                (guard, crate::tx_patch::frame_step(plan))
            }),
            plan.facts.tx_split && plan.facts.live_rows.borrow().has_artwork(),
            plan.facts.fixed_buttons.get(),
            row_hooks.mount,
            row_hooks.placement(),
            &row_hooks.remove(),
            row_hooks.after_patch,
        )?;
    }
    dom = First::compare(&first, plan.facts.replies.patch(dom, cold_patch)?)?;
    if let Some(rebind) = row_hooks.rebind.take() {
        page.region_edits
            .push(Edit::at(head.len(), &row_hooks.binding, rebind));
        page.rebind_controls = true;
    }
    head.push_str(&row_hooks.binding);
    let plain = plan.facts.fixed_text_range.get()
        && pins.is_empty()
        && !retire
        && row_hooks.mount.is_empty()
        && row_hooks.record.is_empty()
        && kinds.iter().all(|k| *k == E::Press);
    let mixed = routed && no_requests && !cold && !split && !mode_sheet && !row_hooks.window_rows;
    if ordered || mixed && plain && !cold_patch && plan.facts.view_each.get() {
        dom = crate::resource::range_rows::ordered_dom(plan, &mut js, dom, plain)?;
    }
    if plan.facts.range_selection.get() {
        js.push_str(&crate::resource::range_rows::selection(plan));
        dom = crate::resource::range_rows::dom(dom)?;
    }
    if !deferred_local && !mode_sheet && !retire && !census.list_windows.enabled() {
        dom = crate::resource::range_rows::unbound_dom(plan, dom)?;
    }
    if plan.facts.binding_graph.get() && crate::leaf_updates::text_preview(plan) {
        js.extend(include_str!("preview-text.js").lines().map(str::trim_start));
        dom.patch(
            "if(node._text.data!==value)node._text.data=value;",
            "previewText(node._text,value);",
        )?;
    }
    if exits {
        // List writers add arguments to the graph patch. The event guard renames both writers.
        let start = if plan.facts.binding_graph.get() {
            "if(parent._rows===rows)return;"
        } else {
            "function patch(parent,rows){"
        };
        dom.after(start, "if(parent._exits?.size)playExits(parent,rows);")?;
        // A static color-scheme can also read a theme color from outside the copy.
        let modes = crate::mode::retained(plan)
            || matches!(f.ink_boundaries.get(), Some(Ok(ink)) if ink.iter().any(|i| i.reads));
        js.push_str(&f.motion.exit_script(modes));
    }
    if patch_guard {
        dom = events::guard_patch(&dom)?;
    }
    crate::projection::nodes::specialize(plan, page, &mut dom)?;
    js.push_str(&dom);
    js.push_str(&row_hooks.listeners);
    if census.list_windows.enabled() {
        let mut windows = crate::list_window::runtime(
            development,
            // Kept heights serve a restore. A page with only `manual` boxes has none.
            (
                routed,
                kept_windows.is_some() && !crate::route_scroll::scroll_kinds(plan).is_empty(),
            ),
            routed
                && authored.is_some_and(|plan| {
                    crate::routes::input(plan) && plan.facts.cold_region.is_none()
                }),
            census.list_windows,
            crate::list_window::Adoption {
                publication: adopt_windows.then_some(adoption_inputs),
                continued,
                cold,
                artwork: (cold || continued) && page.boot.rows.has_artwork(),
            },
            viewport_lists,
            kinds
                .contains(&E::Intersect)
                .then(|| events::sights(plan, &kinds))
                .transpose()?,
            (
                crate::bindings::scoped(plan),
                crate::resource::repeat_keys_qualified(plan, instances, census.session_selection),
                crate::projection::nodes::scoped_ids(plan),
            ),
        )?;
        crate::list_window::recycle_styles(&mut windows, plan, census)?;
        js.push_str(&windows);
    } else if kinds.contains(&E::Intersect) {
        js.push_str(&events::sights(plan, &kinds)?);
    }
    js = crate::leaf_updates::wire(plan, js)?;
    if census.mode_children {
        js.push_str(&crate::mode::child_runtime(window_pins));
    }

    js.push_str(&window_mode::runtime(
        plan,
        &page.root_mode,
        census,
        window_pins,
    ));
    stages::development(plan, &mut js, development, local, read_only, routed);
    if let Some(paths) = paths.filter(|_| census.refusals.is_empty()) {
        view = crate::routes::instances(
            plan,
            (&mut head, &mut js),
            view,
            development,
            startup,
            routed,
            (&instance_slots, paths),
        )?;
    }
    js = crate::tx_opt::prune_runtime(plan, development, delivery, cold_patch, js);
    if plan.facts.tx_split {
        page.boot.writer = crate::region_tx::Writer::record(&mut js);
    }
    // Positional adoption stamps component and list keys only if the root has one child per row.
    // The startup and split readers already skip the script. Platform pages remove it below.
    let count_keyed_rows =
        page.stamp_keys && !cold_patch && !startup && !plan.facts.tx_split && !platform;
    let navigation_shell = || {
        crate::routes::joined(plan)
            && plan.nodes.iter().enumerate().any(|(id, _)| {
                crate::resource::navigation_shell(plan, exact_plan::NodesId(id as u32))
            })
    };
    let mut tail_remove = None;
    if !remove_script && (count_keyed_rows || navigation_shell()) {
        tail_remove = Some(js.len());
        js.push_str(remove);
    }
    let mut edit_tables = None;
    if development {
        edit_tables = stages::host_session(
            plan,
            census,
            &mut js,
            &reached,
            (routed, root_only, reply_cause),
        )?;
    }
    // Instance gates, keys and delays are read before the view commits (`clock-instances.js`).
    js.push_if(!plan.component_def_timers.is_empty(), "const timedCommit=commitView;commitView=(...args)=>{const staged=clockStage();timedCommit(...args);clockStaged=staged;};");
    js.push_if(drawing && delivery, "const drawCommit=commitView;commitView=(...args)=>{const n=drawBatch.length;try{drawCommit(...args);}catch(e){drawBatch.length=n;throw e;}finishDraw();};");
    js.push_if(platform && (controls.ordinary || !remove_script), remove);
    // A guard may read a derive, so the caches and the scopes above must exist.
    let foreign = plan.facts.embed_non_doc.get();
    let opening = pick(guards, crate::routes::requests::guard_opening(foreign));
    let asks = js.len();
    js.push_if(!startup, opening);
    if plan.facts.tx_split {
        page.boot.writer.relative_to(js.len());
        js.push_str(crate::region_tx::TX_BOOT_MARK);
    }
    let adopt = js.len();
    let projection = adoption_inputs.projection(plan, published);
    let isolated = !cold_patch
        && (!projection.is_empty() || adoption_inputs.initialize || adoption_inputs.restore_window);
    let defer = isolated
        && platform
        && !adoption_inputs.structural
        && !startup
        && !cooperative
        && !routed
        && !controls.activates_early();
    let mut adoption = crate::routes::requests::adopt(plan).to_owned();
    if isolated {
        let capture = locals.then_some(&instance_slots);
        adoption_inputs.wire(plan, (&mut head, &mut js), &projection, defer, capture)?;
        if adoption_inputs.window {
            adoption.patch("adopt(r,view());", "publishedView(adopt);")?;
        } else {
            adoption.patch("view()", "publishedView()")?;
        }
    }
    if guards {
        adoption = crate::routes::requests::unless_refused(&adoption, development);
    }
    if startup {
        page.boot.startup = Some(crate::routes::requests::startup_activation(
            &mut js,
            &adoption,
            launch,
            development,
            !crate::route_scroll::scroll_kinds(plan).is_empty(),
            restore_controls,
            page.cold.actions(),
            data_module && page.cold.shared,
            opening,
            first.as_ref(),
            locals,
            &controls,
        ));
    } else {
        if !boot_validation.is_empty() {
            let _ = write!(js, "try{{{boot_validation}}}catch(error){{verdict='CommitRefused';turn.error=error;return;}}");
        }
        // Calls share definition keys in the markup until adoption stamps instance keys. So do rows.
        // Without adoption the first turn makes a row again and moves the elements after it, and
        // what a person did there is lost: text, choices, focus. Adoption goes by position, so the
        // first view must be the published one. Restored state changes that view, and a resource
        // counts as pending in the document but not in the first view.
        page.adopts = page.stamp_keys
            && !cold_patch
            && plan.router.is_none()
            && plan.resources.is_empty()
            && persisted_slots.is_empty()
            && census.fragment.is_none()
            && census.embed.is_none();
        if !cold_patch
            && !component_keys
            && !page.adopts
            && !isolated
            && page.cold.actions()
            && !page.deferred_href
            && !crate::projection::nodes::controlled(plan)
            && !focus
            && !platform
            && !crate::world::active_surface_runtime(plan)
            && !routed
        {
            js.push_str("if(r._log?.length");
            js.push_if(development, "||globalThis.exactSessionCold");
            js.push(')');
        }
        if let Some(first) = &first {
            crate::tx_opt::emit_cold_boot(&mut js, &controls, page.cold.actions(), first);
        } else {
            if fast_adopt {
                js.push_str("const coldMatch=!location.search&&!location.hash");
                js.push_if(routed, "&&!(globalThis.navigation?navigation.currentEntry?.getState():history.state)?.router");
                js.push_if(
                    !persisted_slots.is_empty(),
                    "&&PERSIST_SLOTS.every(row=>row.saved===persistSnapshot(row.initial))",
                );
                js.push(';');
            }
            // Adoption that wires a field, gives a player its first command or reads the press log
            // has to share a task with the first turn, or it misses what a person does before that.
            let adopts_apart =
                controls.ordinary && !page.cold.actions() && !plan.facts.media.enabled();
            let adopt_boot = choose(
                guards,
                "if(bootRows)adopt(r,bootRows);",
                "adopt(r,bootRows);",
            );
            if cooperative {
                js.push_str("function activate(){const queued=turn.boot;turn.boot=null;if(hidden||!r.isConnected)return false;");
                js.push_if(holds, "holdAnswers();");
                js.push_if(!adopts_apart, adopt_boot);
            } else if defer {
                // With no queued press, the first live view can stamp the
                // published rows without running the initializers twice.
                js.push_if(
                    development,
                    "if(globalThis.exactSessionCold)publishedView();",
                );
                js.push_if(development && page.cold.actions(), "else ");
                js.push_if(page.cold.actions(), "if(r._log?.length)publishedView();");
            } else {
                js.push_str(&adoption);
            }
            js.push_if(
                fast_adopt && plan.facts.mounted_refs && focus,
                "mountedReferences([]);",
            );
            js.push_if(plan.facts.worlds.enabled(), "worldStart();");
            controls.boot_turn(&mut js, development, platform, page.cold.actions(), locals);
            js.push_if(locals, "publishedLocals=null;");
            if cooperative {
                let view = if isolated { "publishedView" } else { "view" };
                let refused = pick(guards, "r._refused?null:");
                js.push_str("for(const body of queued)turn(body);}");
                write!(
                    js,
                    "{RESUME}bootRows={refused}runSlice({view},ms);if(ms)return;}}"
                )
                .unwrap();
                if adopts_apart {
                    js.push_str("if(");
                    js.push_if(guards, "bootRows&&");
                    js.push_str("!runSlice(()=>(adopt(r,bootRows),true),ms))return;");
                }
                write!(js, "return activate;}};{RETURN}").unwrap();
            }
        }
        js.push_str("})();</script>");
    }
    let tail_length = js.len();
    if plan.facts.tx_split {
        page.boot.split = Some(tail_length - "})();</script>".len() - adopt);
    }
    page.boot.tail_remove = tail_remove.map(|at| tail_length - "})();</script>".len() - at);
    page.viewport_activation = platform;
    census.handler_count(plan, census.emitted_handlers - emitted_start)?;
    let mut insert_head = |at: usize, code: &str| {
        head.insert_str(at, code);
        page.region_edits
            .iter_mut()
            .for_each(|e| e.shift(at, code.len()));
    };
    let maximum_code =
        crate::list_maximum::runtime(plan, development, crate::list_maximum::Carrier::Transaction);
    insert_head(maximum_start, &maximum_code);
    let view_code = shapes.runtime(reached.len(), detached || module_url) + &view_functions;
    let view_start = shape_start + definitions.len();
    let added = definitions.len() + view_code.len();
    page.boot.session += added + maximum_code.len();
    if remove_script {
        page.boot.remove = Some(shape_start + added - crate::expr::SCRIPT_START.len());
    }
    insert_head(shape_start, &(definitions + &view_code));
    if census.literal_regions {
        if census.split_regions && !view_code.is_empty() {
            page.region_edits
                .push(Edit::at(view_start, &view_code, String::new()));
        } else if detached && !cold {
            census.region_view_code = view_code;
        }
    }
    tail::cold_links(plan, census, &mut head)?;
    let encodes = tail::encodes(plan, launch, routed || standalone);
    let head_length = head.len();
    let mut activation = crate::expr::script(plan, head, !equality.is_empty(), encodes, census)?;
    page.boot.root = activation.len() - head_length;
    page.region_edits
        .iter_mut()
        .for_each(|e| e.shift(0, activation.len() - head_length));
    if plan.facts.tx_split {
        let _ = write!(activation, "const coldView=()=>{view};const view=()=>{{const n=routeTop()[1],f=regionViews.get(n);if(!f)throw Error('Region not loaded: '+n);return f();}};");
    } else {
        activation.push_str("const view=");
        let start = activation.len();
        let _ = write!(activation, "()=>{};", crate::derive::pass(plan, &view));
        page.activation_view = Some(start..activation.len() - 1);
    }
    if census.split_regions {
        let start = activation.len();
        tail::split(page, start, &js, adopt, tail_remove, remove);
        if guards && !startup {
            // A continuation asks in the turn that follows the link.
            (page.region_edits).push(Edit::at(start + asks, opening, String::new()));
        }
    }
    page.edit_activation = edit_tables.map(|tables| {
        let mut script = activation.clone();
        script.push_str(&js[..tables.start]);
        script.push_str(&js[tables.end..]);
        script
    });
    activation.push_str(&js);
    #[cfg(test)]
    {
        let bytes = &census.publication_work.activation_bytes;
        bytes.set(bytes.get() + activation.len());
    }
    page.activation = activation;
    page.control_hooks = Some(controls);
    if !detached && !data_module {
        page.shape_data = shapes.data();
    }
    page.activation_module = data_module;
    Ok(())
}

#[path = "mutation_gates.rs"]
mod gates;
#[path = "mutation_selection.rs"]
mod selection;
#[path = "mutation_stages.rs"]
mod stages;
#[path = "mutation_tail.rs"]
mod tail;
pub(crate) use gates::{
    can_cycle_gates, guard_gates, guarded, keyed_gate, order_route_gates, repeat_page_gates,
    resource_gate, unread_router,
};

#[path = "mutation_host.rs"]
mod host;
#[cfg(test)]
pub(crate) use host::template_tests::{full_transaction, plan_transaction};
pub(crate) use host::Inspector;
pub(crate) use host::{check_local_delivery, replace_many, request};
use host::{
    checkpoint, host_runtime, local_request_rows, reply_recovery, route_turn,
    transaction_with_requests,
};

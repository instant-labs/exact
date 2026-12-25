//! Specialize initial documents and sibling modules for a shared route session.
use crate::control_emission::{choose, pick};
use crate::events::Template;
use crate::{active, plan::Plan, route_scroll};
use exact_plan::{bytecode::Instruction, Opcode, Stdlib};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

/// Drawing arguments participate in binding dependencies. The delivery and
/// cold patch predicates below still keep the drawing hooks in the runtime.
pub(crate) fn release_single_session(
    plan: &Plan,
    options: &crate::Build,
    census: &crate::census::Census,
    tx_split: bool,
) -> bool {
    let large_range = |r: &exact_plan::RegionsRow| {
        crate::list_hint::literal_range_count(plan, r.subject) >= Some(48)
    };
    let large = || plan.nodes.len() >= 48 || plan.regions.iter().any(large_range);
    !options.development
        && options.fragment.is_none()
        && census.embed.is_none()
        && !census.edit_only
        && !census.split_regions
        && !crate::window_mode::enabled(plan)
        && (tx_split || large() || shared_columns(plan, census))
}

// Copies of one shared column add data, so crossing the size threshold
// must not change the functions shipped for that column.
fn shared_columns(plan: &Plan, census: &crate::census::Census) -> bool {
    let probe = plan.selection();
    let (_, graph) = crate::bindings::selection(plan);
    probe.facts.binding_graph.set(graph);
    crate::shapes::Shapes::select(&probe, census).selected()
}

pub(crate) fn fast_scopes(plan: &Plan) -> bool {
    plan.facts.tx_split || plan.facts.release_single_session || plan.nodes.len() >= 48
}

/// True when a release single-session plan has zero resources and only `newest`-mode mutations,
/// enabling generator-fact pruning of dead resource/queue/parallel machinery.
pub(crate) fn newest_only_no_resources(plan: &Plan, development: bool) -> bool {
    no_resources(plan, development)
        && !plan.mutations.is_empty()
        && plan.mutation_failures.is_empty()
        && plan.conditional_mutations().is_empty()
        && plan
            .mutations
            .iter()
            .all(|m| m.mode == exact_plan::MutationMode::Newest)
}

/// True when a release single-session plan has zero resources (even if mixed mutation modes).
pub(crate) fn no_resources(plan: &Plan, development: bool) -> bool {
    !development
        && (plan.facts.tx_split || plan.facts.release_single_session)
        && plan.resources.is_empty()
}

/// The development route inspector can use the local turn's empty request log.
pub(crate) fn no_delivery_routed(plan: &Plan, development: bool, cold: bool) -> bool {
    (!development || crate::routes::enabled(plan))
        && !cold
        && plan.fetches.is_empty()
        && plan.resources.is_empty()
        && plan.mutations.is_empty()
        && plan.timers.is_empty()
        && !crate::commands::enabled(plan)
        && !plan.facts.drawings.enabled()
        && !crate::window_mode::enabled(plan)
}

/// True when the cold view of `plan` (under `plan.facts.route_arms`) carries at least one
/// non-navigation interactive handler (press, input, change, submit, etc.).
pub(crate) fn has_cold_interactive_handlers(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        plan.events(&node)
            .any(|event| event != exact_plan::EventKind::Navigate)
            && crate::regions::included(plan, node.parent, node.arm)
    })
}

// Use the complete alternative so pruning leaves specialized definitions intact.
fn definition(signature: &str) -> &'static str {
    let source = include_str!("mutation.js");
    let start = source.find(signature).expect("mutation helper");
    source[start..]
        .split_once("/*}else{*/")
        .expect("end of mutation helper")
        .0
}

fn decoders(plan: &Plan) -> [(&'static str, bool); 2] {
    [
        ("scalar", plan.facts.scalar_decoder.get()),
        ("array", plan.facts.array_decoder.get()),
    ]
}

/// Prune dead empty-resource loops and unused queue/parallel mutation branches inside the
/// single transactional runtime (matching LLP 1172.011 E16).
pub(crate) fn prune_runtime(
    plan: &Plan,
    development: bool,
    delivery: bool,
    cold_patch: bool,
    mut runtime: String,
) -> String {
    if cold_patch {
        // Skip expensive `snapshot()` (structuredClone of large state tables) during settled
        // cold boot (`coldPatch === true`) where `body` is a no-op and rollback is unreachable.
        runtime = runtime.replace(
            "const saved=snapshot();",
            "const saved=coldPatch?null:snapshot();",
        );
        runtime = runtime.replace("putBack(saved);", "if(saved)putBack(saved);");
    }
    if !delivery || !no_resources(plan, development) {
        return runtime;
    }
    let newest_only = newest_only_no_resources(plan, development);

    for dead in [
        definition("function reconcile("),
        "function gates(){const before=resources.map(r=>r.enabled);let changed;do{changed=false;for(const r of resources){const enabled=r.gate();if(enabled!==r.enabled){r.enabled=enabled;r.pending=enabled;r.failed=false;r.failure=null;changed=true;}}}while(changed);resources.forEach((r,index)=>{if(!r.enabled){r.pending=false;r.failed=false;r.failure=null;r.active=null;}else if(r.enabled!==before[index]||forced.has(index)){r.pending=true;r.failed=false;r.failure=null;r.active={resource:index,request:r.request(),forced:forced.has(index)||before[index]===false};}});forced.clear();}",
        "function routeGates(){forced.clear();}",
    ] {
        runtime = runtime.replace(dead, "");
    }
    if newest_only {
        for dead in [
            "function basis(",
            "function idle(",
            "function scan(",
            "function conclude(",
        ] {
            runtime = runtime.replace(definition(dead), "");
        }
        // The finite argument check is optional in both versions of send.
        let send = definition("function send(");
        let newest = "function send(index,source,args){args.forEach(finite);const mutation=mutations[index],head={mutation:index,source,args,number:++sequence};head.request=requestFor(source,args);mutation.active=[head];}";
        runtime = runtime.replace(send, newest);
        let without_check = |s: &str| s.replace("args.forEach(finite);", "");
        runtime = runtime.replace(&without_check(send), &without_check(newest));
        runtime = runtime.replace(
            "function land(){if(hidden)return verdict='Accepted';pumping=true;let result='Accepted';while(true){const due=mutations.flatMap((m,i)=>[{m,i,at:m.due,kind:0},{m,i,at:m.next,kind:1}]).filter(t=>Number.isFinite(t.at)&&t.at<=sample()).sort((a,b)=>a.at-b.at||a.kind-b.kind||a.i-b.i)[0];if(!due)break;const {m,i,kind}=due;if(kind===0){m.due=Infinity;result=turn(m.then);}else{m.next=Infinity;result=turn(()=>{const head=m.waiting.shift();m.failure=null;head.request=requestFor(head.source,head.args);m.active.push(head);});if(result==='CommitRefused'){m.next=Infinity;m.stalled=basis();}}if(result==='CommitRefused')break;}pumping=false;schedule();return verdict=result;}",
            "function land(){if(hidden)return verdict='Accepted';pumping=true;let result='Accepted';while(true){const due=mutations.map((m,i)=>({m,i,at:m.due})).filter(t=>Number.isFinite(t.at)&&t.at<=sample()).sort((a,b)=>a.at-b.at||a.i-b.i)[0];if(!due)break;due.m.due=Infinity;result=turn(due.m.then);if(result==='CommitRefused')break;}pumping=false;schedule();return verdict=result;}",
        );
    }

    // Remaining empty-resource call sites and fields.
    for (from, to) in [
        ("forced=new Set(),", ""),
        ("forced=new Set();", ""),
        ("forced.clear();", ""),
        (",ended=new Set()", ""),
        ("ended=new Set();", ""),
        ("for(const m of ended)reconcile(m);", ""),
        ("if(mutation.active.length)ended.add(index);", ""),
        ("if(!success)reconcile(entry.mutation);", ""),
        (
            "if(success){for(const r of mutation.refresh)forced.add(r);}",
            "",
        ),
        ("resources:resources.map(r=>({...r})),", ""),
        (
            "resources.splice(0,resources.length,...saved.resources);",
            "",
        ),
        ("routeGates();", ""),
        ("gates();", ""),
        (
            "const wanted=[...resources.map(r=>r.active).filter(Boolean),...mutations.flatMap(m=>m.active).sort((a,b)=>a.number-b.number)];",
            "const wanted=mutations.flatMap(m=>m.active).sort((a,b)=>a.number-b.number);",
        ),
        (
            "if(request.method==='GET')options.cache=forced?'reload':'default';",
            "",
        ),
        (
            "const row=entry.mutation===undefined?resources[entry.resource]:mutations[entry.mutation],source=entry.mutation===undefined?row.source:sourceNames[entry.source],origin=entry.mutation===undefined?row.origin:origins[entry.source];",
            "const row=mutations[entry.mutation],source=sourceNames[entry.source],origin=origins[entry.source];",
        ),
        (
            "if(entry.mutation===undefined){const row=resources[entry.resource];row.active=null;row.pending=false;row.failed=!success;row.failure=answer.failure||null;if(success)row.value=answer.value;}else{const mutation=mutations[entry.mutation];",
            "{const mutation=mutations[entry.mutation];",
        ),
    ] {
        runtime = runtime.replace(from, to);
    }

    // Remaining queue/parallel call sites when all mutations use `mode: "newest"`.
    if newest_only {
        for (from, to) in [
            ("scan(true);", ""),
            ("scan(false);", ""),
            (
                "if(conclude(mutation,entry.number)){mutation.failure=answer.failure||null;if(success)mutation.value=answer.value;}",
                "mutation.failure=answer.failure||null;if(success)mutation.value=answer.value;",
            ),
            (",waiting:[...m.waiting]", ""),
            (
                "m.pending=!!(m.active.length||m.waiting.length);",
                "m.pending=!!m.active.length;",
            ),
            (
                "if(mutations.some(m=>Number.isFinite(m.due)||Number.isFinite(m.next)))",
                "if(mutations.some(m=>Number.isFinite(m.due)))",
            ),
            (
                "for(const m of mutations){m.waiting=[];m.due=m.next=Infinity;}",
                "for(const m of mutations)m.due=Infinity;",
            ),
        ] {
            runtime = runtime.replace(from, to);
        }
    }

    // The mutation table can be a decoder's only caller.
    for (name, used) in decoders(plan) {
        if !used {
            runtime = runtime.replace(definition(&format!("function {name}(")), "");
        }
    }
    runtime
}

/// Whether an action assigns a newest mutation that the page sends and that refreshes a
/// resource, as cancelling its pending send does.
fn cancellation_refreshes(plan: &Plan) -> bool {
    let has = |code: Opcode, row: u32| {
        plan.actions
            .iter()
            .flat_map(|action| exact_plan::bytecode::instructions(plan.code(action.body)).flatten())
            .any(|op| op.op == code && op.args[0] as u32 == row)
    };
    plan.mutations.iter().enumerate().any(|(index, m)| {
        m.mode == exact_plan::MutationMode::Newest
            && m.refreshes.len > 0
            && has(Opcode::StoreSlot, m.slot.0)
            && has(Opcode::Send, index as u32)
    })
}

/// Slot writes invalidate pending work only when the plan declares mutations.
pub(crate) fn apply_write(plan: &Plan, development: bool) -> &'static str {
    if plan.mutations.is_empty() {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);}"
    } else if !plan.conditional_mutations().is_empty() && cancellation_refreshes(plan) {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);if(writes[i]>=0){const m=mutations[writes[i]];m.failure=null;if(m.mode==='newest'&&withdraw(m))ended.add(writes[i]);}}"
    } else if !plan.conditional_mutations().is_empty() {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);if(writes[i]>=0){const m=mutations[writes[i]];m.failure=null;if(m.mode==='newest')withdraw(m);}}"
    } else if newest_only_no_resources(plan, development) {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);if(writes[i]>=0){const m=mutations[writes[i]];m.failure=null;m.active=[];}}"
    } else if no_resources(plan, development)
        || !plan.mutation_failures.is_empty() && !cancellation_refreshes(plan)
    {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);if(writes[i]>=0){const m=mutations[writes[i]];m.failure=null;if(m.mode==='newest')m.active=[];}}"
    } else {
        "function applyWrite(i,v){const a=read();a[i]=v;restore(a);if(writes[i]>=0){const m=mutations[writes[i]];m.failure=null;if(m.mode==='newest'){if(m.active.length)ended.add(writes[i]);m.active=[];}}}"
    }
}

/// Emit one mutation row literal (compact form when `newest_only_no_resources`).
fn mutation_row(
    plan: &Plan,
    development: bool,
    row: &exact_plan::MutationsRow,
    slot: usize,
    handlers: &str,
    dec: &str,
) -> String {
    if newest_only_no_resources(plan, development) {
        format!(
            "{{get value(){{return s{slot}}},set value(v){{s{slot}=v}},pending:false,failure:null,active:[],{handlers},due:Infinity,decode:v=>{dec}}},",
        )
    } else {
        let refresh = &plan.mutation_refreshes
            [row.refreshes.start as usize..(row.refreshes.start + row.refreshes.len) as usize];
        let mode = crate::resource::quote(match row.mode {
            exact_plan::MutationMode::Newest => "newest",
            exact_plan::MutationMode::Queue => "queue",
            _ => "parallel",
        });
        let refs = crate::resource::comma(refresh.iter().map(|r| r.resource.0));
        let retired = pick(
            plan.conditional_mutations().contains_key(&row.slot.0),
            "retired:0,",
        );
        format!(
            "{{get value(){{return s{slot}}},set value(v){{s{slot}=v}},mode:{mode},{retired}pending:false,failure:null,active:[],waiting:[],{handlers},due:Infinity,next:Infinity,stalled:null,concluded:0,refresh:[{refs}],decode:v=>{dec}}},",
        )
    }
}

/// How a start sets `keptBoot` and `coldPatch`. After a refusal (`r._refused`) nothing published is
/// adopted, and only the turn draws, because it can wait for a view.
pub(crate) fn cold_values(guards: bool) -> (&'static str, &'static str) {
    if guards {
        ("!r._refused&&keptHasAny()", "!r._refused")
    } else {
        ("keptHasAny()", "true")
    }
}

/// Emit single-pass settled cold activation boot code.
pub(crate) fn emit_cold_boot(
    js: &mut String,
    controls: &crate::control::Hooks,
    presses: bool,
    first: &crate::tx_patch::First,
) {
    let (kept, cold) = cold_values(first.guards);
    if first.begin(js, "") {
        js.push_str("turn(()=>{});}finally{coldPatch=false;}");
    } else if first.kept {
        let _ = write!(js, "const keptBoot={kept};if(keptBoot){{coldPatch=true;try{{patch(r,view());}}finally{{coldPatch=false;}}turn(()=>{{}});}}else{{coldPatch={cold};try{{turn(()=>{{}});}}finally{{coldPatch=false;}}}}");
    } else {
        let _ = write!(
            js,
            "coldPatch={cold};try{{turn(()=>{{}});}}finally{{coldPatch=false;}}"
        );
    }
    controls.finish_adoption(js, presses, "verdict!=='Accepted'");
}

/// True when `plan` contains any `NodeType::List` with a `PropId::Virtualized` binding.
/// Unwindowed virtualized lists emit an empty `<div data-k="n..."></div>` placeholder at cold
/// SSR expecting boot `turn(()=>{})` to mount their rows, so `coldPatch` and `tx_lazy` must
/// not skip or defer initial list materialization.
pub(crate) fn has_virtualized_list(plan: &Plan) -> bool {
    plan.nodes.iter().any(|n| {
        n.node_type == exact_kernel_style::NodeType::List as u8
            && crate::plan::first_prop(plan, &n, exact_kernel_style::PropId::Virtualized).is_some()
    })
}

/// Both cold paths require a complete document with the ordinary row lifecycle.
pub(crate) fn cold_rows(plan: &Plan, census: &crate::census::Census) -> bool {
    !plan.facts.route_options.client_shell
        && !crate::expr::dataset::has_custom_properties(plan)
        && !census.list_windows.enabled()
        && !has_virtualized_list(plan)
        && !census.mode_children
        && !plan.facts.drawings.enabled()
        && !plan.facts.worlds.enabled()
        && !plan.facts.modules.has_views()
        && !plan.facts.motion.enabled()
        // The cold patch gives a player no commands. The one for viewport lists does.
        && (crate::viewport_list::enabled(plan) || !plan.facts.media.enabled())
}

/// The transactional cold patch skips binding the original readers and references.
pub(crate) fn cold_patch_eligible(plan: &Plan, census: &crate::census::Census) -> bool {
    let facts = &plan.facts;
    (facts.tx_split || !census.split_regions && fast_scopes(plan))
        && (census.literal_regions || facts.cold_region.as_ref().is_none_or(|cold| !cold.has_url))
        && !crate::projection::nodes::scoped_ids(plan)
        && !crate::web_persist::has_persisted_slots(plan)
        && !crate::leaf_updates::enabled(plan)
        // Adoption moves the window to the page's bound offset.
        && !crate::page_scroll::offset(plan)
}

/// Whether a cold `tx_split` document can leave out the rows of its static subtrees.
/// The cold patch is the only one that reads such a row. Any other patch needs the full rows,
/// so this must hold before the view is printed. A template in `regions/<hash>.js` builds its
/// nodes and always needs the full rows.
pub(crate) fn keeps_static(plan: &Plan, census: &crate::census::Census) -> bool {
    plan.facts.tx_split
        && !census.development
        && !census.region_template
        && plan.resources.is_empty()
        && !crate::list_window::enabled(plan)
        && !crate::resource::range_rows::own_patch(plan)
        && cold_rows(plan, census)
        && cold_patch_eligible(plan, census)
        && plan.view_nodes().all(|(id, _)| {
            crate::mode::attached_children(plan, exact_plan::NodesId(id as u32)).is_empty()
        })
}

/// True when node `id` in a cold `tx_split` document is a maximal static-pure subtree whose
/// entire ancestry from the cold route root is unconditionally mounted.
pub(crate) fn is_unconditional_static_keep(plan: &Plan, id: usize) -> bool {
    if !plan.facts.keeps_static.get() {
        return false;
    }
    let node = plan.node(exact_plan::NodesId(id as u32));
    // The root carries the navigate handler and route outlet. Below it only
    // baked route arms guarantee that the subtree stays mounted.
    (node.parent.is_some() || node.arm.is_some())
        && plan
            .arm_path(node.arm)
            .all(|(_, id)| plan.route_arm(id.0).is_some())
        && subtree_static_pure(plan, id, false)
}

// Both route folding and cold subtree selection require stable inputs.
// The caller decides which local bindings and router reads are fixed.
pub(crate) fn needs_live_input(ins: &Instruction) -> bool {
    ins.op == Opcode::LoadSlot
        || active::reads_mutation(ins.op)
        || active::uses_resource(ins.op)
        || (ins.op == Opcode::Call
            && Stdlib::from_wire(ins.args[0] as u8).is_some_and(active::reads_host_or_url))
}

/// True when an included `Each` region on the currently selected cold route reads mutable
/// state or derives (not pure static build-time data), indicating an interactive collection
/// view that benefits from eager 0-RTT inline activation.
pub(crate) fn has_reactive_each(plan: &Plan) -> bool {
    plan.regions.iter().any(|r| {
        r.kind == exact_plan::RegionKind::Each
            && crate::regions::included(plan, r.parent, r.arm)
            && !expr_pure_static(plan, r.subject, true)
    })
}

fn expr_pure_static(plan: &Plan, code: exact_plan::Code, allow_local_item: bool) -> bool {
    let router = plan.router.map(|r| u64::from(r.0));
    let mut reads_router = false;
    for ins in active::walk(plan, vec![code]) {
        if ins.op == Opcode::LoadSlot && Some(ins.args[0]) == router {
            if plan.facts.route_arms.is_none() {
                return false;
            }
            reads_router = true;
        } else if needs_live_input(&ins)
            || (!allow_local_item
                && matches!(
                    ins.op,
                    Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound
                ))
        {
            return false;
        }
    }
    !reads_router || router.is_some_and(|r| crate::regions::only_route_names(plan, code, r))
}

fn region_static_pure(plan: &Plan, reg_idx: usize, allow_local_item: bool) -> bool {
    let region = &plan.regions[reg_idx];
    if let Some(selected) = plan.route_arm(reg_idx as u32) {
        return region
            .arms
            .iter()
            .nth(selected)
            .is_none_or(|arm| children_static_pure(plan, None, Some(arm), allow_local_item));
    }
    let each = region.kind == exact_plan::RegionKind::Each;
    expr_pure_static(plan, region.subject, allow_local_item)
        && (!each || expr_pure_static(plan, region.key, true))
        && region
            .arms
            .iter()
            .all(|arm| children_static_pure(plan, None, Some(arm), each || allow_local_item))
}

fn children_static_pure(
    plan: &Plan,
    parent: Option<exact_plan::NodesId>,
    arm: Option<exact_plan::ArmsId>,
    allow_local_item: bool,
) -> bool {
    // The proof also covers synthetic component regions omitted by regions_at. A component
    // compiled once is not proved: its arguments can change, and its boxes need their row keys.
    plan.nodes_at(parent, arm)
        .all(|(id, _)| subtree_static_pure(plan, id, allow_local_item))
        && plan.uses_at(parent, arm).next().is_none()
        && plan
            .regions
            .iter()
            .enumerate()
            .filter(|(_, row)| row.parent == parent && row.arm == arm)
            .all(|(id, _)| region_static_pure(plan, id, allow_local_item))
}

// A kept subtree has no mutable inputs, handlers, controls, head metadata or dynamic regions.
fn subtree_static_pure(plan: &Plan, id: usize, allow_local_item: bool) -> bool {
    use exact_kernel_style::NodeType::{self, Canvas, Control, Head, NativeView, Video};
    let node_id = exact_plan::NodesId(id as u32);
    let node = plan.node(node_id);
    let kind = NodeType::from_wire(node.node_type);
    if matches!(kind, Some(Head | Canvas | Control | Video | NativeView))
        // Repeated boxes need the row key that adoption adds to the static site key.
        || (allow_local_item && route_scroll::is_scroller(plan, id, &node))
        || !node.handlers.is_empty()
        || crate::control::row_kind(plan, id, &node) != 0
        || crate::list_window::pitch(plan, node_id).is_some()
        || crate::mode::has_pin(plan, node_id)
        || crate::projection::props::artwork::role_inputs(plan, node_id)
            .next()
            .is_some()
        || crate::routes::split::pane(plan, id)
        || crate::resource::navigation_shell(plan, node_id)
    {
        return false;
    }
    crate::projection::nodes::plan_element(plan, &node)
        .is_ok_and(|(tag, _)| !matches!(tag.as_str(), "input" | "select" | "textarea" | "dialog"))
        && crate::plan::bindings(plan, &node)
            .all(|b| expr_pure_static(plan, b.expr, allow_local_item))
        && children_static_pure(plan, Some(node_id), node.arm, allow_local_item)
}

pub(crate) const TX_COLD_NAV_MARK: &str = "/*tx.cold.nav*/";

fn needs_boot_url_parse(plan: &Plan) -> bool {
    if crate::url_inputs::first_read(plan, true).is_some() {
        return true;
    }
    let mut codes = crate::regions::codes(plan);
    codes.extend(plan.derives.iter().map(|d| d.body));
    plan.any_instruction(codes, |i| {
        i.op == Opcode::Call
            && matches!(
                Stdlib::from_wire(i.args[0] as u8),
                Some(Stdlib::SearchParam | Stdlib::Fragment)
            )
    })
}

/// True when a `tx_split` publication can defer navigation-only router machinery into
/// `regions/nav-<hash>.js` behind a synchronous `intercept()` shim.
pub(crate) fn defer_nav_eligible(
    plan: &Plan,
    census: &crate::census::Census,
    startup: bool,
) -> bool {
    !plan.facts.route_options.stack_hash
        && !census.development
        && !startup
        && census.embed.is_none()
        && !crate::routes::split::active(plan, census)
        && plan.resources.is_empty()
        // Window commands and reuse messages need the URL codec before the first link.
        && !crate::route_window::enabled(plan)
        && plan.route_guards.is_empty()
        && plan.redirects.is_empty()
        && plan.query_params.is_empty()
        // A link that changes on the page needs the codec to tell whether a route matches it.
        && !crate::routes::opens_unmatched(plan)
        // The scroll boxes of the pages it keeps register with the router as they mount.
        && !route_scroll::enabled(plan)
        // A measured band retries restoration before the first navigation.
        && !matches!(crate::list_window::kept_ports(plan, true), Some((true, _)))
        && !needs_boot_url_parse(plan)
        && !crate::routes::codec::CodecSpec::from_plan(plan).has_typed_params()
        && !plan.routes.iter().any(|r| {
            plan.str(r.pattern).contains(':')
                && (r.parent.is_some() || plan.route_static_pages(r).is_none())
        })
}

/// The cold session owns the key. The deferred router needs the privacy rules after it.
fn split_scope(session: &str) -> Result<(&str, &str), String> {
    session
        .split_once("const scopeKey=")
        .and_then(|(_, scope)| scope.split_once(';'))
        .ok_or_else(|| "defer_nav: expected a complete scopeKey declaration".into())
}

/// Emit the minimal inline cold route-session core (~1.1 KB raw / ~530 B br) that preserves
/// startup history restoration, `routeScope`, `routeTop()`, and cold `routeCommit()` while
/// deferring `routeURL`, `routeMove`, `route-scroll`, and `route-focus` to `regions/nav-<hash>.js`.
pub(crate) fn cold_nav_core(plan: &Plan, full_session: &str) -> Result<String, String> {
    let (scope_key, _) = split_scope(full_session)?;
    let external = crate::routes::external_return(plan).unwrap_or_default();
    // Timers read this binding before navigation loads. The module increments it
    // through the same session context as the router.
    let revision = ",routeRevision=0";
    let revision = pick(full_session.contains(revision), revision);
    let paint = pick(plan.facts.route_blur.get(), "routePaint();");
    let expanded = crate::routes::expanded(plan);
    let tabs_helpers = if expanded {
        let idx_entries: Vec<_> = crate::routes::roots(plan)
            .enumerate()
            .map(|(i, (_, r))| format!("{}:{i}", crate::resource::quote(plan.str(r.name))))
            .collect();
        format!(
            "const routeTabIndex={{{}}};\
const routeTab=(t,k)=>{{const i=routeTabIndex[k];return i!==undefined&&t[i]?.[0]===k?t[i]:t.find(x=>x[0]===k);}};\
function routeShape(v){{return Object.defineProperties(v,{{stack:{{get(){{return routeTab(this.tabs,this.tab)?.[1]||[];}},set(x){{routeTab(this.tabs,this.tab)[1]=x;}},enumerable:true}},0:{{get(){{return this.tab;}}}},1:{{get(){{return this.tabs;}}}},2:{{get(){{return this.next;}}}}}});}}",
            idx_entries.join(",")
        )
    } else {
        String::new()
    };
    let restore_router = choose(expanded, "routeShape(start.router)", "start.router");
    let parameters = plan
        .routes
        .iter()
        .any(|r| plan.str(r.pattern).contains(':'));
    let url_encode = pick(parameters, include_str!("route-url-encode.js").trim());
    Ok(format!(
        "const scopeKey={scope_key};{url_encode}{tabs_helpers}\
const navigation=globalThis.navigation||{{currentEntry:{{key:'0',index:0,getState:()=>history.state}},entries(){{return[this.currentEntry]}},updateCurrentEntry(o){{history.replaceState(o.state,'')}},addEventListener(t,f){{t=='currententrychange'&&addEventListener('popstate',()=>f({{navigationType:'traverse'}}))}},removeEventListener(){{}},traverseTo(){{}}}};\
const historyEntry=()=>navigation.currentEntry;\
let record,writing,published,traversing,publishing=0{revision},navMod,navLoad,routeMove,routeCommitFn;\
let routeHref=r=>{{{external}if(typeof r!='string'||/\\p{{Cc}}/u.test(r)||(r=r.replace(/^ +| +$/g,''),/^[/\\\\]{{2}}|^(?!(?:https?|mailto|tel):)[^/?#\\\\:]*:/i.test(r)))throw Error('Unsafe href');return /^[/\\\\]/.test(r)?r.replace(/^[^?]*/,p=>p.replace(/\\\\/g,'/')):r;}};\
const current=()=>record??=readRecord();\
function readRecord(){{const s=historyEntry().getState();if(!s)return {{}};if(typeof s.scope==='string'&&s.scope.startsWith(scopeKey))return s;const {{scope,router,visitState,focus,focusVisit,focusFrame,scroll,kept,...host}}=s;return host;}}\
const routeAddress=()=>location.pathname+location.search;\
const start=current(),routeScope=start.scope||scopeKey+crypto.randomUUID();\
let nav={TX_COLD_NAV_MARK};\
if(start.router?.stack?.at(-1)?.[2]===routeAddress())nav={restore_router};\
if(start.scope){{const at=historyEntry().index;for(const e of navigation.entries()){{const s=e.index===at?start:e.getState();const next=s?.router?.next;if(s?.scope===routeScope&&next>nav.next)nav.next=next;}}}}\
const routeTop=()=>nav.stack.at(-1);\
function routeCommit(){{if(routeCommitFn)return routeCommitFn();publishing++;try{{if(publishing>1)return;{paint}if(!published){{const old=current(),state={{...old,scope:routeScope,router:nav}};delete state.kept;delete state.visitState;writing=true;try{{navigation.updateCurrentEntry({{state}});if(record===old)record=state;}}finally{{writing=false;}}}}published=nav;}}finally{{publishing--;}}}}"
    ))
}

/// Build the `visit[4]` positional parameter array literal matching `route-session.js`'s
/// `paramNames.map(n => params?.[n] || '')` for one cold document URL.
fn cold_visit_params(plan: &Plan, url: &str, param_names: &[String]) -> String {
    if param_names.is_empty() {
        return "[]".to_owned();
    }
    let matched = plan.route_table().matches(url);
    let values: Vec<&str> = param_names
        .iter()
        .map(|name| {
            matched
                .as_ref()
                .and_then(|m| m.params.get(name).map(String::as_str))
                .unwrap_or("")
        })
        .collect();
    crate::sanitize::escape_inline_script(&serde_json::to_string(&values).unwrap())
}

/// Emit the compile-time-baked initial `nav` expression for a specific cold route document.
pub(crate) fn cold_nav_init(
    plan: &Plan,
    route_name: &str,
    url: &str,
    boot: &mut crate::tx_lazy::Boot,
) -> Result<String, String> {
    let target_idx = plan
        .routes
        .iter()
        .position(|r| plan.str(r.name) == route_name)
        .ok_or_else(|| format!("defer_nav: unknown cold route {route_name}"))?;
    let q = crate::resource::quote;
    let param_names = crate::routes::codec::CodecSpec::from_plan(plan).param_names();
    let empty_params = serde_json::to_string(&vec![""; param_names.len()]).unwrap();
    let target_params = cold_visit_params(plan, url, &param_names);
    let tabs = crate::routes::roots(plan);
    let (first_root, _) = tabs.clone().next().ok_or("defer_nav: missing root route")?;
    let mut chain = vec![target_idx];
    if plan.routes[target_idx].notfound {
        chain.push(first_root);
    } else {
        chain.extend(crate::routes::declared_ancestors(plan, target_idx));
    }
    chain.reverse();
    let root_idx = chain[0];
    let root_name = plan.str(plan.routes[root_idx].name);

    boot.wrapped_shape = crate::routes::expanded(plan);
    let mut visit = |js: &mut String, id: usize, index: usize, root: &str| {
        let row = &plan.routes[index];
        write!(js, "[{id},{},", q(plan.str(row.name))).unwrap();
        let params = if index == target_idx {
            boot.address = js.len();
            js.push_str("routeAddress()");
            &target_params
        } else {
            js.push_str(&q(plan.str(row.pattern)));
            &empty_params
        };
        write!(js, ",{},{params},'']", q(root)).unwrap();
    };
    let mut js = String::new();
    if boot.wrapped_shape {
        // Root visits own the first IDs, before the selected tab's descendants.
        let mut next = tabs.clone().count();
        js.push_str("routeShape({tabs:[");
        for (id, (idx, row)) in tabs.enumerate() {
            js.push_if(id > 0, ",");
            let name = plan.str(row.name);
            write!(js, "[{},[", q(name)).unwrap();
            visit(&mut js, id, idx, name);
            if idx == root_idx {
                for &child in &chain[1..] {
                    js.push(',');
                    visit(&mut js, next, child, name);
                    next += 1;
                }
            }
            js.push_str("]]");
        }
        write!(js, "],tab:{},next:{next}}})", q(root_name)).unwrap();
    } else {
        js.push_str("{stack:[");
        for (id, &idx) in chain.iter().enumerate() {
            js.push_if(id > 0, ",");
            visit(&mut js, id, idx, root_name);
        }
        write!(js, "],next:{}}}", chain.len()).unwrap();
    }
    Ok(js)
}

/// Another link can interrupt the first while its page is still visible. Update the
/// capture only if Back has returned to the source entry. Replacing it or handing
/// the capture to the router disables this listener’s capture for good.
pub(crate) fn leave(event: &str) -> String {
    format!("const key=navigation.currentEntry.key;\
if(r._left===undefined||r._left.key===key)r._left={event}.navigationType==='push'&&{{key,node:document.activeElement}};")
}

/// Emit the tiny inline synchronous `intercept()` + `currententrychange` shim for deferred
/// parallel loading of `regions/nav-<hash>.js` and destination/cold route chunks.
pub(crate) fn cold_nav_intercept(plan: &Plan) -> Result<String, String> {
    let authored = crate::routes::has_navigate_handler(plan);
    let action = pick(
        authored,
        "if(owner){owner._navigateRun({location:raw,stopPropagation(){}});return;}",
    );
    let owner_expr = crate::routes::link_owner(authored);
    let native = crate::routes::NATIVE_LINK;
    let external = crate::routes::external_guard(plan, "a");
    let leave = leave("event");
    let scroll = route_scroll::link_scroll(plan, "url");
    // Only the accepted link owns the turn. A superseded handler can finish while the
    // next link is loading, or after Back has restored the source. When a file is missing, the
    // address is in place already. Assigning it would come back to this listener without end.
    Ok(format!(
        "function routeInput(raw,owner){{traversing='link';try{{{action}turn(()=>{{nav=routeMove('go',nav,raw)}});}}finally{{traversing=false;}}}}\
async function regionRunLink(event,url,a){{{owner_expr}const guess=regionUrlMap[url.pathname],seq=++regionNavSeq;\
try{{const [nm]=await Promise.all([loadNav(),guess?regionLoad(guess):null]);event.signal.throwIfAborted();if(seq===regionNavSeq)await nm.handleLink(event,url,owner,seq);}}\
catch(error){{if(!event.signal.aborted)location.reload();}}}}\
function regionEntryChange(e){{if(navMod)return navMod.onEntryChange(e);if(writing){{writing=false;return;}}record=null;if(e.navigationType!=='traverse')return;\
const seq=++regionNavSeq,guess=regionUrlMap[location.pathname];Promise.all([loadNav(),guess?regionLoad(guess):null]).then(([nm])=>{{if(seq===regionNavSeq&&!hidden)nm.onEntryChange(e);}},()=>{{if(seq===regionNavSeq&&!hidden)location.reload();}});}}\
navigation.addEventListener('navigate',event=>{{if(publishing||!r.isConnected||!event.canIntercept||event.hashChange||event.downloadRequest!==null||!['push','replace'].includes(event.navigationType))return;\
const a=event.sourceElement?.closest('a');if(a?.matches('{native}'))return;\
const url=new URL(event.destination.url);if(url.origin!==location.origin)return;{external}\
{leave}event.intercept({{focusReset:'manual',scroll:{scroll},handler:()=>regionRunLink(event,url,a)}});\
}});\
navigation.addEventListener('currententrychange',regionEntryChange);"
    ))
}

/// Build the raw body of the shared deferred navigation module `regions/nav-<hash>.js` from
/// the canonical `routes::prelude` + `routes::session` output, stripping only declarations
/// already owned by `cold_nav_core` and assigning live router hooks back into the session context.
pub(crate) fn build_nav_module(plan: &Plan) -> Result<String, String> {
    let full = crate::routes::session(
        plan,
        crate::routes::Session {
            deferred_local: no_delivery_routed(plan, false, false),
            ..Default::default()
        },
    )?;
    // Each section ends at the next declaration, which belongs to the next section.
    // Some templates have an alternate spelling. Prefer the first anchor if both exist.
    let mut rest = full.as_str();
    let mut take = |anchors: &[&str], name: &str| {
        let offset = anchors
            .iter()
            .find_map(|a| rest.find(a))
            .ok_or_else(|| format!("nav_module: missing {name}"))?;
        let (part, tail) = rest.split_at(offset);
        rest = tail;
        Ok::<_, String>(part)
    };
    // The codec prelude supplies routeURL, routeRows, urlDecode and urlEncode.
    // Preserve any prefix before scopeKey and keep routeAncestor with routeMove.
    let codec_part =
        crate::routes::prelude(plan, true, false) + take(&["const scopeKey="], "scopeKey")?;
    // In an app with a password, the rules that keep private rows out of history come next.
    let scope_part = take(&["function routeShape(", "const routeTop="], "routeTop")?;
    let (_, private_rules) = split_scope(scope_part)?;
    take(&["function routeMove("], "routeMove")?;
    let move_part =
        take(&["let nav="], "let nav")?.replacen("function routeMove(", "function _routeMove(", 1);

    // Keep native-pop and scroll locals without redeclaring the cold session's bindings.
    let mid_decls = take(&["function writeRecord("], "writeRecord")?;
    let mut local_decls = String::new();
    for (declared, locals) in [
        (
            "const requests=new Map();",
            "let entry,pending;const requests=new Map();",
        ),
        ("foreign,fresh={}", "let foreign,fresh={};"),
    ] {
        local_decls.push_if(mid_decls.contains(declared), locals);
    }

    let write_record_part = take(
        &["const start=current(),", "const routeAddress="],
        "routeAddress",
    )?;
    take(&["function stamp("], "stamp")?;
    let stamp_part = take(
        &["try{const d=routeURL(", "try{\n  const d=routeURL("],
        "boot try",
    )?;
    take(&["function routeFocus("], "routeFocus")?;
    // The tail owns focus, scroll, commit, pop, entrychange and pageshow.
    let mut tail_part = rest.to_owned();
    tail_part.patch("function routeCommit(){", "function _routeCommit(){")?;
    // Remove dead `function routeGates(){forced.clear();}` (no resources on defer_nav).
    tail_part = tail_part.replace("function routeGates(){forced.clear();}", "");
    // Convert `navigation.addEventListener('currententrychange',(...)=>{...});addEventListener('pageshow'`
    // into `const onEntryChange=(...)=>{...};addEventListener('pageshow'`.
    tail_part.patch(
        "navigation.addEventListener('currententrychange',(",
        "const onEntryChange=(",
    )?;
    tail_part.patch(
        "});addEventListener('pageshow'",
        "};addEventListener('pageshow'",
    )?;
    // Use local `_routeMove` inside `onEntryChange` and elsewhere in nav module.
    tail_part = tail_part.replace("routeMove(", "_routeMove(");

    // The cold page saved no router in its own entry. The one it started with finds that visit,
    // also at an address that the codec would write in another way. An interrupted link leaves
    // an entry without a router too, sometimes at the same address. The page's own entry is the
    // first one of this document.
    tail_part.patch(
        "txFrom=current().router,",
        "txFrom=current().router??(txRaw===launch.stack.at(-1)[2]&&navigation.entries().find(e=>e.sameDocument)===historyEntry()?launch:void 0),",
    )?;

    // Adoption skips the children of a kept block. Their markup can omit keys
    // or repeat one site key for several rows. Only the block itself has a row key.
    tail_part.after(
        "for(let key of path||[]){",
        "if(typeof key==='number'){node=node?.children[key];continue;}",
    )?;
    tail_part.push_script(
        "let left=r._left;
        r._left=false;
        if(left){
          left.visit=routeTop()[0];
          left.focus=[];
          function trace(node){
            if(node===r)return;
            const parent=node.parentElement,kept=trace(parent);
            left.focus.push(!kept&&node.dataset.k||[].indexOf.call(parent.children,node));
            return kept||node._row?.keep;
          }
          if(r.contains(left.node))trace(left.node);
          left.node=null;",
    );

    let boxes = route_scroll::scroll_kinds(plan);
    let mut save_scroll = String::new();
    if !boxes.is_empty() {
        // Back can recreate a visit with a new ID. Its frame identifies which key to update.
        let frames = tail_part.contains("routeOwner(n)");
        let node =
            crate::routes::select_template(route_scroll::SCROLL_NODE, "frame-record", frames);
        let nodes = route_scroll::capture_nodes(plan, &boxes, "routeScrollers()", &node, false);
        tail_part +=
            &format!("left.scroll={{visit:left.visit,window:[scrollX,scrollY],nodes:{nodes}}};");
        let save = choose(tail_part.contains("savePaths("), "savePaths", "writeRecord");
        save_scroll = format!("{save}({{scroll:left.scroll}});");
    }
    tail_part.push('}');
    // The first return consumes the capture even if the visit changed. Any focus
    // already on this entry belongs to the document before a reload.
    tail_part.patch(
        "let node=routeNode(record.focus",
        &format!(
            "let node;if(left&&left.key===historyEntry().key){{\
{save_scroll}if(left.visit===routeTop()[0])node=routeNode(left.focus);\
left=null;}}else node=routeNode(record.focus"
        ),
    )?;

    let href_code = crate::routes::href_helper(plan)?.replacen(
        "function routeHref(",
        "function _routeHref(",
        1,
    );

    Ok(format!(
        "(()=>{{const launch=nav;{codec_part}{private_rules}{local_decls}{move_part}{write_record_part}{stamp_part}{tail_part}{href_code}\
routeMove=_routeMove;routeHref=_routeHref;routeCommitFn=_routeCommit;\
return {{async handleLink(event,url,owner,seq){{let destination;try{{destination=routeURL(url.pathname+url.search).url;}}catch(error){{event.preventDefault?.();routeInput(url.pathname+url.search,owner);return;}}const target=routeURL(destination).row.name;await regionLoad(target);event.signal.throwIfAborted();if(seq!==regionNavSeq)return;routeInput(destination,owner);}},onEntryChange}};}})()"
    ))
}

/// Build the JSON literal mapping literal and small static-pages route URLs to route names
/// for 1-RTT parallel chunk discovery inside the inline `navigate` intercept shim.
pub(crate) fn literal_url_map_json(plan: &Plan) -> String {
    let mut map: std::collections::BTreeMap<String, &str> = std::collections::BTreeMap::new();
    for row in &plan.routes {
        if !row.notfound {
            let pat = plan.str(row.pattern);
            let name = plan.str(row.name);
            if !pat.contains(':') {
                map.insert(pat.to_owned(), name);
            } else if let Ok(docs) = crate::static_pages::expand_route_documents(plan, row) {
                if docs.len() <= 32 {
                    for (url, _) in docs {
                        map.insert(url, name);
                    }
                }
            }
        }
    }
    crate::sanitize::escape_inline_script(&serde_json::to_string(&map).unwrap())
}

/// Tree-shake unused top-level fields of folded constant record derives (e.g., `data` tables)
/// strictly for the route selected in `plan.facts.route_arms`.
///
/// Only prunes a folded derive `id` when every reachable bytecode occurrence of `LoadDerive(id)`
/// in the route's active non-folded closure is immediately followed by `Opcode::Field(idx)`.
/// Unused field slots are replaced with `0` so every live field index stays unchanged.
pub(crate) fn prune_constant_record_fields(
    plan: &Plan,
    runner: &exact_core_engine::DevStyleSnapshot,
    folded: &mut BTreeMap<u32, String>,
) {
    if !plan.facts.tx_split || plan.facts.route_arms.is_none() || folded.is_empty() {
        return;
    }
    let mut queue = crate::regions::codes(plan);
    queue.extend(plan.slots.iter().map(|s| s.init));
    active::extend_async_inputs(plan, &mut queue);
    for d in &plan.derives {
        if d.owner.is_none() && crate::derive::validation_candidate(plan, d.body) {
            queue.push(d.body);
        }
    }

    let mut seen_derives = BTreeSet::new();
    let mut used_fields = BTreeMap::<u32, BTreeSet<usize>>::new();
    let mut escaped = BTreeSet::new();
    while let Some(code) = queue.pop() {
        let Ok(ops) = crate::plan::decode(plan, code) else {
            return;
        };
        for (idx, ins) in ops.iter().enumerate() {
            if ins.op != Opcode::LoadDerive {
                continue;
            }
            let did = ins.args[0] as u32;
            if !folded.contains_key(&did) {
                if seen_derives.insert(did) {
                    queue.extend(plan.derives.get(did as usize).map(|d| d.body));
                }
            } else if let Some(next) = ops.get(idx + 1).filter(|op| op.op == Opcode::Field) {
                let field = next.args[0] as usize;
                used_fields.entry(did).or_default().insert(field);
            } else {
                escaped.insert(did);
            }
        }
    }

    use crate::resource::js_value;
    use exact_plan::Value;
    for (did, used) in used_fields {
        if escaped.contains(&did) {
            continue;
        }
        let name = plan.str(plan.derives[did as usize].name);
        let Some(Value::Record(fields)) = runner.derive(name) else {
            continue;
        };
        if used.len() >= fields.len() {
            continue;
        }
        let fields = fields.iter().enumerate().map(|(i, value)| {
            if used.contains(&i) {
                value.clone()
            } else {
                Value::Number(0.0)
            }
        });
        let literal = folded.get_mut(&did).unwrap();
        if let Some(shorter) =
            js_value(&Value::Record(fields.collect())).filter(|s| s.len() < literal.len())
        {
            *literal = shorter;
        }
    }
}

/// True when sibling mutation bodies (request builders, JSON decoders, `then` continuations)
/// can be hoisted out of cold `tx_split` documents into sibling `regions/<hash>.js` chunks
/// while keeping the complete root slot table and stub `mutations[]` rows intact.
fn hoist_mutations_eligible(plan: &Plan, development: bool) -> bool {
    plan.facts.tx_split
        && newest_only_no_resources(plan, development)
        && plan.facts.route_arms.is_some()
        && plan.mutations.len() > 1
}

#[derive(Default)]
struct RouteRequests {
    mutations: BTreeSet<usize>,
    fetches: BTreeSet<usize>,
}

/// Include sends reached transitively through mutation handlers.
fn route_requests(plan: &Plan) -> RouteRequests {
    let mut reached = RouteRequests::default();
    let roots = crate::regions::codes_with_timer_actions(plan);
    active::visit(plan, roots, |ops, pending| {
        for ins in ops.iter().filter(|i| i.op == Opcode::Send) {
            let m = ins.args[0] as usize;
            let name = plan.str(exact_plan::StrId(ins.args[1] as u32));
            if let Some(index) = crate::resource::sources::fetch_index(plan, name) {
                reached.fetches.insert(index);
            }
            if reached.mutations.insert(m) {
                pending.extend(plan.mutation_arms(m).map(|id| plan.action(id).body));
            }
        }
    });
    reached
}

fn request_factory(plan: &Plan, fetch: &exact_plan::FetchesRow) -> Result<String, String> {
    let request = crate::mutation::request(plan, fetch)?;
    Ok(crate::admission::auth::factory(plan, fetch, request))
}

fn mutation_handler(
    plan: &Plan,
    census: &mut crate::census::Census,
    index: usize,
    action: Option<exact_plan::ActionsId>,
) -> String {
    let Some(id) = action else {
        return "null".into();
    };
    let owner = plan.slot(plan.mutations[index].slot).owner;
    let mut scope = crate::expr::Scope::at_arm(plan, owner);
    scope.instances = owner.is_some();
    let body = census.action_expression(plan, id, &scope, &format!("mutation:{index}"));
    let params = match (
        plan.action(id).params.len,
        crate::window_mode::argument(plan),
    ) {
        (0, mode) => mode,
        (_, "") => "p0",
        _ => "p0,mode",
    };
    format!("({params})=>{{{body}}}")
}

pub(crate) const TX_NAV_HANDLER: &str = concat!(
    "async handler(){const seq=++regionNavSeq;try{",
    "await regionLoad(routeURL(destination).row.name);",
    "event.signal.throwIfAborted();if(seq!==regionNavSeq)return;",
    "traversing='link';try{routeInput(destination,owner);}finally{traversing=false;",
);

/// Emit `const sources=[...],resources=[...],mutations=[...` tables, applying
/// sibling-mutation hoisting on eligible cold `tx_split` documents.
/// Returns `true` if any resource uses reply sources.
pub(crate) fn emit_source_tables(
    plan: &Plan,
    development: bool,
    reached: &[u32],
    page: &crate::projection::Page,
    census: &mut crate::census::Census,
    js: &mut String,
    direct: bool,
) -> Result<bool, String> {
    let route = hoist_mutations_eligible(plan, development).then(|| route_requests(plan));
    let mut reply_source = false;
    js.push_str("const sources=[");
    for (index, f) in plan.fetches.iter().enumerate() {
        if route.as_ref().is_some_and(|r| !r.fetches.contains(&index)) {
            js.push_str("null");
        } else if page.request_head.sources.contains(&index) {
            js.push_str(&format!("formatters[{index}]"));
        } else {
            js.push_str(&request_factory(plan, f)?);
        }
        js.push(',');
    }
    js.push_str("],resources=[");
    for (i, row) in plan.resources.iter().enumerate() {
        use crate::resource::sources;
        let mut scalar = false;
        let emitted = if let Some(page) = plan.pagination(exact_plan::ResourcesId(i as u32)) {
            reply_source |= !crate::app_data::esm::resource(plan, row);
            sources::paginated_row(plan, page)?
        } else if sources::platform(plan, row) {
            sources::platform_row(plan, row)?
        } else if crate::world::resource(plan, row) {
            crate::world::resource_row(plan, row)?
        } else if crate::modules::resource(plan, row) {
            reply_source = true;
            crate::modules::local::resource_row(plan, row)?
        } else if crate::app_data::esm::resource(plan, row) {
            crate::app_data::esm::resource_row(plan, row)?
        } else {
            reply_source = true;
            // Issue scalar and page requests in declaration order before item members.
            if sources::keyed(plan) && (plan.resource_pages.is_empty() || !row.each.is_empty()) {
                sources::keyed_row(plan, row)?
            } else {
                scalar = true;
                sources::scalar_row(plan, row, direct)?
            }
        };
        js.push_str(&emitted);
        js.push(',');
        let key = format!("resource {i}");
        if !scalar || !census.drops(&key) {
            census.record(key, "script");
        }
    }
    // Account changes reset every mutation, including on a read-only account page.
    if crate::resource::sources::read_only(plan) && !crate::admission::auth::declared(plan) {
        return Ok(reply_source);
    }
    js.push_str("],mutations=[");
    for (mutation_id, row) in plan.mutations.iter().enumerate() {
        let slot = reached
            .binary_search(&row.slot.0)
            .map_err(|_| "mutation slot")?;
        if route
            .as_ref()
            .is_some_and(|r| !r.mutations.contains(&mutation_id))
        {
            js.push_str(&format!(
                "{{get value(){{return s{slot}}},set value(v){{s{slot}=v}},pending:false,failure:null,active:[],then:null,due:Infinity}},"
            ));
            continue;
        }
        let mut handlers = format!(
            "then:{}",
            mutation_handler(plan, census, mutation_id, row.then)
        );
        if let Some(action) = plan.failure_action(mutation_id) {
            let failed = mutation_handler(plan, census, mutation_id, Some(action));
            handlers.push_str(&format!(",completed:[],failed:{failed}"));
        }
        let dec = crate::resource::decode(plan, row.ty, "v", Some(plan.str(row.name)))?;
        js.push_str(&mutation_row(plan, development, row, slot, &handlers, &dec));
    }
    Ok(reply_source)
}

/// Emit `regionRegisterMutations(srcs, muts);` inside a sibling `regions/<hash>.js` module for
/// every source and mutation reachable from that route.
pub(crate) fn emit_sibling_mutation_registration(
    plan: &Plan,
    census: &mut crate::census::Census,
    common: &BTreeSet<String>,
) -> Result<String, String> {
    if !newest_only_no_resources(plan, false) || plan.mutations.len() <= 1 {
        return Ok(String::new());
    }
    let route = route_requests(plan);
    if route.mutations.is_empty() && route.fetches.is_empty() {
        return Ok(String::new());
    }
    let mut srcs = Vec::new();
    for fi in route.fetches {
        let req_js = request_factory(plan, &plan.fetches[fi])?;
        srcs.push(format!("[{fi},{req_js}]"));
    }
    let mut muts = Vec::new();
    for m in route.mutations {
        let row = &plan.mutations[m];
        let dec = crate::resource::decode(plan, row.ty, "v", Some(plan.str(row.name)))?;
        let then_fn = mutation_handler(plan, census, m, row.then);
        muts.push(format!("[{m},v=>{dec},{then_fn}]"));
    }
    let mut registration = format!(
        "regionRegisterMutations([{}],[{}]);",
        srcs.join(","),
        muts.join(",")
    );
    // A route can open from any document, including one with no mutation handlers.
    for (name, used) in decoders(plan) {
        if used && !common.contains(name) {
            registration.push_str(definition(&format!("function {name}(")));
        }
    }
    Ok(registration)
}

#[cfg(test)]
#[path = "tx_opt_tests.rs"]
mod tests;

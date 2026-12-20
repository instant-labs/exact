//! Pattern documents and their URL projection (LLP 1172.011).
use crate::control_emission::pick;
use crate::events::Template;
use crate::route_scroll::{client, private_paths, scalar_session, scroll_kinds, scroll_session};
use crate::{
    active::events::replace_once,
    census::Census,
    diagnostic::{refusal, STATIC},
    plan::Plan,
    projection::{nodes, props, Page},
};
use serde_json::json;
use std::collections::BTreeSet;
#[path = "route_codec.rs"]
pub(crate) mod codec;
pub(crate) use codec::{emit_guards, prelude_encodes};
#[path = "route_instances.rs"]
mod route_instances;
pub(crate) use route_instances::instances;
#[path = "route_kept.rs"]
mod kept;
pub(crate) use kept::build_note as kept_values_note;
pub(crate) use kept::{opening_address, standalone, InstanceSlots};
#[path = "route_fragments.rs"]
mod fragments;
#[path = "route_moves.rs"]
mod moves;
use crate::sanitize::wrap_fragment_href as fragment_href;
pub(crate) use fragments::fragment_link;
pub(crate) use moves::{moves_router, operations, Operations};
#[path = "route_requests.rs"]
pub(crate) mod requests;
#[path = "route_split.rs"]
pub(crate) mod split;

pub(crate) const NATIVE_LINK: &str = r#"[target]:not([target=""],[target=_self i]),[download]"#;

pub(crate) fn external(plan: &Plan, raw: &str) -> bool {
    contract_types::routes::external_link(&plan.facts.route_options.external_paths, raw)
        || contract_types::routes::external_exact_match(
            &plan.facts.route_options.external_exact,
            raw,
        )
}

pub(crate) fn local_target<'a>(plan: &Plan, href: Option<&'a str>) -> Option<&'a str> {
    let raw = href?;
    (raw.starts_with('/') && !raw.starts_with("//") && !external(plan, raw))
        .then(|| raw.split('#').next().unwrap())
}

/// The prefix and exact tables contain only root-relative unreserved segments.
/// Compare the authored href before either host formats a local URL.
pub(crate) fn external_test(paths: &[String], exact: &[String]) -> Option<String> {
    let pred = match (paths.is_empty(), exact.is_empty()) {
        (true, true) => return None,
        (false, true) => format!("{}.some(x=>p===x||p.startsWith(x+'/'))", json!(paths)),
        (true, false) => format!("{}.includes(p)", json!(exact)),
        (false, false) => format!(
            "({}.includes(p)||{}.some(x=>p===x||p.startsWith(x+'/')))",
            json!(exact),
            json!(paths)
        ),
    };
    Some(format!(
        r#"(s=>{{const p=s.split(/[?#]/,1)[0];return !/[\\%\x00-\x20\x7f]|\/\.\.?(?:\/|$)/.test(p)&&{pred}}})"#
    ))
}

fn external_anchor(plan: &Plan, anchor: &str) -> Option<String> {
    external_test(
        &plan.facts.route_options.external_paths,
        &plan.facts.route_options.external_exact,
    )
    .map(|test| format!("(a=>a?.origin===location.origin&&a.dataset.exactLocal!=='1'&&{test}(a.getAttribute('href')||''))({anchor})"))
}

pub(crate) fn external_guard(plan: &Plan, anchor: &str) -> String {
    external_anchor(plan, anchor).map_or_else(String::new, |test| format!("if({test})return;"))
}

pub(crate) fn plain_link(plan: &Plan) -> String {
    let local = external_anchor(plan, "e.target?.closest?.('a')")
        .map_or(String::new(), |test| format!("&&!{test}"));
    format!("!e.button&&!e.metaKey&&!e.ctrlKey&&!e.shiftKey&&!e.altKey&&e.target?.closest('a[href]:not({NATIVE_LINK})')?.origin===location.origin{local}")
}

pub(crate) fn dev_link_press(plan: &Plan) -> String {
    let guard =
        external_anchor(plan, "e.target?.closest?.('a')").map(|test| format!("if(!{test})"));
    guard.unwrap_or_default() + "e.preventDefault();"
}

pub(crate) fn link_owner(authored: bool) -> &'static str {
    if authored {
        "const owner=a?.closest('[data-route-navigate]')??r.querySelector('[data-route-navigate]');"
    } else {
        "let owner;"
    }
}

pub(crate) fn has_navigate_handler(plan: &Plan) -> bool {
    *plan.facts.view.has_navigate_handler.get_or_init(|| {
        plan.handlers.iter().any(|h| {
            #[cfg(test)]
            crate::census::record_visit(&plan.facts.publication_work.route_handler_visits);
            h.event == exact_plan::EventKind::Navigate
        })
    })
}

fn has_href(plan: &Plan) -> bool {
    *plan.facts.view.has_href.get_or_init(|| {
        plan.bindings.iter().any(|b| {
            #[cfg(test)]
            crate::census::record_visit(&plan.facts.publication_work.route_binding_visits);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel_style::PropId::Href as u16
        })
    })
}

pub(crate) fn input(plan: &Plan) -> bool {
    plan.router.is_some()
        && *plan
            .facts
            .view
            .route_input
            .get_or_init(|| has_navigate_handler(plan) || has_href(plan))
}
#[path = "route_locations.rs"]
mod locations;
use locations::location_table;
pub(crate) use locations::{location_params, location_rows, CheckedLocations, LocationLookup};

pub(crate) fn address(plan: &Plan, raw: &str) -> Result<String, String> {
    if plan.route_params.is_empty()
        && plan.redirects.is_empty()
        && (plan.facts.route_options.reserve_literals || !plan.routes.iter().any(|r| r.tab))
    {
        location_table(plan, |table| match table.open(raw) {
            Ok(value) => table.url(&value).map_err(|e| e.to_string()),
            Err(error)
                if error.reason == exact_location::Reason::UnknownRoute
                    && plan.routes.iter().any(|r| r.notfound) =>
            {
                table.unmatched_url(raw).map_err(|e| e.to_string())
            }
            Err(error) => Err(error.to_string()),
        })
    } else {
        exact_core_route::canonical_url(plan, Some(raw)).map_err(|e| e.to_string())
    }
}

pub(crate) fn hint_routes(
    plan: &Plan,
    addresses: BTreeSet<String>,
) -> Result<BTreeSet<String>, String> {
    let fallback = plan
        .routes
        .iter()
        .find(|r| r.notfound)
        .map(|r| plan.str(r.name));
    location_table(plan, |table| {
        Ok(table.match_route_names(&addresses, fallback))
    })
}

pub(crate) fn is_scheme_relative(trimmed: &str) -> bool {
    matches!(trimmed.as_bytes(), [b'/' | b'\\', b'/' | b'\\', ..])
}

pub(crate) fn href(plan: &Plan, raw: &str) -> Result<String, String> {
    if external(plan, raw) {
        return Ok(raw.into());
    }
    let (base, fragment) = raw.split_at(raw.find('#').unwrap_or(raw.len()));
    let base = base.trim_matches(' ');
    if is_scheme_relative(base) {
        return Err("Unsafe href".into());
    }
    let base = if base.is_empty()
        || base
            .find([':', '/', '\\', '?'])
            .is_some_and(|c| c > 0 && base.as_bytes()[c] == b':')
    {
        base.to_owned()
    } else if plan.router.is_some() && base.starts_with(['/', '\\']) {
        let (path, query) = base.split_at(base.find('?').unwrap_or(base.len()));
        address(plan, &(path.replace('\\', "/") + query))?
    } else {
        exact_location::url::canonical(base)
    };
    Ok(base + fragment)
}

pub(crate) fn href_helper(plan: &Plan) -> Result<String, String> {
    let mut source = crate::sanitize::route_href_runtime_js(&[]);
    if plan.facts.fragment_href.get() {
        source = fragment_href(&source)?;
    }
    if let Some(guard) = external_return(plan) {
        let start = "function routeHref(r){";
        source.patch(start, &format!("{start}{guard}"))?;
    }
    Ok(source)
}

pub(crate) fn external_return(plan: &Plan) -> Option<String> {
    external_test(
        &plan.facts.route_options.external_paths,
        &plan.facts.route_options.external_exact,
    )
    .map(|test| format!(r"if(typeof r==='string'&&!/\p{{Cc}}/u.test(r)&&{test}(r))return r;"))
}

fn navigation_helpers(
    plan: &Plan,
    scroll: bool,
    deferred: bool,
    startup: bool,
    fragments: bool,
    literal_regions: bool,
) -> Result<String, String> {
    let authored = has_navigate_handler(plan);
    let mode = if scroll { "scroll:'manual'," } else { "" };
    // A departing field can defer the turn beyond the intercept handler.
    let reset = pick(
        scroll && !plan.facts.blur_redirects(),
        "routeScrollRestore(false);",
    );
    let stack_hash = plan.facts.route_options.stack_hash;
    let hash = |include| if include { "+url.hash" } else { "" };
    let mut external = external_guard(plan, "a");
    // A sign-out link can dispatch navigate after click() returns.
    external.push_if(
        plan.fetch_named("exactSignOut").is_some(),
        "if(a?.exactSignOut)return;",
    );
    let mut js = checked_route_hooks(
        include_str!("route-links.js").into(),
        &[
            ("/*startup*/", if startup { "adoption||" } else { "" }),
            ("/*native-link*/", NATIVE_LINK),
            ("/*external*/", &external),
            ("/*raw-hash*/", hash(fragments || stack_hash)),
            ("/*stack-hash*/", hash(stack_hash)),
            (
                "/*fragment*/\n",
                pick(fragments, "  if(a&&r.contains(a)&&event.cancelable&&windowRepeatFragment(event.destination.url)){event.preventDefault();return true;}\n"),
            ),
            (
                "/*listener*/",
                if deferred {
                    "const regionLink=event=>{if(regionState.native)return true;"
                } else {
                    "navigation.addEventListener('navigate',event=>{"
                },
            ),
            (
                "/*action*/",
                if authored && crate::active::events::hover(plan) {
                    "if(owner){if(!owner._retired)owner._navigateRun({location:raw,stopPropagation(){}});return;}"
                } else {
                    pick(authored, "if(owner){owner._navigateRun({location:raw,stopPropagation(){}});return;}")
                },
            ),
            ("/*owner*/", link_owner(authored)),
        ],
    )?;
    if plan.facts.route_href.get() || (plan.facts.tx_split && has_href(plan)) {
        js = href_helper(plan)? + &js;
    }
    let prepare = deferred && crate::regions::redirects(plan);
    js.push_if(
        literal_regions,
        "const name=routeURL(destination).row.name;",
    );
    js.push_if(deferred, "routeCapture();");
    // Interception commits a new entry before the handler runs. Let an
    // authored return to an ancestor pop its original entry and restore focus.
    if !deferred
        && authored
        && plan.facts.route_options.client_shell
        && plan.route_guards.is_empty()
    {
        js.push_str(concat!(
            "if(event.cancelable&&a&&owner&&r.contains(a)&&",
            "nav.stack.slice(0,-1).some(e=>e[2]===destination)){",
            "event.preventDefault();queueMicrotask(()=>routeInput(destination,owner));return;}"
        ));
    }
    js.push_str("  event.intercept({focusReset:'manual',");
    js.push_str(mode);
    if deferred {
        // A field edit can finish while the module loads. Only the link's
        // own turn can claim the arrival and release it before dialog focus.
        let link = "traversing='link';";
        let (start, ready) = if plan.facts.blur_redirects() || prepare {
            ("", link)
        } else {
            (link, "")
        };
        js.push_str("async handler(){");
        js.push_str(start);
        js.push_str("try{");
        let apply = if literal_regions {
            js.push_str("const factory=await regionLoad(name,event.signal);");
            "regionPrepareView(name,factory,destination)();"
        } else {
            js.push_str("await regionLoad(routeURL(destination).row.name);");
            if prepare {
                js.push_str("const draft=await regionPrepare(destination,owner,event.signal);");
                "turn(draft.apply);"
            } else {
                "routeInput(destination,owner);"
            }
        };
        js.push_str("event.signal.throwIfAborted();");
        js.push_str(ready);
        js.push_str(apply);
        js.push_str("}catch(error){regionFallback(event,error);}finally{traversing=false;}");
        js.push_str(reset);
        js.push_str("}});\n");
    } else if plan.facts.tx_split {
        js.push_str(crate::tx_opt::TX_NAV_HANDLER);
        js.push_str(reset);
        js.push_str("}}});\n");
    } else {
        js.push_str("handler(){traversing='link';try{routeInput(destination,owner);}finally{traversing=false;");
        js.push_str(reset);
        js.push_str("}}});\n");
    }
    if deferred {
        js.push_str("return true;};\nregionListen(navigation,'navigate',event=>{if(!regionLink(event))routeCapture();});\n");
    } else {
        js.push_str("});\n");
    }
    Ok(js)
}
pub(crate) fn has_pattern_shell(plan: &Plan) -> bool {
    plan.routes.iter().any(|r| {
        plan.str(r.pattern).contains(':') && !crate::static_pages::is_static_pages_route(plan, r)
    })
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.router.is_some()
        && (has_navigate_handler(plan)
            || expanded(plan) && crate::route_scroll::client(plan)
            || (split::selected(plan) || crate::route_window::enabled(plan))
                && !plan.handlers.is_empty()
            || crate::admission::live(plan)
            || crate::window_mode::enabled(plan)
            || has_pattern_shell(plan)
            || !plan.query_params.is_empty()
            || crate::url_inputs::needed(plan)
            || scalar_session(plan)
            || crate::static_pages::is_scalar_session(plan))
}
type DocumentResult =
    Result<(Vec<(String, String)>, Vec<u8>, BTreeSet<String>), Box<exact_diag::Diagnostic>>;

fn notfound_refusal() -> Box<exact_diag::Diagnostic> {
    refusal(
        STATIC,
        "Authored notfound route needs build-time rendering",
        "Declare notfound with render=build and a static view",
    )
    .into()
}

pub(crate) fn literal_documents(
    plan: &crate::plan::Plan,
) -> Result<Vec<(String, String)>, Box<exact_diag::Diagnostic>> {
    if plan.routes.is_empty() {
        return Ok(vec![("/".into(), "index.html".into())]);
    }
    let mut routes = Vec::new();
    for route in &plan.routes {
        let url = plan.str(route.pattern);
        let build =
            route.render == exact_plan::RenderPolicy::Build && plan.str(route.pages).is_empty();
        if route.notfound {
            if !build {
                return Err(notfound_refusal());
            }
            let mut missing = "/__exact_notfound".to_string();
            while plan
                .routes
                .iter()
                .any(|r| !r.notfound && plan.str(r.pattern) == missing)
            {
                missing.push('_');
            }
            if routes.iter().any(|(_, file)| file == "404.html") {
                return Err(refusal(
                    crate::diagnostic::INPUT,
                    "The notfound route repeats an output",
                    "Declare one notfound route",
                )
                .into());
            }
            routes.push((missing, "404.html".into()));
            continue;
        }
        if crate::static_pages::is_static_pages_route(plan, route) {
            crate::static_pages::push_static_documents(plan, route, &mut routes, None)?;
            continue;
        }
        let segment = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        };
        if !build || !url.starts_with('/') || url != "/" && !url[1..].split('/').all(segment) {
            return Err(refusal(
                STATIC,
                format!("Route {url} needs request-time route enumeration"),
                "Declare a literal path with render=build",
            )
            .into());
        }
        let file = if url == "/" {
            "index.html".into()
        } else {
            format!("{}/index.html", url.trim_matches('/'))
        };
        if routes.iter().any(|(_, f)| *f == file) {
            return Err(refusal(
                crate::diagnostic::INPUT,
                format!("Route {url} repeats an output"),
                "Give each route a unique path",
            )
            .into());
        }
        routes.push((url.to_string(), file));
    }
    Ok(routes)
}

pub(crate) fn documents(plan: &Plan, exact_paths: bool) -> DocumentResult {
    let shell = plan.facts.route_options.client_shell;
    if shell
        && (exact_paths
            || !stateful(plan)
            || !plan.routes.iter().any(|r| plan.str(r.pattern) == "/")
            || plan
                .routes
                .iter()
                .any(|r| r.render != exact_plan::RenderPolicy::Client))
    {
        return Err(refusal(STATIC, "Cannot publish a single client shell",
            "Use a stateful router at /, client-rendered routes and a pattern-capable host, or remove web_routes.client_shell").into());
    }
    let mut documents = vec![];
    let mut rows = vec![];
    let mut shells = BTreeSet::new();
    for (i, r) in plan.routes.iter().enumerate() {
        let pattern = plan.str(r.pattern);
        if crate::static_pages::is_static_pages_route(plan, r) {
            crate::static_pages::push_static_documents(plan, r, &mut documents, Some(&mut rows))?;
            continue;
        }
        if !plan.str(r.pages).is_empty() {
            return Err(crate::static_pages::refuse_external_pages(
                pattern,
                "needs page enumeration",
                "Use a pure compile-time `pages=` expression or one shell document per route pattern",
            ));
        }
        if shell {
            if r.notfound {
                rows.push(json!({"notfound":true,"document":"index.html","status":404}));
            } else {
                rows.push(json!({"pattern":pattern,"document":"index.html"}));
            }
            continue;
        }
        if r.notfound {
            if r.render != exact_plan::RenderPolicy::Build && !joined(plan) {
                return Err(notfound_refusal());
            }
            let depth = plan
                .routes
                .iter()
                .map(|r| plan.str(r.pattern).split('/').count())
                .max()
                .unwrap();
            documents.push(("/__exact_notfound".repeat(depth + 1), "404.html".into()));
            continue;
        }
        let parameter = codec::parameterized(pattern);
        if exact_paths && parameter {
            return Err(refusal(
                STATIC,
                format!("Route {pattern} needs a pattern-capable host"),
                "Deploy this publication to a host that reads routes.json",
            )
            .into());
        }
        let document = if parameter {
            let file = format!("routes/{i}.html");
            shells.insert(file.clone());
            file
        } else if pattern == "/" {
            "index.html".into()
        } else {
            format!("{}/index.html", pattern.trim_matches('/'))
        };
        let sample = pattern
            .split('/')
            .map(|s| s.strip_prefix(':').map_or(s, |_| "__exact_param"))
            .collect::<Vec<_>>()
            .join("/");
        if !parameter && pattern != "/" {
            rows.push(crate::static_pages::literal_escape_redirect_row(
                pattern, &document,
            ));
        }
        documents.push((sample, document.clone()));
        rows.push(json!({"pattern":pattern,"document":document}));
    }
    for rd in &plan.redirects {
        if let Some(target) = plan.routes.get(rd.to_route.0 as usize) {
            let param_map = plan.str(rd.param_map);
            let mut row = json!({
                "pattern": plan.str(rd.from_pattern),
                "redirect": plan.str(target.pattern),
                "status": rd.status,
            });
            if !param_map.is_empty() {
                row["param_map"] = json!(param_map);
            }
            rows.push(row);
        }
    }
    if shell {
        documents.push(("/".into(), "index.html".into()));
        shells.insert("index.html".into());
    }
    Ok((documents, serde_json::to_vec(&rows).unwrap(), shells))
}
pub(crate) fn pane_attr(plan: &Plan, site: usize, covered: &str) -> String {
    if crate::projection::props::has_prop(plan, site, exact_kernel_style::PropId::Inert) {
        format!("'data-route-pane':({covered}?'':'0')")
    } else {
        "'data-route-pane':''".into()
    }
}
pub(crate) fn prelude(plan: &Plan, covered_in_head: bool, split: bool) -> String {
    crate::output::covering_script_if(plan, joined(plan) && !covered_in_head && !split)
        + &url_prelude(plan)
}

#[cfg(test)]
#[path = "../tests/support/route_walk.rs"]
mod route_walk;

pub(crate) fn url_prelude(plan: &Plan) -> String {
    emit_url_prelude(plan, || {
        // The selected route can change which window commands are reachable.
        let windows = crate::route_window::enabled(plan);
        plan.facts.view.url_prelude[usize::from(windows)]
            .get_or_init(|| {
                #[cfg(test)]
                crate::census::record_visit(&plan.facts.publication_work.codec_builds);
                codec::emit_for_plan(plan)
            })
            .clone()
    })
}

fn emit_url_prelude(_plan: &Plan, write: impl FnOnce() -> String) -> String {
    let source = write();
    #[cfg(test)]
    _plan.facts.publication_work.record_url_write(&source);
    source
}

const ROUTE_ENCODER: &str = include_str!("route-url-encode.js");

pub(crate) fn encoder(plan: &Plan, encodes: bool) -> &'static str {
    if plan.facts.route_encode.get() && !encodes {
        ROUTE_ENCODER.trim_end()
    } else {
        ""
    }
}
/// Whether a document's URL can differ from the one the build settled: a pattern with a parameter,
/// the not-found page, a declared query or a location read. Any other stateless document ships no script.
pub(crate) fn varies(plan: &Plan, sample: &str) -> bool {
    stateful(plan)
        || sample.contains("__exact_")
        || !plan.query_params.is_empty()
        || crate::url_inputs::needed(plan)
}
pub(crate) fn stateful(plan: &Plan) -> bool {
    !plan.resource_pages.is_empty()
        || (input(plan) && enabled(plan) || crate::resource::sources::platforms(plan))
        || scalar_session(plan)
        || crate::static_pages::is_scalar_session(plan)
        || crate::admission::live(plan)
        || joined(plan)
        || crate::drawing::Drawings::any_surface(plan)
        || crate::window_mode::enabled(plan)
        || crate::app_data::esm::enabled(plan)
        || enabled(plan) && operations(plan).depth && operations(plan).needs_stack
        || (plan.router.is_some()
            && !expanded(plan)
            && !plan.resources.is_empty()
            && plan.mutations.is_empty()
            && !plan.query_params.is_empty())
        || (!plan.handlers.is_empty()
            && !plan.resources.is_empty()
            && !plan.mutations.is_empty()
            && plan.resources.iter().all(|r| {
                matches!(
                    plan.type_(r.ty).kind,
                    exact_plan::TypeKind::Record | exact_plan::TypeKind::List
                )
            }))
}
pub(crate) fn admit(plan: &Plan) -> Result<(), Box<exact_diag::Diagnostic>> {
    if plan.resource_pages.is_empty()
        && scalar_session(plan)
        && plan.handlers.iter().any(|h| {
            exact_plan::bytecode::instructions(plan.code(plan.action(h.action).body))
                .any(|i| i.is_ok_and(|i| i.op == exact_plan::Opcode::Refresh))
        })
    {
        return Err(refusal(
            STATIC,
            "Unsupported pair: resource refresh + scalar routes. Scalar routed refresh needs transactional action lowering",
            "Use a mutation refresh or add transactional scalar route actions",
        )
        .into());
    }
    if !stateful(plan)
        && (!plan.resources.is_empty()
            || !plan.mutations.is_empty()
            || !plan.handlers.is_empty()
            || plan.slots.len() != 1)
    {
        return Err(refusal(
            STATIC,
            "Routed state needs visit-owned history and retirement lowering",
            "Add an action handler or mark the root route `tab` for multi-screen push stacks",
        )
        .into());
    }
    if first_root(plan).is_none() {
        return Err(refusal(
            STATIC,
            "URL shells need a route root",
            "Declare a literal tab root",
        )
        .into());
    }
    Ok(())
}
/// The plan a routed release writes its rows from, and the handlers it lowered. Input is
/// installed by the DOM node; the event wrapper supplies its scalar.
pub(crate) fn lowered_inputs(plan: &Plan, development: bool) -> BTreeSet<usize> {
    let mut route_inputs = BTreeSet::new();
    if !development && expanded(plan) && plan.mutations.is_empty() {
        let cold_handlers = plan.facts.cold_region.as_ref().map(|_| {
            plan.nodes
                .iter()
                .filter(|node| crate::regions::included(plan, node.parent, node.arm))
                .flat_map(|node| node.handlers.iter().map(|id| id.0 as usize))
                .collect::<BTreeSet<_>>()
        });
        let ordinary = crate::control::admission::outside(plan);
        let mut excluded = std::collections::HashSet::new();
        for n in plan.nodes.iter() {
            if n.handlers.len > 1
                || !ordinary && n.node_type == exact_kernel_style::NodeType::Control as u8
            {
                for h in n.handlers.iter() {
                    excluded.insert(h.0 as usize);
                }
            }
        }
        for (i, h) in plan.handlers.iter().enumerate() {
            if h.event == exact_plan::EventKind::Input
                && cold_handlers.as_ref().is_none_or(|ids| ids.contains(&i))
                && !excluded.contains(&i)
            {
                route_inputs.insert(i);
            }
        }
    }
    route_inputs
}
const ROUTE_ANCESTOR: &str = include_str!("route-ancestor.js");
pub(crate) fn script(plan: &Plan, page: &mut Page, census: &mut Census) -> Result<(), String> {
    if !census.development {
        admit(plan).map_err(|d| d.message.clone())?;
    }
    if census.development || stateful(plan) {
        let mut selected = plan.selection();
        selected.facts.route_inputs = lowered_inputs(plan, census.development);
        #[cfg(test)]
        census.observe_routes(&mut selected);
        crate::control::admission::hand(plan, &selected);
        if scalar_session(plan)
            || crate::static_pages::is_scalar_session(plan)
            || requests::has_refresh(plan)
        {
            selected.facts.transactional.get_or_init(|| true);
        }
        plan.facts
            .copy_to_selection(&mut selected.facts, census.development);
        crate::mutation::script(&selected, page, census, census.development, Some(plan))?;
        page.route_href |= selected.facts.route_href.get();
        let mut script = std::mem::take(&mut page.activation);
        if !census.refusals.is_empty() {
            page.shape_data.clear();
            return Ok(());
        }
        if split::has_route_modal(&selected) {
            let end = "})();</script>";
            if let Some(body) = script.strip_suffix(end) {
                page.boot.extend_tail(split::MODAL_ESCAPE_JS.len());
                script = format!("{body}{}{end}", split::MODAL_ESCAPE_JS);
            }
        }
        if input(plan) && plan.facts.cold_region.is_none() {
            let end = "})();</script>";
            let body = script.strip_suffix(end).ok_or("route script wrapper")?;
            let scroll = !scroll_kinds(plan).is_empty();
            let fragments = census.list_windows.fragments;
            let helpers = if page.boot.nav.is_some() {
                crate::tx_opt::cold_nav_intercept(&selected)?
            } else {
                navigation_helpers(
                    &selected,
                    scroll,
                    false,
                    page.boot.startup.is_some(),
                    fragments,
                    false,
                )?
            };
            if census.split_regions {
                let deferred = navigation_helpers(
                    &selected,
                    scroll,
                    true,
                    false,
                    fragments,
                    census.literal_regions,
                )?;
                page.region_edits
                    .push(crate::regions::Edit::at(body.len(), &helpers, deferred));
            }
            page.boot.links = helpers.len();
            page.boot.extend_tail(helpers.len());
            script = format!("{body}{helpers}{end}");
        }
        page.activation = script;
        return Ok(());
    }
    let mut js = format!(
        "{}const r=document.currentScript.parentElement;{}",
        crate::expr::SCRIPT_START,
        prelude(plan, page.covered, split::active(plan, census),)
    );
    let reads_depth = operations(plan).depth;
    js.push_str("let nav;const routeTop=()=>nav;try{const d=routeURL(location.pathname+location.search,true);let depth=0,row=d.row;");
    if reads_depth && plan.facts.route_options.reserve_literals {
        js.push_str(ROUTE_ANCESTOR);
        js.push_str("while(row.parent!==null){row=routeRows[row.parent];if(routeAncestor(row,d.params))depth++;}");
    } else {
        js.push_str("while(row.parent!==null){depth++;row=routeRows[row.parent];}");
    }
    js.push_str("nav=[d.row.notfound?1:depth,d.row.name,d.url,routeRows.find(r=>!r.notfound&&r.parent===null).name,paramNames.map(n=>d.params[n]),location.hash.slice(1)];");
    js.push_if(
        reads_depth,
        "var visitCount=d.row.notfound||d.ctx?2:depth+1;",
    );
    js.push_str("if(location.pathname+location.search!==d.url)history.replaceState(history.state,'',d.url+location.hash);}catch(refusal){r.textContent=JSON.stringify(refusal);return;}const k='';");
    if expanded(plan) {
        js=js.replace("let nav;", "const roots=routeRows.filter(r=>!r.notfound&&r.parent===null);let nav;")
            .replace("d.row.notfound?1:depth", "d.row.notfound?roots.length:depth?roots.length+depth-1:roots.findIndex(r=>r.name===row.name)")
            .replace("routeRows.find(r=>!r.notfound&&r.parent===null).name", "(row.notfound?roots[0]:row).name");
    }
    let helper = if plan
        .regions
        .iter()
        .any(|r| r.kind == exact_plan::RegionKind::Each)
    {
        "function each("
    } else {
        "function patch("
    };
    let template = crate::resource::runtime(false, false, true);
    let runtime = template
        .split_once(helper)
        .unwrap()
        .1
        .split_once("r.exact=")
        .unwrap()
        .0;
    let runtime = format!("{helper}{runtime}").replace("node.onclick=row.press||null;", "");
    let runtime = crate::head::simple_patch(plan, &runtime, census)?;
    let mut runtime = crate::resource::each_runtime(plan, &runtime, false)?;
    let view = crate::resource::children(plan, None, None, census)?;
    crate::projection::nodes::specialize(plan, page, &mut runtime)?;
    js.push_str(&runtime);
    crate::list_maximum::route_helpers(plan, &mut js);
    if plan.facts.route_href.get() {
        js.push_str(&href_helper(plan)?);
    }
    if crate::route_window::enabled(plan) {
        js.push_str(&crate::route_window::runtime(plan, census, false));
    }
    js.push_str("const view=()=>");
    js.push_str(&view);
    js.push_str(";patch(r,view());addEventListener('hashchange',()=>{nav[5]=location.hash.slice(1);patch(r,view());});})();</script>");
    page.activation = crate::expr::script(plan, js, false, prelude_encodes(plan), census)?;
    Ok(())
}
// Match exact_location::search_param_url, including form encoding and first match.
fn query_param(entry: &str, name: &str) -> String {
    format!("((u,k)=>new URLSearchParams(u.split('#',1)[0].replace(/^[^?]*/,'')).get(k)??'')({entry}[2],{name})")
}

pub(crate) fn call(
    plan: &Plan,
    f: exact_plan::Stdlib,
    stack: &mut Vec<String>,
) -> Result<String, String> {
    use exact_plan::Stdlib::*;
    let pop = |s: &mut Vec<String>| s.pop().ok_or("route argument".to_string());
    Ok(match f {
        EncodeRouteSegment => {
            plan.facts.route_encode.set(true);
            format!("((v)=>{{if(!v||v==='.'||v==='..'||/[\\/\\\\\\0]/.test(v))throw Error('PathParameter: Use a path segment without separators or NUL');return urlEncode(v)}})({})",pop(stack)?)
        }
        Select => {
            let name = pop(stack)?;
            let nav = pop(stack)?;
            format!("routeMove('select',{nav},{name})")
        }
        Back => format!("routeMove('back',{},'')", pop(stack)?),
        Stack => format!("{}.stack", pop(stack)?),
        Depth | Top => {
            let router = pop(stack)?;
            match f {
                Depth if !plan.facts.development && !stateful(plan) => "visitCount".into(),
                Depth => format!("{router}.stack.length"),
                _ if router == "nav" => "routeTop()".into(),
                _ => format!("{router}.stack.at(-1)"),
            }
        }
        SearchParam => {
            let name = pop(stack)?;
            let entry = pop(stack)?;
            query_param(&entry, &name)
        }
        Push | Replace | Go | Open | Reset => {
            let url = pop(stack)?;
            let nav = pop(stack)?;
            let verb = match f {
                Push => "push",
                Replace => "replace",
                Go => "go",
                Reset => "reset",
                _ => "open",
            };
            format!(r#"routeMove("{verb}", {nav}, {url})"#)
        }
        Fragment => format!("{}[5]", pop(stack)?),
        _ => return Err(format!("route {f:?} standard function")),
    })
}

pub(crate) fn joined(plan: &Plan) -> bool {
    *plan.facts.joined.get_or_init(|| joined_fact(plan))
}
fn joined_fact(plan: &Plan) -> bool {
    if plan.handlers.is_empty() {
        return false;
    }
    let retained = plan.slots.len() > 1
        || !plan.mutations.is_empty()
        || crate::route_scroll::back_or_select(plan);
    expanded(plan) && client(plan) && retained
        || split::selected(plan)
        || crate::route_window::enabled(plan)
        || plan.resources.len() == 2
            && plan.mutations.len() == 1
            && [exact_plan::TypeKind::List, exact_plan::TypeKind::Record]
                .into_iter()
                .all(|kind| {
                    plan.resources
                        .iter()
                        .filter(|r| plan.type_(r.ty).kind == kind)
                        .count()
                        == 1
                })
}

/// A visit frame and several roots are linked only by plans that use them.
pub(crate) fn expanded(plan: &Plan) -> bool {
    plan.slots.iter().any(|s| s.owner.is_some())
        || multiple_roots(plan)
        || crate::route_scroll::back_or_select(plan)
}
fn first_root(plan: &Plan) -> Option<usize> {
    let root = plan.routes.iter().position(|r| r.tab).unwrap_or(0);
    plan.routes.get(root).filter(|r| !r.notfound).map(|_| root)
}
pub(crate) fn multiple_roots(plan: &Plan) -> bool {
    let routes = plan.routes.iter();
    let mut roots = routes.filter(|r| !r.notfound && r.parent.is_none());
    roots.nth(1).is_some()
}
pub(crate) fn select_template(mut rest: &str, choice: &str, selected: bool) -> String {
    let start = format!("/*{choice}{{*/");
    let end = format!("/*}}{choice}*/");
    let mut out = String::with_capacity(rest.len());
    // contains can rule out the long suffix after the last marker with a vectorized search.
    while rest.contains(&start) {
        let (head, tail) = rest.split_once(&start).unwrap();
        out.push_str(head);
        let (yes, tail) = tail.split_once("/*}else{*/").expect("route alternative");
        let (no, tail) = tail.split_once(&end).expect("route alternative end");
        out.push_str(if selected { yes } else { no });
        rest = tail;
    }
    out + rest
}

// These hooks apply to the fixed focus template before authored code enters.
const HEADING_CHILD: &str = "const heading=routeHeading(child,within);if(heading)return heading;";
const PLAIN_HEADING: &[(&str, &str)] = &[
    ("function routeHeading(node=r,within=false)", "function routeHeading(node)"),
    (
        "node.inert||node.hidden)return;within||=!!node.getAttribute('data-route-frame');if(within&&(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading'))",
        "node.hidden||node.inert)return;if(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading')",
    ),
    ("routeHeading()||routeHeading(r,true)", "routeHeading(r)"),
];

// A top-level destination opens above the first tab, implicit when none is declared.
fn stack_parent(plan: &Plan) -> impl Fn(&exact_plan::RoutesRow) -> Option<u32> {
    let root = first_root(plan).map(|i| (plan.routes[i].name, i as u32));
    move |r| {
        let implicit = root.filter(|&(name, _)| !r.tab && !r.notfound && r.name != name);
        r.parent.map(|p| p.0).or(implicit.map(|(_, i)| i))
    }
}

fn record_key(plan: &Plan) -> serde_json::Value {
    #[cfg(test)]
    crate::census::record_visit(&plan.facts.publication_work.scope_key_builds);
    use exact_plan::RoutesRow;
    let text = |id| plan.str(id);
    let parent = stack_parent(plan);
    let row = |r: &RoutesRow| (text(r.name), text(r.pattern), parent(r), r.tab, r.notfound);
    let routes: Vec<_> = plan.routes.iter().map(row).collect();
    let query: Vec<_> = plan.query_params.iter().map(|q| text(q.name)).collect();
    // When the capture rule changes, advance its version so older entries of every
    // sensitive publication become foreign.
    const SAVED_PATH_RULE_VERSION: u32 = 1;
    let version = private_paths(plan).then_some(SAVED_PATH_RULE_VERSION);
    json!([routes, query, expanded(plan), version])
}

pub(crate) use kept::scope_key;

pub(crate) fn activated(plan: &Plan, development: bool) -> bool {
    plan.router.is_some() && (development || enabled(plan)) && plan.facts.cold_region.is_none()
}

pub(crate) fn dialog_or_popover(plan: &Plan, site: usize) -> bool {
    props::has_prop(plan, site, exact_kernel_style::PropId::Popover)
        || nodes::plan_element(plan, &plan.node(exact_plan::NodesId(site as u32)))
            .is_ok_and(|(tag, _)| tag == "dialog")
}

#[derive(Default)]
pub(crate) struct Session {
    pub(crate) deferred_local: bool,
    pub(crate) has_continuation: bool,
    pub(crate) startup: bool,
    pub(crate) data_module: bool,
    pub(crate) kept_windows: (bool, bool),
    pub(crate) hydrate: bool,
}

// Only the data split knows which views moved. Leave its hooks intact,
// removing the empty alternatives before selecting surrounding branches.
pub(crate) fn split_hooks(source: &str, deferred: bool) -> String {
    if deferred {
        source.replace("/*}else{*//*}split-blur*/", "/*}split-blur*/")
    } else {
        select_template(source, "split-blur", false)
    }
}

// Split fields cannot redirect, but their requests and timers still run after the stamp.
pub(crate) fn defers_until_stamp(plan: &Plan, data_module: bool) -> bool {
    crate::active::departing_field(plan)
        || !plan.route_guards.is_empty() && operations(plan).reset
        || crate::commands::selected(plan).queues_window(plan, data_module)
}

pub(crate) fn session(plan: &Plan, options: Session) -> Result<String, String> {
    use exact_kernel_style::PropId;
    use exact_plan::{Opcode, RoutesRow};
    let (root, _) = plan
        .nodes_at(None, None)
        .next()
        .ok_or("route landing needs a root node")?;
    let root = format!("r.querySelector('[data-k=n{root}]')");
    let frames = plan
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(id, node)| {
            let binding = crate::plan::first_prop(plan, &node, PropId::NavigationKey)?;
            let item = !crate::active::access(plan, binding.expr, Opcode::LoadItem).is_empty();
            item.then(|| format!("[data-k^='n{id}[']"))
        })
        .collect::<Vec<_>>();
    let pane = match frames.as_slice() {
        [] => root,
        [frame] => format!(r#"r.querySelector(`[data-k$=',"${{visit[0]}}:0"]]']{frame}`)||{root}"#),
        _ => format!(
            r#"r.querySelector(`[data-k$=',"${{visit[0]}}:0"]]']:is({})`)||{root}"#,
            frames.join(",")
        ),
    };
    let overlay = (0..plan.nodes.len()).any(|id| {
        dialog_or_popover(plan, id)
            || props::literal(plan, id, PropId::AccessibilityRole).as_deref() == Some("menu")
    });
    let redirects = plan.facts.blur_redirects();
    let authored = crate::regions::redirects(plan);
    let blur = crate::active::focused_field(plan, redirects && authored);
    let blurs = !blur.is_empty();
    let parameters = |r: &RoutesRow| codec::parameterized(plan.str(r.pattern));
    let captured_parent = plan.routes.iter().any(|row| {
        row.parent
            .is_some_and(|id| parameters(&plan.routes[id.0 as usize]))
    });
    let root = first_root(plan);
    let captured_root = root.is_some_and(|i| parameters(&plan.routes[i]));
    let parameterized = plan.routes.iter().any(parameters);
    let fallback = plan.routes.iter().any(|r| r.notfound);
    let redo = plan.routes.len() > 1 || fallback || parameterized || !plan.query_params.is_empty();
    let ops = operations(plan);
    let kinds = scroll_kinds(plan);
    let routed_input = input(plan);
    let place_scroll_in_task = redo || routed_input || ops.store;
    let mut source = scroll_session(
        plan,
        &kinds,
        crate::route_scroll::enabled(plan),
        place_scroll_in_task,
        routed_input || ops.store && ops.shorten,
        private_paths(plan),
        options.kept_windows,
    )?;
    source = select_template(&source, "overlay-scroll", overlay);
    if !plan.nodes.iter().any(|node| entry_frame(plan, &node)) {
        source = checked_route_hooks(source, PLAIN_HEADING)?;
        // Preserve the shorter Brotli spelling for each existing pane selection.
        let recurse = if frames.is_empty() {
            "const first=routeHeading(child);if(first)return first;"
        } else if !plan.facts.development && place_scroll_in_task && !kinds.is_empty() {
            "const h=routeHeading(child);if(h)return h;"
        } else {
            "const heading=routeHeading(child);if(heading)return heading;"
        };
        source = checked_route_hooks(source, &[(HEADING_CHILD, recurse)])?;
    }
    let source = select_template(&source, "embed", plan.facts.embed_non_doc.get());
    let waits = options.data_module && (redirects || !plan.route_guards.is_empty());
    let source = split_hooks(&source, waits);
    let reset_scroll = redirects && routed_input && !kinds.is_empty();
    let source = select_template(&source, "link-scroll", reset_scroll);
    let source = select_template(&source, "keep-arrival", options.has_continuation);
    let source = select_template(&source, "redirect-link", authored && !redirects);
    let source = select_template(&source, "commit-blur", redirects);
    let source = select_template(&source, "authored-link", authored);
    let after_history = defers_until_stamp(plan, options.data_module);
    let timed = after_history && !plan.timers.is_empty();
    let source = select_template(&source, "timed-commit", timed);
    let native = ops.shorten || plan.facts.development;
    let source = select_template(&source, "retry-receipt", native && after_history);
    let source = select_template(&source, "retry-stamp", after_history);
    let source = select_template(&source, "field-blur", blurs);
    let source = select_template(&source, "tx-split", plan.facts.tx_split);
    let source = select_template(&source, "cold-continuation", crate::regions::eligible(plan));
    let source = select_template(&source, "continuation", options.has_continuation);
    let source = select_template(&source, "startup", options.startup);
    let viewport = crate::resource::sources::platforms(plan);
    let source = select_template(&source, "refresh", requests::refreshable(plan));
    let mut source = select_template(&source, "hydrate", options.hydrate);
    if plan.facts.development {
        source.patch("crypto.randomUUID()", crate::mutation::PREVIEW_ID)?;
    }
    let sweep = !options.deferred_local && crate::mutation::order_route_gates(plan, &mut source)?;
    let esm = crate::app_data::esm::enabled(plan);
    let esm_sweep = esm && crate::mutation::repeat_page_gates(plan);
    let source = select_template(&source, "esm-sweep", esm_sweep);
    let source = select_template(&source, "esm-batch", esm && !esm_sweep);
    let source = select_template(&source, "gate-sweep", sweep);
    let source = select_template(&source, "platform-gates", viewport);
    let source = select_template(&source, "page-gates", !plan.resource_pages.is_empty());
    let source = select_template(&source, "world-gates", plan.facts.worlds.enabled());
    let source = select_template(
        &source,
        "route-gates",
        viewport || !plan.resources.is_empty(),
    );
    let source = select_template(&source, "route-delivery", !options.deferred_local);
    let source = select_template(&source, "tab-focus", plan.routes.iter().any(|r| r.tab));
    let autofocus = plan.facts.route_options.client_shell
        && crate::plan::has_prop(plan.view_bindings(), exact_kernel_style::PropId::Autofocus);
    let source = select_template(&source, "arrival-autofocus", autofocus);
    let visit_params = parameterized || options.has_continuation;
    let source = select_template(&source, "path-params", parameterized);
    let source = select_template(&source, "visit-params", visit_params);
    let source = select_template(&source, "ancestor", captured_parent || captured_root);
    let source = select_template(&source, "fallback", fallback);
    let source = select_template(&source, "back", ops.back || split::has_route_modal(plan));
    let has_id_queries = plan.route_params.iter().any(|p| p.is_query && p.identity);
    let source = select_template(&source, "id-queries", has_id_queries);
    let has_guards = !plan.route_guards.is_empty();
    let source = select_template(&source, "guards", has_guards);
    let source = select_template(&source, "local-fence", has_guards && ops.reset);
    let source = select_template(&source, "auth-fence", has_guards);
    let has_modal = plan
        .routes
        .iter()
        .any(|r| r.presentation != exact_plan::RoutePresentation::Push);
    let source = select_template(&source, "modal", has_modal);
    let has_tab_contexts = plan.routes.iter().filter(|r| !r.notfound && r.tab).count() >= 2;
    let source = select_template(&source, "tab-contexts", has_tab_contexts);
    let source = select_template(&source, "replace", ops.replace);
    let source = select_template(&source, "reset", ops.reset);
    let source = select_template(&source, "select", ops.select);
    let expanded = expanded(plan);
    let source = select_template(&source, "tabs", expanded);
    let other_tabs = multiple_roots(plan);
    let source = select_template(&source, "other-tabs", other_tabs);
    let fixed_root = fallback && !other_tabs && !parameterized;
    let source = select_template(&source, "fixed-root", fixed_root && root.is_some());
    let source = if fallback || !expanded {
        let root = match root {
            Some(root) if !expanded || fixed_root || !visit_params => format!("routeRows[{root}]"),
            _ => "routeRows.find(r=>!r.notfound&&r.parent===null)".into(),
        };
        checked_route_hooks(source, &[("/*fallback.root*/", &root)])?
    } else {
        source
    };
    let slots = crate::resource::slots(plan);
    let source = kept::session(plan, &source, plan.facts.development)?;
    let source = select_template(&source, "split-push", !plan.route_splits.is_empty());
    let source = select_template(&source, "redo", redo);
    let source = select_template(&source, "saved-router", redo && ops.saved);
    let source = select_template(&source, "stamp-skip", !slots.is_empty());
    let source = select_template(&source, "native-pop", native);
    let source = select_template(&source, "stack-prefix", native);
    // Boot opens an empty stack. Later live writes on a single stack preserve its root.
    let source = select_template(&source, "empty-stack", expanded || native);
    let source = select_template(&source, "development", plan.facts.development);
    let source = select_template(
        &source,
        "frame-record",
        plan.facts.development || !frames.is_empty(),
    );
    let source = select_template(&source, "visit-frame", !frames.is_empty());
    // The templates use explicit statement boundaries. Authored strings enter after this step.
    let source: String = source.lines().map(str::trim).collect();
    const OVERLAY: &str = "||Array.from(r.querySelectorAll('dialog[open],:popover-open,[role=menu]:not([popover])')).some(routeVisible)";
    const EMBED_MODAL: &str = "||!!(typeof document==='object'&&document.querySelector?.('dialog:modal')&&!r.closest?.('dialog:modal'))";
    let arrival_overlay = [
        overlay.then_some(OVERLAY).unwrap_or(""),
        plan.facts
            .embed_non_doc
            .get()
            .then_some(EMBED_MODAL)
            .unwrap_or(""),
    ]
    .concat();
    // A navigationSplit push moves focus into the detail. Adaptive columns
    // keep focus in an interactive list while its selected detail changes.
    let covered = if split::bound(plan) {
        ",[data-route-top=false]:not([data-route-width]),[data-route-top=false]:not([data-route-width]) *"
    } else if !plan.route_splits.is_empty() {
        ",[data-route-top=false]:not([data-route-list]),[data-route-top=false]:not([data-route-list]) *"
    } else {
        pick(
            split::selected(plan),
            ",[data-route-top=false],[data-route-top=false] *",
        )
    };
    checked_route_hooks(
        source,
        &[
            ("/*arrival.cover*/", covered),
            ("/*arrival.pane*/", &pane),
            ("/*arrival.overlay*/", &arrival_overlay),
            ("/*route.blur*/", &blur),
        ],
    )
}
pub(crate) fn development(plan: &Plan) -> String {
    let source = select_template(include_str!("route-dev.js"), "tabs", expanded(plan));
    source.lines().map(str::trim).collect()
}
pub(crate) fn wrap_direct_handlers(plan: &Plan, development: bool) -> bool {
    plan.router.is_some()
        && !development
        && !crate::resource::transactional(plan)
        && plan.mutations.is_empty()
        && plan.timers.is_empty()
        && !plan.multiple_handlers()
        && !crate::resource::guarded(plan, None)
}

pub(crate) fn entry_frame(plan: &Plan, node: &exact_plan::NodesRow) -> bool {
    crate::plan::bindings(plan, node).any(|b| {
        b.kind == exact_plan::BindingKind::Prop
            && b.id == exact_kernel_style::PropId::NavigationKey as u16
            && exact_plan::bytecode::instructions(plan.code(b.expr))
                .any(|i| i.is_ok_and(|i| i.op == exact_plan::Opcode::LoadItem && i.args[0] == 0))
    })
}

pub(crate) fn commit_body(plan: &Plan, routed: bool) -> &'static str {
    if routed && plan.facts.route_blur.get() {
        "routeCommit();"
    } else if routed {
        "patch(r,prepared);routeCommit();"
    } else {
        "patch(r,prepared);"
    }
}
pub(crate) fn session_template() -> Result<String, String> {
    let hooks = [
        ("/*route.path*/", include_str!("route-path.js").trim()),
        ("/*route.valid*/", include_str!("route-valid.js").trim()),
        ("/*route.ancestor*/", ROUTE_ANCESTOR.trim()),
    ];
    checked_route_hooks(include_str!("route-session.js").into(), &hooks)
}

fn checked_route_hooks(script: String, hooks: &[(&str, &str)]) -> Result<String, String> {
    hooks
        .iter()
        .try_fold(script, |body, &(from, to)| replace_once(&body, from, to))
}
#[cfg(test)]
#[path = "routes_tests.rs"]
mod tests;

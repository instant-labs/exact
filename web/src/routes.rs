//! Pattern documents and their URL projection (LLP 1172.011).
use crate::control_emission::pick;
pub(crate) use crate::control_emission::select_template;
use crate::events::Template;
use crate::resource::sources;
use crate::route_scroll::{client, private_paths, scalar_session, scroll_kinds, scroll_session};
use crate::{
    active::{events::replace_once, reached, single_visit, visit_row},
    census::Census,
    diagnostic::{invalid, unsupported},
    plan::Plan,
    projection::{nodes, props, Page},
};
use exact_kernel_style::PropId;
use exact_plan::{Opcode, Plan as RawPlan, RenderPolicy, RoutesRow, TypeKind};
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
pub(crate) use fragments::{fragment_link, unmatched_link};
pub(crate) use moves::{back_or_select, moves_router, operations, Operations};
#[path = "route_requests.rs"]
pub(crate) mod requests;
#[path = "route_slide.rs"]
pub(crate) mod slide;
#[path = "route_split.rs"]
pub(crate) mod split;

pub(crate) const NATIVE_LINK: &str = r#"[target]:not([target=""],[target=_self i]),[download]"#;

pub(crate) fn external(plan: &Plan, raw: &str) -> bool {
    contract_types::routes::external_link(&plan.facts.route_options.external_paths, raw)
}

pub(crate) fn local_target<'a>(plan: &Plan, href: Option<&'a str>) -> Option<&'a str> {
    let raw = href?;
    (raw.starts_with('/') && !raw.starts_with("//") && !external(plan, raw))
        .then(|| raw.split('#').next().unwrap())
}

/// Exact entries are already safe by construction. Prefixes also need
/// to check the rest of the authored path before any URL formatting.
pub(crate) fn external_test(paths: &contract_syntax::ExternalPaths) -> Option<String> {
    if paths.is_empty() {
        return None;
    }
    let mut tests = Vec::new();
    if !paths.exact.is_empty() {
        tests.push(format!("{}.includes(p)", json!(paths.exact)));
    }
    if !paths.prefixes.is_empty() {
        tests.push(format!(
            r#"!/[\\%\x00-\x20\x7f]|\/\.\.?(?:\/|$)/.test(p)&&{}.some(x=>p===x||p.startsWith(x+'/'))"#,
            json!(paths.prefixes)
        ));
    }
    Some(format!(
        "(s=>{{const p=s.split(/[?#]/,1)[0];return {}}})",
        tests.join("||")
    ))
}

// Map and filter skip their callback bodies in these origin analyses.
// The fragment proof also needs to know whether every target was reached.
fn forward<T: Clone + Default>(
    code: impl Iterator<Item = Option<exact_plan::bytecode::Instruction>>,
    join: impl Fn(&mut T, T) -> Option<()>,
    mut visit: impl FnMut(&mut T, &exact_plan::bytecode::Instruction) -> Option<()>,
) -> Option<bool> {
    use exact_plan::Opcode as O;
    let mut stack = Some(T::default());
    let mut joins = std::collections::BTreeMap::new();
    for op in code {
        let op = op?;
        if let Some(incoming) = joins.remove(&op.pc) {
            if let Some(stack) = &mut stack {
                join(stack, incoming)?;
            } else {
                stack = Some(incoming);
            }
        }
        let Some(current) = &mut stack else { continue };
        visit(current, &op)?;
        let branch = match op.op {
            O::JumpIfFalse | O::JumpIfNone => current.clone(),
            O::Jump | O::Map | O::Filter => stack.take()?,
            O::Return => {
                stack = None;
                continue;
            }
            _ => continue,
        };
        let target = op.args[0] as usize;
        (target > op.pc).then_some(())?;
        if let Some(incoming) = joins.get_mut(&target) {
            join(incoming, branch)?;
        } else {
            joins.insert(target, branch);
        }
    }
    Some(joins.is_empty())
}

/// The attributes of a link with a computed address, and whether the browser can have to open it.
pub(crate) fn link(plan: &Plan, code: exact_plan::Code, value: &str) -> (String, bool) {
    let away = opens_unmatched(plan) && unmatched_link(plan, code);
    let (helper, marks, href) = if away {
        ("routeLink", "...h", "h.href")
    } else {
        ("routeHref", "href:h", "h")
    };
    let attributes = if plan.facts.route_options.external_paths.is_empty() {
        format!("{}{helper}({value})", if away { "..." } else { "href:" })
    } else {
        format!(
            "...((s,h={helper}(s))=>({{{marks},'data-exact-local':s!=={href}?1:null}}))({value})"
        )
    };
    (attributes, away)
}

fn external_anchor(plan: &Plan, anchor: &str) -> Option<String> {
    let external = external_test(&plan.facts.route_options.external_paths).map(|test| format!("(a=>a?.origin===location.origin&&a.dataset.exactLocal!=='1'&&{test}(a.getAttribute('href')||''))({anchor})"));
    if !opens_unmatched(plan) {
        return external;
    }
    let away = format!("{anchor}?.dataset.exactAway==='1'");
    Some(external.map_or_else(|| format!("({away})"), |test| format!("({away}||{test})")))
}

/// Whether a link can take an address that no route matches. The app has no `notfound` route to
/// show for it, so `routeLink` marks the link and every listener leaves it to the browser.
pub(crate) fn opens_unmatched(plan: &Plan) -> bool {
    *plan.facts.view.opens_unmatched.get_or_init(|| {
        plan.router.is_some()
            && !plan.routes.iter().any(|route| route.notfound)
            && plan.view_nodes().any(|(_, node)| {
                node.node_type != exact_kernel_style::NodeType::SvgUse as u8
                    && crate::plan::first_prop(plan, &node, PropId::Href)
                        .is_some_and(|href| unmatched_link(plan, href.expr))
            })
    })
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
            b.kind == exact_plan::BindingKind::Prop && b.id == PropId::Href as u16
        })
    })
}

pub(crate) fn input(plan: &Plan) -> bool {
    plan.router.is_some() && (has_navigate_handler(plan) || has_href(plan))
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
    source.push_if(opens_unmatched(plan), include_str!("route-link.js"));
    Ok(source)
}

pub(crate) fn external_return(plan: &Plan) -> Option<String> {
    external_test(&plan.facts.route_options.external_paths)
        .map(|test| format!(r"if(typeof r==='string'&&!/\p{{Cc}}/u.test(r)&&{test}(r))return r;"))
}

fn navigation_helpers(
    plan: &Plan,
    scroll: bool,
    deferred: bool,
    startup: &str,
    fragments: bool,
    literal_regions: bool,
) -> Result<String, String> {
    let authored = has_navigate_handler(plan);
    let stack_hash = plan.facts.route_options.stack_hash;
    let hash = |include| if include { "+url.hash" } else { "" };
    let mut external = external_guard(plan, "a");
    // A sign-out link can dispatch navigate after click() returns.
    external.push_if(
        plan.fetch_named("exactSignOut").is_some(),
        "if(a?.exactSignOut)return;",
    );
    let mut js = crate::bindings::hooks(
        include_str!("route-links.js"),
        &[
            ("/*startup*/", startup),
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
    // The commit places intercepted visits. Leave native fragment targeting
    // to the browser when the session tracks neither fragments nor scrollers.
    js.push_str("  event.intercept({focusReset:'manual',scroll:");
    js.push_if(!scroll && !stack_hash, "url.hash?undefined:");
    js.push_str("'manual',");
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
        js.push_str("}});\n");
    } else if plan.facts.tx_split {
        js.push_str(crate::tx_opt::TX_NAV_HANDLER);
        js.push_str("}}catch(error){if(!event.signal.aborted)location.reload();}}});\n");
    } else {
        js.push_str("handler(){traversing='link';try{routeInput(destination,owner);}finally{traversing=false;");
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
            || retained(plan) && client(plan)
            || plan.reads_split()
            || (split::selected(plan) || crate::route_window::enabled(plan))
                && !plan.handlers.is_empty()
            || crate::admission::live(plan)
            || crate::window_mode::enabled(plan)
            || has_pattern_shell(plan)
            || !plan.query_params.is_empty()
            || !plan.route_guards.is_empty()
            || crate::url_inputs::needed(plan)
            || scalar_session(plan)
            || crate::static_pages::is_scalar_session(plan)
            || local_move(plan)
            || keyed_stack(plan))
}
type DocumentResult =
    Result<(Vec<(String, String)>, Vec<u8>, BTreeSet<String>), Box<exact_diag::Diagnostic>>;

fn document_path(url: &str) -> String {
    if url == "/" {
        "index.html".into()
    } else {
        format!("{}/index.html", url.trim_matches('/'))
    }
}

/// `written`: the compiler wrote the `notfound` route (LLP 1116.009 D2), so
/// the app has no `notfound` line to add `render=build` to yet.
fn notfound_refusal(written: bool) -> Box<exact_diag::Diagnostic> {
    if written {
        return unsupported(
            "The notfound route the compiler adds needs build-time rendering",
            "Add `notfound render=build` to the routes table",
        );
    }
    unsupported(
        "Authored notfound route needs build-time rendering",
        "Declare notfound with render=build and a static view",
    )
}

pub(crate) fn literal_documents(
    plan: &crate::plan::Plan,
    written_notfound: bool,
) -> Result<Vec<(String, String)>, Box<exact_diag::Diagnostic>> {
    if plan.routes.is_empty() {
        return Ok(vec![("/".into(), "index.html".into())]);
    }
    let mut routes = Vec::new();
    for route in &plan.routes {
        let url = plan.str(route.pattern);
        let build = route.render == RenderPolicy::Build && plan.str(route.pages).is_empty();
        if route.notfound {
            if !build {
                return Err(notfound_refusal(written_notfound));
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
                return Err(invalid(
                    "The notfound route repeats an output",
                    "Declare one notfound route",
                ));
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
            return Err(unsupported(
                format!("Route {url} needs request-time route enumeration"),
                "Declare a literal path with render=build",
            ));
        }
        let file = document_path(url);
        if routes.iter().any(|(_, f)| *f == file) {
            return Err(invalid(
                format!("Route {url} repeats an output"),
                "Give each route a unique path",
            ));
        }
        routes.push((url.to_string(), file));
    }
    Ok(routes)
}

fn all_render(plan: &Plan, policy: RenderPolicy) -> bool {
    plan.routes.iter().all(|r| r.render == policy)
}

pub(crate) fn documents(plan: &Plan, exact_paths: bool, written_notfound: bool) -> DocumentResult {
    let shell = plan.facts.route_options.client_shell;
    if shell
        && (exact_paths
            || !stateful(plan)
            || !plan.routes.iter().any(|r| plan.str(r.pattern) == "/")
            || !all_render(plan, RenderPolicy::Client))
    {
        return Err(unsupported(
            "Cannot publish a single client shell",
            "Use a stateful router at /, client-rendered routes and a pattern-capable host, or remove web_routes.client_shell",
        ));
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
            if r.render != RenderPolicy::Build && !joined(plan) {
                return Err(notfound_refusal(written_notfound));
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
            return Err(unsupported(
                format!("Route {pattern} needs a pattern-capable host"),
                "Deploy this publication to a host that reads routes.json",
            ));
        }
        let document = if parameter {
            let file = format!("routes/{i}.html");
            shells.insert(file.clone());
            file
        } else {
            document_path(pattern)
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
    if props::has_prop(plan, site, PropId::Inert) {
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
    let missing = plan.facts.route_encode.get() && !encodes;
    pick(missing, ROUTE_ENCODER.trim_end())
}
/// Whether a document's URL can differ from the one the build settled: a pattern with a parameter,
/// the not-found page, a declared query or a location read. Any other stateless document ships no script.
pub(crate) fn varies(plan: &Plan, sample: &str) -> bool {
    stateful(plan)
        || sample.contains("__exact_")
        || !plan.query_params.is_empty()
        || crate::url_inputs::needed(plan)
}
fn only_router(plan: &Plan) -> bool {
    plan.resources.is_empty()
        && plan.mutations.is_empty()
        && plan.handlers.is_empty()
        && plan.slots.len() == 1
}

// A press on a build-rendered route can move even if it reads no stack.
fn local_move(plan: &Plan) -> bool {
    reached(plan).moves && all_render(plan, RenderPolicy::Build)
}

fn moving_stack(plan: &Plan) -> bool {
    let ops = reached(plan);
    ops.moves && (ops.stack || ops.depth || local_move(plan))
}

pub(crate) fn stateful(plan: &Plan) -> bool {
    session_state(plan)
        || !plan.route_guards.is_empty()
        || crate::page_scroll::offset(plan)
        || enabled(plan) && {
            let reads = reached(plan);
            reads.alias_top || only_router(plan) && (reads.stack || reads.tab || reads.record)
        }
}

// A stack read can select the session writer for a URL shell. It cannot
// provide navigation for a keyed view that depends on the opening URL.
pub(crate) fn session_state(plan: &Plan) -> bool {
    !plan.resource_pages.is_empty()
        || (input(plan) && enabled(plan) || sources::platforms(plan))
        || scalar_session(plan)
        || crate::static_pages::is_scalar_session(plan)
        || crate::admission::live(plan)
        || joined(plan)
        || crate::drawing::Drawings::any_surface(plan)
        || crate::window_mode::enabled(plan)
        || crate::app_data::esm::enabled(plan)
        || plan.router.is_some() && moving_stack(plan)
        || enabled(plan) && reached(plan).stack && reached(plan).depth
        || (plan.router.is_some()
            && !retained(plan)
            && !plan.resources.is_empty()
            && plan.mutations.is_empty()
            && !plan.query_params.is_empty())
        || (!plan.handlers.is_empty()
            && !plan.resources.is_empty()
            && !plan.mutations.is_empty()
            && plan
                .resources
                .iter()
                .all(|r| matches!(plan.type_(r.ty).kind, TypeKind::Record | TypeKind::List)))
}
pub(crate) fn admit(plan: &Plan) -> Result<(), Box<exact_diag::Diagnostic>> {
    if plan.resource_pages.is_empty()
        && scalar_session(plan)
        && plan.handlers.iter().any(|h| {
            exact_plan::bytecode::instructions(plan.code(plan.action(h.action).body))
                .any(|i| i.is_ok_and(|i| i.op == Opcode::Refresh))
        })
    {
        return Err(unsupported(
            "Unsupported pair: resource refresh + scalar routes. Scalar routed refresh needs transactional action lowering",
            "Use a mutation refresh or add transactional scalar route actions",
        ));
    }
    if !stateful(plan) && !only_router(plan) {
        return Err(unsupported(
            "Routed state needs visit-owned history and retirement lowering",
            "Add an action handler or mark the root route `tab` for multi-screen push stacks",
        ));
    }
    if first_root(plan).is_none() {
        return Err(unsupported(
            "URL shells need a route root",
            "Declare a literal tab root",
        ));
    }
    Ok(())
}
/// The builder gives each node its own handler range. A lone input handler
/// can take its scalar directly from the DOM event wrapper.
pub(crate) fn lowered_inputs(plan: &Plan, development: bool) -> BTreeSet<usize> {
    if development || !expanded(plan) || !plan.mutations.is_empty() {
        return BTreeSet::new();
    }
    let ordinary = crate::control::admission::outside(plan);
    let cold = plan.facts.cold_region.is_some();
    plan.nodes
        .iter()
        .filter(|n| n.handlers.len == 1)
        .filter(|n| ordinary || n.node_type != exact_kernel_style::NodeType::Control as u8)
        .filter(|n| !cold || crate::regions::included(plan, n.parent, n.arm))
        .map(|n| n.handlers.start as usize)
        .filter(|&i| plan.handlers[i].event == exact_plan::EventKind::Input)
        .collect()
}
const ROUTE_ANCESTOR: &str = include_str!("route-ancestor.js");
pub(crate) fn script(plan: &Plan, page: &mut Page, census: &mut Census) -> Result<(), String> {
    if !census.development {
        admit(plan).map_err(|d| d.message.clone())?;
    }
    if census.development || stateful(plan) {
        let mut selected = plan.route_selection(census.development);
        selected.facts.route_inputs = lowered_inputs(plan, census.development);
        #[cfg(test)]
        census.observe_routes(&mut selected);
        crate::control::admission::hand(plan, &selected);
        if scalar_session(plan)
            || crate::static_pages::is_scalar_session(plan)
            || requests::has_refresh(plan)
            || reached(plan).moves && (!joined(plan) || crate::active::writes_again(plan))
        {
            selected.facts.transactional.get_or_init(|| true);
        }
        crate::mutation::script(&selected, page, census, census.development, Some(plan))?;
        let materials = selected.facts.materials.take();
        plan.facts.materials.borrow_mut().extend(materials);
        let part_rules = selected.facts.part_rules.take();
        plan.facts.part_rules.borrow_mut().extend(part_rules);
        page.route_href |= selected.facts.route_href.get();
        let mut script = std::mem::take(&mut page.activation);
        if !census.refusals.is_empty() {
            page.shape_data.clear();
            return Ok(());
        }
        let (end, pending) = crate::mutation::tail(&script, page.boot.startup.is_some());
        let end = end.to_owned();
        if split::has_route_modal(&selected) {
            if let Some(body) = script.strip_suffix(&end) {
                let escape = split::modal_escape_js(plan);
                page.boot.extend_tail(escape.len());
                script = format!("{body}{escape}{end}");
            }
        }
        if input(plan) && plan.facts.cold_region.is_none() {
            let body = script.strip_suffix(&end).ok_or("route script wrapper")?;
            let scroll = !scroll_kinds(plan).is_empty();
            let links = |deferred: bool| {
                navigation_helpers(
                    &selected,
                    scroll,
                    deferred,
                    pick(!deferred, pending),
                    census.list_windows.fragments,
                    deferred && census.literal_regions,
                )
            };
            let helpers = if page.boot.nav.is_some() {
                crate::tx_opt::cold_nav_intercept(&selected)?
            } else {
                links(false)?
            };
            if census.split_regions {
                page.region_edits.push(crate::regions::Edit::at(
                    body.len(),
                    &helpers,
                    links(true)?,
                ));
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
    let reads_depth = reached(plan).depth;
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
    let view = crate::resource::children(plan, None, None, census)?;
    let runtime = crate::head::simple_patch(plan, &runtime, census)?;
    census.emitted_component_defs.clear();
    let view_functions = census.view_functions.take();
    let mut runtime = crate::resource::each_runtime(plan, &runtime, false)?;
    crate::projection::nodes::specialize(plan, page, &mut runtime)?;
    js.push_str(&runtime);
    crate::list_maximum::route_helpers(plan, &mut js);
    if plan.facts.route_href.get() {
        js.push_str(&href_helper(plan)?);
    }
    if crate::route_window::enabled(plan) {
        js.push_str(&crate::route_window::runtime(plan, census, false));
    }
    js.push_str(&view_functions);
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

/// Whether the stack can hold two visits. A direct load can include a parent visit even when no
/// action moves the stack.
pub(crate) fn layered(plan: &Plan) -> bool {
    let parent = stack_parent(plan);
    reached(plan).moves || plan.routes.iter().any(|r| parent(r).is_some())
}

// A direct load can include a parent or another tab even without a navigation action.
fn keyed_stack(plan: &Plan) -> bool {
    *plan.facts.keyed_stack.get_or_init(|| {
        plan.router.is_some()
            && !(plan.handlers.is_empty() && plan.timers.is_empty())
            && crate::resource::outlet_key(plan).is_some()
            && (reached(plan).stack || reached(plan).tabs)
            && (reached(plan).can_stack
                || plan.routes.iter().filter(|r| !r.notfound).nth(1).is_some())
            && plan.nodes.iter().any(|n| visit_row(plan, &n).is_some())
    })
}

pub(crate) fn joined(plan: &Plan) -> bool {
    *plan.facts.joined.get_or_init(|| {
        if plan.handlers.is_empty() {
            return plan.reads_split() || keyed_stack(plan);
        }
        let keeps_state =
            plan.slots.len() > 1 || !plan.mutations.is_empty() || back_or_select(plan);
        retained(plan) && client(plan) && keeps_state
            || keyed_stack(plan)
            || split::selected(plan)
            || crate::route_window::enabled(plan)
            || plan.resources.len() == 2
                && plan.mutations.len() == 1
                && [TypeKind::List, TypeKind::Record]
                    .into_iter()
                    .all(|kind| plan.resources.iter().any(|r| plan.type_(r.ty).kind == kind))
    })
}

// Indexed Router fields also work on a single stack. Reading them alone
// does not change which pages keep history or require a session.
pub(crate) fn expanded(plan: &Plan) -> bool {
    retained(plan)
        || plan.router.is_some() && {
            let reads = reached(plan);
            reads.tab || reads.record
        }
}

pub(crate) fn retained(plan: &Plan) -> bool {
    plan.slots.iter().any(|s| s.owner.is_some()) || multiple_roots(plan) || back_or_select(plan)
}
pub(crate) fn first_root(plan: &Plan) -> Option<usize> {
    let root = plan.routes.iter().position(|r| r.tab).unwrap_or(0);
    plan.routes.get(root).filter(|r| !r.notfound).map(|_| root)
}
pub(crate) fn roots(plan: &RawPlan) -> impl Iterator<Item = (usize, &RoutesRow)> + Clone {
    plan.routes
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.notfound && r.parent.is_none())
}

/// Whether a route other than the first root has neither a parent nor `tab`.
pub(crate) fn loose_root(plan: &Plan) -> bool {
    roots(plan).any(|(id, r)| !r.tab && Some(id) != first_root(plan))
}

pub(crate) fn multiple_roots(plan: &Plan) -> bool {
    roots(plan).nth(1).is_some()
}

pub(crate) fn declared_ancestors(plan: &RawPlan, index: usize) -> impl Iterator<Item = usize> + '_ {
    std::iter::successors(Some(index), |&i| {
        Some(plan.routes.get(i)?.parent?.0 as usize)
    })
    .skip(1)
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
pub(crate) fn stack_parent(plan: &Plan) -> impl Fn(&RoutesRow) -> Option<u32> {
    let root = first_root(plan).map(|i| (plan.routes[i].name, i as u32));
    move |r| {
        // The first tab can be declared under a page, which stands on that tab all the same.
        if root.is_some_and(|(name, _)| r.name == name) {
            return None;
        }
        let implicit = root.filter(|_| !r.tab && !r.notfound);
        r.parent.map(|p| p.0).or(implicit.map(|(_, i)| i))
    }
}

fn record_key(plan: &Plan) -> serde_json::Value {
    #[cfg(test)]
    crate::census::record_visit(&plan.facts.publication_work.scope_key_builds);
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
    plan.router.is_some()
        && (development || enabled(plan) || moving_stack(plan))
        && plan.facts.cold_region.is_none()
}

pub(crate) fn dialog_or_popover(plan: &Plan, site: usize) -> bool {
    props::has_prop(plan, site, PropId::Popover)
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

/// Whether the router keeps more than one stack, so that one can be left.
pub(crate) fn tab_contexts(plan: &Plan) -> bool {
    plan.routes.iter().filter(|r| !r.notfound && r.tab).count() >= 2
}

pub(crate) fn session(plan: &Plan, options: Session) -> Result<String, String> {
    let (root, _) = plan
        .nodes_at(None, None)
        .next()
        .ok_or("route landing needs a root node")?;
    let root = format!("r.querySelector('[data-k=n{root}]')");
    let frames = plan
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, node)| visit_row(plan, node).is_some() || single_visit(plan, node))
        .map(|(site, _)| format!("[data-k='n{site}'],[data-k^='n{site}[']"))
        .collect::<Vec<_>>();
    let pane = match frames.as_slice() {
        _ if !plan.route_splits.is_empty() => {
            format!(r#"r.querySelector(`[data-exact-visit="${{visit[0]}}"]`)||{root}"#)
        }
        [] => root,
        // The document prints the site of a frame, and its element holds the visit.
        frames => format!(
            r#"[...r.querySelectorAll("{}")].find(n=>(n._k??n.dataset.k).endsWith(`,"${{visit[0]}}:0"]]`))||{root}"#,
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
    let framed = plan.nodes.iter().any(|node| entry_frame(plan, &node));
    if !framed {
        source.patch_all(PLAIN_HEADING)?;
        // Preserve the shorter Brotli spelling for each existing pane selection.
        let recurse = if frames.is_empty() {
            "const first=routeHeading(child);if(first)return first;"
        } else if !plan.facts.development && place_scroll_in_task && !kinds.is_empty() {
            "const h=routeHeading(child);if(h)return h;"
        } else {
            "const heading=routeHeading(child);if(heading)return heading;"
        };
        source.patch(HEADING_CHILD, recurse)?;
    }
    let embed = plan.facts.embed_non_doc.get();
    // The fragment of the page around an embedded app must not decide a guard.
    let own_hash = embed && !plan.route_guards.is_empty();
    let source = source.replace("/*own-hash*/", pick(own_hash, "const location={hash:typeof routeHashFull==='function'?routeHashFull().replace(/^[^#]*/,''):new URL(routeMemEntries[routeMemIdx].url).hash};"));
    let source = select_template(&source, "embed", embed);
    let waits = options.data_module && (redirects || !plan.route_guards.is_empty());
    let source = split_hooks(&source, waits);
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
    let source = select_template(&source, "platform-gates", sources::platforms(plan));
    let source = select_template(&source, "page-gates", !plan.resource_pages.is_empty());
    let source = select_template(&source, "input-gates", sources::tracks_inputs(plan));
    let source = select_template(&source, "world-gates", plan.facts.worlds.enabled());
    let source = select_template(&source, "route-gates", !plan.resources.is_empty());
    let source = select_template(&source, "route-delivery", !options.deferred_local);
    let source = select_template(&source, "tab-focus", plan.routes.iter().any(|r| r.tab));
    let autofocus = plan.facts.route_options.client_shell
        && crate::plan::has_prop(plan.view_bindings(), PropId::Autofocus);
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
    let source = select_template(&source, "tab-contexts", tab_contexts(plan));
    let source = select_template(&source, "reset", ops.reset);
    let source = select_template(&source, "select", ops.select);
    let expanded = expanded(plan);
    let source = select_template(&source, "tabs", expanded);
    let source = select_template(&source, "replace", ops.replace);
    let other_tabs = multiple_roots(plan);
    let source = select_template(&source, "other-tabs", other_tabs);
    let fixed_root = fallback && !other_tabs && !parameterized;
    let mut source = select_template(&source, "fixed-root", fixed_root && root.is_some());
    if fallback || !expanded {
        let root = match root {
            Some(root) if !expanded || fixed_root || !visit_params => format!("routeRows[{root}]"),
            _ => "routeRows.find(r=>!r.notfound&&r.parent===null)".into(),
        };
        source.patch("/*fallback.root*/", &root)?;
    }
    let slots = crate::resource::slots(plan);
    let source = kept::session(plan, &source, plan.facts.development)?;
    let source = select_template(&source, "split-push", !plan.route_splits.is_empty());
    let source = select_template(&source, "mint-id", redo || ops.replace);
    let source = select_template(&source, "redo", redo);
    let source = select_template(&source, "saved-router", redo && ops.saved);
    let source = select_template(&source, "stamp-skip", !slots.is_empty());
    let source = select_template(&source, "native-pop", native);
    let source = select_template(&source, "stack-prefix", native);
    // Boot opens an empty stack. Later live writes on a single stack preserve its root.
    let source = select_template(&source, "empty-stack", expanded || native);
    let source = select_template(&source, "development", plan.facts.development);
    let source = select_template(&source, "frame-record", plan.facts.development || framed);
    let source = select_template(&source, "visit-frame", framed);
    // The templates use explicit statement boundaries. Authored strings enter after this step.
    let source: String = source.lines().map(str::trim).collect();
    const OVERLAY: &str = "||Array.from(r.querySelectorAll('dialog[open],:popover-open,[role=menu]:not([popover])')).some(routeVisible)";
    const EMBED_MODAL: &str = "||!!(typeof document==='object'&&document.querySelector?.('dialog:modal')&&!r.closest?.('dialog:modal'))";
    let arrival_overlay = [
        pick(overlay, OVERLAY),
        pick(plan.facts.embed_non_doc.get(), EMBED_MODAL),
    ]
    .concat();
    // A navigationSplit push moves focus into the detail. Adaptive columns
    // keep focus in an interactive list while its selected detail changes.
    let covered = if plan.route_splits.is_empty() && split::bound(plan) {
        ",[data-route-top=false]:not([data-route-width]),[data-route-top=false]:not([data-route-width]) *"
    } else if !plan.route_splits.is_empty() {
        ",[data-route-top=false]:not([data-route-list]),[data-route-top=false]:not([data-route-list]) *"
    } else {
        pick(
            split::selected(plan),
            ",[data-route-top=false],[data-route-top=false] *",
        )
    };
    crate::bindings::hooks(
        &source,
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
    // The last pair in the frame key must belong to the visit itself.
    let nearest = |row| plan.repeat_regions(node.arm).next() == Some(row);
    single_visit(plan, node) || joined(plan) && visit_row(plan, node).is_some_and(nearest)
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
    crate::bindings::hooks(
        include_str!("route-session.js"),
        &[
            ("/*route.path*/", include_str!("route-path.js").trim()),
            ("/*route.valid*/", include_str!("route-valid.js").trim()),
            ("/*route.ancestor*/", ROUTE_ANCESTOR.trim()),
        ],
    )
}
#[cfg(test)]
#[path = "routes_tests.rs"]
mod tests;

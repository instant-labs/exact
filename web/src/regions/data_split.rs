//! The data split (LLP 1191 D2.3): the documents of a routed app that sends data, or reads data
//! its route addresses (`data_eligible`), share content-addressed modules in place of each
//! carrying its whole activation inline.
//!
//! A document keeps an import map and a small inline boot where its activation was. The boot
//! fetches the shared runtime module and the modules of its document's routes at once, holds
//! the presses that arrive before activation, and leaves typing to the fields, whose text the
//! activation adopts (LLP 1177.022 I2). A media event that follows a held press is held with
//! it, and so is a submit in a document that records such events. The route manifest starts
//! the runtime, or the boot in a client shell where the browser selects the opening route.
//! The runtime runs the document's, and delivers the held presses in order, once, to the
//! controls still present. A navigation fetches any missing views of its route, including
//! shared views (`data_arms`). Every module is authenticated by the import map's integrity
//! before it runs (I8). A failed fetch refuses the presses held for it, and the next press
//! fetches again (I1).
use super::{chunk, cold, data_arms::GROUP, Files};
use crate::control::ColdControls;
use crate::control_emission::{optional, pick};
use crate::projection::props::artwork::{pressed, Pressed};
use crate::{census::Census, plan::Plan, resource};
use exact_kernel_style::PropId;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

#[derive(Clone, Copy, Default)]
struct Mouse {
    event: bool,
    offsets: bool,
}

/// The end of an inline activation; its opening is `crate::expr::SCRIPT_START`.
const SCRIPT_END: &str = "})();</script>";

/// The shared runtime's loader: everything after the route manifest and the shared library.
/// `regionModule` fetches a route's module once, sharing a pending fetch and forgetting a
/// failed one so a later need fetches again. The loader opens the document's routes, and the
/// routes of the visit history restores, then runs the first, handing it the library. The
/// import map, already applied, and the launch script, which the activation reads through its
/// root, leave the document first, so the activation adopts the cold markup, and the text
/// typed into it, as the root's only content. Edits and presses keep their order: the first held
/// press gets back the values its fields held when it was pressed, a later one only the edits made
/// since the press before it, and after the last a field edited since gets what it holds now, each
/// change delivered as the input it was. Any other field keeps what the presses left in it.
/// The browser toggles a checkbox before dispatching its click and rolls it back when the boot
/// cancels the click. Undo the toggle in the saved fields too, so only replay delivers the change.
/// The media events from before the first held press come first.
fn runtime(
    library: Option<&str>,
    enabled: &str,
    arrow: &str,
    mouse: Mouse,
    drawings: Pressed,
    checkbox: bool,
    media: bool,
    groups: &BTreeMap<&str, Vec<&str>>,
    cooperative: bool,
    deferred: bool,
    shell: bool,
) -> String {
    let restore = if groups.is_empty() {
        String::new()
    } else {
        let names = serde_json::to_string(groups).unwrap();
        format!("const regionGroups={names};for(const r of routes)if(Object.hasOwn(regionGroups,r))for(const g of regionGroups[r])if(!routes.includes(g))routes.push(g);")
    };
    // A shell hands the loader its manifest. Bind the resulting importer to this session.
    let (begin, export, argument) = if shell {
        (
            "let regionOpening=null;export default function(regionScript,routes,door,regionPaths){",
            "",
            ",Object.assign(regionLibrary.bind(null,regionModule),{start:regionLibrary.start})",
        )
    } else {
        (
            "",
            "let regionOpening=null;export default function(regionScript,routes,door){",
            library.map_or("", |_| ",regionLibrary"),
        )
    };
    let remove = "if(map?.type==='importmap')map.remove();r.exactLaunchScript?.remove();regionScript.remove();";
    let open = format!("m.default(r{argument})");
    // Keep the capture listener installed between tasks. Read the last draft
    // after the last yield, before activation can publish a new field value.
    // A module that cannot stop activates the page as it opens.
    let prepare = format!("let resume,now=door.values();const prepare={open},step=()=>shown&&!held.length&&pause();if(prepare){{await step();while(!(resume=prepare(shown&&!held.length&&{SLICE_MS})))await step();await step();now=door.values();}}");
    // A large route can attach its listeners in a later task. Keep the door open until
    // then and take the final snapshot in the same task as the first turn.
    let (before, after, finish) = if deferred {
        let pause = pick(cooperative, YIELD_BOOT);
        let start = format!(";{pause}{remove}const deliver=(activate,now=door.values())=>{{const ");
        let immediate = if cooperative {
            format!("{{{prepare}deliver(resume,now);}}")
        } else {
            format!("deliver(()=>{open});")
        };
        let end = format!("}};if(door.defer){{r._boot.start=deliver;{open};}}else {immediate}");
        let resume = "r._boot=null;if(activate?.()===false)return;";
        (start, resume.to_owned(), end)
    } else if cooperative {
        let start = format!(";{YIELD_BOOT}{remove}{prepare}const ");
        (
            start,
            "if(resume?.()===false)return;".to_owned(),
            String::new(),
        )
    } else {
        (",".to_owned(), format!("{remove}{open};"), String::new())
    };
    let write = crate::control::restore_held();
    let unclicked = pick(
        checkbox,
        "if(n.type==='checkbox')for(const v of values)if(v[0]===n)v[2]=!v[2];",
    );
    // A later edit can replace the source of an earlier image. Let activation see only the
    // edits up to the first held entry. Its field snapshot carries the matching log position
    // even when a failed fetch has dropped the first press.
    let rewind = optional(media, || {
        let unclicked = optional(checkbox, || {
            format!("for(const[n,values]of held){unclicked}")
        });
        format!(
            "{unclicked}const first=held[0]?.[1];if(first){{put(first);if(first.end>=0)r._log.length=first.end;}}"
        )
    });
    // A media event's action can disable or remove a field that the person changed after it.
    // The change still reaches the field's action.
    let (opens, change) = if media {
        let tell = "if(live)n.dispatchEvent(new Event(type,{bubbles:true}));else n['_'+type]?.({type,target:n,stopPropagation(){}});";
        let open = "n.isConnected&&!n.matches(':disabled,[inert],[inert] *')";
        (
            format!("open=n=>{open},change=(n,value,checked)=>{{{write}const live=open(n);for(const type of['input','change']){tell}}},"),
            "change(n,value,checked);".to_owned(),
        )
    } else {
        let fire =
            "for(const type of['input','change'])n.dispatchEvent(new Event(type,{bubbles:true}));";
        (String::new(), format!("{write}{fire}"))
    };
    format!(
        concat!(
            "{library}const regionLoaded=globalThis.__exactLoaded=new Map(),regionLoads=Object.create(null);",
            "{begin}function regionModule(name){{return regionLoads[name]??=import(regionPaths[name])",
            ".then(m=>{{regionLoaded.set(name,m);return m}},e=>{{delete regionLoads[name];throw e}})}}",
            "{export}",
            "const rs=(globalThis.navigation?navigation.currentEntry?.getState():history.state)?.router;",
            "function add(stack){{if(Array.isArray(stack))for(const e of stack)",
            "if(Object.hasOwn(regionPaths,e?.[1])&&!routes.includes(e[1]))routes.push(e[1])}}",
            "add(rs?.stack);if(Array.isArray(rs?.tabs))for(const t of rs.tabs)if(t?.[0]===rs.tab)add(t?.[1]);",
            "{restore}return regionOpening??=Promise.all(routes.map(regionModule)).then({wait}([m])=>{{",
            "const r=regionScript.parentElement,held=door.held,map=regionScript.previousElementSibling{before}",
            "{now}{opens}put=(values,was)=>{{for(const[i,[n,value,checked]]of values.entries())",
            "if({present}(n.value!==value||n.checked!==checked)&&!(was?.[i]?.[1]===value&&was[i][2]===checked)){{",
            "{change}}}}};",
            "r.removeEventListener('click',door,true);door.held=null;",
            "{rewind}{after}{redrawn}{early}",
            "let last{initial};for(const[n,values{event}]of held){{{unclicked}put(values,last);last=values;{send}{closed}if(n.isConnected&&r.contains(n){enabled}){arrow}n.{click};}}",
            "if(last)put(now,last);{finish}}},error=>{{regionOpening=null;throw error;}});}}"
        ),
        finish = finish,
        now = pick(!cooperative && !deferred, "now=door.values(),"),
        opens = opens,
        present = pick(!media, "n.isConnected&&"),
        change = change,
        early = pick(
            media,
            "const early=r._media;r._media=null;for(const[,send]of early??[])send();"
        ),
        event = pick(mouse.event || media || !arrow.is_empty(), ",e"),
        arrow = arrow,
        // The activation can draw an icon again, under the same parent. The new icon has the
        // printed one's key with a prefix.
        // Find it before a media event or a press can change the image again.
        redrawn = pick(
            drawings.redrawn,
            "for(const h of held)if(!h[0].isConnected)h[0]=[...h[3].children].find(c=>(c._k??c.dataset.k)==='svg:'+(h[0]._k??h[0].dataset.k))??h[0];"
        ),
        send = pick(media, "if(e?.call)e();else "),
        // The first snapshot was restored before activation. Keep any writes its actions made.
        initial = pick(media, "=first"),
        rewind = rewind,
        unclicked = pick(!media, unclicked),
        closed = pick(
            checkbox && media,
            "if(n.type==='checkbox'&&!open(n))change(n,n.value,!n.checked);else "
        ),
        enabled = enabled,
        click = if drawings.any && !mouse.event {
            "click?.()"
        } else {
            crate::active::events::replay_click(mouse.event, mouse.offsets)
        },
        library = library.unwrap_or_default(),
        begin = begin,
        export = export,
        restore = restore,
        before = before,
        after = after,
        wait = if cooperative { "async" } else { "" },
    )
}

/// How long a start draws before it lets the browser paint and take input.
const SLICE_MS: u32 = 24;

/// A page that hides its rows until the script knows the screen starts at once. A page of an
/// address with its own state gives way to what a person can see, and any other to all other work.
/// A press that waits for the start ends the pauses.
const YIELD_BOOT: &str = concat!(
    "const pause=()=>globalThis.scheduler?.postTask?scheduler.postTask(()=>{},{priority:background?'background':'user-visible'}):",
    "new Promise(done=>{const {port1,port2}=new MessageChannel();",
    "port1.onmessage=()=>{port1.close();port2.close();done()};port2.postMessage(0)});",
    "const shown=!document.querySelector('style[data-exact-viewport-pending]'),background=shown&&!rs&&!location.search&&!location.hash;",
    "if(shown&&!held.length){await pause();if(!r.isConnected)return;}"
);

/// The runtime module's own bindings, which shared code may not read as globals.
const RUNTIME_NAMES: [&str; 5] = [
    "regionPaths",
    "regionOpening",
    "regionLoaded",
    "regionLoads",
    "regionModule",
];

pub(crate) fn in_tab_panel(plan: &Plan, region_id: exact_plan::RegionsId) -> bool {
    let row = plan.region(region_id);
    crate::mode::dom_parent(plan, row.parent, row.arm)
        .is_some_and(|parent| crate::output::is_tabpanel(plan, parent.0 as usize))
}

/// Only a tab panel may defer visits to unloaded routes (LLP 1243.001 D4).
/// An ordinary list can display all the stacks at once.
pub(crate) fn tab_panel_active_expr(
    plan: &Plan,
    region_id: exact_plan::RegionsId,
    scope: &crate::expr::Scope,
    joined: bool,
) -> Option<String> {
    let (_, depth) = crate::route_scroll::entry_frame(plan, region_id).flatten()?;
    if !in_tab_panel(plan, region_id) {
        return None;
    }
    let tab = scope.item(depth, joined)?;
    Some(format!(
        "typeof globalThis.__exactLoaded==='undefined'||nav[0]==={tab}[0]||{tab}[1].some(e=>globalThis.__exactLoaded.has(e[1]))"
    ))
}

/// The inline boot, around the runtime's address and the document's routes, each with its
/// module, the document's own first. It fetches them all at once. A press on a link navigates
/// natively; any other press is held for the activation with the values its fields held when
/// it was pressed, and a failed fetch refuses the presses held until then. Artwork can be
/// replaced when a shared component mounts or an earlier press changes an image source.
/// Keep its original control. An HTML element inside a drawing keeps its own press.
/// The boot keeps the media events, which do not happen again. A callback carries its own
/// target. Hold it on the root so replay never looks for a replacement when its original
/// element is gone.
fn boot(
    runtime: &str,
    routes: &[(&str, &str)],
    mouse: Mouse,
    drawings: Pressed,
    cold: ColdControls,
    markup: &[u8],
    asked: bool,
) -> String {
    let imports: String = routes
        .iter()
        .map(|(_, path)| format!(",import({})", resource::quote(path)))
        .collect();
    let names: Vec<_> = routes.iter().map(|(route, _)| *route).collect();
    let names = serde_json::to_string(&names).unwrap();
    let runtime = resource::quote(runtime);
    let open =
        format!("Promise.all([import({runtime}){imports}]).then(([m])=>m.default(s,{names},d))");
    // A field, and a button that names the popover or dialog it opens, need no activation.
    let native = pick(
        asked,
        ",input,textarea,select,label,[popovertarget],[commandfor]",
    );
    capture("", &open, native, mouse, drawings, cold, markup)
}

fn capture(
    setup: &str,
    open: &str,
    native: &str,
    mouse: Mouse,
    drawings: Pressed,
    cold: ColdControls,
    markup: &[u8],
) -> String {
    let media = cold.media;
    let logged = cold.media_log && cold.edits();
    // Only fields in the opening markup can receive edits before activation.
    let mut fields = BTreeSet::new();
    for tag in markup.split(|&b| b == b'<').skip(1) {
        match tag.split(|&b| b == b' ' || b == b'>').next() {
            Some(b"input") => fields.insert("input:not([type=file])"),
            Some(b"select") => fields.insert("select"),
            Some(b"textarea") => fields.insert("textarea"),
            _ => continue,
        };
    }
    let values = if fields.is_empty() {
        "[]".to_owned()
    } else {
        let selector = resource::comma(fields);
        format!("Array.from(r.querySelectorAll('{selector}'),n=>[n,n.value,n.checked])")
    };
    format!(
        concat!(
            "<script>{{{setup}const s=document.currentScript,r=s.parentNode,d=e=>{{",
            "if(e){{if(e.target.closest('a[href]{native}'))return;",
            "e.preventDefault();e.stopImmediatePropagation();{icon}{point}d.held.push([{pressed},d.values(){event}]);}}",
            "{open}.catch(e=>{{{refuse};console.error(e)}})}};",
            "d.values=()=>{snapshot}{values}{end};",
            "{take}{defer}d.held=[];r.addEventListener('click',d,true);d()}}",
            "</script>"
        ),
        refuse = if media {
            "d.held&&=d.held.filter(x=>x[2]?.call)"
        } else {
            "d.held=[]"
        },
        snapshot = pick(logged, "Object.assign("),
        end = pick(logged, ",{end:r._log.length})"),
        defer = pick(cold.deferred_media, "d.defer=true;"),
        take = pick(media, "r._boot=send=>d.held?.[0]&&d.held.push([r,d.values(),send]);"),
        icon = pick(
            drawings.fallback,
            "const t=e.target,a=t.click?t.matches('img')&&t:t.closest('svg[data-k]'),n=a&&a.closest('button,[role]:not([role=img])')||a||t;"
        ),
        point = crate::active::events::hold_point(mouse.offsets),
        pressed = if drawings.fallback { "n" } else { "e.target" },
        event = match (drawings.redrawn, mouse.event) {
            (true, _) => ",e,n.parentNode",
            (_, true) => ",e",
            _ => "",
        },
        setup = setup,
        open = open,
        native = native,
        values = values,
    )
}

/// Move the session's URL reader to the boot unless an early request already supplies it.
pub(crate) fn shell_codec(plan: &Plan, launch: bool, activation: &mut String) -> String {
    if launch {
        return "document.currentScript.parentElement.exactLaunchScript.exactLaunch".into();
    }
    let encoder = pick(crate::routes::prelude_encodes(plan), ",urlEncode");
    let decoder = pick(
        crate::route_window::enabled(plan)
            && plan.route_params.iter().any(|p| p.is_query && p.identity),
        ",urlDecode",
    );
    let names = format!("routeRows,paramNames,routePathname,routeURL{encoder}{decoder}");
    activation.push_str(&format!("const {{{names}}}=r.codec;"));
    let prelude = crate::routes::url_prelude(plan);
    format!("document.currentScript.parentElement.codec=(()=>{{{prelude}return{{{names}}}}})()")
}

fn shell_boot(
    plan: &Plan,
    runtime: &str,
    manifest: &str,
    codec: &str,
    mouse: Mouse,
    drawings: Pressed,
    cold: ColdControls,
    markup: &[u8],
) -> String {
    let continuation = super::continuation_declaration(runtime);
    let manifest = crate::sanitize::escape_inline_script(manifest);
    let mut setup = format!("{continuation}const regionPaths={manifest};const codec={codec};");
    // Only stack views can draw an ancestor on a direct visit.
    let parents = if !crate::active::reached(plan).stack {
        String::new()
    } else {
        let root = crate::routes::first_root(plan).unwrap();
        // A literal can own a captured parent's URL. The formatter checks ownership.
        let check = pick(
            plan.facts.route_options.reserve_literals && crate::routes::has_pattern_shell(plan),
            "if(p.parts.some(k=>k.startsWith(':')))try{codec.routePathname(p,d.params)}catch{continue}",
        );
        format!("const rows=codec.routeRows;for(let p=d.row.notfound?rows[{root}]:rows[d.row.parent];p;p=rows[p.parent]){{{check}names.push(p.name)}}")
    };
    setup.push_str(&format!(
        "const opening=()=>{{const d=codec.routeURL(location.pathname+location.search,true),names=[d.row.name];{parents}return names}};"
    ));
    let open = concat!(
        "Promise.resolve().then(()=>{let names;try{names=opening()}",
        "catch(e){r.removeEventListener('click',d,true);r.textContent=JSON.stringify(e);return}",
        "return Promise.all([import(regionContinuation),...names.map(n=>import(regionPaths[n]))])",
        ".then(([m])=>m.default(s,names,d,regionPaths))})"
    );
    capture(&setup, open, "", mouse, drawings, cold, markup)
}

/// The routes a cold entry of `route` stands on, itself first: its parents, and the root under
/// a not-found route, as the router opens it.
pub(crate) fn chain<'p>(plan: &'p Plan, route: usize) -> Vec<&'p str> {
    let row = &plan.routes[route];
    let mut chain = vec![plan.str(row.name)];
    let mut parent = match row.notfound {
        true => crate::routes::first_root(plan),
        false => row.parent.map(|p| p.0 as usize),
    };
    while let Some(at) = parent {
        chain.push(plan.str(plan.routes[at].name));
        parent = plan.routes[at].parent.map(|p| p.0 as usize);
    }
    chain
}

/// Whether a routed app's documents share modules: the data rule admits it, and they serve
/// more than one authored route, so that a split has something to share. The compiler says
/// whether it wrote the `notfound` route, having merged every file the app loads.
pub(crate) fn admitted(
    plan: &Plan,
    documents: &[(String, String)],
    map: &contract::SourceMap,
) -> bool {
    if plan.facts.route_options.client_shell {
        return documents.len() == 1
            && plan.route_guards.is_empty()
            && !plan.routes.iter().any(|r| r.tab)
            && plan.routes.iter().filter(|r| !r.notfound).nth(1).is_some()
            && crate::routes::activated(plan, false)
            && super::data_eligible(plan)
            && !crate::routes::standalone(plan);
    }
    let written = map.wrote_notfound();
    #[cfg(test)]
    let written = written && !plan.facts.publication_work.count_written_notfound;
    shares(plan, documents, written) && super::data_eligible(plan)
}

/// Whether documents serve more than one authored route, or at least two concrete
/// documents of a `pages="@static"` route (`LLP 1243.001` D4). Concrete entries of a
/// non-`pages=` route remain unsplit, and a compiler-written `notfound` route when
/// `written` (LLP 1116.009 D2) is not counted as an authored route.
fn shares(plan: &Plan, documents: &[(String, String)], written: bool) -> bool {
    #[cfg(test)]
    if plan.facts.publication_work.count_data_documents {
        return documents.len() > 1;
    }
    let fallback = plan.route_index().fallback();
    let mut routes = documents.iter().filter_map(|(url, _)| {
        let route = plan.route_pattern(url).or(fallback)?;
        (!written || !plan.routes[route].notfound).then_some(route)
    });
    let Some(first) = routes.next() else {
        return false;
    };
    routes.any(|r| r != first || crate::static_pages::is_static_pages_route(plan, &plan.routes[r]))
}

fn activation_body<'a>(html: &'a [u8], range: Range<usize>, file: &str) -> Result<&'a str, String> {
    html.get(range)
        .and_then(|bytes| std::str::from_utf8(bytes).ok())
        .and_then(|activation| activation.strip_prefix(crate::expr::SCRIPT_START))
        .and_then(|rest| rest.strip_suffix(SCRIPT_END))
        .ok_or_else(|| format!("Expected one emitted script for the activation in {file}"))
}

const EXPORT: &str = "export default ";
const MISSING: &str = "Missing route activation";

/// A browser compiles a function in parentheses with its module, away from the page's thread. It only looks for the
/// end of another function, and has to read all of it on that thread at the first call.
fn eager(function: &str) -> String {
    format!("({function})")
}

fn route_module(body: &str, _census: &Census) -> String {
    #[cfg(test)]
    if _census.publication_work.evaluate_in_data_module {
        return format!("export default function(r){{{body}eval('0');}}");
    }
    format!("export default function(r){{{body}}}")
}

// The listener stays in each module and the capture and stamp functions can
// move to the library. Match comments so a field's label can quote a hook.
// The documents tell which parts for early media events they need (`crate::media::parts`).
fn select_parts<'a>(
    source: &'a str,
    moved: bool,
    media: &[(&str, bool)],
) -> Result<std::borrow::Cow<'a, str>, String> {
    let parts = || media.iter().copied().chain([("split-blur", moved)]);
    if !parts().any(|(name, _)| source.contains(&format!("/*{name}{{*/"))) {
        return Ok(source.into());
    }
    let allocator = oxc_allocator::Allocator::default();
    let parsed = oxc_parser::Parser::new(&allocator, source, oxc_span::SourceType::mjs())
        .with_options(oxc_parser::ParseOptions {
            allow_return_outside_function: true,
            ..Default::default()
        })
        .parse();
    if let Some(error) = parsed.diagnostics.first() {
        return Err(format!("A route session does not parse: {error:?}"));
    }
    let mut cuts = Vec::new();
    for comment in &parsed.program.comments {
        let start = comment.span.start as usize;
        let body = comment.span.end as usize;
        let mark = &source[start..body];
        if let Some((name, keep)) = parts().find(|(name, _)| mark == format!("/*{name}{{*/")) {
            let close = format!("/*}}{name}*/");
            let end = source[body..]
                .find(&close)
                .ok_or_else(|| format!("Missing end of {name}"))?;
            let end = body + end..body + end + close.len();
            if keep {
                cuts.extend([start..body, end]);
            } else {
                cuts.push(start..end.end);
            }
        }
    }
    Ok(super::data_library::splice(source, 0..source.len(), &[], &cuts).into())
}

/// Splits every document whose activation was emitted in module form. A route whose
/// documents emitted different activations keeps them inline, bound to their own script.
pub(crate) fn split(
    plan: &Plan,
    documents: &[(String, String)],
    activations: &BTreeMap<String, Range<usize>>,
    files: &mut Files,
    census: &mut Census,
    import_map: &mut crate::chunk_api::ImportMap,
) -> Result<crate::native_route::SplitOutcome, String> {
    let mut outcome = crate::native_route::SplitOutcome::default();
    let fallback = plan.route_index().fallback();
    let mut routes: BTreeMap<&str, (Option<String>, bool)> = BTreeMap::new();
    let mut placed = Vec::new();
    for (url, file) in documents {
        let Some(range) = activations.get(file) else {
            continue;
        };
        let index = plan
            .route_pattern(url)
            .or(fallback)
            .ok_or_else(|| format!("{file} serves no route"))?;
        let route = plan.str(plan.routes[index].name);
        let html = files.get(file).ok_or("Missing data split document")?;
        let module = route_module(activation_body(html, range.clone(), file)?, census);
        let (shared, agrees) = routes.entry(route).or_insert((None, true));
        *agrees &= shared.as_ref().is_none_or(|first| *first == module);
        shared.get_or_insert(module);
        placed.push((file.clone(), index, range.clone()));
    }
    let mut modules: BTreeMap<&str, String> = routes
        .into_iter()
        .filter_map(|(route, (module, agrees))| Some((route, module.filter(|_| agrees)?)))
        .collect();
    let mut views = BTreeMap::new();
    let shell = census.shell_codec.is_some();
    let shared = if shell || modules.len() > 1 {
        super::data_library::share(&modules, &RUNTIME_NAMES)?
    } else {
        None
    };
    let library = match shared {
        Some((library, split)) => {
            modules = split;
            let split = super::data_arms::split(&library, &modules, &mut views, plan, census)?;
            let mut library = format!("const regionLibrary={};", eager(&split.unwrap_or(library)));
            if !views.is_empty() {
                share_start(&mut library, &mut modules)?;
            }
            Some(library)
        }
        None => None,
    };
    let moved = !views.is_empty();
    if shell {
        if !moved {
            return Ok(outcome);
        }
        // The shell has one activation. Extract it once before adding each view.
        let start = modules.values().next().unwrap();
        modules = plan
            .routes
            .iter()
            .map(|r| (plan.str(r.name), start.clone()))
            .collect();
    }
    let mut media = false;
    let mut sources = false;
    let mut deferred = false;
    for (file, index, _) in &placed {
        if modules.contains_key(plan.str(plan.routes[*index].name)) {
            if let Some(cold) = census.cold_documents.get(file) {
                media |= cold.media;
                deferred |= cold.deferred_media;
                sources |= cold.early.sources;
            }
        }
    }
    let early = crate::media::parts(media, false, sources);
    let library = library
        .as_deref()
        .map(|text| select_parts(text, moved, &early))
        .transpose()?;
    let mut region_files = Files::new();
    let mut templates = BTreeMap::new();
    for (route, module) in &mut modules {
        let activation = module.strip_prefix(EXPORT).ok_or(MISSING)?;
        *module = format!("{EXPORT}{};", eager(activation));
        #[cfg(test)]
        if census.publication_work.duplicate_data_runtime {
            module.push_str(library.as_deref().unwrap_or_default());
        }
        if let Some(view) = views.get(*route) {
            module.push_str(view);
        }
        templates.insert(
            *route,
            chunk(
                &mut region_files,
                select_parts(module, moved, &early)?.into_owned(),
            ),
        );
    }
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for (name, view) in &views {
        let name = name.as_str();
        if let Some(group) = name.strip_prefix(GROUP) {
            templates.insert(
                name,
                chunk(
                    &mut region_files,
                    select_parts(view, true, &early)?.into_owned(),
                ),
            );
            for member in group.split('+') {
                groups.entry(member).or_default().push(name);
            }
        }
    }
    let manifest = serde_json::to_string(&templates).unwrap();
    let drawings = pressed(plan);
    let mouse = Mouse {
        event: drawings.in_control || plan.takes_mouse_record(),
        offsets: plan.uses_mouse_offsets(),
    };
    let checkbox = plan.view_nodes().any(|(site, _)| {
        let kind = crate::projection::props::literal(plan, site, PropId::Type);
        matches!(kind.as_deref(), Some("checkbox" | "switch"))
    });
    let cooperative = census.cooperative_boot;
    let asked = plan.facts.route_options.external_script;
    let enabled = if drawings.in_control {
        "&&!n.closest(':disabled:not(fieldset),[inert]')"
    } else {
        pick(mouse.event, "&&!n.closest(':disabled:not(fieldset)')")
    };
    let mut source = runtime(
        library.as_deref(),
        &crate::control_emission::disabled_guard(
            enabled,
            mouse.event && !plan.disabled_fieldsets().is_empty(),
        ),
        plan.facts.tab_keys.replay_arrow(),
        mouse,
        drawings,
        checkbox,
        media,
        &groups,
        cooperative,
        deferred,
        shell,
    );
    if !shell {
        source.insert_str(0, &format!("const regionPaths={manifest};"));
    }
    let runtime = chunk(&mut region_files, source);
    let integrity = cold::integrity(region_files.keys().map(String::as_str));
    #[cfg(test)]
    let integrity = {
        let mut integrity = integrity;
        if census.publication_work.omit_data_integrity {
            integrity.remove(&format!("/{}", templates.values().next().unwrap()));
        }
        integrity
    };
    let map = cold::Map::new(integrity, None);
    let mut entries = serde_json::Map::new();
    for (file, index, range) in placed {
        let html = files.get_mut(&file).ok_or("Missing data split document")?;
        let route = plan.str(plan.routes[index].name);
        let cold = census
            .cold_documents
            .get(&file)
            .copied()
            .unwrap_or_default();
        let Some(template) = templates.get(route) else {
            // Give the inline activation the same root as the module.
            let parts = crate::media::parts(cold.media, true, cold.early.sources);
            let body = activation_body(html, range.clone(), &file)?;
            let inline = format!(
                "{}const r=document.currentScript.parentElement;document.currentScript.remove();{}{}",
                crate::expr::SCRIPT_START,
                select_parts(body, false, &parts)?,
                SCRIPT_END
            );
            html.splice(range, inline.bytes());
            if cold.media {
                // The rest of the document can quote the hooks that go with the boot.
                let text = std::str::from_utf8(html).map_err(|error| error.to_string())?;
                let (before, rest) = text
                    .split_once(crate::control::RECORDER)
                    .ok_or("Missing recorder of early media events")?;
                let recorder = rest.split("</script>").next().unwrap_or_default();
                let start = before.len() + crate::control::RECORDER.len();
                let range = start..start + recorder.len();
                let recorder = recorder
                    .replace(crate::media::HELD, "")
                    .replace(crate::media::HELD_SUBMIT, "");
                html.splice(range, recorder.bytes());
            }
            continue;
        };
        // Its own module, and the module of each route below it that holds a view of its own.
        let mut routes: Vec<(&str, &str)> = vec![];
        for name in chain(plan, index) {
            let Some(path) = templates.get(name) else {
                continue;
            };
            if routes.is_empty() || views.contains_key(name) {
                routes.push((name, path));
            }
            for &group in groups.get(name).into_iter().flatten() {
                if !routes.iter().any(|(key, _)| *key == group) {
                    routes.push((group, &templates[group]));
                }
            }
        }
        let markup = &html[..range.start];
        let mouse = Mouse {
            event: mouse.event || plan.facts.tab_keys.menus(),
            ..mouse
        };
        let boot = if let Some(codec) = &census.shell_codec {
            shell_boot(
                plan, &runtime, &manifest, codec, mouse, drawings, cold, markup,
            )
        } else {
            boot(&runtime, &routes, mouse, drawings, cold, markup, asked)
        };
        // The boot is the document's last script: without these its modules wait for the markup.
        let hints = if asked {
            let links: String = std::iter::once(runtime.as_str())
                .chain(routes.iter().map(|(_, path)| *path))
                .map(|path| {
                    let digest = cold::sri(path);
                    format!(r#"<link rel="modulepreload" href="/{path}" integrity="{digest}">"#)
                })
                .collect();
            crate::output::link_in_head(html, &links)
        } else {
            0
        };
        let range = range.start + hints..range.end + hints;
        map.attach(import_map, &file, range.start);
        html.splice(range, map.markup.bytes().chain(boot.bytes()));
        entries.insert(
            file.clone(),
            serde_json::json!({"template": format!("/{template}"), "press": false, "route": route}),
        );
        outcome.scripted.push(file);
    }
    if outcome.scripted.is_empty() {
        return Ok(outcome);
    }
    let mut manifest = super::manifest(plan, &templates, entries);
    manifest["continuation"] = format!("/{runtime}").into();
    manifest["press"] = serde_json::Value::Null;
    manifest["shared_url"] = serde_json::Value::Null;
    manifest["data"] = true.into();
    if shell {
        manifest["client_shell"] = true.into();
    }
    census.regions = Some(manifest);
    files.append(&mut region_files);
    Ok(outcome)
}

/// Different views give otherwise identical modules different hashes. Publish their
/// common startup once, leaving the call in place so only the opening route runs it.
fn share_start(library: &mut String, modules: &mut BTreeMap<&str, String>) -> Result<(), String> {
    let Some(start) = modules.values().next() else {
        return Ok(());
    };
    if !modules.values().all(|module| module == start) {
        return Ok(());
    }
    let activation = super::data_library::read(start)?;
    if activation
        .globals
        .iter()
        .any(|(name, _)| RUNTIME_NAMES.contains(&name.as_str()))
    {
        return Ok(());
    }
    let function = eager(start.strip_prefix(EXPORT).ok_or(MISSING)?);
    library.push_str(&format!("regionLibrary.start={function};"));
    for module in modules.values_mut() {
        *module = concat!(
            "export default function(r,regionLibrary){",
            "return regionLibrary.start.call(this,r,regionLibrary)}"
        )
        .into();
    }
    Ok(())
}

#[cfg(test)]
#[path = "data_split_tests.rs"]
mod tests;

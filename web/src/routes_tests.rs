use super::*;
use std::fmt::Write as _;

#[allow(dead_code)]
#[path = "../tests/support/activation.rs"]
mod activation;

#[test]
fn seeded_scroller_mount_template_rejects_an_absent_or_duplicate_part() {
    let source = include_str!("mutation-dom.js");
    let part = "/*control.mount*/";
    let values = [("mount", "routeScrollAdd(node);")];
    assert!(crate::control_emission::parts(source, &values).is_ok());
    for seed in ["".into(), part.repeat(2)] {
        let changed = source.replace(part, &seed);
        let refusal = crate::control_emission::parts(&changed, &values).unwrap_err();
        assert!(refusal.contains(part), "{refusal}");
    }
}

#[test]
fn seeded_only_a_single_permanent_scroller_can_stop_at_the_first_match() {
    let source = include_str!("../tests/workloads/routes.contract");
    let clipped = r#"      box overflow="hidden"
      box overflow-x="clip" overflow-y="visible"
"#;
    for (extra, single) in [
        ("scroll height=80", true),
        ("scroll height=80\n      scroll height=80", false),
        ("for n in range(8) key=n\n        scroll height=80", false),
        ("if count == 0\n        scroll height=80", false),
    ] {
        let app = format!("{source}{clipped}      {extra}\n");
        let page = crate::expr_tests::build(&app).unwrap();
        let check =
            |step: &str, expected| assert_eq!(page.contains(step), expected, "{extra}: {step}");
        check("old.focusVisit===fields.focusVisit", false);
        check("r.querySelectorAll(routeScrollQuery)", !single);
        if single {
            check("node.scrollLeft=0;node.scrollTop=0;", false);
        }
        // Restore the saved pair directly. Reset only an owner without a record.
        for step in [
            "recentPush?.visit===id",
            "routeScrollRestore(true,true);",
            "r.querySelector(routeScrollQuery)",
            "nodes:routeScrollers().map(n=>",
            "let [owner]=routeScrollers();",
            "if(routeShown(node)){if(owner===node)owner=null;place(node,x,y);",
            "if(owner)place(owner,0,0);",
        ] {
            check(step, single);
        }
    }
}

#[test]
fn seeded_navigation_hooks_refuse_missing_and_duplicate_anchors() {
    let original = include_str!("route-links.js");
    for anchor in [
        "/*action*/",
        "/*owner*/",
        "/*native-link*/",
        "/*external*/",
        "/*raw-hash*/",
        "/*stack-hash*/",
        "/*listener*/",
        "/*startup*/",
        "/*fragment*/\n",
    ] {
        assert_route_hook_seeds(original, anchor, &[(anchor, "")]);
    }
}

fn assert_route_hook_seeds(source: &str, anchor: &str, hooks: &[(&str, &str)]) {
    assert!(crate::bindings::hooks(source, hooks).is_ok());
    for replacement in [String::new(), anchor.repeat(2)] {
        let changed = source.replace(anchor, &replacement);
        let refusal = crate::bindings::hooks(&changed, hooks).unwrap_err();
        assert!(refusal.contains(&format!("{anchor:?}")), "{refusal}");
        eprintln!("{refusal}");
    }
}
#[test]
fn seeded_shared_route_hooks_refuse_missing_and_duplicate_anchors() {
    let session = include_str!("route-session.js");
    for anchor in ["/*route.path*/", "/*route.valid*/", "/*route.ancestor*/"] {
        assert_route_hook_seeds(session, anchor, &[(anchor, "")]);
    }
    let valid = "/*route.valid*/";
    assert_route_hook_seeds(include_str!("region-capture.js"), valid, &[(valid, "")]);
}

#[test]
fn seeded_plain_heading_hooks_refuse_missing_and_duplicate_anchors() {
    let plan =
        contract::compile(include_str!("../../apps/web-fixture/routes/app.contract")).unwrap();
    let plan = Plan::new(&plan);
    let retained = crate::route_scroll::enabled(&plan);
    let kinds = scroll_kinds(&plan);
    let source =
        scroll_session(&plan, &kinds, retained, true, false, false, (false, false)).unwrap();
    let emitted = session(&plan, Default::default()).unwrap();
    assert!(emitted.contains("function routeHeading(node)"));
    for &(anchor, _) in PLAIN_HEADING {
        assert_route_hook_seeds(&source, anchor, PLAIN_HEADING);
    }
    assert_route_hook_seeds(&source, HEADING_CHILD, &[(HEADING_CHILD, "")]);
}

#[test]
fn a_box_in_the_slot_of_a_shared_component_is_found_by_its_use() {
    let lines = "      text \"Line\"\n".repeat(80);
    let source = format!(
        r#"routes nav:
  home "/"
component App:
  view:
    column:
      Pane()
      Pane()
component Pane:
  view:
    column:
      Card():
        column overflow-y="auto":
          text "Top"
{lines}component Card:
  slot
  view:
    column:
      children
"#
    );
    let plan = contract::compile(&source).unwrap();
    let plan = Plan::new(&plan);
    let boxes = scroll_kinds(&plan);
    assert!(boxes[0] * 10 < plan.nodes.len(), "{boxes:?}");
    let selector = crate::route_scroll::scroll_selector(&plan, &boxes, false);
    let uses = format!(r#"[data-k^="n{}:"]"#, boxes[0]);
    assert!(selector.contains(&uses), "{selector}");
}

#[test]
fn route_source_stays_within_its_ceiling() {
    crate::recorded::assert_route_source(&crate::recorded::ratchets());
}

#[test]
fn routed_helpers_hold_their_raw_and_brotli_ceilings() {
    use std::io::Write;
    let source = include_str!("../../apps/web-fixture/routes/links/app.contract");
    let links = contract::compile(source).unwrap();
    let navigate = contract::compile(include_str!(
        "../../apps/web-fixture/routes/navigate/app.contract"
    ))
    .unwrap();
    let (links, navigate) = (Plan::new(&links), Plan::new(&navigate));
    // A path() is never empty. Exercise the default tint with a removable destination.
    let dynamic = contract::compile(&source.replace(
        r#"href="/about""#,
        r#"href=(choice == "a" ? "/about" : "")"#,
    ))
    .unwrap();
    let view = crate::resource::children(&Plan::new(&dynamic), None, None, &mut Census::default())
        .unwrap();
    let start = view
        .find("((v)=>{if(v==='inherit')")
        .expect("live default link tint");
    let ink = &view[start..];
    let end = ink.find("})(").unwrap() + 2;
    let links_script = navigation_helpers(&links, false, false, "", false, false).unwrap();
    let navigate_script = navigation_helpers(&navigate, false, false, "", false, false).unwrap();
    let helpers = [
        ("routed_link_ink", ink[..end].to_owned()),
        ("routed_link_input", links_script),
        ("navigate_input", navigate_script),
        (
            "navigate_attachment",
            crate::active::events::runtime_for_plan(
                &navigate,
                navigate.multiple_handlers(),
                false,
                String::new(),
                crate::press_keys::selected(&navigate),
                false,
            ),
        ),
        ("routed_href", include_str!("route-href.js").into()),
        (
            "fragment_href",
            crate::sanitize::fragment_href_runtime_js(&[]),
        ),
    ];
    let limits: toml::Value = crate::recorded::ratchets();
    let mut failures = vec![];
    for (name, source) in helpers {
        let mut compressed = vec![];
        {
            let mut encoder = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
            encoder.write_all(source.as_bytes()).unwrap();
        }
        println!(
            "HELPER_BYTES {name} {}/{} raw/Brotli",
            source.len(),
            compressed.len()
        );
        for (key, size) in [("raw", source.len()), ("brotli", compressed.len())] {
            let limit = limits[name][key].as_integer().unwrap() as usize;
            let accepts = |size| size <= limit;
            if !accepts(size) {
                failures.push(format!("{name}.{key}: {size}/{limit}"));
            }
            assert!(!accepts(limit + 1), "growth seed");
            assert!(accepts(0), "shrinkage");
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn seeded_instance_commit_requires_one_patch() {
    let commit = "patch(r,prepared);";
    let wire = |tail| kept::wire(tail, commit, true);
    let runtime = include_str!("mutation.js");
    let wired = wire(runtime.into()).unwrap();
    assert!(wired.contains("patch(r,prepared);keptFinish();"));
    for seed in [String::new(), commit.repeat(2)] {
        let error = wire(runtime.replace(commit, &seed)).unwrap_err();
        assert!(error.contains(commit), "{error}");
    }
}

#[test]
fn seeded_initializer_hooks_refuse_missing_and_duplicate_anchors() {
    for own in [false, true] {
        let runtime = select_template(include_str!("route-instances.js"), "mixed-kept", own);
        let runtime = select_template(&runtime, "owner-kept", own);
        for anchor in ["function routeLocal(slot,key){", "{value:read()[slot]}"] {
            assert_route_hook_seeds(&runtime, anchor, &[(anchor, "")]);
        }
    }
}

#[test]
fn seeded_fallback_root_hook_refuses_missing_and_duplicate_anchors() {
    let anchor = "/*fallback.root*/";
    for expanded in [false, true] {
        let source = select_template(include_str!("route-session.js"), "fallback", true);
        let source = select_template(&source, "tabs", expanded);
        assert_route_hook_seeds(&source, anchor, &[(anchor, "routeRows[0]")]);
    }
}

#[test]
fn fragment_link_tracks_page_failure_messages() {
    let compiled = contract::compile(
        r#"component App:
  resource feed = read(cursor)
    pages cursor: string
    next page => some(page)
    limit 3
    as shape string
  derive message = match failureMore(feed) { case some(f) => f.message, case none => "" }
  derive status = failedMore(feed)
  view:
    text message
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    assert!(fragment_link(&plan, plan.derives[0].body));
    assert!(!fragment_link(&plan, plan.derives[1].body));
}

#[test]
fn only_a_link_that_can_miss_every_route_selects_the_mark_for_the_browser() {
    let opens = |more: &str, link: &str| {
        let app = format!(
            r#"routes nav:
  home "/"
  item "/items/:id: uint"
  zero "/files/0"
  search "/search" ?q: string
  doc "/docs/:slug" render=build pages=["a", "b"]
  {more}
component App:
  state to = "/"
  state id = 3
  state shown = "/items/3"
  state listed = "/docs/a"
  action choose(address: string):
    to = address
    listed = "/docs/c?page=2"
    id = id + 1
    shown = "/items/4#top"
  view:
    column:
      Go(address="/items/3")
      Go(address="/")
      link "Open" href={link}
component Go(address: string):
  view:
    link "Go" href=address
"#
        );
        let compiled = contract::compile(&app).unwrap_or_else(|e| panic!("{link}: {e:?}"));
        opens_unmatched(&Plan::new(&compiled))
    };
    let missing = [
        "to",
        "listed",
        "\"/\"\n      Go(address=to)",
        r#"(id == 3 ? "/" : `/files/${encodeRouteSegment(to)}`)"#,
        r#"(id == 3 ? "/" : `${shown}/report.pdf`)"#,
        r#"(id == 3 ? "/" : shown.replaceAll("items", "files"))"#,
    ];
    assert_eq!(missing.map(|link| opens("", link)), [true; 6]);
    let known = [
        r#"path("item", id)"#,
        r#"`mailto:${to}`"#,
        r#"path("doc", id == 3 ? "a" : "b")"#,
        r#"path("search", q=to)"#,
        "shown",
        r##"(id == 3 ? "/" : (shown + "#top"))"##,
    ];
    assert_eq!(known.map(|link| opens("", link)), [false; 6]);
    assert!(!opens("notfound render=build", "to"));
}

#[test]
fn seeded_fragment_href_hook_refuses_missing_and_duplicate_names() {
    let source = include_str!("route-href.js");
    let anchor = "function routeHref(";
    assert!(fragment_href(source).is_ok());
    for replacement in [String::new(), anchor.repeat(2)] {
        assert!(fragment_href(&source.replace(anchor, &replacement)).is_err());
    }
}

#[test]
fn visit_mount_emits_one_route_frame() {
    let source = include_str!("../tests/routes/history.contract");
    let (_temp, request) = crate::regressions_tests::fixture(source);
    let site = crate::prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    let html = activation::expand(html, |f| String::from_utf8(site.files[f].clone()).unwrap());
    assert_eq!(html.matches("'data-route-frame':k").count(), 1);
}

#[test]
fn a_key_reading_only_an_outer_item_does_not_select_the_framed_heading_walk() {
    let plan = contract::compile(
        r#"routes nav
  home "/"
    detail "/detail"
component App
  state count = 0
  action open
    nav = push(nav, "/detail")
  action follow(url: string)
    nav = go(nav, url)
  view
    column navigationKey=`${top(nav).id}` navigate=follow
      button press=open
        text `${count}`
      for visit in stack(nav) key=visit.id
        for item in [1] key=item
          column navigationKey=`${visit.id}`
            text `${item}`
"#,
    )
    .unwrap();
    let plan = Plan::new(&plan);
    assert!(!plan.nodes.iter().any(|node| entry_frame(&plan, &node)));
    let script = session(&plan, Default::default()).unwrap();
    assert!(
        script.contains("function routeHeading(node)"),
        "plain heading walk"
    );
    assert!(
        script.contains("].find(n=>(n._k??n.dataset.k).endsWith("),
        "keyed arrival pane"
    );
}

#[test]
fn visit_params_follow_the_published_continuation() {
    let source = include_str!("../tests/routes/cold-visit-reload.contract");
    let compiled = contract::compile(source).unwrap();
    let mut plan = Plan::new(&compiled);
    assert!(crate::regions::eligible(&plan) && crate::regions::can_defer(&plan));
    fn emits_params(plan: &Plan<'_>, deferred: bool, continuation: bool) -> bool {
        session(
            plan,
            Session {
                deferred_local: deferred,
                has_continuation: continuation,
                ..Default::default()
            },
        )
        .unwrap()
        .contains("const mint=(row,url,params")
    }
    assert!(!emits_params(&plan, false, false), "full entry");
    assert!(emits_params(&plan, true, true), "published continuation");
    plan.facts.development = true;
    assert!(!emits_params(&plan, false, false), "development entry");
    let forced = source
        .replace(
            "  view:\n",
            "  action pushDetail:\n    nav = push(nav, \"/detail\")\n  view:\n",
        )
        .replace(
            "      if top(nav).name == \"other\":",
            "      button press=pushDetail:\n        text \"Push detail\"\n      if top(nav).name == \"other\":",
        );
    let compiled = contract::compile(&forced).unwrap();
    let plan = Plan::new(&compiled);
    assert!(crate::regions::eligible(&plan) && !crate::regions::can_defer(&plan));
    assert!(!emits_params(&plan, true, false), "inline fallback");
    assert!(emits_params(&plan, true, true), "forced continuation");
}

#[test]
fn a_live_single_stack_uses_the_open_branch_only_for_open() {
    let compiled = contract::compile(include_str!(
        "../../apps/web-fixture/routes/links/app.contract"
    ))
    .unwrap();
    let mut plan = Plan::new(&compiled);
    for development in [false, true, false] {
        plan.facts.development = development;
        let source = session(&plan, Default::default()).unwrap();
        assert_eq!(source.contains("op==='open'||!stack.length"), development);
        assert_eq!(source.contains("op==='reset'"), development);
    }
}

fn project_viewport_on_workers(derives: &str, view: &str) -> String {
    let mut source = String::from(
        r#"type View = { width: number }
routes nav:
  home "/":
"#,
    );
    for n in 0..16 {
        writeln!(source, "    item{n} \"/p{n}\"").unwrap();
    }
    source.push_str(
        "  notfound render=build
component App:
  resource screen = exactViewport() as shape View
  state d0 = 0
",
    );
    source.push_str(derives);
    source.push_str(
        r#"  action follow(url: string):
    nav = go(nav, url)
  action inc:
    d0 = d0 + 1
  view:
    main(navigationKey=`${top(nav).id}`, navigate=follow):
      for e in stack(nav) key=e.id:
        column(navigationKey=`${e.id}`):
          button("Add", press=inc)
"#,
    );
    source.push_str(view);
    let publish = || {
        let (_dir, mut request) = crate::regressions_tests::fixture(&source);
        request.development = false;
        let mut census = Census::default();
        std::rc::Rc::get_mut(&mut census.publication_work)
            .unwrap()
            .available_threads = Some(4);
        let mut site = crate::prepare_recorded(&request, &mut census).unwrap();
        assert_eq!(census.publication_work.projection_threads.borrow().len(), 4);
        String::from_utf8(site.files.remove("p15/index.html").unwrap()).unwrap()
    };
    // Publish on Rust's default 2 MiB thread stack, which a session worker has,
    // whatever `RUST_MIN_STACK` gives the test's own thread.
    let caller = std::thread::Builder::new().stack_size(2 << 20);
    std::thread::scope(|scope| caller.spawn_scoped(scope, publish).unwrap().join().unwrap())
}

#[test]
fn route_projection_lowers_a_viewport_derive_chain_on_workers() {
    let mut derives = String::new();
    for n in 1..=32 {
        writeln!(derives, "  derive d{n} = d{} + screen.width", n - 1).unwrap();
    }
    let page = project_viewport_on_workers(&derives, "          text(`${d32}`)\n");
    for id in 0..32 {
        let declaration = format!("function d{id}(");
        assert_eq!(page.matches(&declaration).count(), 1, "{declaration}");
    }
}

fn check_conditional_columns(depth: usize, leaf: &str) {
    let mut view = String::new();
    let mut indent = "          ".to_owned();
    for n in 1..=depth {
        writeln!(view, "{indent}if d0 < {n}:\n{indent}  column:").unwrap();
        indent.push_str("    ");
    }
    writeln!(view, "{indent}{leaf}").unwrap();
    let page = project_viewport_on_workers("", &view);
    let (markup, script) = page.split_once("</main>").unwrap();
    assert!(markup.contains(">390</div>"));
    assert!(script.contains(&format!("s0<{depth}")));
    assert!(script.contains("s0+resources[0].value[0]"));
}

/// The longest chain a view may inline: 32 components that each pass `value` on.
fn forwarding_components() -> String {
    let mut view = String::from("C0(value=d0 + screen.width)\n");
    for n in 0..32 {
        writeln!(view, "component C{n}(value: number):").unwrap();
        writeln!(view, "  view:\n    if value > {n}:").unwrap();
        if n == 31 {
            view.push_str("      text(`${value}`)\n");
        } else {
            writeln!(view, "      C{}(value=value)", n + 1).unwrap();
        }
    }
    view
}

#[test]
fn route_projection_lowers_conditional_columns_on_workers() {
    check_conditional_columns(80, "text(`${d0 + screen.width}`)");
}

#[test]
fn route_projection_forwards_props_on_workers() {
    check_conditional_columns(1, &forwarding_components());
}

#[test]
#[ignore = "hourly: 126 conditional columns publish on workers"]
fn route_projection_lowers_nested_conditionals_on_workers() {
    check_conditional_columns(126, "text(`${d0 + screen.width}`)");
}

#[test]
#[ignore = "hourly: the forwarding components publish under 110 conditional columns"]
fn route_projection_forwards_props_through_conditional_components() {
    check_conditional_columns(110, &forwarding_components());
}

#[test]
fn route_tab_lookup_is_constant_time_and_multi_route_publishes() {
    let count = 8;
    let loader = include_str!("../tests/route-loading/loader-law.mjs");
    // Verify O(1) tab lookup across 8, 64, and 512 routes using the actual route-session.js source.
    let session_src = include_str!("route-session.js");
    let tab_block = session_src
        .strip_prefix("/*tabs{*/")
        .and_then(|rest| rest.split_once("/*}else{*/"))
        .map(|(yes, _)| yes)
        .expect("route-session.js tabs block");
    assert!(
        tab_block.contains("routeTabIndex") && tab_block.contains("routeTab("),
        "route-session.js must define indexed O(1) tab lookup"
    );
    assert!(
        !session_src.contains("this.tabs.find("),
        "routeShape must not linearly scan this.tabs on every stack read/write"
    );
    let probe = format!(
        r#"
{loader}
const origFind = Array.prototype.find;
let findCalls = 0;
Array.prototype.find = function(...args) {{ findCalls++; return origFind.apply(this, args); }};
function testSize(n) {{
  const routeRows = Array.from({{length: n}}, (_, i) => ({{ name: 'tab' + i, parts: ['tab' + i], parent: null, notfound: false }}));
  {tab_block}
  const tabs = routeRows.map((r, i) => [r.name, [[i, r.name, '/' + r.name, r.name, [], '']]]);
  const nav = routeShape({{ tabs, tab: 'tab' + (n - 1), next: n }});
  findCalls = 0;
  for (let iter = 0; iter < 50; iter++) {{
    const target = 'tab' + ((iter * 17) % n);
    nav.tab = target;
    const top = nav.stack.at(-1);
    if (top[1] !== target) throw Error('mismatch ' + top[1] + ' vs ' + target);
    const chosen = routeTab(nav.tabs, target);
    if (chosen[0] !== target) throw Error('select mismatch');
  }}
  return findCalls;
}}
const counts = [8, 64, 512].map(testSize);
if (counts.some(c => c !== 0)) throw Error('linear tab lookup: ' + counts);
Array.prototype.find = origFind;
process.stdout.write(sized(contract, {count}));
"#
    );
    let output = crate::tests::bun::run(&probe);
    assert!(
        output.status.success(),
        "O(1) tab lookup failed: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let source = std::str::from_utf8(&output.stdout).unwrap();
    let (_dir, mut request) = crate::regressions_tests::fixture(source);
    request.development = false;
    let built = crate::build_with_cold_entries(&request, crate::ColdEntries::CompareDeferred);
    assert_eq!(built.exit_code, 0, "count={count}: {:?}", built.findings);
    let templates = built.result["regions"]["templates"]
        .as_object()
        .expect("split templates");
    assert_eq!(templates.len(), count);
}

#[test]
fn seeded_route_source_contract_forbids_precommit_and_legacy_routers() {
    fn forbidden(source: &str) -> Option<&'static str> {
        ["precommitHandler", "NavigationPrecommitController"]
            .into_iter()
            .find(|token| source.contains(token))
    }
    for seed in [
        "event.intercept({async precommitHandler(c){}})",
        "typeof NavigationPrecommitController==='function'",
    ] {
        assert!(forbidden(seed).is_some(), "accepted {seed}");
    }

    let root = crate::recorded::root();
    let mut pending = vec![root.join("web/src")];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("rs" | "js" | "mjs")
            ) && !path.ends_with("routes_tests.rs")
            {
                let source = std::fs::read_to_string(&path).unwrap();
                if let Some(token) = forbidden(&source) {
                    panic!("{} contains {token}", path.display());
                }
            }
        }
    }
    assert!(!include_str!("routes.rs").contains("exact_route::canonical"));
    for retired in [
        "web/src/route-url.js",
        "host/web-js/router.js",
        "host/web/navigation/routes.js",
    ] {
        assert!(!root.join(retired).exists(), "retired router {retired}");
    }
}

#[test]
fn a_path_capture_supersedes_a_shared_query_only_on_its_route() {
    let compiled = contract::compile(
        r#"routes nav:
  home "/"
  extension "/extensions/:tld"
component App:
  view:
    column:
      text searchParam(top(nav), "tld")
      text searchParam(top(nav), "sort")
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    for url in [
        "/",
        "/?tld=org",
        "/extensions/com",
        "/extensions/com?sort=name",
    ] {
        assert_eq!(address(&plan, url).unwrap(), url);
    }
    let duplicate = "/extensions/com?tld=org";
    let refusal = exact_core_route::canonical_url(&compiled, Some(duplicate)).unwrap_err();
    assert_eq!(refusal.reason, exact_location::Reason::Duplicate);
    assert_eq!(address(&plan, duplicate).unwrap_err(), refusal.to_string());
}

#[test]
fn search_param_lowering_preserves_embedded_question_and_equals() {
    let source = "routes nav\n  home \"/\"\ncomponent App\n  view\n    text searchParam(top(nav), \"next\")\n";
    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    let mut stack = vec!["routeTop()".to_string(), "\"next\"".to_string()];
    let emitted = call(&plan, exact_plan::Stdlib::SearchParam, &mut stack).unwrap();
    let probe = format!(
        "const routeTop=()=>[0,0,'/new?next=a+b%2Bc?d=e&next=later#end'];if({emitted}!=='a b+c?d=e')throw Error('query');"
    );
    assert!(crate::tests::bun::run(&probe).status.success());
    let session_js = include_str!("route-session.js");
    assert!(
        session_js.contains("const routeQ=(u,k)=>{const q=u.indexOf('?');"),
        "routeQ must use indexOf('?')"
    );
}

/// `routeAncestor` validates synthesized ancestor URLs against `routeURL` so literal sibling
/// routes shadowing a parameterized parent are never fabricated on the stack, embedded `routeArrive`
/// respects host top-layer `dialog:modal` overlays, and `queueHover` ignores touch pointer taps
/// (LLP 1245 Wave 3).
#[test]
fn route_ancestor_and_modal_arrival_guards_are_present_in_templates() {
    let session_js = session_template().unwrap();
    assert!(
        session_js.contains("routeURL(url).row!==row"),
        "routeAncestor must skip shadowed parameterized ancestors"
    );
    let hover_js = include_str!("hover.js");
    assert!(
        hover_js.contains("event.pointerType==='touch'"),
        "queueHover must guard against spurious touch hover transitions"
    );
    let modules_rs = include_str!("modules.rs");
    assert!(
        modules_rs.contains("$modReady.then(h=>h?.command(ext,op,args),()=>{})")
            && modules_rs
                .contains("$modReady.then(h=>gen===accountGen&&h?.command(ext,op,args),()=>{})"),
        "both moduleCommand paths must handle a rejected $modReady"
    );
    let routes_rs = include_str!("routes.rs");
    assert!(
        routes_rs.contains("document.querySelector?.('dialog:modal')&&!r.closest?.('dialog:modal')"),
        "embedded routeArrive must check host top-layer dialog:modal before focusing background pane"
    );
}

#[test]
fn seeded_workspace_tables_agree_on_canonical_paths() {
    codec::tests::check_workspace_tables(false);
}

#[path = "publication_work_tests.rs"]
mod publication_work;

#[path = "router_read_tests.rs"]
mod router_reads;

#[path = "shared_document_tests.rs"]
mod shared_documents;

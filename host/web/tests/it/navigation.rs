//! @ref LLP 1038 D7/D11 — actual Chrome history, the real glue and runner.
use exact_runner::{DataError, DataSource, Value};
use std::path::Path;
use std::process::Command;

#[derive(Default)]
struct Empty;
impl DataSource for Empty {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::list(vec![]))
    }
}

#[test]
fn incoming_notification_locations_use_the_route_corpus_through_the_web_abi() {
    let corpus: serde_json::Value =
        serde_json::from_str(include_str!("../../../../route/tests/corpus.json")).unwrap();
    let mut bridge = exact_web::abi::Bridge::<caltrain_data::Caltrain>::new();
    for section in ["location_of", "canonical"] {
        for case in corpus[section].as_array().unwrap() {
            let input = case["input"].as_str().unwrap();
            let href = if section == "canonical" {
                format!(
                    "https://x{}{input}",
                    if input.starts_with('/') { "" } else { "/" }
                )
            } else {
                input.to_owned()
            };
            let count = bridge.input_write(href.as_bytes());
            let len = bridge.location_of(count);
            let location = std::str::from_utf8(bridge.output_bytes(len as usize)).unwrap();
            // A canonical case through a URL keeps its fragment (LLP 1153
            // D5), which its canonical form drops.
            let location = match section {
                "canonical" => location.split('#').next().unwrap_or_default(),
                _ => location,
            };
            assert_eq!(location, case["expected"].as_str().unwrap(), "{href}");
        }
    }
}

#[test]
fn route_elements_emit_data_exact_visit_only_for_router_entries() {
    // @ref LLP 1038 D7 — a route carries `data-exact-visit` with the `id` of the committed router
    // `Entry` its `navigationKey` evaluates directly to (`id` or `name`, through derives, component
    // arguments, pure `fn` helpers, and active ternary/`match` arms); static routes, local sheets,
    // composite strings, ignoring helpers, and hypothetical routers carry none.
    let source = r#"routes nav
  tab home "/"
    a "/a"
      ask "/ask"

fn ignoreEntry(e: Entry): string = "editor"
fn keyFor(r: Router): string = `${top(r).id}`
fn sameRouter(r: Router): Router = r

component App
  derive current = top(nav)
  derive currentKey = `${current.id}`
  derive prefixedKey = `editor-${currentKey}`
  derive fake = top(push(nav, "/a"))
  state local = true
  state editing = true
  state showOpt = true
  action toggleEditing
    editing = not editing
  action toggleOpt
    showOpt = not showOpt
  view
    main navigationKey=`${current.id}` navigationBack="close" testId="nav-root" width="100%" height="100%"
      button "Toggle" press=toggleEditing testId="toggle-editing"
      button "Toggle opt" press=toggleOpt testId="toggle-opt"
      column navigationKey="list" navigationSplit="split" testId="static-list"
        text "List"
      for e in stack(nav) key=e.id
        if e.name != "home"
          column navigationKey=e.name navigationPresentation=(e.name == "ask" ? "modal" : "push") testId=`entry-${e.name}`
            text e.name
        if local and e.name == "ask"
          column navigationKey="in-loop" navigationPresentation="modal" testId="local-in-loop"
            text "Local in loop"
          column navigationKey=(editing ? "editor" : `${e.id}`) navigationPresentation="modal" testId="ternary-route"
            text "Ternary"
          column navigationKey=ignoreEntry(e) navigationPresentation="modal" testId="fn-ignore"
            text "Ignored"
          column navigationKey=(match stack(nav).at(0) { case some(x) => "editor", case none => "editor" }) navigationPresentation="modal" testId="literal-match"
            text "Literal match"
          column navigationKey=`editor-${e.id}` navigationPresentation="modal" testId="composite-local"
            text "Composite"
        match stack(nav).at(0)
          case some(first)
            if e.name == "ask"
              column navigationKey=`${e.id}` testId="inner-match-outer"
                text first.name
              column navigationKey=`${e.id}-${first.id}` testId="ambiguous-key"
                text first.name
          case none
        if e.name == "ask"
          IdRoute(entryId=e.id, label="comp-id")
      for t in nav.tabs key=t.name
        column navigationKey=(match first(t.stack) { case some(e) => `${e.id}`, case none => "" }) testId=`tab-first-${t.name}`
          text t.name
      for e in stack(nav).map(x => x) key=e.id
        if e.name == "ask"
          column navigationKey=`${e.id}` navigationPresentation="modal" testId="mapped-entry"
            text e.name
      for e in stack(push(nav, "/a")).map(x => x) key=e.id
        if e.name == "a"
          column navigationKey=`${e.id}` testId="hypothetical-mapped"
            text e.name
      column navigationKey="preview" testId="static-preview"
        text "Preview"
      if local
        column navigationKey="2" navigationPresentation="modal" testId="local-sheet"
          text "Local"
        column navigationKey=prefixedKey navigationPresentation="modal" testId="derived-prefix"
          text "Prefixed"
        column navigationKey=`${fake.id}` navigationPresentation="modal" testId="hypothetical-derive"
          text "Hypothetical derive"
        column navigationKey=`${top(push(nav, "/a")).id}` navigationPresentation="modal" testId="hypothetical-direct"
          text "Hypothetical direct"
      if current.name == "ask"
        column navigationKey=`${current.id}` navigationPresentation="modal" testId="derived-current"
          text current.name
        column navigationKey=currentKey testId="derived-key"
          text current.name
        column navigationKey=`${top(nav).id}` testId="direct-top"
          text current.name
        column navigationKey=keyFor(nav) navigationPresentation="modal" testId="fn-key-for"
          text current.name
        column navigationKey=`${top(sameRouter(sameRouter(nav))).id}` navigationPresentation="modal" testId="nested-fn"
          text current.name
        column navigationKey=(match (showOpt ? some(current) : none) { case some(e) => `${e.id}`, case none => "" }) navigationPresentation="modal" testId="opt-match"
          text current.name
        column navigationKey=(match (showOpt ? some(fake) : none) { case some(e) => `${e.id}`, case none => "" }) testId="hypothetical-opt-match"
          text current.name
        EntryRoute(entry=current, label="comp-entry")

component EntryRoute
  props
    entry: Entry
    label: string
  view
    column navigationKey=`${entry.id}` testId=label
      text entry.name

component IdRoute
  props
    entryId: number
    label: string
  view
    column navigationKey=`${entryId}` testId=label
      text `${entryId}`
"#;
    let plan = contract::compile(source).unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (mut host, first) =
        exact_web::Host::boot(&plan.encode(), Empty, Default::default(), "/ask").unwrap();
    let doc = host.document().unwrap();
    let batch: serde_json::Value = serde_json::from_str(&first).unwrap();
    let mut seen = std::collections::BTreeMap::<String, Option<String>>::new();
    let mut ids = std::collections::BTreeMap::<String, u32>::new();
    for op in batch["ops"].as_array().unwrap() {
        if op["op"] == "create" {
            if let Some(id) = op["props"]["data-testid"].as_str() {
                ids.insert(id.to_owned(), op["id"].as_u64().unwrap() as u32);
                seen.insert(
                    id.to_owned(),
                    op["props"]["data-exact-visit"].as_str().map(str::to_owned),
                );
            }
        }
    }
    assert_eq!(seen.get("nav-root"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("static-list"), Some(&None));
    assert_eq!(seen.get("entry-a"), Some(&Some("1".to_owned())));
    assert_eq!(seen.get("entry-ask"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("local-in-loop"), Some(&None));
    assert_eq!(seen.get("ternary-route"), Some(&None));
    assert_eq!(seen.get("fn-ignore"), Some(&None));
    assert_eq!(seen.get("literal-match"), Some(&None));
    assert_eq!(seen.get("composite-local"), Some(&None));
    assert_eq!(seen.get("inner-match-outer"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("ambiguous-key"), Some(&None));
    assert_eq!(seen.get("comp-id"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("tab-first-home"), Some(&Some("0".to_owned())));
    assert_eq!(seen.get("mapped-entry"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("hypothetical-mapped"), Some(&None));
    assert_eq!(seen.get("static-preview"), Some(&None));
    assert_eq!(seen.get("local-sheet"), Some(&None));
    assert_eq!(seen.get("derived-prefix"), Some(&None));
    assert_eq!(seen.get("hypothetical-derive"), Some(&None));
    assert_eq!(seen.get("hypothetical-direct"), Some(&None));
    assert_eq!(seen.get("derived-current"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("derived-key"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("direct-top"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("fn-key-for"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("nested-fn"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("opt-match"), Some(&Some("2".to_owned())));
    assert_eq!(seen.get("hypothetical-opt-match"), Some(&None));
    assert_eq!(seen.get("comp-entry"), Some(&Some("2".to_owned())));
    // Boot SSR HTML agrees with live view on committed visits and omits local/hypothetical ones.
    for (tid, want) in [
        ("nav-root", Some("2")),
        ("derived-current", Some("2")),
        ("fn-key-for", Some("2")),
        ("ternary-route", None),
        ("hypothetical-derive", None),
        ("hypothetical-direct", None),
    ] {
        let tag = doc
            .root
            .split('<')
            .find(|tag| tag.contains(&format!(r#"data-testid="{tid}""#)))
            .unwrap_or_else(|| panic!("{tid} tag in boot document"));
        match want {
            Some(v) => assert!(
                tag.contains(&format!(r#"data-exact-visit="{v}""#)),
                "expected data-exact-visit=\"{v}\" in boot HTML tag: <{tag}"
            ),
            None => assert!(
                !tag.contains("data-exact-visit"),
                "unexpected data-exact-visit in boot HTML tag: <{tag}"
            ),
        }
    }
    // Toggling `ternary-route` off its literal arm sets `data-exact-visit="2"`, and toggling back clears it.
    let toggle_id = ids["toggle-editing"];
    let ternary_id = ids["ternary-route"];
    let set_batch: serde_json::Value =
        serde_json::from_str(&host.dispatch(toggle_id, exact_runner::Event::Press)).unwrap();
    let set_visit = set_batch["ops"].as_array().unwrap().iter().find_map(|op| {
        (op["op"] == "props" && op["id"].as_u64() == Some(ternary_id as u64))
            .then(|| op["set"]["data-exact-visit"].as_str().map(str::to_owned))
            .flatten()
    });
    assert_eq!(set_visit.as_deref(), Some("2"));
    let clear_batch: serde_json::Value =
        serde_json::from_str(&host.dispatch(toggle_id, exact_runner::Event::Press)).unwrap();
    let cleared = clear_batch["ops"].as_array().unwrap().iter().any(|op| {
        op["op"] == "props"
            && op["id"].as_u64() == Some(ternary_id as u64)
            && op["clear"]
                .as_array()
                .is_some_and(|keys| keys.iter().any(|k| k == "data-exact-visit"))
    });
    assert!(
        cleared,
        "expected data-exact-visit cleared in {clear_batch}"
    );
    // Repeated diamond derives stay linear in lowering and emit the shared visit id.
    let mut diamond = String::from(
        "routes nav\n  tab home \"/\"\n    a \"/a\"\n\ncomponent Diamond\n  state flag = true\n  state other = true\n  derive d0 = flag ? `${top(nav).id}` : \"local\"\n",
    );
    for i in 1..=24 {
        let prev = i - 1;
        diamond.push_str(&format!(
            "  derive d{i} = flag ? d{prev} : (other ? d{prev} : \"local\")\n"
        ));
    }
    diamond.push_str(
        "  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"close\" width=\"100%\" height=\"100%\"\n      column navigationKey=d24 testId=\"diamond-route\"\n        text \"Diamond\"\n",
    );
    let diamond_plan = contract::compile(&diamond).unwrap();
    let (_, diamond_first) =
        exact_web::Host::boot(&diamond_plan.encode(), Empty, Default::default(), "/a").unwrap();
    let diamond_batch: serde_json::Value = serde_json::from_str(&diamond_first).unwrap();
    let diamond_visit = diamond_batch["ops"]
        .as_array()
        .unwrap()
        .iter()
        .find_map(|op| {
            (op["op"] == "create" && op["props"]["data-testid"] == "diamond-route")
                .then(|| op["props"]["data-exact-visit"].as_str().map(str::to_owned))
                .flatten()
        });
    assert_eq!(diamond_visit.as_deref(), Some("1"));
    // Deepest accepted `fn` chain (33 forwarding helpers, matching `expr::MAX_FN_DEPTH`) and a
    // 10-level branching helper called on both arms of a toggled ternary keep `data-exact-visit`.
    let mut deep = String::from("routes nav\n  tab home \"/\"\n    a \"/a\"\n\n");
    deep.push_str("fn f1(r: Router): Router = r\n");
    for i in 2..=33 {
        deep.push_str(&format!("fn f{i}(r: Router): Router = f{}(r)\n", i - 1));
    }
    deep.push_str("fn b0(r: Router, k: bool): string = `${top(r).id}`\n");
    for i in 1..=10 {
        deep.push_str(&format!(
            "fn b{i}(r: Router, k: bool): string = k ? b{p}(r, k) : b{p}(r, k)\n",
            p = i - 1
        ));
    }
    deep.push_str(
        "component Deep\n  state flip = false\n  action toggle\n    flip = not flip\n  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"close\" width=\"100%\" height=\"100%\"\n      button \"Flip\" press=toggle testId=\"flip\"\n      column navigationKey=`${top(f33(nav)).id}` testId=\"deep-33\"\n        text \"33\"\n      column navigationKey=(flip ? b10(nav, false) : b10(nav, true)) testId=\"branch-10\"\n        text \"10\"\n",
    );
    let deep_plan = contract::compile(&deep).unwrap();
    let (mut deep_host, deep_first) =
        exact_web::Host::boot(&deep_plan.encode(), Empty, Default::default(), "/a").unwrap();
    let deep_batch: serde_json::Value = serde_json::from_str(&deep_first).unwrap();
    let mut deep_seen = std::collections::BTreeMap::<String, Option<String>>::new();
    let mut flip_id = 0u32;
    let mut branch_id = 0u32;
    for op in deep_batch["ops"].as_array().unwrap() {
        if op["op"] == "create" {
            if let Some(tid) = op["props"]["data-testid"].as_str() {
                let id = op["id"].as_u64().unwrap() as u32;
                if tid == "flip" {
                    flip_id = id;
                } else if tid == "branch-10" {
                    branch_id = id;
                }
                deep_seen.insert(
                    tid.to_owned(),
                    op["props"]["data-exact-visit"].as_str().map(str::to_owned),
                );
            }
        }
    }
    assert_eq!(deep_seen.get("deep-33"), Some(&Some("1".to_owned())));
    assert_eq!(deep_seen.get("branch-10"), Some(&Some("1".to_owned())));
    let flipped: serde_json::Value =
        serde_json::from_str(&deep_host.dispatch(flip_id, exact_runner::Event::Press)).unwrap();
    let cleared_branch = flipped["ops"].as_array().unwrap().iter().any(|op| {
        op["op"] == "props"
            && op["id"].as_u64() == Some(branch_id as u64)
            && op["clear"]
                .as_array()
                .is_some_and(|keys| keys.iter().any(|k| k == "data-exact-visit"))
    });
    assert!(
        !cleared_branch,
        "branch-10 must keep data-exact-visit after toggle: {flipped}"
    );
    // A name-keyed retained stack carries `data-exact-visit` on both the navigation root and
    // each router route so duplicate route names resolve to the active visit in SSR and live DOM,
    // while a conditional local arm clears `data-exact-visit` on the root.
    let named = r#"routes nav
  tab home "/"
    a "/a"
    b "/b"

component Named
  state showLocal = false
  action toggleLocal
    showLocal = not showLocal
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=(showLocal ? "local" : top(nav).name) navigationBack="back" navigate=follow testId="named-root" width="100%" height="100%"
      button "Toggle local" press=toggleLocal testId="toggle-local"
      for e in stack(nav) key=e.id
        column navigationKey=e.name testId=`visit-${e.id}`
          header
            text `visit ${e.id}` role="heading" aria-level=1
          text e.name
      if showLocal
        column navigationKey="local" testId="local-screen"
          header
            text "Local" role="heading" aria-level=1
"#;
    let named_plan = contract::compile(named).unwrap();
    let (mut named_host, named_first) = exact_web::Host::boot(
        &named_plan.encode(),
        Empty,
        Default::default(),
        "/\n/a\n/b\n/a",
    )
    .unwrap();
    let named_doc = named_host.document().unwrap();
    assert_eq!(named_doc.route_title.as_deref(), Some("visit 3"));
    let visit1_tag = named_doc
        .root
        .split('<')
        .find(|tag| tag.contains(r#"data-testid="visit-1""#))
        .expect("visit-1 in boot HTML");
    let visit3_tag = named_doc
        .root
        .split('<')
        .find(|tag| tag.contains(r#"data-testid="visit-3""#))
        .expect("visit-3 in boot HTML");
    assert!(
        visit1_tag.contains("inert") && visit1_tag.contains("data-exact-route-hidden"),
        "earlier duplicate visit 1 must be inert and route-hidden in SSR: <{visit1_tag}"
    );
    assert!(
        !visit3_tag.contains("inert") && !visit3_tag.contains("data-exact-route-hidden"),
        "selected duplicate visit 3 must be active and visible in SSR: <{visit3_tag}"
    );
    let named_batch: serde_json::Value = serde_json::from_str(&named_first).unwrap();
    let mut named_ids = std::collections::BTreeMap::<String, u32>::new();
    let mut named_root_visit = None;
    for op in named_batch["ops"].as_array().unwrap() {
        if op["op"] == "create" {
            if let Some(tid) = op["props"]["data-testid"].as_str() {
                named_ids.insert(tid.to_owned(), op["id"].as_u64().unwrap() as u32);
                if tid == "named-root" {
                    named_root_visit = op["props"]["data-exact-visit"].as_str().map(str::to_owned);
                }
            }
        }
    }
    assert_eq!(named_root_visit.as_deref(), Some("3"));
    let local_toggle: serde_json::Value = serde_json::from_str(
        &named_host.dispatch(named_ids["toggle-local"], exact_runner::Event::Press),
    )
    .unwrap();
    let root_id = named_ids["named-root"] as u64;
    let cleared_root = local_toggle["ops"].as_array().unwrap().iter().any(|op| {
        op["op"] == "props"
            && op["id"].as_u64() == Some(root_id)
            && op["clear"]
                .as_array()
                .is_some_and(|keys| keys.iter().any(|k| k == "data-exact-visit"))
    });
    assert!(
        cleared_root,
        "local arm must clear data-exact-visit on navigation root: {local_toggle}"
    );
}

/// Real Chrome sweep, run by `bun scripts/smoke.mjs web`: the wasm host.
#[test]
#[ignore = "real Chrome sweep: bun scripts/smoke.mjs web"]
fn browser_session_history_and_published_deep_locations() {
    sweep(false);
}

/// The same sweep on the JS target (LLP 1071): each plan a JS build.
#[test]
#[ignore = "real Chrome sweep: bun scripts/smoke.mjs web"]
fn browser_session_history_on_the_js_target() {
    sweep(true);
}

fn sweep(js: bool) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dist = std::env::var_os("EXACT_ROUTER_DIST")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| root.join("host/web/dist"));
    assert!(
        js || dist.join("app.wasm").exists(),
        "build the web dist first"
    );
    // A paired replacement must name its carrier's app.
    let app_id = if js {
        "com.exact.caltrain".to_owned()
    } else {
        let envelope: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dist.join("exact.json")).unwrap()).unwrap();
        envelope["app"]["id"].as_str().unwrap().to_owned()
    };
    let encode = |mut plan: exact_plan::Plan| {
        plan.app_id = app_id.clone();
        plan.encode()
    };
    // The history fixture retains the corpus's route value, actions and
    // projection. Its data is constant state, not resources: a paired reload
    // refuses a plan that names a source the Caltrain carrier's module does
    // not answer. The Back counter and refusal are authored Contract state.
    let source = include_str!("../../../../contract/corpus/routes.contract")
        .replace("  notfound", "  other \"/other\"\n  notfound")
        .replace(
            "  resource questions = loadQuestions(params(nav, \"question\")) as shape string[]\n  resource posts = loadPosts(params(nav, \"post\")) as shape Post[]\n  resource people = loadPeople(params(nav, \"person\")) as shape Person[]\n",
            "  state questions: string[] = []\n  state posts: Post[] = []\n  state people: Person[] = []\n",
        )
        .replace(
            "  state initialUrl",
            "  state blurPresses = 0\n  action editorBlur\n    blurPresses = blurPresses + 1\n  state initialUrl",
        )
        .replace(
            "  state initialUrl",
            "  state redirectLink = false\n  state followEnabled = true\n  state navigatePresses = 0\n  state backEnabled = true\n  state backReplacement = false\n  state backPresses = 0\n  state initialUrl",
        )
        // Every attribute that navigates, given a script URL: a literal
        // `link href`, an inline run's `href` and an iframe's `src` bound
        // to data (the tab hides the scheme from a naive prefix check).
        .replace(
            "  state initialUrl",
            "  state scriptURL = \"java\\tscript:parent.scriptProbe++\"\n  state initialUrl",
        )
        .replace(
            "          if e.name == \"home\"\n",
            "          link href=\"/post/42\" testId=`link-post-${e.id}` padding=8\n            text \"Link post\"\n          text testId=`link-text-${e.id}`\n            text \"Link person\" href=\"/people/7\" testId=`link-person-${e.id}`\n          link href=\"/prompts\" press=selectTab(\"prompts\") testId=`link-press-${e.id}` padding=8\n            text \"Link prompts by press\"\n          link href=\"/post/43\" press=push(\"/post/43\") testId=`link-push-${e.id}` padding=8\n            text \"Link that pushes\"\n          link href=\"/manifest.json\" testId=`link-file-${e.id}` padding=8\n            text \"Link undeclared\"\n          if e.name == \"home\"\n",
        )
        .replace(
            "          if e.name == \"home\"\n            text \"Home\"\n",
            "          if e.name == \"home\"\n            text \"Home\"\n            link href=\"javascript:globalThis.scriptProbe++\" testId=`script-link-${e.id}` padding=8\n              text \"Script link\"\n            text testId=`script-text-${e.id}`\n              text \"Script run\" href=scriptURL testId=`script-run-${e.id}`\n            iframe scriptURL width=40 height=20 testId=`script-frame-${e.id}`\n",
        )
        // A `data:` document shows in a sandbox without `allow-same-origin`
        // and nowhere else (LLP 1020 §10): a literal or bound source, under a
        // literal or bound sandbox that `flipFrame` opens and closes. A
        // flipped one posts its letter from the opaque origin (a post at
        // boot can come before the wasm host hears input, which drops it).
        .replace(
            "  state initialUrl",
            "  state frameSandbox = \"allow-same-origin\"\n  state frameDoc = \"data:text/html,<script>parent.postMessage('b','*')</script>\"\n  state frameHref = \"/post/42\"\n  state frameHeard = \"\"\n  state httpHeard = 0\n  action heardHTTP(m: string)\n    httpHeard = httpHeard + 1\n  action flipFrame\n    frameSandbox = frameSandbox == \"allow-scripts\" ? \"allow-same-origin\" : \"allow-scripts\"\n  action restrictFrame\n    frameSandbox = \"\"\n  action clearFrameLink\n    frameHref = \"\"\n  action heardFrame(m: string)\n    frameHeard = `${frameHeard}${m}`\n  state initialUrl",
        )
        .replace(
            "            iframe scriptURL width=40 height=20 testId=`script-frame-${e.id}`\n",
            "            iframe scriptURL width=40 height=20 testId=`script-frame-${e.id}`\n            iframe \"data:text/html,<p>s</p>\" sandbox=\"allow-scripts\" width=40 height=20 testId=`data-frame-${e.id}`\n            iframe \"data:text/html,x\" width=40 height=20 testId=`data-bare-${e.id}`\n            iframe \"data:text/html,x\" sandbox=\"allow-scripts allow-same-origin\" width=40 height=20 testId=`data-same-${e.id}`\n            iframe \"data:text/html,<script>parent.postMessage('l','*')</script>\" sandbox=frameSandbox message=heardFrame width=40 height=20 testId=`data-literal-${e.id}`\n            iframe frameDoc sandbox=frameSandbox message=heardFrame width=40 height=20 testId=`data-bound-${e.id}`\n            iframe \"/__test-guest\" sandbox=frameSandbox message=heardHTTP width=40 height=20 testId=`http-frame-${e.id}`\n            button press=flipFrame testId=`flip-frame-${e.id}`\n              text \"Flip frame\"\n            button press=restrictFrame testId=`restrict-frame-${e.id}`\n              text \"Restrict frame\"\n            link href=frameHref testId=`empty-frame-link-${e.id}`\n              text \"Frame link\"\n            button press=clearFrameLink testId=`clear-frame-link-${e.id}`\n              text \"Clear frame link\"\n",
        )
        .replace(
            "  action followLink(url: string)\n    nav = go(nav, url)",
            "  action followLink(url: string)\n    navigatePresses = navigatePresses + 1\n    if redirectLink\n      nav = push(nav, \"/other\")\n    else\n      if followEnabled\n        nav = go(nav, url)\n  action redirectNextLink\n    redirectLink = true\n  action refuseLink\n    followEnabled = false",
        )
        .replace(
            "  action back\n    nav = back(nav)",
            "  action back\n    backPresses = backPresses + 1\n    if backReplacement\n      nav = replace(back(nav), \"/?from=back\")\n    else\n      nav = back(nav)\n  action replaceBack\n    backReplacement = true\n  action refuseBack\n    backEnabled = false",
        )
        .replace(
            "          button appearance=\"none\" id=\"back\"",
            "          textarea blur=editorBlur testId=`editor-${e.id}` height=32\n          button press=redirectNextLink testId=`redirect-link-${e.id}`\n            text \"Redirect link\"\n          button press=refuseLink testId=`refuse-link-${e.id}`\n            text \"Refuse link\"\n          button press=open(\"//evil.invalid/x\") testId=`open-unknown-${e.id}`\n            text \"Open unknown\"\n          button press=replace(\"//evil.invalid/y\") testId=`replace-unknown-${e.id}`\n            text \"Replace unknown\"\n          button appearance=\"none\" id=\"back\"",
        )
        .replace("button appearance=\"none\" id=\"back\" press=back", "button appearance=\"none\" id=\"back\" disabled=(!backEnabled) press=back")
        // A screen with no Back control: browser Back still goes back.
        .replace(
            "          button appearance=\"none\" id=\"back\" disabled=(!backEnabled) press=back testId=`back-${e.id}` padding=8\n            text \"Back\"\n",
            "          if e.name != \"notifications\"\n            button appearance=\"none\" id=\"back\" disabled=(!backEnabled) press=back testId=`back-${e.id}` padding=8\n              text \"Back\"\n          button press=push(\"/notifications\") testId=`push-notifications-${e.id}` padding=8\n            text \"Push notifications\"\n",
        )
        .replace(
            "          if e.name == \"home\"",
            "          button press=replaceBack testId=`replace-back-${e.id}`\n            text \"Rewrite Back\"\n          button press=refuseBack testId=`refuse-${e.id}`\n            text \"Refuse Back\"\n          button press=replace(\"/post/43\") testId=`replace-${e.id}`\n            text \"Replace\"\n          button press=home testId=`go-home-${e.id}`\n            text \"Go home\"\n          if e.name == \"home\"",
        );
    assert!(
        source.contains("textarea blur=editorBlur"),
        "the corpus Back anchor must install the focus fixture"
    );
    assert!(
        !source.contains("resource "),
        "the corpus resources must become constant state"
    );
    let plan = contract::bake(contract::compile(&source).unwrap(), Empty).unwrap();
    let dir = crate::TestDir::new(if js {
        "exact-router-browser-js"
    } else {
        "exact-router-browser"
    });
    std::fs::write(dir.join("app.plan"), encode(plan)).unwrap();
    let no_handler = contract::bake(
        contract::compile(&source.replace(" navigate=followLink", "")).unwrap(),
        Empty,
    )
    .unwrap();
    std::fs::write(dir.join("no-navigate.plan"), encode(no_handler)).unwrap();
    // No `notfound` route and a navigation root: the compiler writes the route and its screen, so a
    // location no route matches keeps its URL and says so (LLP 1116.009 D2).
    let no_notfound = contract::bake(
        contract::compile(
            "routes nav\n  home \"/\"\n    item \"/item/:id\"\n\ncomponent App\n  state backPresses = 0\n  state navigatePresses = 0\n  action back\n    backPresses = backPresses + 1\n    nav = back(nav)\n  action follow(url: string)\n    navigatePresses = navigatePresses + 1\n    nav = go(nav, url)\n  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"back\" navigate=follow testId=\"navigation\" width=\"100%\" height=\"100%\"\n      for e in stack(nav) key=e.id\n        column navigationKey=`${e.id}` position=\"absolute\" inset=0\n          if e.name == \"home\"\n            text \"Home\" testId=\"home\"\n          if e.name == \"item\"\n            text e.params.id testId=\"item\"\n",
        )
        .unwrap(),
        Empty,
    )
    .unwrap();
    std::fs::write(dir.join("no-notfound.plan"), encode(no_notfound)).unwrap();
    // No navigation root either: no screen to draw "Page not found" in, so a launch no route matches opens
    // the first screen, journaled, on every target.
    let no_root = contract::bake(
        contract::compile("routes nav\n  home \"/\"\n  about \"/about\"\n\ncomponent App\n  view\n    text top(nav).url testId=\"url\"\n")
            .unwrap(),
        Empty,
    )
    .unwrap();
    std::fs::write(dir.join("no-root.plan"), encode(no_root)).unwrap();
    // A visit whose `#moves` and `#other` are far down its navigation root,
    // which scrolls, beside a picture the server is slow to send, and a bar
    // stuck at its top: links to its fragments, a `go` only computed, one
    // in a commit that is refused, and the app's own `scrollIntoView` (LLP
    // 1153 D5).
    let rows = |from: usize| -> String {
        (from..from + 20)
            .map(|i| format!("            box id=\"row-{i}\" height=100\n"))
            .collect()
    };
    let fragment = r##"routes nav
  home "/"
    item "/item/:id"

component App
  state peeked = ""
  state blank = ""
  action follow(url: string)
    nav = go(nav, url)
  action back
    nav = back(nav)
  action peek
    peeked = fragment(top(go(nav, "/item/7#moves")))
  action refused
    nav = go(nav, "/item/7#moves")
    nav = push(nav, path("item", blank))
  action aim
    scrollIntoView("row-3")
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" navigate=follow testId="port" width="100%" height="100%" overflow-y="auto"
      row position="sticky" top=0 height=40 gap=8 z-index=1 background-color="#ffffff"
        link href="#moves" testId="to-moves"
          text "Moves"
        link href="#other" testId="to-other"
          text "Other"
        link href="#top" testId="to-top"
          text "Top"
        button press=peek testId="peek"
          text "Peek"
        button press=refused testId="refused"
          text "Refused"
        button press=aim testId="aim"
          text "Aim"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}`
          if e.name == "item"
            image "/__test-slow.png" id="first" width=100 display="block"
ROWS0            box id="moves" height=100
ROWS20            box id="other" height=100
ROWS40"##
        .replace("ROWS0", &rows(0))
        .replace("ROWS20", &rows(20))
        .replace("ROWS40", &rows(40));
    // The same with no `navigate` handler: the router restores each traversal's visit itself (LLP 1038 D7)
    let bare = contract::compile(&fragment.replace(" navigate=follow", "")).unwrap();
    let bare = contract::bake(bare, Empty).unwrap();
    std::fs::write(dir.join("fragment-bare.plan"), encode(bare)).unwrap();
    let fragment = contract::bake(contract::compile(&fragment).unwrap(), Empty).unwrap();
    std::fs::write(dir.join("fragment.plan"), encode(fragment)).unwrap();
    let accessibility = contract::compile(include_str!(
        "../../../../contract/corpus/accessibility.contract"
    ))
    .unwrap();
    std::fs::write(dir.join("accessibility.plan"), encode(accessibility)).unwrap();
    let output = Command::new(std::env::var_os("BUN").unwrap_or_else(|| "bun".into()))
        .arg("host/web/tests/navigation.mjs")
        .env("EXACT_ROUTER_DIST", dist)
        .env("EXACT_ROUTER_TEST", &*dir)
        .env("EXACT_ROUTER_TARGET", if js { "js" } else { "wasm" })
        .current_dir(root)
        .output()
        .unwrap();
    eprintln!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn server_rendered_transparent_bar_marks_route_and_header() {
    let source = r#"routes nav
  tab home "/"
    gap "/gap"
    own "/own"
    site "/site"

component App
  view
    main navigationKey=`${top(nav).id}` navigationBack="back" width="100%" height="100%"
      for e in stack(nav) key=e.id
        column navigationKey=`${e.id}` navigationBar="transparent" testId=`route-${e.name}`
          header testId=`header-${e.name}` appearance=(e.name == "own" ? "none" : "auto") margin-bottom=(e.name == "gap" ? 16 : none)
            text e.name role="heading" aria-level=1
            if e.name == "site"
              nav aria-label="Site"
                link href=path("home")
                  text "Home"
          column height=600
            text "Body"
"#;
    let bytes = contract::compile(source).unwrap().encode();
    exact_web::link(exact_web_capabilities::ALL);
    let tag_for = |launch: &str, test_id: &str| {
        let (host, _) = exact_web::Host::boot(&bytes, Empty, Default::default(), launch).unwrap();
        let doc = host.document().unwrap().root;
        let at = doc.find(&format!("data-testid=\"{test_id}\"")).unwrap();
        let start = doc[..at].rfind('<').unwrap();
        doc[start..at + doc[at..].find('>').unwrap() + 1].to_owned()
    };
    let home_route = tag_for("/", "route-home");
    let home_header = tag_for("/", "header-home");
    assert!(
        home_route.contains("data-exact-bar-route=\"ssr\""),
        "{home_route}"
    );
    assert!(
        home_header.contains("data-exact-clear=\"ssr\""),
        "{home_header}"
    );

    let gap_route = tag_for("/gap", "route-gap");
    let gap_header = tag_for("/gap", "header-gap");
    assert!(
        gap_route.contains("data-exact-bar-route")
            && !gap_route.contains("data-exact-bar-route=\"ssr\""),
        "{gap_route}"
    );
    assert!(
        gap_header.contains("data-exact-clear") && !gap_header.contains("data-exact-clear=\"ssr\""),
        "{gap_header}"
    );

    for (launch, name) in [("/own", "own"), ("/site", "site")] {
        let route = tag_for(launch, &format!("route-{name}"));
        let header = tag_for(launch, &format!("header-{name}"));
        assert!(!route.contains("data-exact-bar-route"), "{route}");
        assert!(!header.contains("data-exact-clear"), "{header}");
    }
}

//! The data split's acceptance check (LLP 1191 D2.3), run on `apps/notes`, the routed fixture
//! and a routed app that only reads data, with the seeds it refuses.
use crate::census::{Census, PublicationWork};
use crate::{build_for, drawing, Build, ColdEntries, Envelope};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[path = "data_split_media_tests.rs"]
mod media;

const NOTES: &str = "apps/notes";
const ROUTED: &str = "apps/web-fixture/routes";
const READ: &str = "web/tests/route-loading/read-routes";
const STACK_ROUTES: &str = "web/tests/route-loading/stack-routes";

#[path = "data_split_tests/drawn_routes_tests.rs"]
mod drawn_routes;
#[path = "data_split_tests/fixture_tests.rs"]
mod fixtures;
#[path = "data_split_tests/publication_tests.rs"]
mod publication;
use fixtures::{IMPORTED, IMPORTING, SINGLE, STACK};

#[test]
fn the_activation_range_must_include_both_script_boundaries() {
    let html = format!("{}'é'{}", crate::expr::SCRIPT_START, super::SCRIPT_END);
    let read = |range| super::activation_body(html.as_bytes(), range, "index.html");
    assert_eq!(read(0..html.len()).unwrap(), "'é'");
    for range in [1..html.len(), 0..html.len() - 1, 0..html.len() + 1] {
        assert!(read(range).unwrap_err().contains("index.html"));
    }
}

#[test]
fn only_a_moved_view_needs_the_arrival_guard() {
    let hook = "/*split-blur{*/turn.receive=/*}split-blur*/";
    let label = format!("const label={hook:?};");
    let source = format!("{label}{hook}()=>0;");
    for moved in [false, true] {
        let read = super::select_parts(&source, moved, &[]).unwrap();
        let prefix = if moved { "turn.receive=" } else { "" };
        assert_eq!(read, format!("{label}{prefix}()=>0;"));
    }
    let broken = source.replace("/*}split-blur*/", "");
    assert_eq!(
        super::select_parts(&broken, false, &[]).unwrap_err(),
        "Missing end of split-blur"
    );
}

#[test]
fn field_retries_survive_only_in_the_shared_runtime_of_a_moved_view() {
    let entry = include_str!("../route-turn-entry.js");
    let body = format!("function turn(){{{entry}}}");
    let plain = crate::routes::split_hooks(&body, false);
    let deferred = crate::routes::split_hooks(&body, true);
    let inline = super::select_parts(&deferred, false, &[]).unwrap();
    assert_eq!(inline, plain);
    assert!(!inline.contains("routeBlur.pending"));
    let moved = super::select_parts(&deferred, true, &[]).unwrap();
    assert!(moved.contains("routeBlur.pending"));
    assert!(moved.contains("routeBlur.steps.push"));
    for source in [inline, moved] {
        assert_eq!(source.matches("return routeReceive(arguments)").count(), 1);
        assert!(!source.contains("split-blur"));
    }
}

fn publish(app: &str, cold: ColdEntries, work: PublicationWork) -> (Envelope, tempfile::TempDir) {
    publish_at(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(app),
        cold,
        work,
    )
}

fn publish_at(
    app: &Path,
    cold: ColdEntries,
    work: PublicationWork,
) -> (Envelope, tempfile::TempDir) {
    let temp = tempfile::tempdir().unwrap();
    let mut census = Census::default();
    census.publication_work = std::rc::Rc::new(work);
    let app = app.display().to_string();
    let build = Build {
        app: PathBuf::from(&app),
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    };
    let result = build_for(
        &build,
        None,
        cold,
        drawing::Transport::Worker,
        crate::Measure::RawOnly,
        &mut census,
    );
    assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
    (result, temp)
}

fn base64url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(Sha256::digest(bytes))
}

/// Each inline script a document runs or reads as its import map, with its attributes.
fn inline_scripts(html: &str) -> Vec<(&str, &str)> {
    let mut scripts = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.find("<script") {
        let tag_end = open + rest[open..].find('>').unwrap();
        let close = tag_end + rest[tag_end..].find("</script>").unwrap();
        let attributes = &rest[open + "<script".len()..tag_end];
        if !attributes.contains("src=") {
            scripts.push((attributes, &rest[tag_end + 1..close]));
        }
        rest = &rest[close..];
    }
    scripts
}

/// Each `eval` or `Function` named as code: an identifier that a call or `new` follows.
fn evaluations(source: &str) -> usize {
    ["eval", "Function"]
        .iter()
        .map(|name| {
            source
                .match_indices(name)
                .filter(|(at, _)| {
                    let before = source[..*at].chars().next_back();
                    let after = source[at + name.len()..].trim_start();
                    !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$' || c == '.')
                        && after.starts_with('(')
                })
                .count()
        })
        .sum()
}

/// The shared library the runtime declares: the body of `regionLibrary`, without its return.
fn library_of(runtime: &str) -> Option<&str> {
    let start = runtime.find("function regionLibrary($c){")? + "function regionLibrary($c){".len();
    let body = &runtime[start..];
    let end = body
        .find("});regionLibrary.start=")
        .or_else(|| body.find("});const regionLoaded="))?;
    let body = &body[..end];
    Some(&body[..body.rfind("return{")?])
}

/// The top-level statements of an activation body.
fn statements(body: &str) -> Vec<String> {
    let module = format!("export default function(){{{body}}}");
    let activation = super::super::data_library::read(&module).unwrap();
    activation
        .statements
        .iter()
        .map(|s| activation.text(s).to_owned())
        .collect()
}

/// `text` with each read through a handle written back as the plain name it replaced:
/// `(0,$c.f)` and a property `f:$c.f` as `f`, and `$c.x` as `x`.
fn unhandled(text: &str) -> String {
    let ident = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
    let mut text = text.to_owned();
    for handle in ["$c.", "$.", "$a."] {
        // Each name read through the handle, as `(before, name, after)` offsets.
        let reads = |text: &str| -> Vec<(usize, usize, usize)> {
            let mut found = vec![];
            let mut from = 0;
            while let Some(at) = text[from..].find(handle) {
                let start = from + at + handle.len();
                let end = start + text[start..].find(|c: char| !ident(c)).unwrap_or(0);
                found.push((from + at, start, end));
                from = end.max(start);
            }
            found
        };
        for (at, start, end) in reads(&text).into_iter().rev() {
            let name = text[start..end].to_owned();
            let next = text[end..].chars().next();
            if text[..at].ends_with("(0,") && next == Some(')') {
                text.replace_range(at - 3..=end, &name);
            } else if text[..at].ends_with(&format!("{name}:"))
                && !text[..at - name.len() - 1].ends_with(ident)
                && matches!(next, Some(',' | '}'))
            {
                text.replace_range(at - 1..end, "");
            } else {
                text.replace_range(at..start, "");
            }
        }
    }
    text
}

#[derive(Debug, Default)]
struct Reading {
    documents: usize,
    modules: usize,
    /// The routes whose module holds their view.
    views: BTreeSet<String>,
}

/// Every failure of a publication against the data split's claims, in one pass.
fn data_split_failures(result: &Envelope, out: &Path) -> Result<Reading, Vec<String>> {
    let mut failures = Vec::new();
    let regions = &result.result["regions"];
    if regions["data"] != Value::Bool(true) {
        return Err(vec![format!("the data split did not apply: {regions}")]);
    }
    let read = |url: &str| std::fs::read(out.join(url.trim_start_matches('/'))).unwrap();
    let continuation = regions["continuation"].as_str().unwrap();
    let templates: BTreeMap<String, String> =
        serde_json::from_value(regions["templates"].clone()).unwrap();
    let mut modules: BTreeSet<&str> = templates.values().map(String::as_str).collect();
    modules.insert(continuation);
    let mut smallest = usize::MAX;
    for url in &modules {
        let bytes = read(url);
        let name = url.trim_start_matches("/regions/").trim_end_matches(".js");
        if base64url(&bytes) != name {
            failures.push(format!("{url} names a module with a different digest"));
        }
        let source = String::from_utf8(bytes).unwrap();
        if evaluations(&source) != 0 {
            failures.push(format!("{url} evaluates text"));
        }
        if *url != continuation {
            smallest = smallest.min(source.len());
        }
    }
    // The runtime names each route's module first, as the host reads it.
    let runtime = String::from_utf8(read(continuation)).unwrap();
    // It holds the code every route shares, and no route module repeats it.
    match library_of(&runtime) {
        None => failures.push("the runtime holds no shared library".into()),
        Some(library) => {
            let shared: Vec<String> = statements(library)
                .into_iter()
                .filter(|statement| statement.len() >= 64)
                .collect();
            for (name, url) in &templates {
                let module = String::from_utf8(read(url)).unwrap();
                let export = if name.starts_with("$group:") {
                    super::super::data_arms::ARM_EXPORT
                } else {
                    "export default (function(r,regionLibrary){"
                };
                if !module.starts_with(export) {
                    failures.push(format!("{url} does not receive the shared library"));
                }
                if shared
                    .iter()
                    .any(|s| module.contains(s.as_str()) || module.contains(&unhandled(s)))
                {
                    failures.push(format!("{url} repeats the shared runtime"));
                }
            }
        }
    }
    let paths = runtime
        .strip_prefix("const regionPaths=")
        .and_then(|rest| {
            serde_json::Deserializer::from_str(rest)
                .into_iter::<BTreeMap<String, String>>()
                .next()?
                .ok()
        })
        .unwrap_or_default();
    let named: BTreeMap<_, _> = paths
        .iter()
        .map(|(route, path)| (route.clone(), format!("/{path}")))
        .collect();
    if named != templates {
        failures.push(format!(
            "the runtime names {named:?}, the envelope {templates:?}"
        ));
    }
    let entries = regions["entries"].as_object().unwrap();
    for (file, entry) in entries {
        let html = String::from_utf8(read(file)).unwrap();
        let scripts = inline_scripts(&html);
        let maps: Vec<_> = scripts
            .iter()
            .filter(|(attributes, _)| attributes.contains("importmap"))
            .collect();
        if maps.len() != 1 {
            failures.push(format!("{file} has {} import maps", maps.len()));
            continue;
        }
        let map: Value = serde_json::from_str(maps[0].1).unwrap();
        for url in &modules {
            let digest = url.trim_start_matches("/regions/").trim_end_matches(".js");
            if map["integrity"][*url] != Value::String(format!("sha256-{digest}")) {
                failures.push(format!("{file} omits integrity for {url}"));
            }
        }
        if entry["template"] != Value::String(templates[entry["route"].as_str().unwrap()].clone()) {
            failures.push(format!("{file} names another route's module"));
        }
        let boot = format!("import({:?})", continuation.trim_start_matches('/'));
        // The least a document's activation can be: the runtime and its route's module.
        let activation = runtime.len() + smallest;
        if !scripts.iter().any(|(_, body)| body.contains(&boot)) {
            failures.push(format!("{file} has no boot that opens the runtime"));
        }
        if scripts.iter().any(|(_, body)| body.contains("beforeinput")) {
            failures.push(format!("{file} refuses text typed before activation"));
        }
        for (_, body) in &scripts {
            if body.len() * 4 > activation {
                failures.push(format!("{file} carries an activation inline"));
            }
        }
        let policy = regions["policies"][file].as_str().unwrap_or_default();
        for refused in ["'unsafe-eval'", "'unsafe-inline'", "blob:"] {
            if policy.contains(refused) {
                failures.push(format!("{file}'s policy admits {refused}"));
            }
        }
        let hashes: BTreeSet<String> = scripts
            .iter()
            .map(|(_, body)| {
                use base64::Engine;
                let digest = base64::engine::general_purpose::STANDARD
                    .encode(Sha256::digest(body.as_bytes()));
                format!("'sha256-{digest}'")
            })
            .collect();
        let named: BTreeSet<String> = policy
            .split_whitespace()
            .filter(|token| token.starts_with("'sha256-"))
            .map(|token| token.trim_end_matches(';').to_owned())
            .collect();
        if !policy.starts_with("script-src 'self' ") || named != hashes {
            failures.push(format!("{file}'s policy does not name its inline scripts"));
        }
    }
    if failures.is_empty() {
        Ok(Reading {
            documents: entries.len(),
            modules: modules.len(),
            views: runtime
                .split("(...a){return regionArm(\"")
                .skip(1)
                .map(|rest| rest.split_once('"').unwrap().0.to_owned())
                .collect(),
        })
    } else {
        Err(failures)
    }
}

fn site(temp: &tempfile::TempDir) -> PathBuf {
    temp.path().join("site")
}

#[test]
fn boot_samples_only_opening_field_types() {
    let boot = |markup| {
        let drawings = super::Pressed::default();
        super::boot(
            "runtime",
            &[("home", "home")],
            Default::default(),
            drawings,
            Default::default(),
            markup,
            false,
        )
    };
    assert!(!boot(b"<p>text</p>").contains("querySelectorAll"));
    assert!(boot(b"<input><input>").contains("querySelectorAll('input:not([type=file])')"));
    assert!(boot(b"<textarea></textarea><select>").contains("querySelectorAll('select,textarea')"));
}

/// Each app's documents share authenticated modules, and each route whose view is worth a
/// fetch of its own draws it from its module, not the runtime.
#[test]
fn routed_data_apps_share_authenticated_modules() {
    for (app, documents, views) in [
        (NOTES, 3, &["note", "notes", "notfound"][..]),
        (ROUTED, 4, &["item"]),
        (READ, 4, &["item"]),
        (STACK_ROUTES, 3, &["about", "home", "item", "notfound"]),
    ] {
        let (result, temp) = publish(app, ColdEntries::Automatic, Default::default());
        let reading = data_split_failures(&result, &site(&temp))
            .unwrap_or_else(|failures| panic!("{app}: {}", failures.join("\n")));
        if app == NOTES {
            let regions = &result.result["regions"];
            let script = |url: &Value| {
                let path = site(&temp).join(url.as_str().unwrap().trim_start_matches('/'));
                std::fs::read_to_string(path).unwrap()
            };
            let shared = script(&regions["continuation"]);
            assert!(
                shared.contains("exact:kept:v1:"),
                "share the saved reply key"
            );
            assert!(
                !shared.contains("keptHasAny"),
                "adoption needs no storage scan"
            );
            for url in regions["templates"].as_object().unwrap().values() {
                assert!(!script(url).contains("exact:kept:v1:"));
            }
            for (file, fields) in [("404.html", false), ("routes/1.html", true)] {
                let html = std::fs::read_to_string(site(&temp).join(file)).unwrap();
                let boot = inline_scripts(&html).last().unwrap().1;
                assert_eq!(boot.contains("querySelectorAll"), fields, "{file}");
            }
        }
        assert!(
            reading.documents >= documents && reading.modules >= 2,
            "{app}: {reading:?}"
        );
        let views: BTreeSet<String> = views.iter().map(|v| v.to_string()).collect();
        assert_eq!(reading.views, views, "{app}");
        println!("{app}: {reading:?}");
    }
}

/// A seed that leaves every view in the runtime is refused by the views check.
#[test]
fn the_views_check_refuses_views_left_in_the_runtime() {
    let work = PublicationWork {
        keep_data_views: true,
        ..Default::default()
    };
    let (result, temp) = publish(NOTES, ColdEntries::Automatic, work);
    let reading = data_split_failures(&result, &site(&temp)).unwrap();
    assert!(reading.views.is_empty(), "{reading:?}");
}

#[test]
fn fullscreen_entry_keeps_the_press_synchronous_but_exit_can_split() {
    let pages: String = (1..8)
        .map(|n| format!("  page{n} \"/p{n}\" render=build\n"))
        .collect();
    for (command, split) in [
        ("requestFullscreen(\"player\")", false),
        ("exitFullscreen()", true),
    ] {
        let source = format!(
            r#"routes nav:
  home "/" render=build
{pages}
component App:
  action change:
    {command}
  action next:
    nav = push(nav, "/p1")
  view:
    column id="player":
      button "Full screen" press=change
      button "Next" press=next
"#
        );
        let compiled = contract::compile(&source).unwrap();
        let plan = crate::plan::Plan::new(&compiled);
        assert_eq!(crate::regions::data_eligible(&plan), split, "{command}");
    }
}

/// An app that only reads data is admitted by the data rule.
#[test]
fn a_routed_app_that_only_reads_is_admitted() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../")
        .join(READ)
        .join("app.contract");
    let checked = contract::compile_path_mapped_with_omissions(&path, false).unwrap();
    let plan = crate::plan::Plan::new(&checked.0);
    assert!(!plan.resources.is_empty() && plan.mutations.is_empty());
    assert!(crate::regions::data_eligible(&plan));
}

/// A publication's region envelope and every file it writes, by path.
fn published(app: &Path, work: PublicationWork) -> (serde_json::Value, BTreeMap<PathBuf, Vec<u8>>) {
    let (result, temp) = publish_at(app, ColdEntries::Automatic, work);
    let mut files = BTreeMap::new();
    let mut pending = vec![site(&temp)];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => pending.push(path),
                false => drop(files.insert(
                    path.strip_prefix(site(&temp)).unwrap().to_owned(),
                    std::fs::read(&path).unwrap(),
                )),
            }
        }
    }
    (result.result["regions"].clone(), files)
}

#[test]
fn a_read_the_route_does_not_address_keeps_every_byte() {
    // The clock reads a resource of local state; the route-requests fixture renders a route
    // per request. Neither has route-shaped data to share.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for app in ["apps/web-fixture/clock", "web/tests/route-requests"] {
        let app = root.join(app);
        let (regions, whole) = published(&app, Default::default());
        assert!(regions.is_null(), "{}: {regions}", app.display());
        let refused = PublicationWork {
            exclude_data_regions: true,
            ..Default::default()
        };
        assert!(
            published(&app, refused).1 == whole,
            "{}: bytes changed",
            app.display()
        );
        let seeded = PublicationWork {
            admit_local_reads: true,
            ..Default::default()
        };
        assert!(
            published(&app, seeded).0["data"] == true,
            "{}: the seed that admits every read was not refused",
            app.display()
        );
    }
}

/// One authored route publishes no split, whatever documents its declared entries add: its
/// bytes are those of a publication the data rule refuses. A seed that counts documents
/// splits it and is refused. The stack view's `notfound` route is the compiler's (LLP
/// 1116.009 D2), so it adds no authored route, whether the view's screen is in the root file or
/// imported from another: a seed that counts it splits the stack view and is refused.
#[test]
fn one_authored_route_keeps_every_byte() {
    let temp = tempfile::tempdir().unwrap();
    for (name, files, seed) in [
        (
            "single",
            &[("app.contract", SINGLE)][..],
            "count_data_documents",
        ),
        (
            "stack",
            &[("app.contract", STACK)],
            "count_written_notfound",
        ),
        (
            "imported",
            &[("app.contract", IMPORTING), ("ui.contract", IMPORTED)],
            "count_written_notfound",
        ),
    ] {
        let app = temp.path().join(name);
        std::fs::create_dir(&app).unwrap();
        std::fs::write(
            app.join("app.json"),
            r#"{"name":"Single","app":{"id":"dev.exact.web.single","name":"Single"},"web_entries":["/?q=a","/?q=b"]}"#,
        )
        .unwrap();
        for (file, contract) in files {
            std::fs::write(app.join(file), contract).unwrap();
        }
        let bytes = |work| published(&app, work);
        let (regions, published) = bytes(Default::default());
        assert!(regions.is_null(), "{name}: {regions}");
        assert!(published.len() >= 4, "{name}: {:?}", published.keys());
        let refused = PublicationWork {
            exclude_data_regions: true,
            ..Default::default()
        };
        assert!(
            bytes(refused).1 == published,
            "{name}: one route's bytes changed"
        );
        let seeded = PublicationWork {
            count_data_documents: seed == "count_data_documents",
            count_written_notfound: seed == "count_written_notfound",
            ..Default::default()
        };
        let (regions, split) = bytes(seeded);
        assert!(
            regions["data"] == true && split != published,
            "{name}: the seed {seed} was not refused"
        );
    }
}

/// Admission takes whether the compiler wrote the `notfound` route from the source map alone
/// (LLP 1116.009 D2). The stack view's plan and documents, a home entry and one no route
/// matches, are held fixed while the map changes: with the stack view's own map they serve one
/// authored route and are refused; with a map that says no `notfound` was written, though the
/// entry parsed alone says one was, the compiler's `notfound` counts as authored and they
/// are admitted.
#[test]
fn admission_follows_the_maps_notfound_decision() {
    let temp = tempfile::tempdir().unwrap();
    let compile = |name: &str, contract: &str| {
        let app = temp.path().join(name);
        std::fs::create_dir(&app).unwrap();
        std::fs::write(app.join("app.contract"), contract).unwrap();
        contract::compile_path_mapped_with_omissions(&app.join("app.contract"), false).unwrap()
    };
    let (stack, written) = compile("stack", STACK);
    let (_, unwritten) = compile("single", SINGLE);
    let entry = contract_syntax::parse_source(STACK, 0).unwrap();
    assert!(contract_syntax::implicit_notfound(&entry));
    assert!(written.wrote_notfound() && !unwritten.wrote_notfound());
    let plan = crate::plan::Plan::new(&stack);
    let documents = ["/?q=a", "/nowhere"].map(|url| (url.to_owned(), String::new()));
    assert!(!super::admitted(&plan, &documents, &written));
    assert!(super::admitted(&plan, &documents, &unwritten));
}

/// The text of each file a cold `/` fetches, and of each route module by route.
fn cold_home(app: &str, work: PublicationWork) -> (String, BTreeMap<String, String>) {
    let (result, temp) = publish(app, ColdEntries::Automatic, work);
    let regions = &result.result["regions"];
    let read =
        |url: &str| std::fs::read_to_string(site(&temp).join(url.trim_start_matches('/'))).unwrap();
    let templates: BTreeMap<String, String> =
        serde_json::from_value(regions["templates"].clone()).unwrap();
    let cold = [
        read("index.html"),
        read(regions["continuation"].as_str().unwrap()),
        read(&templates["home"]),
    ];
    let modules = templates
        .iter()
        .map(|(route, path)| (route.clone(), read(path)));
    (cold.concat(), modules.collect())
}

fn local_app(shell: bool, body: &str) -> tempfile::TempDir {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.json"),
        serde_json::json!({"app":{"id":"test.local.routes","name":"Routes"},
            "web_routes":{"client_shell":shell}})
        .to_string(),
    )
    .unwrap();
    let mut source = String::from("routes nav:\n  home \"/\" render=client\n");
    for i in 1..8 {
        source.push_str(&format!("  page{i} \"/page{i}\" render=client\n"));
    }
    source.push_str(body);
    std::fs::write(app.path().join("app.contract"), source).unwrap();
    app
}

fn local_routes(shell: bool, rows: usize) -> tempfile::TempDir {
    let mut source = String::from(
        r#"component App:
  state count = 0
  action increment:
    count = count + 1
  action visit(url: string):
    nav = push(nav, url)
  view:
    main navigationKey=top(nav).id.toString() navigate=visit:
      button count.toString() press=increment
      button "Next" press=visit("/page1")
      if top(nav).name == "home":
        text "Welcome"
"#,
    );
    for i in 1..8 {
        source.push_str(&format!("      if top(nav).name == \"page{i}\":\n"));
        for row in 0..rows {
            source.push_str(&format!("        text \"Screen {i} row {row}\"\n"));
        }
    }
    local_app(shell, &source)
}

#[test]
fn local_state_routes_leave_other_screens_out_of_the_cold_load() {
    let app = local_routes(false, 20);
    let (cold, modules) = cold_home(app.path().to_str().unwrap(), Default::default());
    assert!(!cold.contains("Screen "), "home fetches another screen");
    assert!(cold.contains("routeRows"));
    for i in 1..8 {
        let module = &modules[&format!("page{i}")];
        assert!(module.contains(&format!("Screen {i} row 0")));
        assert_eq!(module.matches("Screen ").count(), 20);
        assert!(!module.contains("routeRows"), "page {i} repeats the router");
    }
}

#[test]
fn shared_calls_keep_their_receiver_and_live_writes() {
    let start = "export default function(r){let n=0;function read(){return [this,n,r]}n++;return {read,value:read()}}";
    let modules = BTreeMap::from([("home", start.into()), ("item", start.into())]);
    let (library, routes) = super::super::data_library::share(&modules, &[])
        .unwrap()
        .unwrap();
    assert!(library.contains("set n($v){n=$v}"));
    assert!(routes["home"].contains("$.n++;return {read:$.read,value:(0,$.read)()}"));
}

#[test]
fn moved_functions_leave_no_empty_lines() {
    let start = "export default function(r){const n=one(r)\n\n\nfunction one(v){return v}\n\nfunction two(v){return v}\n// Kept.\nreturn two(n)}";
    let modules = BTreeMap::from([("home", start.into()), ("item", start.into())]);
    let (_, routes) = super::super::data_library::share(&modules, &[])
        .unwrap()
        .unwrap();
    let kept = "const n=(0,$.one)(r)\n// Kept.\nreturn (0,$.two)(n)}";
    assert!(routes["home"].ends_with(kept), "{}", routes["home"]);
}

#[test]
fn seeded_client_shell_shares_one_session_and_splits_large_views() {
    let app = local_routes(true, 48);
    let (regions, files) = published(app.path(), Default::default());
    assert_eq!(regions["data"], true);
    assert_eq!(regions["entries"].as_object().unwrap().len(), 1);
    let read = |url: &Value| {
        std::str::from_utf8(&files[Path::new(url.as_str().unwrap().trim_start_matches('/'))])
            .unwrap()
    };
    let html = read(&Value::from("index.html"));
    let runtime = read(&regions["continuation"]);
    assert!(!runtime.contains("const regionPaths="));
    assert_eq!(
        html.matches("function routeURL(").count() + runtime.matches("function routeURL(").count(),
        1
    );
    assert!(!html.contains("Screen ") && !runtime.contains("Screen "));
    for i in 1..8 {
        let view = read(&regions["templates"][format!("page{i}")]);
        assert!(view.contains(&format!("Screen {i} row 0")));
        assert_eq!(view.matches("Screen ").count(), 48);
    }
    assert_cached_session(local_routes(true, 1).path());
    let seeded = PublicationWork {
        keep_data_views: true,
        ..Default::default()
    };
    assert!(published(app.path(), seeded).0.is_null());
}

fn assert_cached_session(app: &Path) {
    let (regions, files) = published(app, Default::default());
    assert!(regions.is_null());
    assert!(files.keys().any(|path| path.starts_with("assets")));
    let (_, reference) = publish_at(app, ColdEntries::Full, Default::default());
    for (path, body) in files {
        let expected = std::fs::read(site(&reference).join(&path));
        assert!(
            expected.is_ok_and(|bytes| bytes == body),
            "changed {}",
            path.display()
        );
    }
}

#[test]
fn client_shell_with_an_extra_document_keeps_each_activation() {
    let app = local_routes(true, 48);
    let path = app.path().join("app.json");
    let mut manifest: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    manifest["web_entries"] = serde_json::json!(["/page1"]);
    std::fs::write(path, manifest.to_string()).unwrap();
    assert_cached_session(app.path());
}

#[test]
fn standalone_client_shell_keeps_a_classic_script() {
    let app = local_app(
        true,
        r#"  redirect "/old" -> home
component App:
  state count = 0
  action increment:
    count = count + 1
  view:
    button count.toString() press=increment
"#,
    );
    assert_cached_session(app.path());
}

#[test]
fn shared_start_keeps_global_reads_outside_the_loaders_scope() {
    let start = "export default function(r,regionLibrary){regionModule(r)}";
    let mut modules = BTreeMap::from([("home", start.to_owned()), ("item", start.to_owned())]);
    let mut library = String::new();
    super::share_start(&mut library, &mut modules).unwrap();
    assert!(library.is_empty());
    assert!(modules.values().all(|module| module == start));
}

#[test]
fn notes_is_admitted_by_the_data_rule() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/notes/app.contract");
    let checked = contract::compile_path_mapped_with_omissions(&path, false).unwrap();
    let plan = crate::plan::Plan::new(&checked.0);
    assert!(!plan.resources.is_empty() && !plan.mutations.is_empty());
    assert!(crate::regions::data_eligible(&plan));
    assert!(
        !crate::regions::eligible(&plan),
        "the continuation split refuses notes"
    );
}

/// The views the route modules hold: each module's `regionArm` statements, once per file.
fn views(modules: impl Iterator<Item = String>) -> Vec<String> {
    let export = super::super::data_arms::ARM_EXPORT;
    let files: BTreeSet<String> = modules.collect();
    let mut views = vec![];
    for module in files {
        if let Some(at) = module.find(export) {
            let arms = &module[at + export.len()..module.rfind("return{").unwrap()];
            views.extend(statements(arms));
        }
    }
    views
}

/// The library's statements as the activation had them: without the stubs that draw a moved
/// view and the code that loads it, and with the turn they wrap under its own name.
fn unwrapped(library: Vec<String>) -> Vec<String> {
    let added = [
        "function turn(...a){",
        "let regionScope",
        "addEventListener('popstate',",
        "const regionArms=",
        "function regionArm(name){",
    ];
    library
        .into_iter()
        .filter(|s| {
            !s.contains("(...a){return regionArm(") && !added.iter().any(|a| s.starts_with(a))
        })
        .map(|s| s.replacen("function regionTurn(", "function turn(", 1))
        .collect()
}

/// A route module, the runtime's library and the views the route modules hold together run
/// the document's own activation: the monolithic publication's script, its statements each
/// where the split moved it, bound to the boot in place of `document.currentScript`. What the
/// cold entry reads from its URL (a query, a malformed escape) is therefore read by the same
/// code.
#[test]
fn a_route_module_and_the_library_are_the_monolithic_activation() {
    for app in [NOTES, ROUTED, READ] {
        let (split, split_temp) = publish(app, ColdEntries::Automatic, Default::default());
        let (whole, whole_temp) = publish(app, ColdEntries::Full, Default::default());
        assert!(whole.result["regions"].is_null(), "{app}");
        let regions = &split.result["regions"];
        let read = |url: &str| {
            std::fs::read_to_string(site(&split_temp).join(url.trim_start_matches('/'))).unwrap()
        };
        let runtime = read(regions["continuation"].as_str().unwrap());
        assert_eq!(runtime.contains("v[2]=!v[2]"), app == READ, "{app}");
        assert_eq!(
            runtime
                .matches("const r=regionScript.parentElement,")
                .count(),
            1
        );
        assert_eq!(runtime.matches("regionScript.remove();").count(), 1);
        assert_eq!(runtime.matches("m.default(r,regionLibrary)").count(), 1);
        let library = unwrapped(statements(library_of(&runtime).unwrap()));
        let templates = regions["templates"].as_object().unwrap().values();
        let views = views(templates.map(|path| read(path.as_str().unwrap())));
        let mut compared = 0;
        for (file, entry) in regions["entries"].as_object().unwrap() {
            let module = read(entry["template"].as_str().unwrap());
            let export = super::super::data_arms::ARM_EXPORT;
            let module = &module[..module.find(export).unwrap_or(module.len())];
            let html = std::fs::read_to_string(site(&whole_temp).join(file)).unwrap();
            let activation = inline_scripts(&html)
                .into_iter()
                .map(|(_, body)| body)
                .max_by_key(|body| body.len())
                .unwrap();
            let body = activation
                .strip_prefix("(()=>{")
                .and_then(|rest| rest.strip_suffix("})();"))
                .unwrap();
            let route_body = module
                .strip_prefix("export default (function(r,regionLibrary){")
                .and_then(|rest| rest.strip_suffix("});"))
                .unwrap();
            let mut route = statements(route_body);
            assert!(
                route[0].contains("regionLibrary({"),
                "{app} {file}: {}",
                route[0]
            );
            route.remove(0);
            let mut joined: Vec<String> = route
                .iter()
                .chain(&library)
                .chain(&views)
                .map(|s| unhandled(s).trim_end_matches(';').to_owned())
                .collect();
            let mut monolithic: Vec<String> = statements(body)
                .iter()
                .map(|s| s.trim_end_matches(';').to_owned())
                .collect();
            // The runtime performs these operations once for all routes.
            joined.push("const r=document.currentScript.parentElement".into());
            joined.push("document.currentScript.remove()".into());
            joined.sort();
            monolithic.sort();
            assert_eq!(joined, monolithic, "{app} {file}");
            compared += 1;
        }
        assert!(compared >= 3, "{app}: {compared} documents compared");
    }
}

fn publication_bytes(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => publication_bytes(&path),
                false => std::fs::metadata(&path).unwrap().len() as usize,
            }
        })
        .sum()
}

/// Interactive `pages="@static"` apps share a single content-addressed module across all
/// concrete documents, keeping strict CSP/SRI without duplicating runtime+data per page
/// (`LLP 1243.001` D4).
#[test]
fn interactive_static_pages_share_one_authenticated_module() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("blog");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Blog","app":{"id":"dev.exact.web.blog","name":"Blog"}}"#,
    )
    .unwrap();
    let articles: Vec<serde_json::Value> = (0..16)
        .map(|i| {
            serde_json::json!({
                "slug": format!("post-{i:02}"),
                "title": format!("Post {i}"),
                "body": format!("Body text for post {i}.")
            })
        })
        .collect();
    std::fs::write(
        app.join("articles.json"),
        serde_json::to_string(&articles).unwrap(),
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        r#"type Article = {
  slug: string,
  title: string,
  body: string,
}
data articles: Article[] from "./articles.json"
routes nav:
  home "/" render=build
  article "/articles/:slug" render=build pages=articles.map(a => a.slug)
  notfound render=build
component App:
  state likes = 0
  action like:
    likes = likes + 1
  provide:
    likes = likes
    like = like
  view:
    column:
      if top(nav).name == "home":
        h1("Home")
      if top(nav).name == "article":
        ArticlePage(slug=top(nav).params.slug)
      if top(nav).name == "notfound":
        h1("Not found")
component ArticlePage(slug: string):
  inject:
    likes: number
    like: action
  derive article = articles.find(a => a.slug == slug)
  view:
    match article:
      some(a):
        article:
          h1(a.title)
          text(a.body)
          button(press=like):
            text(`Likes: ${likes}`)
      none:
        main:
          h1("Missing")
"#,
    )
    .unwrap();
    let (result, out_temp) = publish_at(&app, ColdEntries::Automatic, Default::default());
    let regions = &result.result["regions"];
    assert_eq!(regions["data"], Value::Bool(true), "{regions}");
    let entries = regions["entries"].as_object().unwrap();
    assert_eq!(entries.len(), 16, "all 16 interactive articles split");
    let templates = regions["templates"].as_object().unwrap();
    assert_eq!(templates.len(), 1, "one shared module for all 16 articles");
    let total = publication_bytes(&site(&out_temp));
    let (_, whole_temp) = publish_at(&app, ColdEntries::Full, Default::default());
    let whole = publication_bytes(&site(&whole_temp));
    assert!(
        total * 2 < whole,
        "shared module publication ({total} B) must be < half of monolithic ({whole} B)"
    );
}

#[path = "data_split_icon_tests.rs"]
mod icons;

#[test]
fn nested_tab_stacks_read_the_tab_beyond_the_panel_and_condition() {
    let source = r#"routes nav
  tab home "/"
  tab next "/next"
component App
  state visible = true
  view
    main
      for tab in nav.tabs key=tab.name
        column role="tabpanel"
          for panel in ["left", "right"] key=panel
            if visible
              for visit in tab.stack key=visit.id
                text visit.name
"#;
    let gates = |source: &str| {
        let compiled = contract::compile(source).unwrap();
        let plan = crate::plan::Plan::new(&compiled);
        (0..plan.regions.len())
            .filter_map(|i| {
                let id = exact_plan::RegionsId(i as u32);
                let scope = crate::expr::Scope::at_arm(&plan, plan.region(id).arm?);
                super::tab_panel_active_expr(&plan, id, &scope, true)
            })
            .collect::<Vec<_>>()
    };
    let panel = gates(source);
    assert_eq!(panel.len(), 1);
    assert!(panel[0].contains("nav[0]===items[2][0]||items[2][1].some("));
    let visible = source.replace(" role=\"tabpanel\"", "");
    assert!(
        gates(&visible).is_empty(),
        "an ordinary list shows every visit"
    );
}

#[test]
fn derived_guards_share_one_authenticated_view_only_on_matching_routes() {
    let app = tempfile::tempdir().unwrap();
    std::fs::write(
        app.path().join("app.json"),
        r#"{"app":{"id":"test.group.routes","name":"Tools"}}"#,
    )
    .unwrap();
    let mut source = String::from(
        r#"routes nav:
  home "/" render=build
  research "/research" render=build
  appraisal "/appraisal" render=build
  bulkResults "/bulk" render=build
  generator "/generator" render=build
  extensions "/extensions" render=build
  other "/other" render=build
  extra "/extra" render=build
component App:
  state open = false
  derive page = top(nav).name
  derive tool = page.endsWith("Results") ? page.slice(0, -7) : page
  derive valuation = page == "research" || page == "appraisal"
  action toggle:
    open = !open
  action visit(url: string):
    open = true
    nav = push(nav, url)
  view:
    column:
      text searchParam(top(nav), "q")
      link href="/bulk" press=visit("/bulk"):
        text "Bulk"
      button "Open" press=toggle
      button "Research" press=visit("/research")
      if valuation:
"#,
    );
    for (guard, marker, rows) in [
        ("", "Valuation", 320),
        (
            r#"(page == "appraisal" || page == "research") && open"#,
            "Details",
            20,
        ),
        (r#"tool == "bulk""#, "Batch", 20),
        (r#"page == "home" || open"#, "Unrestricted", 20),
        (r#"page != "bulkResults""#, "Common", 320),
        (r#"page == "other" || page == "extra""#, "Small group", 20),
    ] {
        if !guard.is_empty() {
            source.push_str(&format!("      if {guard}:\n"));
        }
        for row in 0..rows {
            source.push_str(&format!(
                "        text \"{marker} workspace entry number {row}\"\n"
            ));
        }
    }
    std::fs::write(app.path().join("app.contract"), source).unwrap();
    let (result, temp) = publish_at(app.path(), ColdEntries::Automatic, Default::default());
    let out = site(&temp);
    let reading = data_split_failures(&result, &out).unwrap();
    let group = "$group:appraisal+research";
    assert_eq!(
        reading.views,
        BTreeSet::from(["bulkResults".into(), group.into()])
    );
    let regions = &result.result["regions"];
    let read = |url: &str| std::fs::read_to_string(out.join(url.trim_start_matches('/'))).unwrap();
    let path = regions["templates"][group].as_str().unwrap();
    let shared = read(path);
    assert_eq!(shared.matches("Valuation workspace").count(), 320);
    assert_eq!(shared.matches("Details workspace").count(), 20);
    let runtime = read(regions["continuation"].as_str().unwrap());
    assert!(
        runtime.contains("Unrestricted workspace") && runtime.contains("Small group workspace")
    );
    assert!(!runtime.contains("Valuation workspace") && !runtime.contains("Details workspace"));
    for (file, entry) in regions["entries"].as_object().unwrap() {
        let import = format!("import({:?})", path.trim_start_matches('/'));
        let member = matches!(entry["route"].as_str(), Some("research" | "appraisal"));
        assert_eq!(
            read(file).matches(&import).count(),
            usize::from(member),
            "{file}"
        );
    }
}

/// Publishes `source` with `web_routes.external_script` as `asked` says.
fn external_script(source: &str, asked: bool) -> (Envelope, tempfile::TempDir) {
    let app = tempfile::tempdir().unwrap();
    let manifest = serde_json::json!({
        "name": "Asked",
        "app": {"id": "test.asked", "name": "Asked"},
        "web_routes": {"external_script": asked},
    });
    std::fs::write(app.path().join("app.json"), manifest.to_string()).unwrap();
    std::fs::write(app.path().join("app.contract"), source).unwrap();
    publish_at(app.path(), ColdEntries::Automatic, Default::default())
}

fn read(temp: &tempfile::TempDir, file: &str) -> String {
    std::fs::read_to_string(site(temp).join(file)).unwrap()
}

const FOCUSES: &str = r##"routes nav:
  home "/" render=build
  archive "/archive" render=build
component App:
  state count = 0
  action follow(url: string):
    nav = go(nav, url)
  action bump:
    count = count + 1
    focus("bump")
  view:
    column navigationKey=`${top(nav).id}` navigate=follow:
      button "Bump" id="bump" press=bump
      text `${count}`
      if top(nav).name == "archive":
        column padding=12 background-color="#f4f4f5":
          text "Archived one" padding=12 color="#1c1917"
          text "Archived two" padding=12 color="#1c1917"
          text "Archived three" padding=12 color="#1c1917"
          text "Archived four" padding=12 color="#1c1917"
      else:
        column padding=12 background-color="#f4f4f5":
          link href=path("archive"):
            text "Open" padding=12 color="#1c1917"
"##;

#[test]
fn an_app_that_moves_focus_shares_modules_only_when_it_asks() {
    let (result, temp) = external_script(FOCUSES, false);
    assert_eq!(result.result["regions"], Value::Null);
    let whole = read(&temp, "index.html");
    assert!(!whole.contains("modulepreload") && whole.contains("Bump"));

    let (result, temp) = external_script(FOCUSES, true);
    let out = site(&temp);
    let reading = data_split_failures(&result, &out).unwrap();
    assert_eq!((reading.documents, reading.modules), (2, 2), "{reading:?}");
    let home = read(&temp, "index.html");
    let head = &home[..home.find("</head>").unwrap()];
    let hints: Vec<_> = head
        .match_indices(r#"rel="modulepreload" href="/"#)
        .collect();
    assert!(
        hints.len() >= 2,
        "the runtime and the route's module: {head}"
    );
    for (at, hint) in hints {
        let path = &head[at + hint.len()..];
        let path = &path[..path.find('"').unwrap()];
        assert!(out.join(path).is_file(), "{path}");
        assert!(home[head.len()..].contains(path), "{path} is not imported");
    }
    // Presses on a field or on a popover's own button stay native before the activation.
    assert!(home.contains("closest('a[href],input,textarea,select,label,[popovertarget],"));
}

#[test]
fn documents_that_repeat_a_style_differently_share_one_module() {
    // Only alpha repeats the card often enough for a class to pay for itself there.
    let card = "column padding=12 border-radius=8 background-color=\"#f4f4f5\":";
    let repeats = format!("          {card}\n            text \"again\"\n").repeat(6);
    let source = format!(
        r#"data slugs: string[] = ["alpha", "beta"]
routes nav:
  home "/" render=build
  item "/items/:slug" render=build pages=slugs
component App:
  state count = 0
  action follow(url: string):
    nav = go(nav, url)
  action bump:
    count = count + 1
    focus("bump")
  view:
    column navigationKey=`${{top(nav).id}}` navigate=follow:
      button "Bump" id="bump" press=bump
      text `${{count}}`
      if top(nav).name == "item":
        {card}
          text top(nav).params.slug
        if top(nav).params.slug == "alpha":
{repeats}      else:
        text "Home"
"#
    );
    let (result, temp) = external_script(&source, true);
    let reading = data_split_failures(&result, &site(&temp)).unwrap();
    assert!(reading.documents >= 3, "{reading:?}");
    for slug in ["alpha", "beta"] {
        let html = read(&temp, &format!("items/{slug}/index.html"));
        assert!(
            html.contains(r#"class="e"#),
            "{slug} draws its card with a class"
        );
        assert!(
            html.contains("modulepreload"),
            "{slug} loads the shared module"
        );
    }
}

#[test]
fn a_startup_pauses_before_and_after_it_draws() {
    let source = r#"type Device = { width: number }
routes nav:
  home "/" render=build
  other "/other" render=build
component App:
  resource device = exactViewport() as shape Device
  state items: string[] = ["alpha", "beta"]
  action follow(url: string):
    nav = go(nav, url)
  action add:
    items = items.concat(["gamma"])
    focus("add")
  view:
    column navigationKey=`${top(nav).id}` navigate=follow:
      button "Add" id="add" press=add
      text (device.width < 640 ? "phone" : "desktop")
      for item in items key=item:
        text item
      if top(nav).name == "other":
        text "Other"
"#;
    let (result, temp) = external_script(source, true);
    data_split_failures(&result, &site(&temp)).unwrap();
    let modules: String = std::fs::read_dir(site(&temp).join("regions"))
        .unwrap()
        .map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap())
        .collect();
    assert!(modules.contains("throw SLICE_OVER"));
    assert!(modules
        .contains("while(!(resume=prepare(shown&&!held.length&&24)))await step();await step();"));
    // Nothing after the return runs, so the page listens for links before it.
    let listens = modules.find("addEventListener('navigate',event=>").unwrap();
    assert!(
        listens
            < modules
                .find(")()();else return ")
                .or(modules.find("prepare()();else return "))
                .unwrap()
    );
    assert!(modules[listens..].contains("turn.boot||"));
}

/// Runs the loader of an app whose pages start in slices, with `page` as the module of its route.
fn start(setup: &str, check: &str, error: &str, (from, to): (&str, &str)) {
    let none = BTreeMap::new();
    let loader = super::runtime(
        None,
        "",
        "",
        Default::default(),
        Default::default(),
        false,
        false,
        &none,
        true,
        false,
        false,
    );
    assert!(loader.contains(from), "missing seed {from}");
    let loader = loader
        .replace(from, to)
        .replace("export default function(", "const load=function(")
        .replace("import(regionPaths[name])", "Promise.resolve(page)");
    let script = format!("let page;const regionPaths={{home:'home'}};globalThis.history={{state:null}};{setup}{loader}{check}");
    let output = std::process::Command::new("bun")
        .args(["-e", &script])
        .output()
        .unwrap();
    let message = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.success(), error.is_empty(), "{message}");
    assert!(message.contains(error), "{error}: {message}");
}

/// A page that hides its rows until its script runs has nothing to give way to, and a press has
/// waited long enough.
#[test]
fn a_start_draws_in_slices_and_gives_way_to_what_a_person_can_see() {
    let setup = r#"
let hides;const log=[];
globalThis.location={search:'',hash:''};
globalThis.document={querySelector:()=>hides};
globalThis.scheduler={postTask:(task,{priority})=>{log.push(priority);return Promise.resolve().then(task);}};
"#;
    let check = r#"
async function want(search,hidden,stops,expected,held=[]){
  regionOpening=null;delete regionLoads.home;log.length=0;location.search=search;hides=hidden?{}:null;
  let slices=0;
  page={default(){log.push('open');if(stops)return ms=>{log.push('draw '+ms);if(ms&&!slices++)return;return()=>{log.push('turn')};}}};
  await load({parentElement:{isConnected:true,contains:()=>true,removeEventListener(){}},remove(){}},['home'],{held,values:()=>[]});
  if(log.join()!==expected)throw Error('was '+log);
}
const steps=p=>[p,'open',p,'draw 24',p,'draw 24',p,'turn'].join();
await want('',false,true,steps('background'));
await want('?q=a',false,true,steps('user-visible'));
await want('?q=a',true,true,'open,draw false,turn');
await want('',false,false,'background,open');
const button={isConnected:true,closest(){},click(){log.push('press')},dispatchEvent(){log.push('press')}};
await want('',false,true,'open,draw false,turn,press',[[button,[],{}]]);
"#;
    for (error, seed) in [
        ("", ("", "")),
        (
            "was background,open,background,draw 24,background,draw 24,turn",
            ("await step();now=", "now="),
        ),
        (
            "was open,draw false,turn",
            ("shown=!document", "shown=!location.search&&!document"),
        ),
        (
            "was background,open,background,draw 24,background,draw 24,background,turn",
            ("&&!location.search", ""),
        ),
    ] {
        start(setup, check, error, seed);
    }
}

/// Runs the start of a page with a checkbox and a text field, one pause at a time, and makes
/// every edit of a person in each of its pauses.
#[test]
fn a_press_that_waits_for_the_start_keeps_the_edits_around_it() {
    let setup = r#"
const settle=()=>new Promise(done=>setTimeout(done));
globalThis.location={search:'',hash:''};globalThis.document={querySelector:()=>null};
let paused;globalThis.scheduler={postTask:task=>new Promise(done=>{paused=()=>{task();done();};})};
"#;
    let check = r#"
class Field{
  constructor(checked){this.value='';this.checked=checked;this.isConnected=true;this.model={value:'',checked};}
  dispatchEvent(){this.model={value:this.value,checked:this.checked};}
  publish(){Object.assign(this,this.model);}
  // A person's edit, which only a wired field hears.
  edit(change){Object.assign(this,change);if(this.live)this.dispatchEvent();}
}
async function run(stops,gap,edit){
  regionOpening=null;delete regionLoads.home;paused=null;
  const box=new Field(false),text=new Field(false),late=new Field(false),seen=[];
  let fields=[box,text];
  const clear={isConnected:true,closest(){},dispatchEvent(){},click(){seen.push(box.model.checked+':'+text.model.value);text.model.value='';text.publish();}};
  const door={held:[],values:()=>fields.map(n=>[n,n.value,n.checked])};
  // The first turn publishes the checkbox, reads the text field and mounts a field ahead of both.
  const turn=()=>{box.live=text.live=true;box.publish();text.dispatchEvent();fields=[late,box,text];late.value='late';};
  let slices=0;
  page={default(){if(!stops)return turn();return ms=>slices++?turn:undefined;}};
  const r={isConnected:true,contains:()=>true,removeEventListener(){}};
  const done=load({parentElement:r,remove(){}},['home'],door);
  for(let at=0;;at++){
    await settle();
    if(at===gap){if(!paused)return null;edit({box,text,press:()=>door.held.push([clear,door.values()])});}
    if(!paused)break;
    const next=paused;paused=null;next();
  }
  await done;
  return {box:box.model.checked,text:text.model.value,seen:seen.join()};
}
const same=(gap,got,want)=>{if(JSON.stringify(got)!==JSON.stringify(want))throw Error('pause '+gap+': '+JSON.stringify(got));};
for(const [stops,pauses]of[[true,4],[false,1]]){
  let gap=0;
  for(;;gap++){
    const cleared=await run(stops,gap,({box,text,press})=>{box.edit({checked:true});text.edit({value:'a'});press();});
    if(!cleared)break;
    same(gap,cleared,{box:true,text:'',seen:'true:a'});
    same(gap,await run(stops,gap,({box,text,press})=>{text.edit({value:'a'});press();text.edit({value:'ab'});}),{box:false,text:'ab',seen:'false:a'});
  }
  if(gap!==pauses)throw Error('pauses: '+gap);
}
"#;
    start(setup, check, "", ("", ""));
    start(
        setup,
        check,
        "pause ",
        ("await step();now=door.values();}", "await step();}"),
    );
}

#[test]
fn a_move_that_edits_only_the_query_keeps_a_press_that_waits_for_its_view() {
    let (split, temp) = publish(ROUTED, ColdEntries::Automatic, Default::default());
    let reading = data_split_failures(&split, &site(&temp)).unwrap();
    assert!(!reading.views.is_empty(), "a press can wait for a view");
    let runtime = split.result["regions"]["continuation"].as_str().unwrap();
    let runtime = read(&temp, runtime.trim_start_matches('/'));
    assert!(
        runtime.contains("at=e=>e[2].split('?',1)[0];if(n[0]!==o[0]&&at(n)!==at(o))regionVisit++;")
    );
}

/// An app with a field that acts as it loses focus, or with a guarded route, holds the press itself.
#[test]
fn a_press_held_beside_a_field_or_a_guard_outlives_a_move_that_edits_only_the_query() {
    let stubs = r#"
let moved,ready,loading,ran=0,traversing=false,published=true,publishing=0;
const routeBlur={steps:[],retry:null},historyEntry=()=>({key:'new'}),routeTop=()=>[1,'home','/'];
globalThis.addEventListener=()=>{};
globalThis.navigation={addEventListener:(_,listener)=>{moved=listener;}};
globalThis.location={};
function regionTurn(){
  if(ready){ran++;return 'Accepted';}
  turn.error={regionPending:loading.promise};
  return 'CommitRefused';
}
"#;
    let check = r#"
const home='https://a.example/';
for(const [navigationType,to,expected]of [
  ['push',home+'?q=a',1],['replace',home+'?q=a',1],['push',home+'#a',1],['push',home+'b?q=a',0],['traverse',home+'?q=a',0],
]){
  ran=0;ready=false;loading=Promise.withResolvers();location.href=home;
  if(turn()!=='Deferred')throw Error('the press did not wait');
  location.href=to;
  moved({navigationType,from:{key:'old',url:home}});
  ready=true;loading.resolve();
  await loading.promise;await 0;
  if(ran!==expected)throw Error(navigationType+' to '+to+' ran '+ran);
}
"#;
    for (field, guards) in [(true, false), (false, true)] {
        let retry =
            crate::routes::select_template(include_str!("blur-retry.js"), "field-retry", field);
        let retry = crate::routes::select_template(&retry, "guards", guards);
        let output = std::process::Command::new("bun")
            .args(["-e", &format!("{stubs}{retry}{check}")])
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "field {field}, guards {guards}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

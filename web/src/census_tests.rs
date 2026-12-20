use super::*;
use crate::census::Census;
use crate::tests::options;
use std::path::{Path, PathBuf};

#[cfg(debug_assertions)]
#[derive(Default)]
pub(crate) struct RouterWork {
    pub(crate) metadata: std::sync::atomic::AtomicUsize,
    pub(crate) table_checks: std::sync::atomic::AtomicUsize,
    pub(crate) launch_visits: std::sync::atomic::AtomicUsize,
    pub(crate) indexes: std::sync::atomic::AtomicUsize,
    pub(crate) guard_scans: std::sync::atomic::AtomicUsize,
}

#[cfg(debug_assertions)]
impl RouterWork {
    pub(crate) fn counts(&self) -> (usize, usize, usize) {
        use std::sync::atomic::Ordering::Relaxed;
        (
            self.metadata.load(Relaxed),
            self.table_checks.load(Relaxed),
            self.launch_visits.load(Relaxed),
        )
    }
}

pub(crate) fn record_visit(counter: &std::cell::Cell<usize>) {
    counter.set(counter.get() + 1);
}

#[derive(Default)]
pub(crate) struct PublicationWork {
    pub(crate) location_checks: std::cell::Cell<usize>,
    pub(crate) rebuild_location_table: bool,
    pub(crate) location_validation_visits: std::cell::Cell<usize>,
    pub(crate) location_lookup_visits: std::cell::Cell<usize>,
    pub(crate) scan_name_guards: bool,
    pub(crate) scan_route_siblings: bool,
    pub(crate) share_by_shells: bool,
    pub(crate) restrict_kept_documents: bool,
    pub(crate) count_publication_handlers: bool,
    pub(crate) route_candidates: std::cell::Cell<usize>,
    pub(crate) native_route_invariants: std::cell::Cell<usize>,
    pub(crate) native_route_actions: std::cell::Cell<usize>,
    pub(crate) native_route_timer_checks: std::cell::Cell<usize>,
    pub(crate) inline_timer_tables: bool,
    pub(crate) name_guard_evaluations: std::cell::Cell<usize>,
    pub(crate) name_guard_selections: std::cell::Cell<usize>,
    pub(crate) rebuild_router: bool,
    pub(crate) rebuild_evaluation_router: bool,
    #[cfg(debug_assertions)]
    pub(crate) routing: Option<std::sync::Arc<RouterWork>>,
    pub(crate) copied_route_rows: std::cell::Cell<usize>,
    pub(crate) rebuild_view_index: bool,
    pub(crate) action_body_visits: std::cell::Cell<usize>,
    pub(crate) initializer_visits: std::cell::Cell<usize>,
    pub(crate) owner_paths: std::cell::Cell<usize>,
    pub(crate) selection_tables: std::cell::Cell<usize>,
    pub(crate) route_hash_rows: std::cell::Cell<usize>,
    pub(crate) codec_builds: std::cell::Cell<usize>,
    pub(crate) scope_key_builds: std::cell::Cell<usize>,
    pub(crate) handler_node_visits: std::cell::Cell<usize>,
    pub(crate) route_handler_visits: std::cell::Cell<usize>,
    pub(crate) route_binding_visits: std::cell::Cell<usize>,
    pub(crate) arm_emissions: std::cell::Cell<usize>,
    pub(crate) row_label_scans: std::cell::Cell<usize>,
    pub(crate) timer_guard_reads: std::cell::RefCell<std::collections::BTreeMap<String, usize>>,
    pub(crate) activation_bytes: std::cell::Cell<usize>,
    pub(crate) url_bytes: std::cell::Cell<usize>,
    pub(crate) url_writes: std::cell::Cell<usize>,
    pub(crate) max_single_write_bytes: std::cell::Cell<usize>,
    /// Seed: the data split excludes apps with resources or mutations again.
    pub(crate) exclude_data_regions: bool,
    /// Seed: a data split import map omits a module's integrity.
    pub(crate) omit_data_integrity: bool,
    /// Seed: a data split route module evaluates text.
    pub(crate) evaluate_in_data_module: bool,
    /// Seed: each data split route module carries the shared library again.
    pub(crate) duplicate_data_runtime: bool,
    /// Seed: the data split leaves every route's view in the shared library.
    pub(crate) keep_data_views: bool,
    /// Seed: the data split counts documents, not authored routes, as what it shares.
    pub(crate) count_data_documents: bool,
    /// Seed: disable ActivationCache to verify byte-identical cached vs uncached parity.
    pub(crate) disable_activation_cache: bool,
    pub(crate) available_threads: Option<usize>,
    pub(crate) projection_threads:
        std::cell::RefCell<std::collections::HashSet<std::thread::ThreadId>>,
    /// Seed: the data split admits a read whose request reads only local state.
    pub(crate) admit_local_reads: bool,
    /// Seed: a view's comparison of any value with a route's name selects that route.
    pub(crate) any_route_test: bool,
    /// Seed: the data split moves only the first arm a route selects.
    pub(crate) one_data_arm: bool,
    /// Seed: the `notfound` route the compiler wrote counts as an authored route.
    pub(crate) count_written_notfound: bool,
    /// Seed: a stack view's route test reads its entry only from the `each` it stands in.
    pub(crate) item_frame_zero: bool,
}

impl PublicationWork {
    pub(crate) fn record_timer_guard(&self, entry: &str) {
        *self
            .timer_guard_reads
            .borrow_mut()
            .entry(entry.into())
            .or_default() += 1;
    }

    pub(crate) fn record_url_write(&self, source: &str) {
        let bytes = source.len();
        self.url_bytes.set(self.url_bytes.get() + bytes);
        self.url_writes.set(self.url_writes.get() + 1);
        self.max_single_write_bytes
            .set(self.max_single_write_bytes.get().max(bytes));
    }
}

fn files(path: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else if path.extension().is_some_and(|s| s == "contract") {
            out.push(path);
        }
    }
}
fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let dest = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &dest);
        } else {
            std::fs::copy(path, dest).unwrap();
        }
    }
}

#[path = "../tests/support/collections.rs"]
pub(crate) mod collections;

#[test]
#[ignore = "hourly: every admitted plan accounts for every item"]
fn every_admitted_plan_accounts_for_every_item() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut paths = Vec::new();
    for dir in ["contract/corpus", "apps", "web/tests/fixtures"] {
        files(&root.join(dir), &mut paths);
    }
    paths.sort();
    let mut admitted = 0;
    let mut refused = BTreeMap::<String, usize>::new();
    let mut kinds = BTreeMap::<String, usize>::new();
    let mut missing = Vec::new();
    for path in &paths {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("app");
        copy(path.parent().unwrap(), &app);
        std::fs::copy(path, app.join("app.contract")).unwrap();
        if !app.join("app.json").exists() {
            std::fs::write(
                app.join("app.json"),
                r#"{"name":"Census","app":{"id":"dev.exact.census","name":"Census"}}"#,
            )
            .unwrap();
        }
        let mut census = Census::default();
        let source = path.strip_prefix(root).unwrap();
        let name = source.display();
        let named = collections::unpublished(source);
        match prepare_recorded(&options(&app, &temp.path().join("out")), &mut census) {
            Ok(_) => {
                if named.is_some() {
                    missing.push(format!("{name}: named unpublished, published"));
                }
                admitted += 1;
                println!("admitted: {name}");
                for classes in census.emitted.values() {
                    for class in classes {
                        *kinds.entry(class.to_string()).or_default() += 1;
                    }
                }
            }
            Err(ds) => {
                match (named, ds.iter().any(collections::port)) {
                    (Some(why), true) => println!("not published: {name}, {why}"),
                    (Some(_), false) => missing.push(format!("{name}: refused, not by the port")),
                    (None, true) => missing.push(format!("{name}: name it in UNPUBLISHED")),
                    (None, false) => {}
                }
                for d in ds {
                    if d.message.contains("Unaccounted") {
                        missing.push(format!("{name}: {}", d.message));
                    }
                    *refused.entry(d.id.to_string()).or_default() += 1;
                }
            }
        }
    }
    println!(
        "Census: {} plans; {admitted} admitted; refused {refused:?}; accounted {kinds:?}",
        paths.len()
    );
    assert!(admitted > 0);
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
#[test]
fn seeded_emitter_omissions_fail_the_same_census() {
    for (app, key) in [
        ("apps/web-fixture/counter", "handler 0"),
        ("apps/web-fixture/products", "property 2:href"),
        ("apps/web-fixture/feed", "resource 0"),
        ("apps/web-fixture/feed", "binding 16"),
    ] {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let temp = tempfile::tempdir().unwrap();
        let options = options(&root.join(app), &temp.path().join("out"));
        assert!(prepare_recorded(&options, &mut Census::default()).is_ok());
        let mut census = Census::default();
        census.omit = Some(key.into());
        let refusal = prepare_recorded(&options, &mut census)
            .err()
            .expect("seed must be refused")
            .remove(0);
        assert!(refusal.message.contains("Unaccounted"), "{refusal:?}");
        assert!(refusal.message.contains(key), "{refusal:?}");
        println!("seed refused: {}", refusal.message);
    }
}

#[test]
fn resource_reads_follow_transitive_resource_and_derive_inputs() {
    let plan = contract::compile("component App\n  state count = 0\n  derive input = count + 1\n  resource first = load(input) as shape string\n  resource second = load(first.length) as shape string\n  action increment\n    count = count + 1\n  view\n    button press=increment\n      text \"Add\"\n").unwrap();
    let plan = crate::plan::Plan::new(&plan);
    let second = plan
        .resources
        .iter()
        .find(|r| plan.str(r.name) == "second")
        .unwrap();
    let code = crate::active::resource_inputs(&plan, second)
        .next()
        .unwrap();
    assert!(crate::active::depends(&plan, code));
    // Without the transitive walk, this expression contains no direct slot load.
    assert!(!plan.code(code).is_empty());
}

#[test]
#[ignore = "hourly: resource multiple handlers require live projection"]
fn resource_multiple_handlers_require_live_projection() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut plan =
        contract::compile_path(&root.join("apps/web-fixture/feed/app.contract")).unwrap();
    let first = plan.nodes.iter().position(|n| n.handlers.len == 1).unwrap();
    let second = plan
        .nodes
        .iter()
        .enumerate()
        .find(|(i, n)| *i != first && n.handlers.len == 1)
        .unwrap()
        .0;
    plan.nodes.to_mut()[first].handlers.len = 2;
    plan.nodes.to_mut()[second].handlers.len = 0;
    let mut census = Census::default();
    census.plan(&crate::plan::Plan::new(&plan));
    for live in [false, true] {
        let mut recorded = Census::default();
        let d = crate::projection::project(
            &crate::projection::boot(plan.clone(), "/").unwrap(),
            &contract::compile_path_mapped(&root.join("apps/web-fixture/feed/app.contract"))
                .unwrap()
                .1,
            &root.join("apps/web-fixture/feed"),
            &[],
            &mut recorded,
            live,
            false,
        );
        if live {
            assert!(!d
                .expect("multiple handlers use the live event table")
                .html
                .is_empty());
        } else {
            d.unwrap();
            assert!(recorded
                .refusals
                .values()
                .any(|d| d.message.contains("one handler per node")));
        }
    }
}

#[test]
fn seeded_record_two_emit_one_fails_the_handler_census() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let plan = contract::compile_path(&root.join("apps/web-fixture/feed/app.contract")).unwrap();
    let plan = crate::plan::Plan::new(&plan);
    let mut census = Census::default();
    census.plan(&plan);
    for id in 0..plan.handlers.len() {
        census.record(format!("handler {id}"), "script");
    }
    assert!(census.handler_count(&plan, plan.handlers.len()).is_ok());
    let refusal = census.handler_count(&plan, 1).unwrap_err();
    assert!(
        refusal.contains("1 emitted, 2 recorded, 2 planned"),
        "{refusal}"
    );
    println!("seed refused: {refusal}");
}

#[test]
fn seeded_early_expression_return_loses_a_refusal() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let mut request = options(
        &root.join("apps/web-fixture/refusals"),
        &temp.path().join("site"),
    );
    request.development = true;
    let full = prepare_recorded(&request, &mut Census::default())
        .err()
        .unwrap();
    assert_eq!(full.len(), 4, "{full:?}");
    let mut seeded = Census::default();
    seeded.first_expression_refusal = true;
    let short = prepare_recorded(&request, &mut seeded).err().unwrap();
    assert_eq!(
        short.len(),
        3,
        "early-return seed must lose exactly the later statement: {short:?}"
    );
    assert!(!request.out.exists());
    println!(
        "early-return seed refused: expected 4 refusals, received {}",
        short.len()
    );
}

mod collection_acceptance {
    use crate as exact_static_web;
    include!("../tests/collection.rs");
}

#[test]
#[ignore = "hourly: publication reports the selected site closure"]
fn publication_reports_the_selected_site_closure() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let app = root.join("apps/web-fixture/counter");
    let temp = tempfile::tempdir().unwrap();
    let result = build(&options(&app, &temp.path().join("site")));
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let plan = contract::compile_path(&app.join("app.contract")).unwrap();
    let complete = |closure: &serde_json::Value| {
        plan.nodes.iter().all(|n| {
            n.bindings
                .iter()
                .all(|b| closure.get(format!("binding {}", b.0)).is_some())
                && n.handlers
                    .iter()
                    .all(|h| closure.get(format!("handler {}", h.0)).is_some())
        })
    };
    assert!(complete(&result.result["closure"]), "{}", result.result);
    let mut seeded = result.result["closure"].clone();
    seeded.as_object_mut().unwrap().remove("binding 0");
    assert!(
        !complete(&seeded),
        "an omitted closure entry must fail the same coverage check"
    );
}

#[test]
fn static_required_binding_names_authored_style_and_hints_resource_move() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"BindLabel","app":{"id":"dev.exact.bindlabel","name":"BindLabel"}}"#,
    )
    .unwrap();
    std::fs::write(
        app.join("app.contract"),
        r#"source loadColor() -> string:
  url "https://example.com/color"

component App:
  resource c = loadColor() as shape string else empty()
  view:
    column background-color=c:
      text "Hi"
"#,
    )
    .unwrap();
    let res = crate::build(&options(&app, &temp.path().join("out")));
    assert_eq!(res.exit_code, 1, "{:?}", res.findings);
    let d = res
        .findings
        .iter()
        .find(|d| d.id == "web.static-required")
        .expect("web.static-required finding");
    let actual = d.actual.as_deref().unwrap_or("");
    let source = std::fs::read_to_string(app.join("app.contract")).unwrap();
    let range = d.range.as_ref().unwrap();
    assert_eq!(&source[range.start..range.end], "background-color");
    assert!(
        actual.starts_with("style `background-color` (binding:"),
        "expected authored style label in actual, got: {actual:?}"
    );
    assert!(
        d.fixes.iter().any(|f| f
            .title
            .contains("Move style values out of `app.ts`/resources")),
        "expected resource-to-derive fix hint, got: {:?}",
        d.fixes
    );
}

#[test]
fn dead_length_pruned_component_def_passes_handler_census() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"DeadDef","app":{"id":"dev.exact.deaddef","name":"DeadDef"}}"#,
    )
    .unwrap();
    let build_with = |items_expr: &str, out_name: &str| {
        let source = format!(
            r#"routes nav:
  home "/" render=build
  other "/other" render=build

type Item = {{
  id: string,
  label: string,
}}

fn seedItems() -> Item[] = {items_expr}

component App:
  derive items = seedItems()

  view:
    column:
      text (top(nav).name)
      if items.length > 0:
        for item in items key=item.id:
          ActionCard(label=item.label)
      if items.length > 1:
        for item in items key=item.id:
          ActionCard(label=item.label)

component ActionCard(label: string):
  state picks = 0
  action pick:
    picks = picks + 1
  view:
    column:
      row:
        text label
        text "a"
        text "b"
        text "c"
        text "d"
        text "e"
      row:
        text "f"
        text "g"
        text "h"
        text "i"
        text picks.toString()
        button "Pick" press=pick
"#
        );
        std::fs::write(app.join("app.contract"), &source).unwrap();
        let compiled = contract::compile_path(&app.join("app.contract")).unwrap();
        assert!(
            !compiled.component_defs.is_empty(),
            "test fixture must exercise compiled-once component_defs"
        );
        crate::build(&options(&app, &temp.path().join(out_name)))
    };

    // Every use of compiled-once ActionCard sits inside dead-length branches.
    let dead = build_with("[]", "out-dead");
    assert_eq!(dead.exit_code, 0, "{:?}", dead.findings);
    assert!(dead.findings.is_empty(), "{:?}", dead.findings);

    // When a branch is live, ActionCard and its handler stay included.
    let live = build_with(r#"[Item(id="1", label="Alpha")]"#, "out-live");
    assert_eq!(live.exit_code, 0, "{:?}", live.findings);
    assert!(live.findings.is_empty(), "{:?}", live.findings);
}

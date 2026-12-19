use super::*;
struct Mono;
impl exact_engine_api::StyledPlatform for Mono {
    fn measure(&self, r: &exact_engine_api::Measurement<'_>) -> exact_engine_api::Metrics {
        let len: usize = r.runs.iter().map(|run| run.text.len()).sum();
        let size = r.runs[0].style.font_size;
        exact_engine_api::Metrics::new(len as f32 * size / 2., size, size * 0.8)
    }
}
fn run(source: &str, seed: bool) -> bool {
    let compiled = contract::compile(source).unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.development = true;
    plan.facts.derive_cache.set(true);
    let call = call(&plan, 1, &Scope::default()).unwrap();
    let definitions = plan
        .facts
        .derive_functions
        .borrow()
        .values()
        .cloned()
        .collect::<String>();
    let equal = equality();
    let runtime = if seed {
        assert_eq!(RUNTIME.matches("if(old&&").count(), 1);
        RUNTIME.replace("if(old&&", "if(false&&old&&")
    } else {
        RUNTIME.into()
    };
    let finite = include_str!("finite.js");
    let script=format!("{}{equal}{finite}const $work={{derives:{{}}}};let s0=0;{runtime}{definitions}{call};{call};s0=2;{call};if($work.derives[0]!==2||$work.derives[1]!==1)process.exit(1);",crate::bindings::EQUALITY);
    std::process::Command::new("bun")
        .args(["-e", &script])
        .status()
        .unwrap()
        .success()
}
#[test]
#[ignore = "hourly: derives pull once and equal values cut off their readers"]
fn derives_pull_once_and_equal_values_cut_off_their_readers() {
    let source="component App\n  state n = 0\n  derive parity = n % 2\n  derive label = `${parity}`\n  action change\n    n = n + 2\n  view\n    text label\n";
    assert!(run(source, false));
    assert!(
        !run(source, true),
        "seeded repeated derive work must fail the same count check"
    );
}
#[test]
#[ignore = "hourly: conditional dependencies do not pull an unread trap"]
fn conditional_dependencies_do_not_pull_an_unread_trap() {
    let source="component App\n  state show = false\n  state zero = 0\n  derive unused = zero\n  derive value = show ? 1 / zero : 1\n  view\n    text `${value}`\n";
    let compiled = contract::compile(source).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(
        compiled.clone(),
        1,
        exact_core_engine::HostInputs {
            viewport: exact_engine_api::DEFAULT_VIEWPORT,
            platform: Box::new(Mono),
            column: exact_kernel_style::style::metrics::column(),
        },
    )
    .unwrap();
    assert!(
        exact_engine_api::Engine::open(&mut engine, "/").is_ok(),
        "CoreEngine decides when an unread derive traps"
    );
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let expr = call(&plan, 1, &Scope::default()).unwrap();
    let definitions = plan
        .facts
        .derive_functions
        .borrow()
        .values()
        .cloned()
        .collect::<String>();
    let equal = equality();
    let finite = include_str!("finite.js");
    let script=format!("{}{equal}{finite}let s0=false,s1=0;{RUNTIME}{definitions}if({expr}!==1)process.exit(1);s0=true;let trapped=false;try{{{expr}}}catch{{trapped=true}}if(!trapped)process.exit(1);",crate::bindings::EQUALITY);
    assert!(std::process::Command::new("bun")
        .args(["-e", &script])
        .status()
        .unwrap()
        .success());
}
#[test]
fn unread_root_refusals_keep_the_copied_runners_turn_boundary() {
    let source="component App\n  state zero = 1\n  derive bad = 1 / zero\n  action change\n    zero = 0\n  view\n    button press=change\n      text \"safe\"\n";
    let compiled = contract::compile(source).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(
        compiled.clone(),
        1,
        exact_core_engine::HostInputs {
            viewport: exact_engine_api::DEFAULT_VIEWPORT,
            platform: Box::new(Mono),
            column: exact_kernel_style::style::metrics::column(),
        },
    )
    .unwrap();
    exact_engine_api::Engine::open(&mut engine, "/").unwrap();
    assert!(engine.act_by_name("change", &[]).is_err());
    assert_eq!(engine.slot_by_name("zero").unwrap().as_number(), Some(1.));
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let (_, checks, _) = validation(&plan).unwrap();
    let definitions = plan
        .facts
        .derive_functions
        .borrow()
        .values()
        .cloned()
        .collect::<String>();
    let equal = equality();
    let finite = include_str!("finite.js");
    for (seed, check) in [(false, checks.as_str()), (true, "")] {
        let script=format!("{}{equal}{finite}let s0=1;{RUNTIME}{definitions}{checks}s0=0;let trapped=false;try{{{check}}}catch{{trapped=true;s0=1}}if(!trapped||s0!==1)process.exit(1);",crate::bindings::EQUALITY);
        assert_eq!(
            std::process::Command::new("bun")
                .args(["-e", &script])
                .status()
                .unwrap()
                .success(),
            !seed
        );
    }
}

#[test]
#[ignore = "hourly: cache leaves distinguish signed zero and retain nan"]
fn cache_leaves_distinguish_signed_zero_and_retain_nan() {
    let accepts = |comparison: &str| {
        let script = format!("{comparison}{RUNTIME}if(cacheEqual(-0,0)||cacheEqual([-0],[0])||cacheEqual([[-0]],[[0]])||!cacheEqual(NaN,NaN))process.exit(1);let calls=0;derived(0,'',[NaN],()=>{{calls++;return NaN}});derived(0,'',[NaN],()=>{{calls++;return NaN}});if(calls!==1)process.exit(2);");
        std::process::Command::new("bun")
            .args(["-e", &script])
            .status()
            .unwrap()
            .success()
    };
    assert!(accepts(crate::bindings::EQUALITY));
    assert!(!accepts(
        &crate::bindings::EQUALITY.replace("Object.is(a,b)", "(a===b)")
    ));
}

#[test]
#[ignore = "hourly: field paths and conservative reads keep their outcomes"]
fn field_paths_and_conservative_reads_keep_their_outcomes() {
    let prefix = "type Inner = {\n  value: number,\n}\ntype Box = {\n  inner: Inner,\n  other: number,\n  items: number[],\n}\ncomponent App:\n  state box = Box(inner=Inner(value=1), other=9, items=[3, 4])\n  state selected = true\n  state index = 0\n";
    for (body, expected, calls) in [
        ("box.inner.value", vec![1, 1, 2], 2),
        ("selected ? box.inner.value : box.other", vec![1, 1, 2], 3),
        (
            "match box.items.at(index) { case some(n) => n, case none => 0 }",
            vec![3, 3, 7],
            2,
        ),
        (
            "(match box.items.at(index) { case some(n) => n, case none => 0 }) + box.inner.value",
            vec![4, 4, 9],
            2,
        ),
    ] {
        let compiled = contract::compile(&format!(
            "{prefix}  derive value = {body}\n  view\n    text `${{value}}`\n"
        ))
        .unwrap();
        let mut plan = Plan::new(&compiled);
        plan.facts.development = true;
        plan.facts.derive_cache.set(true);
        let expr = call(&plan, 0, &Scope::default()).unwrap();
        let defs = plan
            .facts
            .derive_functions
            .borrow()
            .values()
            .cloned()
            .collect::<String>();
        let initial = slots(&plan)
            .iter()
            .enumerate()
            .map(|(at, id)| {
                format!(
                    "let s{at}={};",
                    ["[[1],9,[3,4]]", "true", "0"][*id as usize]
                )
            })
            .collect::<String>();
        let script = format!("{}{}{}{initial}const $work={{derives:{{}}}};{RUNTIME}{defs}const values=[{expr}];s0=[[1],10,[3,4]];values.push({expr});s0=[[2],10,[7,4]];values.push({expr});if(JSON.stringify(values)!=={:?}||$work.derives[0]!=={calls})process.exit(1);", crate::bindings::EQUALITY, equality(), include_str!("finite.js"), serde_json::to_string(&expected).unwrap());
        assert!(
            std::process::Command::new("bun")
                .args(["-e", &script])
                .status()
                .unwrap()
                .success(),
            "{body}: {script}"
        );
        if body == "box.inner.value" {
            let seed = script.replace("[s0?.[0]?.[0]]", "[]");
            assert_ne!(script, seed);
            assert!(!std::process::Command::new("bun")
                .args(["-e", &seed])
                .status()
                .unwrap()
                .success());
        }
    }
}

#[test]
fn page_dependencies_and_lengths_leave_the_prefix_lazy() {
    let compiled = contract::compile(
        r#"type Page = { items: string[3], token: string? }
component App:
  resource feed = read(cursor) pages cursor: string next page => page.token limit 3 as shape Page
  derive rows = feed.map(page => page.items).flat()
  derive count = feed.length + rows.length
  view:
    text count.toString()
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let scope = Scope::default();
    let code = plan.derives[1].body;
    let deps = inputs(&plan, code, &scope).unwrap();
    let body = crate::expr::lower(&plan, code, &scope).unwrap();
    let script = format!(
        r#"
const row={{version:{{}},get value(){{throw Error('eager pages')}}}},resources=[row];
const pageView=(r,field)=>({{length:field===-1?2:5,get value(){{throw Error('eager rows')}}}});
const versions=[{}];
if(versions.length!==1||versions[0]!==row.version||({body})!==7)throw Error('page dependencies');
"#,
        deps.join(",")
    );
    let result = std::process::Command::new("bun")
        .args(["-e", &script])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn seeded_callback_read_is_lazy_and_local_to_one_evaluation() {
    let source = r#"component App
  state items = [0, 1, 2, 3]
  state wanted = 2
  derive picked = wanted + 0
  derive found = items.filter(x => x > 0 && x == picked)
  view
    text found.length.toString()
"#;
    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let read = call(&plan, 1, &Scope::default()).unwrap();
    let functions = plan.facts.derive_functions.borrow();
    let body = &functions[&1];
    let check = r#"
function verify(items, wanted, expected, n) {
    s0=items;
    s1=wanted;
    visits=0;
    const values=read();
    if (values.join()!==expected) throw Error('value');
    if (visits!==n) throw Error('reads '+visits+' instead of '+n);
}
verify([],2,'',0);
verify([0,0],3,'',0);
verify([0,1,2,3],2,'2',1);
verify([0,1,2,3],1,'1',1);
verify([0,1,2,3],1,'1',0);
"#;
    let runtime = format!("{}{}{}{RUNTIME}let s0,s1,visits;function d0(){{visits++;return s1;}}const read=()=>{read};",
        crate::bindings::EQUALITY, equality(), include_str!("finite.js"));
    for (fault, code) in [
        ("", body.to_owned()),
        ("reads 3", body.replace("($d0??=d0(''))", "d0('')")),
        ("reads 1", body.replace("let $d0;", "let $d0=d0('');")),
        ("value", format!("let $d0;{}", body.replace("let $d0;", ""))),
    ] {
        let script = format!("{runtime}{code}{check}");
        let output = std::process::Command::new("bun")
            .args(["-e", &script])
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.success(), fault.is_empty(), "{body}\n{error}");
        assert!(error.contains(fault), "{fault}: {error}");
    }
}

#[test]
fn direct_validation_skips_indirect_trapping_root_derives() {
    let source = r#"component App:
  state denom = 1
  derive ratio = 10 / denom
  derive label = ratio == 5 ? "five" : "other"
  action zero:
    denom = 0
  view:
    column:
      button "Zero" press=zero
      text label
"#;
    let compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    let ratio_id = plan
        .derives
        .iter()
        .position(|d| plan.str(d.name) == "ratio")
        .unwrap() as u32;
    let label_id = plan
        .derives
        .iter()
        .position(|d| plan.str(d.name) == "label")
        .unwrap() as u32;
    assert!(
        candidate(&plan, ratio_id),
        "root derive with a direct division trap must remain a validation candidate"
    );
    assert!(
        !candidate(&plan, label_id),
        "root derive that only reads an already-validated settled root derive must not be eagerly re-validated"
    );
}

#[test]
fn release_hoists_literals_and_elides_trivial_forwarder_derives() {
    let source = r#"type Device = { width: number }
component App:
  resource device = exactViewport() as shape Device
  state title = "Instant"
  derive heading = title == "Narrow" ? "N" : "W"
  action update:
    title = device.width < 640 ? "Narrow" : "Wide"
  view:
    column:
      button "Update" press=update
      Badge(label=heading, paths=["M0 0L1 1", "M2 2L3 3"])

component Badge(label: string, paths: string[]):
  view:
    column:
      text label
      for p in paths key=p:
        text p
"#;
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"name":"Forwarders","app":{"id":"test.forwarders","name":"Forwarders"}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    let built = crate::build(&crate::Build {
        app: dir.path().into(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        html.contains("_v=[\"M0 0L1 1\",\"M2 2L3 3\"];"),
        "constant @argument array literal must hoist to a module-level const in release builds"
    );
    assert_eq!(
        html.matches("return derived(").count(),
        1,
        "only the non-trivial root derive (`heading`) should emit a derived() cache; literal and pass-through @argument forwarders must omit derived()"
    );
}

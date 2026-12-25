use super::*;
struct Mono;
impl exact_engine_api::StyledPlatform for Mono {
    fn measure(&self, r: &exact_engine_api::Measurement<'_>) -> exact_engine_api::Metrics {
        let len: usize = r.runs.iter().map(|run| run.text.len()).sum();
        let size = r.runs[0].style.font_size;
        exact_engine_api::Metrics::new(len as f32 * size / 2., size, size * 0.8)
    }
}

fn prelude(plan: &Plan) -> String {
    steady_runtime(plan, false, false).unwrap() + &defined(plan)
}

fn defined(plan: &Plan) -> String {
    let definitions = plan
        .facts
        .derive_functions
        .borrow()
        .values()
        .cloned()
        .collect::<String>();
    format!(
        "{}{}{}{definitions}",
        crate::bindings::EQUALITY,
        equality(),
        include_str!("finite.js")
    )
}

fn execute(script: &str) -> bool {
    std::process::Command::new("bun")
        .args(["-e", script])
        .status()
        .unwrap()
        .success()
}

fn run(source: &str, seed: bool) -> bool {
    let compiled = contract::compile(source).unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.development = true;
    plan.facts.derive_cache.set(true);
    let call = call(&plan, 1, &Scope::default()).unwrap();
    let prelude = prelude(&plan);
    let runtime = if seed {
        assert_eq!(RUNTIME.matches("if(old&&").count(), 1);
        RUNTIME.replace("if(old&&", "if(false&&old&&")
    } else {
        RUNTIME.into()
    };
    let script=format!("{prelude}const $work={{derives:{{}}}};let s0=0;{runtime}{call};{call};s0=2;{call};if($work.derives[0]!==2||$work.derives[1]!==1)process.exit(1);");
    execute(&script)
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
    let prelude = prelude(&plan);
    let script=format!("{prelude}let s0=false,s1=0;{RUNTIME}if({expr}!==1)process.exit(1);s0=true;let trapped=false;try{{{expr}}}catch{{trapped=true}}if(!trapped)process.exit(1);");
    assert!(execute(&script));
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
    let prelude = prelude(&plan);
    for (seed, check) in [(false, checks.as_str()), (true, "")] {
        let script=format!("{prelude}let s0=1;{RUNTIME}{checks}s0=0;let trapped=false;try{{{check}}}catch{{trapped=true;s0=1}}if(!trapped||s0!==1)process.exit(1);");
        assert_eq!(execute(&script), !seed);
    }
}

#[test]
#[ignore = "hourly: cache leaves distinguish signed zero and retain nan"]
fn cache_leaves_distinguish_signed_zero_and_retain_nan() {
    let accepts = |comparison: &str| {
        let script = format!("{comparison}{RUNTIME}if(cacheEqual(-0,0)||cacheEqual([-0],[0])||cacheEqual([[-0]],[[0]])||!cacheEqual(NaN,NaN))process.exit(1);let calls=0;derived(0,'',[NaN],()=>{{calls++;return NaN}});derived(0,'',[NaN],()=>{{calls++;return NaN}});if(calls!==1)process.exit(2);");
        execute(&script)
    };
    assert!(accepts(crate::bindings::EQUALITY));
    assert!(!accepts(
        &crate::bindings::EQUALITY.replace("Object.is(a,b)", "(a===b)")
    ));
}

#[test]
fn a_refused_dependency_leaves_its_caller_uncached() {
    let compiled = contract::compile(
        r#"component App:
  derive clock = performanceNow()
  derive seconds = clock / 1000
  view:
    text seconds.toString()
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    for _ in 0..2 {
        assert_eq!(
            call(&plan, 1, &Scope::default()).unwrap_err(),
            "resource standard function:PerformanceNow"
        );
    }
}

/// A chain in which each part reads the one before it twice costs its length, not two to its length.
#[test]
fn a_pass_works_out_each_derive_and_each_answer_once() {
    let derives: String = (1..12)
        .map(|i| format!("  derive d{i} = [d{}]\n", i - 1))
        .collect();
    let source = format!(
        "component App:\n  state n = \"\"\n  derive d0 = [n]\n{derives}  view:\n    text d11.length.toString()\n"
    );
    let compiled = contract::compile(&source).unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let read = call(&plan, 11, &Scope::default()).unwrap();
    let asked: String = (1..12)
        .map(|i| {
            format!(
                "{i}:()=>{{asks++;return [$current({0}),$current({0})];}},",
                i - 1
            )
        })
        .collect();
    let current = include_str!("current.js").replace("/*asked*/", &format!("0:()=>[s0],{asked}"));
    let check = |runtime: &str| {
        format!(
            r#"{}{runtime}
let value='a',reads=0,asks=0,held=0;
Object.defineProperty(globalThis,'s0',{{get(){{reads++;return value;}}}});
const resources=Array.from({{length:12}},()=>({{enabled:true}}));
function scopeUse(kind,name){{held+=name==='11|';}}
const read=()=>{read}.flat(12).join();
const look=()=>[read(),$current(11),read(),$current(11)].join();
if(steadily(look)!=='a,false,a,false')throw Error('drew '+look());
if(asks!==11)throw Error('asked '+asks);
if(reads!==3)throw Error('read '+reads);
if(held!==2)throw Error('held '+held);
value='bb';
$settled();
if(steadily(look)!=='bb,true,bb,true')throw Error('kept an old value');
try{{steadily(()=>{{throw Error('refused');}});}}catch{{}}
read();value='ccc';
if(read()!=='ccc'||$current(11))throw Error('left a pass open');
"#,
            defined(&plan)
        )
    };
    crate::viewport_list::tests::check_edits(
        &[
            runtime(true, false, false).unwrap(),
            steady_runtime(&plan, true, false).unwrap(),
            current,
        ]
        .concat(),
        check,
        &[
            ("read ", "held.pass===steady", "false"),
            ("held ", "scopeUse('d',name);", ""),
            ("asked ", "row.pass===steady", "false"),
            ("kept an old value", "held.pass===steady", "true"),
            (
                "left a pass open",
                "try{return read();}finally{steady=0;}",
                "const v=read();steady=0;return v;",
            ),
        ],
    );
}

#[test]
fn a_cached_derive_reads_a_visit_draft_once() {
    let source = include_str!("../tests/fixtures/reply-visits.contract")
        .replace("action edit", "derive echo = draft + draft\n  action edit")
        .replace("value=draft", "value=echo");
    let compiled = contract::compile(&source).unwrap();
    let plan = Plan::new(&compiled);
    define(&plan, 0).unwrap();
    assert_eq!(prelude(&plan).matches("routeLocal(").count(), 1);
}

#[test]
fn moving_a_row_preserves_its_field_and_forwarded_argument() {
    let source = "type Row = {\n  id: number,\n  label: string,\n}\ncomponent App:\n  state rows = [Row(id=1, label=\"one\"), Row(id=2, label=\"two\")]\n  view:\n    column:\n      for row in rows key=row.id:\n        Label(value=row.label)\ncomponent Label(value: string):\n  view:\n    Caption(label=value)\ncomponent Caption(label: string):\n  view:\n    text label\n";
    let compiled = contract::compile(source).unwrap();
    let mut plan = Plan::new(&compiled);
    plan.facts.development = true;
    plan.facts.derive_cache.set(true);
    plan.facts.joined.set(true).unwrap();
    plan.facts.indexed.set(true).unwrap();
    let mut scope = Scope::at_arm(&plan, plan.derives[1].owner.unwrap());
    scope.turns = true;
    let expr = call(&plan, 1, &scope).unwrap();
    let script = format!(
        r#"{}{RUNTIME}
const $work={{derives:{{}}}};
function read(k,label,index){{const items=[[1,label]],indices=[index];return {expr};}}
if([read('x','A',0),read('x','A',1),read('x','B',1),read('y','B',1)].join('')!=='AABB')process.exit(1);
if($work.derives[0]!==3||$work.derives[1]!==3)process.exit(1);
"#,
        prelude(&plan)
    );
    assert!(execute(&script));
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
        let prelude = prelude(&plan);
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
        let script = format!("{prelude}{initial}const $work={{derives:{{}}}};{RUNTIME}const values=[{expr}];s0=[[1],10,[3,4]];values.push({expr});s0=[[2],10,[7,4]];values.push({expr});if(JSON.stringify(values)!=={:?}||$work.derives[0]!=={calls})process.exit(1);", serde_json::to_string(&expected).unwrap());
        assert!(execute(&script), "{body}: {script}");
        if body == "box.inner.value" {
            let seed = script.replace("[s0?.[0]?.[0]]", "[]");
            assert_ne!(script, seed);
            assert!(!execute(&seed));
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
    let runtime = format!("{}{}{}{RUNTIME}{}let s0,s1,visits;function d0(){{visits++;return s1;}}const read=()=>{read};",
        crate::bindings::EQUALITY, equality(), include_str!("finite.js"), steady_runtime(&plan, false, false).unwrap());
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
fn only_direct_root_traps_validate_before_the_view() {
    let source = r#"component App:
  state denom = 1
  derive ratio = 10 / denom
  derive label = ratio == 5 ? "five" : "other"
  derive caption = label == "five" ? "small" : "large"
  derive inverse = 1 / (ratio - 5)
  action halve:
    denom = 2
  view:
    column:
      button "Halve" press=halve
      text caption
"#;
    let mut compiled = contract::compile(source).unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let (_, checks, _) = validation(&plan).unwrap();
    assert_eq!(checks, "d0('');d3('');");
    assert_eq!(route_validators(&plan), [0, 3]);
    let script = format!(
        r#"{}{RUNTIME}
let s0=1;
{checks}
s0=2;
try {{
    {checks}
    throw Error("accepted division by zero");
}} catch (error) {{
    if (!error.message.includes("inverse")) throw error;
}}"#,
        prelude(&plan)
    );
    assert!(execute(&script));

    // If ratio runs at its use, label becomes the first settled reader.
    compiled.derives[0].unsettled = true;
    assert_eq!(route_validators(&Plan::new(&compiled)), [1, 3]);
}

#[test]
fn range_validation_indexes_only_the_root_that_builds_the_range() {
    let compiled = contract::compile(
        r#"component App:
  state count = 1
  derive rows = range(count)
  derive empty = rows.length == 0
  action edit:
    count = -1
  view:
    button (empty ? "Empty" : "Edit") press=edit
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let (lookup, checks, _) = validation(&plan).unwrap();
    assert_eq!(checks, "validateRanges();");
    assert!(lookup.contains(":d0"), "{lookup}");
    assert!(!lookup.contains(":d1"), "{lookup}");
}

#[test]
fn numeric_fields_and_list_items_still_check_their_own_finiteness() {
    let compiled = contract::compile(
        r#"type Quote = { price: number }
component App:
  state denom = 1
  derive quote = Quote(price=10 / denom)
  derive price = quote.price
  derive prices = [10 / denom]
  derive firstPrice = first(prices)
  derive lastPrice = prices.at(-1)
  derive count = prices.length
  action zero:
    denom = 0
  view:
    button "Zero" press=zero
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    assert!(validates(&plan, 1));
    assert!(validates(&plan, 3));
    assert!(validates(&plan, 4));
    assert!(!validates(&plan, 5));
}

#[test]
fn seeded_release_forwarders_keep_independent_refusals() {
    let mut compiled = contract::compile(
        r#"component App:
  state n = 1
  derive ratio = 10 / n
  derive firstRead = ratio
  derive secondRead = firstRead
  derive inverse = 1 / (secondRead - 5)
  derive directly = n
  action advance:
    n = n + 1
  view:
    button `${secondRead}` press=advance
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    let (_, checks, _) = validation(&plan).unwrap();
    assert_eq!(checks, "d0('');d3('');");
    assert_eq!(call(&plan, 4, &Scope::default()).unwrap(), "s0");
    assert_eq!(call(&plan, 2, &Scope::default()).unwrap(), "d0('')");
    assert!(!prelude(&plan).contains("function d1("));
    assert!(execute(&format!(
        r#"{}{RUNTIME}
let s0=1;
{checks}
for(const [n,name] of [[0,"ratio"],[2,"inverse"]]){{
    s0=n;
    try {{ {checks} throw Error("accepted"); }}
    catch(error) {{ if(!error.message.includes(name)) throw error; }}
}}"#,
        prelude(&plan)
    )));
    compiled.derives[0].unsettled = true;
    let plan = Plan::new(&compiled);
    plan.facts.derive_cache.set(true);
    assert_eq!(call(&plan, 1, &Scope::default()).unwrap(), "d1('')");
}

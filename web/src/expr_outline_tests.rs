//! The functions of a page's script: which code calls one, and that a page shows the same.

use crate::component_factories::component_dom;
use crate::expr_tests::{build, engine};
use crate::plan::Plan;
use exact_plan::Opcode;

/// Publish `source` with `files` beside it, and return the directory and the page.
fn site(source: &str, files: &[(&str, &str)]) -> Result<(tempfile::TempDir, String), String> {
    let (dir, mut request) = crate::regressions_tests::fixture(source);
    request.development = false;
    for (name, text) in files {
        let path = request.app.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let result = crate::build(&request);
    if result.exit_code != 0 {
        return Err(format!("{:?}", result.findings));
    }
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    Ok((dir, html))
}

/// The plan that a web build of `source` prints.
fn web(source: &str) -> exact_plan::Plan {
    let (dir, request) = crate::regressions_tests::fixture(source);
    let entry = request.app.join("app.contract");
    let plan = contract::compile_path_mapped_with_omissions(&entry, false);
    drop(dir);
    plan.unwrap().0
}

/// Each derive of `source` as script, and the functions that they call.
fn derives(source: &str) -> (Vec<String>, String) {
    let compiled = web(source);
    let plan = Plan::new(&compiled);
    let scope = super::Scope {
        functions: true,
        ..Default::default()
    };
    let derives = (compiled.derives.iter())
        .map(|row| super::lower(&plan, row.body, &scope).unwrap())
        .collect();
    let helpers = plan.facts.expr_helpers.get();
    (derives, helpers.script(&plan, false, false).unwrap())
}

/// The script draws what the engine shows for each id.
#[track_caller]
fn same(source: &str, ids: &[&str]) -> String {
    let ids: Vec<_> = ids.iter().map(|id| id.to_string()).collect();
    let shown = engine(source, &ids);
    let want: Vec<_> = ids.iter().map(|id| &shown[id]).collect();
    let html = build(source).unwrap();
    let checks = format!(
        "const want = {}; const shown = walk(root).slice(0, want.length);
if (JSON.stringify(shown) !== JSON.stringify(want)) throw Error(JSON.stringify(shown));",
        serde_json::to_string(&want).unwrap()
    );
    component_dom::run(&component_dom::extract_scripts(&html), &checks);
    html
}

#[test]
fn a_script_holds_each_fn_once_and_shows_what_the_engine_shows() {
    let source = r#"type Pair = { label: string, score: number }
fn clampScore(n: number) -> number = n < 0 ? 0 : n > 100 ? 100 : n
fn describe(prefix: string, raw: number) -> Pair = Pair(label=prefix + ":" + clampScore(raw).toString(), score=clampScore(raw) * 2)
fn maybeName(opt: option<string>) -> string = match opt { case some(v) => v.trim() + " " + v.length.toString(), case none => "empty" }
component App:
  state a = 120
  state b = -5
  state note: option<string> = some("  hi  ")
  derive p1 = describe("one", a)
  derive p2 = describe("two", b)
  derive p3 = describe("three", a + b)
  action bump:
    a = clampScore(a - 50)
    b = clampScore(b + 25)
    note = none
  view:
    column:
      text `${p1.label} ${p1.score}` testId="one"
      text `${p2.label} ${p2.score}` testId="two"
      text `${p3.label} ${p3.score}` testId="three"
      text maybeName(note) testId="note"
      if a > 0:
        text maybeName(p1.label == "one:0" ? none : some(p2.label)) testId="label"
      button "Bump" press=bump
"#;
    let html = same(source, &["one", "two", "three", "note", "label"]);
    for id in 0..3 {
        let count = |text: &str| {
            let ordered = text.replace("$fn", "$fno");
            html.matches(text).count() + html.matches(&ordered).count()
        };
        assert_eq!(count(&format!("const $fn{id}=")), 1, "{html}");
        assert!(count(&format!("$fn{id}(")) > 1, "{html}");
    }
    component_dom::run(
        &component_dom::extract_scripts(&html),
        r#"
buttons(root)[0].onclick(ev());
const shown = walk(root).join('|');
if (shown !== 'one:70 140|two:20 40|three:90 180|empty|two:20 6|Bump') throw Error(shown);
"#,
    );
}

#[test]
fn a_branch_that_ends_inside_the_code_of_a_fn_keeps_that_code() {
    // The second arm and what follows both arms are the operations of `tail`.
    let source = r#"fn tail(s: string) -> string = s + " and the first part" + " and the last part"
component App:
  state c = true
  state p = "p"
  state q = "q"
  derive joined = (c ? p : q) + " and the first part" + " and the last part"
  derive called = tail(p) + tail(q)
  action flip:
    c = !c
  view:
    column:
      text joined testId="joined"
      text called testId="called"
      if c:
        text "flipped"
      button "Flip" press=flip
"#;
    let (derives, functions) = derives(source);
    assert!(!derives[0].contains("$fn"), "{derives:?}");
    assert_eq!(derives[1].matches("$fn0(").count(), 2, "{derives:?}");
    assert_eq!(functions.matches("$fn").count(), 1, "{functions}");
    let html = same(source, &["joined", "called"]);
    assert!(html.contains(">p and the first part and the last part<"));
}

#[test]
fn a_function_never_calls_itself_through_a_more_general_one() {
    let source = r#"fn one(a: string) -> string = a + ", then the same word again: " + a + "."
fn two(a: string, b: string) -> string = a + ", then the same word again: " + b + "."
fn swapped(a: string, b: string) -> string = b + ", then the same word again: " + a + "."
component App:
  state x = "x"
  state y = "y"
  action change:
    x = x + "1"
    y = y + "2"
  view:
    column:
      text one(x) + one(y) testId="one"
      text two(x, y) + two(y, x) testId="two"
      text swapped(x, y) + swapped(y, x) testId="swapped"
      text two(x, x) + swapped(y, y) testId="same"
      if x != "x":
        text "changed"
      button "Change" press=change
"#;
    let html = same(source, &["one", "two", "swapped", "same"]);
    for (at, _) in html.match_indices("const $fn") {
        let definition = html[at..].split(';').next().unwrap();
        let (name, body) = definition[6..].split_once('=').unwrap();
        assert!(!body.contains(&format!("{name}(")), "{definition}");
    }
}

#[test]
fn a_function_keeps_an_option_inside_an_option() {
    let source = r#"type Row = { note: option<string> }
fn told(row: option<Row>) -> string = match row { case some(r) => match r.note { case some(n) => "note " + n, case none => "a row without a note" }, case none => "no row" }
fn inner(o: option<string>) -> option<string> = match o { case some(v) => v.length > 3 ? some(v + v) : none, case none => some("nothing") }
component App:
  state long: option<string> = some("four")
  state short: option<string> = some("one")
  state gone: option<string> = none
  action change:
    gone = some("later")
    short = none
    long = some("fours")
  view:
    column:
      text told(some(Row(note=long))) + told(some(Row(note=gone))) + told(none) testId="rows"
      text (inner(long) ?? "none") + (inner(short) ?? "none") + (inner(gone) ?? "none") testId="inner"
      if gone == none:
        text "nothing"
      button "Change" press=change
"#;
    same(source, &["rows", "inner"]);
}

#[test]
fn a_fn_called_in_an_action_refuses_at_its_place() {
    let source = r#"fn grown(s: string) -> string = s + s + s + s + s + s + s + s + "/"
component App:
  state seen = 0
  state out = "-"
  action fill:
    seen = seen + 1
    out = grown(out) + grown(out + "b")
  view:
    column:
      text seen.toString()
      if seen > 1:
        text "more"
      button "Fill" press=fill
"#;
    let compiled = web(source);
    let plan = Plan::new(&compiled);
    let mut scope = super::Scope {
        functions: true,
        ..Default::default()
    };
    scope.turns = true;
    let js = super::lower(&plan, compiled.actions[0].body, &scope).unwrap();
    let first = js.find("$fno0(").unwrap_or_else(|| panic!("{js}"));
    let second = first + 1 + js[first + 1..].find("$fno0(").unwrap();
    assert!(second < js.find("write(").unwrap(), "{js}");
    let (_dir, html) = site(source, &[]).unwrap();
    component_dom::run(
        &component_dom::extract_scripts(&html),
        r#"
const seen = [];
for (let i = 0; i < 9; i++) {
  buttons(root)[0].onclick(ev());
  seen.push(walk(root)[0]);
}
if (seen.join() !== '1,2,3,4,5,6,6,6,6') throw Error(seen.join());
"#,
    );
}

#[test]
fn a_native_plan_and_a_development_page_name_no_function() {
    let source = r#"fn kind(place: string) -> string = place == "list" ? "list" : place == "item" ? "listitem" : "group"
component App:
  state place = "list"
  view:
    column role=kind(place):
      text kind(place + "s")
"#;
    let (dir, request) = crate::regressions_tests::fixture(source);
    let entry = request.app.join("app.contract");
    for target in ["ios", "macos", "linux", "android"] {
        let Ok(contract::PortCompiled::Ordinary(plan, _)) =
            contract::compile_path_ported_for_target(&entry, target)
        else {
            panic!("{target} refuses the app");
        };
        assert!(plan.outlines.0.is_empty(), "{target}");
    }
    let web = web(source);
    assert_eq!(web.outlines.0.len(), 1);
    let wire = exact_plan::Plan::decode(&web.encode()).unwrap();
    assert!(wire.outlines.0.is_empty() && wire == web);
    // The names of the source are those of its code, which a function would move.
    assert_eq!(crate::build(&request).exit_code, 0);
    let page = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(!page.contains("$fn"), "{page}");
    drop(dir);
}

#[test]
fn a_script_cannot_leave_out_the_functions_it_calls() {
    let helpers = super::Helpers::default().with_function(3, true);
    assert!(helpers.definitions(false, false).is_err());
    assert!(super::Helpers::default().definitions(false, false).is_ok());
}

#[test]
fn a_fn_keeps_the_callers_values_in_a_numeric_style() {
    let source = r#"fn pickOr(index: number, fallback: number) -> number = index >= 0 ? index : fallback
component App:
  state show = true
  state current = "20"
  action toggle:
    show = !show
  view:
    column:
      button "Toggle" press=toggle
      if show:
        RangeSlider(stops=["0", "10", "20", "30"], selected=current)
component RangeSlider:
  props:
    stops: string[]
    selected: string
  derive last = max(1, stops.length - 1)
  derive low = pickOr(stops.indexOf(selected), 0)
  view:
    view position="relative" width=100 height=16:
      view position="absolute" left=`${low * 100 / last}%` width=10 height=pickOr(last, low)
"#;
    site(source, &[]).unwrap();
}

#[test]
fn the_ids_and_pictures_that_a_fn_makes_stay_published_names() {
    let source = r#"type Partner = { name: string, logo: string }
fn drawerId(key: string) -> string = `nav-drawer-${key}`
fn partners() -> Partner[] = [Partner(name="Acme", logo="assets/acme.svg")]
component App:
  view:
    column:
      for k in ["search", "lists"] key=k:
        button "Open" popovertarget=drawerId(k)
      for k in ["search", "lists"] key=k:
        if k == "lists":
          column id=drawerId("lists") popover="auto":
            text "Lists"
        else:
          column id=drawerId(k) popover="auto":
            text "Other"
      for p in partners() key=p.name:
        image p.logo width=16 height=16 alt=""
"#;
    let (dir, mut request) = crate::regressions_tests::fixture(source);
    request.development = false;
    std::fs::create_dir(request.app.join("assets")).unwrap();
    std::fs::write(
        request.app.join("assets/acme.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"></svg>"#,
    )
    .unwrap();
    std::fs::write(
        request.app.join("app.json"),
        r#"{"name":"FnIds","app":{"id":"test.fnids","name":"FnIds"},"web_mounted_references":true}"#,
    )
    .unwrap();
    let result = crate::build(&request);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = std::fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(html.contains("id=\"nav-drawer-lists\""), "{html}");
    assert!(!html.contains("id=\"nav-drawer-lists@"), "{html}");
    assert!(html.contains("assets/acme."), "{html}");
    assert!(!html.contains("src=\"/assets/acme.svg\""), "{html}");
    drop(dir);
}

#[test]
fn a_reference_finds_the_row_ids_that_a_fn_makes() {
    let source = r#"type Row = {
  id: number,
  name: string,
}
fn rowId(id: number) -> string = `the-row-with-the-number-${id}`
fn sameId(id: number) -> string = "the-row-with-the-number-" + id.toString()
fn otherId(id: number) -> string = `another-row-with-the-number-${id}`
component App:
  state xs = [Row(id=1, name="a"), Row(id=2, name="b")]
  action add:
    xs = xs.concat([Row(id=xs.length + 1, name="n")])
  view:
    column:
      button "Add" press=add
      for r in xs key=`${r.id}`:
        view aria-labelledby=rowId(r.id):
          text r.name id=rowId(r.id)
"#;
    let (_dir, html) = site(source, &[]).unwrap();
    for row in ["the-row-with-the-number-1", "the-row-with-the-number-2"] {
        assert!(html.contains(&format!("id=\"{row}\"")), "{row}: {html}");
        let reference = format!("aria-labelledby=\"{row}\"");
        assert!(html.contains(&reference), "{row}: {html}");
    }
    let missing = source.replace("aria-labelledby=rowId", "aria-labelledby=otherId");
    assert!(
        site(&missing, &[]).is_err(),
        "no row has an id from otherId"
    );
}

#[test]
fn text_that_a_fn_translates_follows_the_language() {
    let source = r#"fn label(key: string) -> string = key == "a" ? t("one") : t("two")
fn plain(key: string) -> string = key == "a" ? `the first of them, ${key}` : "the second of them"
component App:
  state key = "a"
  derive shown = label(key)
  action flip:
    key = key == "a" ? "b" : "a"
  view:
    column:
      text shown
      text plain(key)
      text plain(key + key)
      if key == "a":
        text label("b")
      button "Flip" press=flip
"#;
    let strings = [
        ("strings/en.json", r#"{"one":"One","two":"Two"}"#),
        ("strings/fr.json", r#"{"one":"Un","two":"Deux"}"#),
    ];
    let (dir, html) = site(source, &strings).unwrap();
    assert!(html.contains(">One<") && html.contains(">Two<"));
    let script = html.rsplit("<script>").next().unwrap();
    assert_eq!(
        script.matches("const $fn").count(),
        1,
        "only a fn of its arguments alone is a function: {script}"
    );
    let plan = contract::compile_path(&dir.path().join("app/app.contract")).unwrap();
    let mut rows = plan.derives.iter();
    let shown = rows.find(|row| plan.str(row.name) == "shown").unwrap();
    let slots = exact_plan::bytecode::instructions(plan.code(shown.body))
        .map(|op| op.unwrap())
        .filter(|op| op.op == Opcode::LoadSlot)
        .map(|op| op.args[0])
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        slots.len(),
        2,
        "the text depends on its key and the language"
    );
}

#[test]
fn a_fn_that_reads_the_address_leaves_its_read_in_the_page() {
    for (body, read) in [
        (
            r#"e.fragment == "" ? "none" : `at ${e.fragment}`"#,
            "location.hash",
        ),
        (
            r#"searchParam(e, "q") == "" ? "none" : `for ${searchParam(e, "q")}`"#,
            "location.search",
        ),
    ] {
        for (ty, arg, entry) in [
            ("Entry", "top(nav)", "e"),
            ("Held", "Held(entry=top(nav))", "e.entry"),
        ] {
            let body = body
                .replace("e.fragment", &format!("{entry}.fragment"))
                .replace("(e,", &format!("({entry},"));
            let source = format!(
                r#"type Held = {{ entry: Entry }}
fn told(e: {ty}) -> string = {body}
routes nav:
  home "/" render=build
  notfound render=build
component App:
  view:
    column:
      text told({arg})
      text told({arg}) + "!"
"#
            );
            let (_dir, html) = site(&source, &[]).unwrap();
            assert!(html.contains(">none<"), "{html}");
            assert!(html.contains(read), "{ty}: the page never reads {read}");
        }
    }
}

#[test]
fn a_fn_cannot_hide_a_failure_message_from_the_web_refusal() {
    let source = r#"type Profile = { subject: string }
fn why(f: Failure) -> string = `${f.code}: ${f.message}`
source me() -> Profile:
  origin serving
  url "/api/me"
component App:
  resource p = me() as shape Profile else empty(subject="")
  view:
    column:
      match failure(p):
        some(f):
          text why(f)
          text why(f) + "!"
        none:
          text p.subject
"#;
    let refused = site(source, &[]).unwrap_err();
    assert!(refused.contains("host-specific"), "{refused}");
    let code = source.replace(": ${f.message}", "");
    assert!(site(&code, &[]).is_ok());
}

#[test]
fn a_page_of_plain_text_runs_a_fn_in_text_and_in_an_action() {
    let source = r#"fn greet(name: string) -> string = name == "" ? "Hello" : `Hello, ${name}! ${name}`
fn next(n: number) -> number = n > 1 ? 0 : n + 1
component App:
  state name = ""
  state n = 0
  action set(to: string):
    name = to
    n = next(n)
  view:
    column:
      text greet(name)
      text `${n} ${next(n)}`
      button "Ann" press=set("Ann")
"#;
    let (_dir, html) = site(source, &[]).unwrap();
    assert!(html.contains(">Hello<") && html.contains(">0 1<"), "{html}");
    let script = html.rsplit("<script>").next().unwrap();
    let script = script.split("</script>").next().unwrap();
    let check = format!(
        r#"const nodes = {{}};
const querySelector = q => nodes[q] ??= {{ firstChild: {{ data: '' }} }};
globalThis.document = {{ currentScript: {{ parentElement: {{ querySelector }} }} }};
{script}
const button = Object.values(nodes).find(node => node.onclick);
const texts = Object.values(nodes).filter(node => node !== button);
const shown = [];
for (let i = 0; i < 3; i++) {{
  button.onclick({{ stopPropagation() {{}} }});
  shown.push(texts.map(node => node.firstChild.data).join('|'));
}}
const want = ['Hello, Ann! Ann|1 2', 'Hello, Ann! Ann|2 0', 'Hello, Ann! Ann|0 1'];
if (shown.join() !== want.join()) throw Error(shown.join());"#
    );
    let status = std::process::Command::new("node")
        .args(["-e", &check])
        .status();
    assert!(status.unwrap().success());
}

#[test]
fn a_fn_called_in_a_callback_keeps_the_callers_names_apart() {
    let source = r#"fn tri(v: number) -> string = [1, 2].map(q => `${q}:${v}`).join(",")
component App:
  state out = "-"
  action go(v: number):
    let a = [v, v + 1].map((x, i) => x + i)
    let b = a.map((x, i) => tri(x * 2 + i))
    out = b.join("|") + tri(0)
  view:
    column:
      button "Go" press=go(3)
      text out
      if out != "":
        text "shown"
"#;
    let (_dir, html) = site(source, &[]).unwrap();
    assert!(html.contains("$fn"), "{html}");
    component_dom::run(
        &component_dom::extract_scripts(&html),
        r#"
buttons(root)[0].onclick(ev());
const shown = walk(root);
if (!shown.includes('1:6,2:6|1:11,2:111:0,2:0')) throw Error(JSON.stringify(shown));
"#,
    );
}

#[test]
fn a_built_value_may_call_many_fns() {
    let source = r#"fn a(i: number) -> number = i % 2 == 0 ? i * 2 + 1 : i * 3 + 2
fn b(i: number) -> number = i % 3 == 0 ? i * 2 + 1 : i * 3 + 2
component App:
  state n = 20000
  derive total = sum(range(n).map(i => a(i) + b(i) + a(i + 1) + b(i + 1)))
  action more:
    n = n + 1
  view:
    column:
      text `total ${total}`
      button "More" press=more
"#;
    let part = |i: u64, by: u64| if i % by == 0 { i * 2 + 1 } else { i * 3 + 2 };
    let row = |i: u64| part(i, 2) + part(i, 3);
    let want: u64 = (0..20000).map(|i| row(i) + row(i + 1)).sum();
    let (_dir, html) = site(source, &[]).unwrap();
    assert!(html.contains("$fn"));
    assert!(html.contains(&format!(">total {want}<")), "no first value");
}

#[test]
fn a_page_keeps_the_data_fields_that_only_a_function_reads() {
    let source = r#"type Dish = { id: string, name: string }
type Faq = { q: string, a: string }
type Store = { menu: Dish[], faqs: Faq[], title: string }
data store: Store from "./store.json"
fn answer(i: number) -> string = store.faqs.at(i)?.a ?? "no answer to that question"
routes nav:
  order "/" render=build
  other "/other" render=build
  notfound render=build
component App:
  state i = 0
  action follow(url: string):
    nav = go(nav, url)
  action more:
    i = i + 1
  derive current = top(nav)
  derive shown = answer(i) + answer(i + 1)
  view:
    view navigationKey=`${current.id}` navigate=follow:
      if current.name == "order":
        column:
          text store.title
          text shown
          button "More" press=more
          link href=path("other"):
            text "Other"
      elif current.name == "other":
        text store.menu.map(m => m.name).join(",")
      else:
        text "404"
"#;
    let rows = |row: &dyn Fn(usize) -> String| (0..24).map(row).collect::<Vec<_>>().join(",");
    let menu =
        rows(&|i| format!(r#"{{"id":"m{i}","name":"Wood-Fired Dish {i} with Fresh Herbs"}}"#));
    let faqs = rows(&|i| format!(r#"{{"q":"Question {i}","a":"The kitchen's answer {i}"}}"#));
    let data = format!(r#"{{"menu":[{menu}],"faqs":[{faqs}],"title":"Kitchen"}}"#);
    let (dir, _) = site(source, &[("store.json", &data)]).unwrap();
    let regions = std::fs::read_dir(dir.path().join("site/regions")).unwrap();
    let mut scripts = regions.map(|entry| std::fs::read_to_string(entry.unwrap().path()).unwrap());
    assert!(
        scripts.any(|js| js.contains("answer 2") && !js.contains("Wood-Fired")),
        "a later press reads this answer, and no reader needs the menu"
    );
}

#[test]
fn fragment_link_follows_the_fn_that_makes_the_address() {
    let compiled = contract::compile(
        r##"fn anchored(k: string, n: number) -> string = n > 2 ? `/item#${k}-${n}` : "/item"
fn joined(end: string, n: number) -> string = n > 2 ? `/item${end}` : "/item"
fn nested(n: number) -> string = joined("#end", n)
component App:
  state n = 1
  derive own = anchored("a", n)
  derive argument = joined("#end", n)
  derive inner = nested(n)
  derive plain = joined("/end", n)
  view:
    text `${own} ${argument} ${inner} ${plain}`
"##,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    for (name, fragment) in [
        ("own", true),
        ("argument", true),
        ("inner", true),
        ("plain", false),
    ] {
        let row = plan.derives.iter().find(|row| plan.str(row.name) == name);
        assert_eq!(
            crate::routes::fragment_link(&plan, row.unwrap().body),
            fragment,
            "{name}"
        );
    }
}

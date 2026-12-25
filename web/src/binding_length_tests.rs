use super::*;
use crate::regressions_tests::{fixture, refused};

#[test]
fn a_press_mounts_a_percentage_width_from_static_data() {
    use crate::component_factories::component_dom;

    let source = r#"type Item = { size: string }
data item: Item from "./sample.json"
component App:
  state opened = false
  action show:
    opened = true
  view:
    column:
      button("Open", press=show)
      if opened:
        row(width=100):
          column(width=item.size, height=8)
        text(item.size)
"#;
    let (_temp, mut request) = fixture(source);
    request.development = false;
    let data = request.app.join("sample.json");
    std::fs::write(&data, r#"{"size":"oops"}"#).unwrap();
    let range = refused(&request, "Width").range.unwrap();
    assert_eq!(&source[range.start..range.end], "width");

    std::fs::write(&data, r#"{"size":"77%"}"#).unwrap();
    let site = crate::prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    component_dom::run(
        &component_dom::extract_scripts(html),
        r#"
if (walk(root).includes('77%')) throw Error('label visible before Open');
buttons(root)[0].onclick(ev());
if (!walk(root).includes('77%')) throw Error('Open did not reveal the label');
const bar = root.firstElementChild.children[1].firstElementChild;
if (!bar.getAttribute('style').includes('width:77%;')) throw Error('lost the percentage');
"#,
    );
}

#[test]
fn a_live_record_cannot_supply_an_unbounded_string_as_a_width() {
    let app = r#"type Item = { percent: number, size: string, label: string? }
type Reply = { item: Item, rows: Item[] }
source load() -> Reply:
  url "https://example.com/items"
component App:
  resource reply = load() as shape Reply
  derive item = reply.item
  state opened = false
  action show:
    opened = true
  view:
    column:
      button("Open", press=show)
      if opened:
"#;
    for view in [
        "column(width=reply.item.size)",
        "column(width=item.size)",
        r#"column(width=(item.label ?? "0%"))"#,
        "for row in reply.rows key=row.size:\n          column(width=row.size)",
        r#"svg:
          defs:
            pattern id="tile" width=item.size height=10 patternUnits="userSpaceOnUse":
              rect width=5 height=5"#,
    ] {
        let source = format!("{app}        {view}\n");
        let (_temp, request) = fixture(&source);
        let range = refused(&request, "needs finite constant alternatives")
            .range
            .unwrap();
        assert_eq!(&source[range.start..range.end], "width", "{view}");
    }

    let (_temp, request) = fixture(&format!(
        "{app}        column(width=`${{item.percent}}%`, height=item.percent)\n"
    ));
    crate::prepare(&request).unwrap();
}

#[test]
fn computed_rows_keep_the_field_type_at_live_lengths() {
    let app = r#"type Item = { id: number, size: string }
type Group = { id: number, rows: Item[] }
component App:
  state items = [Item(id=1, size="50%")]
  state groups = [Group(id=1, rows=[])]
  state shown = false
  action reveal:
    groups = [Group(id=1, rows=items)]
    items = [Item(id=2, size="75%")]
    shown = true
  view:
    column:
      button "Reveal" press=reveal
      if shown:
"#;
    let check = |view: &str| {
        let source = format!("{app}        {}\n", view.replace('\n', "\n        "));
        let numeric = source
            .replace("size: string", "size: number")
            .replace("\"50%\"", "50")
            .replace("\"75%\"", "75")
            .replace("\"0%\"", "0");
        let (_temp, request) = fixture(&numeric);
        let site = crate::prepare(&request).unwrap_or_else(|e| panic!("{view}: {e:?}"));
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(!html.contains("reportError("), "{view}");
        let (_temp, request) = fixture(&source);
        let range = refused(&request, "replace the unbounded result with literal arms")
            .range
            .unwrap();
        assert_eq!(&source[range.start..range.end], "width", "{view}");
    };
    check("for group in groups key=group.id:\n  for row in group.rows key=row.id:\n    column width=row.size");
    check(r#"column width=(first(items.map(row => row.size)) ?? "0%")"#);
    check(r#"column width=`${(first(items)?.size ?? "0%").toString()}px`"#);
    check(
        r#"for row in items.slice(0, 1) key=row.id:
  svg:
    defs:
      pattern id="tile" width=row.size height=10 patternUnits="userSpaceOnUse":
        rect width=5 height=5"#,
    );
    for list in [
        "items.filter(i => i.id > 0)",
        "items.map(i => i)",
        "items.map(i => Item(id=i.id, size=i.size))",
        "items.slice(0, 1)",
        "(shown ? items : [])",
    ] {
        check(&format!(
            "for row in {list} key=row.id:\n  column width=row.size"
        ));
    }
    for item in ["first(items)", "items.at(0)", "items.find(i => i.id > 0)"] {
        check(&format!(r#"column width=({item}?.size ?? "0%")"#));
        check(&format!(
            "match {item}:\n  some(row):\n    column width=row.size\n  none:\n    text \"Empty\""
        ));
        check(&format!(
            r#"column width=(match {item} {{ case some(row) => row.size, case none => "0%" }})"#
        ));
    }
}

#[test]
fn empty_selections_leave_only_the_literal_width() {
    let app = r#"type Item = { size: string }
component App:
  state items = [Item(size="50%")]
  state shown = false
  action reveal:
    items = [Item(size="75%")]
    shown = true
  view:
    column:
      button "Reveal" press=reveal
      text "Visible" width=(shown ? (first(LIST)?.size ?? "75%") : "50%")
"#;
    for list in [
        "shown ? [] : items",
        "!shown ? items : []",
        "items.slice(items.length, items.length)",
        "items.slice(2, 1).map(item => item)",
        "items.slice(0, 0)",
        "items.filter(i => false)",
    ] {
        let (_temp, request) = fixture(&app.replace("LIST", list));
        crate::prepare(&request).unwrap_or_else(|e| panic!("{list}: {e:?}"));
    }
    for list in [
        "shown ? items : []",
        "!shown ? [] : items",
        "items.slice(0, 0).concat(items)",
        "items.slice(-1, 2)",
        "items.slice(0, 1)",
        "items.filter(i => true)",
    ] {
        let (_temp, request) = fixture(&app.replace("LIST", list));
        refused(&request, "replace the unbounded result with literal arms");
    }
}

fn check_width_under_view_condition(view: &str, value: &str) {
    let app = r#"type Item = { size: string, id: number }
type Group = { rows: Item[], id: number }
component App:
  state items = [Item(size="50%", id=1)]
  state groups = [Group(rows=[Item(size="50%", id=2)], id=1)]
  state shown = false
  action reveal:
    items = [Item(size="75%", id=2)]
    groups = [Group(rows=[Item(size="75%", id=2)], id=2)]
    shown = true
  view:
    column:
      button "Reveal" press=reveal
      if shown:
"#;
    let source = format!("{app}        {view} width={value}\n");
    let fixed = format!("{app}        {view} width=({value} == \"75%\" ? \"75%\" : \"0%\")\n");
    for development in [false, true] {
        let (_temp, mut request) = fixture(&source);
        request.development = development;
        let range = refused(&request, "replace the unbounded result with literal arms")
            .range
            .unwrap();
        assert_eq!(&source[range.start..range.end], "width");

        let (_temp, mut request) = fixture(&fixed);
        request.development = development;
        let result = crate::build_unmeasured(&request);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    }
}

#[test]
fn reject_string_row_width_even_when_the_enclosing_view_guarantees_no_rows() {
    check_width_under_view_condition(
        r#"for row in (shown ? [] : items) key=row.id:
          text "Visible""#,
        "row.size",
    );
}

#[test]
fn reject_string_width_from_first_even_when_the_enclosing_view_guarantees_none() {
    check_width_under_view_condition(
        r#"text "Visible""#,
        r#"(first((shown ? [] : items))?.size ?? "0%")"#,
    );
}

#[test]
fn numeric_widths_keep_their_printed_calls_without_error_reporting() {
    let app = r#"type Item = { size: string }
component App:
  state item = Item(size="50")
  state values = [10]
  action reveal:
    item = Item(size="75")
    values = [10, 20]
  view:
    column:
      button "Reveal" press=reveal
      text "Index" width=(values.map((v, i) => i).at(1) ?? 0)
      text "Parsed" width=(parseNumber(item.size) ?? 0)
      text "Choice" width=(item.size.toString() == "75" ? 75 : 50)
"#;
    let (_temp, request) = fixture(app);
    let site = crate::prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    assert!(!html.contains("reportError("));
    assert!(html.contains("String(s0[0])"));
}

fn prepare_untracked_size(request: &crate::Build) -> crate::Prepared {
    // Seed a field whose type the length printer does not track.
    let entry = request.app.join("app.contract").canonicalize().unwrap();
    let mut compiled = contract::compile_path_mapped_with_omissions(&entry, false).unwrap();
    let plan = &mut compiled.0;
    let field = plan
        .fields
        .iter()
        .position(|field| plan.str(field.name) == "size")
        .unwrap();
    let shown = plan
        .slots
        .iter()
        .find(|slot| plan.str(slot.name) == "shown")
        .unwrap();
    plan.fields[field].ty = shown.ty;
    crate::prepare_checked(request, &mut Default::default(), Some(&compiled)).unwrap()
}

#[test]
fn a_resource_that_handles_an_invalid_width_has_no_page_error() {
    use crate::component_factories::component_dom;
    let app = r#"routes nav:
  home "/" render=build
type Item = { size: string }
type Reply = { value: string }
source load() -> Reply[]:
  url "https://example.com/items"
component App:
  resource items = load() as shape Reply[]
  state shown = false
  action reveal:
    shown = true
  view:
    column:
      button "Reveal" press=reveal
      if shown:
        text "Shown"
      if failed(items):
        text "Handled"
      elif items.length > 0:
        text "Visible" width=Item(size=(first(items)?.value ?? "0%")).size
"#;
    let (_temp, mut request) = fixture(app);
    request.development = false;
    let site = prepare_untracked_size(&request);
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    let js = component_dom::extract_scripts(html).replacen(
        "(()=>{",
        r#"(()=>{
globalThis.self=globalThis;
const location=new URL('https://example.org/'),history={replaceState(){}};
const fetch=async()=>new Response('[{"value":"invalid"}]');
globalThis.reportError=e=>{throw e};
"#,
        1,
    );
    component_dom::run(
        &js,
        "setImmediate(()=>{if(!walk(root).includes('Handled'))throw Error(walk(root))});",
    );
}

#[test]
fn a_length_without_a_declared_field_type_reports_rollback() {
    use crate::component_factories::component_dom;
    let app = r#"type Item = { size: string }
component App:
  state shown = false
  state size = "50%"
  action reveal:
    size = "invalid"
    shown = true
  view:
    column:
      button "Reveal" press=reveal
      if shown:
"#;
    for value in [
        "Item(size=size).size",
        "`${Item(size=size).size.toString()}px`",
    ] {
        let (_temp, mut request) =
            fixture(&format!("{app}        text \"Visible\" width={value}\n"));
        for development in [false, true] {
            request.development = development;
            let site = prepare_untracked_size(&request);
            let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
            let js = component_dom::extract_scripts(html);
            component_dom::run(
                &js,
                r#"
const errors = [];
console.error = message => errors.push(message);
globalThis.reportError = e => errors.push(e.message);
buttons(root)[0].onclick(ev());
if (walk(root).includes('Visible')) throw Error('committed an invalid width');
queueMicrotask(() => {
  if (errors.length !== 1 || !errors[0].includes('Invalid width. Bind a number'))
    throw Error('expected one width diagnostic, got ' + errors);
});
"#,
            );
        }
    }
}

#[test]
fn length_alternatives_test_the_slot_against_javascript_numbers() {
    let (_temp, request) = fixture(
        r#"fn flip(size: number) -> number = size == 1e22 ? 8 : 1e22

component App:
  state size = 1e21
  action next:
    size = flip(size)
  view:
    column:
      button "Next" press=next
      view width=size
"#,
    );
    let site = crate::prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    assert!(html.contains("(s0===1e+21?"), "{html}");
}

#[test]
fn a_windowed_row_reaches_live_length_selection() {
    for virtualized in [false, true] {
        let compiled = contract::compile(&format!(
            r#"component Dimensions
  state wide = false
  action toggle
    wide = !wide
  view
    column
      button press=toggle
        text "Toggle"
      list virtualized={virtualized} height=64
        for row in [0] key=row
          box width=(wide ? "60px" : "30px") height=32
"#
        ))
        .expect("the length is the row's only live style");
        let plan = Plan::new(&compiled);
        assert!(
            reachable_length(&plan),
            "virtualized={virtualized}: a mounted row's bound length must select live style"
        );
    }
}

fn width(value: &str) -> (tempfile::TempDir, crate::Build) {
    fixture(&format!(
        r#"component App:
  state size = 25
  action grow:
    size = size + 1
  view:
    column:
      button "Grow" press=grow
      view width=`{value}`
"#
    ))
}

#[test]
fn a_numeric_slot_takes_the_units_its_row_accepts() {
    for unit in ["em", "rem", "vw", "dvh"] {
        let (_temp, request) = width(&format!("${{size}}{unit}"));
        let site = crate::prepare(&request).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert!(html.contains(&format!("+'{unit};'")), "missing {unit}");
    }
    for value in ["${size}qu", "${size}vb", "${size}cqw", "${size}${size}em"] {
        let (_temp, request) = width(value);
        refused(&request, "width needs a number or a numeric slot");
    }
    let (_temp, request) = width("calc(${size}em + 25px)");
    refused(&request, "width needs numeric slots in a fixed template");
}

#[test]
fn calculated_lengths_require_whole_number_slots() {
    for (value, divisors) in [
        ("calc(${size} * 1px)", 0),
        ("min(${size}px, ${size}%)", 0),
        ("max(1px, ${size}*2px/2)", 0),
        ("clamp(0px, 100%/+${size}, 90px)", 1),
        (
            "calc(${size} * (100% - ${size}px) / ${size} + ${size}px)",
            1,
        ),
    ] {
        let (_temp, request) = width(value);
        let site = crate::prepare(&request).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert_eq!(html.matches("v<=0)throw").count(), divisors, "{value}");
    }
    for value in [
        "calc(${size}qu + 25px)",
        "calc(${size}${size}px + 25px)",
        "calc(.${size}px + 25px)",
        "calc(1e${size}px + 25px)",
        "calc(${size}px + 25px",
        "calc(100% /* ${size}px */)",
    ] {
        let (_temp, request) = width(value);
        refused(&request, "width needs numeric slots in a fixed template");
    }
    let (_temp, request) = width("calc(${size} + 25px)");
    refused(&request, "a number where a length goes");
    for value in [
        "calc(100% / (${size}))",
        "calc(100% / min(2, ${size}))",
        "calc(100% / 0 + ${size}px)",
    ] {
        let (_temp, request) = width(value);
        refused(&request, "divisor");
    }
}

#[test]
fn a_length_starts_from_a_constant_child_prop() {
    let boxed = |start: &str, action: &str| {
        let route = crate::expr_tests::days::BUILD_ROUTE;
        format!(
            r#"{route}component App:
  view:
    Box(start={start})

component Box(start: number):
  state size = start
  state presses = 0
  action press:
    {action}
  view:
    column:
      button "Press" press=press
      view width=size
      text `${{presses}}`
"#
        )
    };
    let count = "presses = presses + 1";

    let (_temp, mut request) = fixture(&boxed("20 * 2", count));
    request.development = false;
    let site = crate::prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    assert!(html.contains(r#"style:"width:40px;""#), "{html}");

    run_route_document(
        &boxed("20 * 2", "size = 80"),
        "index.html",
        "/",
        r#"
const width = () => root.firstElementChild.children[1].getAttribute('style');
const assert = require('node:assert/strict');
assert.match(width(), /width:40px;/);
buttons(root)[0].onclick(ev());
assert.match(width(), /width:80px;/);
"#,
    );

    let (_temp, mut request) = fixture(&boxed("-5", count));
    for development in [false, true] {
        request.development = development;
        refused(&request, "nonnegative length");
    }
}

#[test]
fn numeric_rows_bind_a_changing_number() {
    let (_temp, request) = fixture(include_str!("../tests/numeric-rows.contract.in"));
    crate::prepare(&request).unwrap();
}

#[test]
fn numeric_style_templates_reject_invalid_literals_units_and_partial_slots() {
    for style in [
        "aspect-ratio=`${n} / ${n} / 1`",
        "aspect-ratio=`${n} / -1`",
        "aspect-ratio=`${n} / 1.`",
        "aspect-ratio=`2${n} / 1`",
        "transform-origin=`${n}em 1px`",
        "transform-origin=`${n}px 1.px`",
        "line-height=`${n}em`",
        "line-height=`${n}px${n}px`",
    ] {
        let (name, template) = style.split_once('=').unwrap();
        let initial = if name == "aspect-ratio" { "2" } else { "2px" };
        let source = format!(
            r#"component App:
  state n = 2
  action more:
    n = n + 1
  view:
    column:
      button "More" press=more
      view {name}=(n == 2 ? "{initial}" : {template})
"#
        );
        let (_temp, request) = fixture(&source);
        refused(&request, &format!("{name} needs"));
    }
}

#[test]
fn a_changing_string_cannot_supply_a_numeric_style() {
    for (view, first, next) in [
        ("text \"A\" line-height=styleValue", "10px", "20px"),
        ("view aspect-ratio=styleValue", "2", "3"),
        ("view aspect-ratio=styleValue.trim()", "2", "3"),
        ("view aspect-ratio=`${styleValue} / 1`", "2", "3"),
        ("svg:\n        circle cx=styleValue r=2", "2px", "3px"),
    ] {
        let source = format!(
            r#"component App:
  state styleValue = "{first}"
  action more:
    styleValue = "{next}"
  view:
    column:
      button "More" press=more
      {view}
"#
        );
        let (_temp, request) = fixture(&source);
        refused(&request, "needs finite constant alternatives");
    }
}

fn tone_fixture(view: &str) -> (tempfile::TempDir, crate::Build) {
    fixture(&format!(
        r#"component App:
  state tone = "a"
  action next:
    tone = "b"
  view:
    column:
      button "Next" press=next
      {view}
"#
    ))
}

#[test]
fn string_choices_fold_for_every_style() {
    for (view, css) in [
        (
            r#"view color=`#${tone == "a" ? "ff0000" : "0000ff"}`"#,
            "color:#0000ffff;",
        ),
        (
            r#"view border-color=`#${tone == "a" ? "111111" : tone == "b" ? "222222" : "333333"}`"#,
            "border-top-color:#333333ff;",
        ),
        (
            r#"svg:
        path d="M0 0" fill=`#${tone == "a" ? "ff0000" : "0000ff"}`"#,
            "fill:#0000ffff;",
        ),
        (
            r#"svg:
        defs:
          pattern id="tile" width=`${tone == "a" ? "10" : "20"}px` height=10 patternUnits="userSpaceOnUse":
            rect width=5 height=5"#,
            r#""20px""#,
        ),
        (
            r##"view color=(match (tone == "a" ? some("#123456") : none) { case some(v) => v, case none => "#abcdef" })"##,
            "color:#abcdefff;",
        ),
        (
            r#"view cursor=`${tone == "a" ? "point" : "progress"}${tone == "a" ? "er" : ""}`"#,
            "cursor:progress;",
        ),
        (
            r#"button appearance="none" press=next:
        :active:
          color=`#${tone == "a" ? "ff0000" : "0000ff"}`
        text "Pressed""#,
            "color:#0000ffff!important",
        ),
    ] {
        let (_temp, mut request) = tone_fixture(view);
        for development in [true, false] {
            request.development = development;
            let site = crate::prepare(&request).unwrap();
            let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
            assert!(html.contains(css), "{view}");
        }
    }
}

#[test]
fn invalid_string_choices_refuse_publication() {
    for (view, why) in [
        (
            r#"view color=`#${tone == "a" ? "ff0000" : "zzz"}`"#,
            "BadColor",
        ),
        (
            r#"view color=`#${tone}00000`"#,
            "finite constant alternatives",
        ),
    ] {
        let (_temp, mut request) = tone_fixture(view);
        request.development = false;
        refused(&request, why);
    }
}

// Each half fits the budget. Joining them prints the prefix at every
// level of the choice tree, even when the final expression fits.
#[test]
fn a_string_template_with_many_flags_exceeds_the_work_budget() {
    let flags = 0..12;
    let states: String = flags
        .clone()
        .map(|i| format!("  state b{i} = false\n"))
        .collect();
    let writes: String = flags.map(|i| format!("    b{i} = !b{i}\n")).collect();
    let holes = |start| {
        (start..start + 6)
            .map(|i| format!(r#"${{b{i} ? " " : "  "}}"#))
            .collect::<String>()
    };
    let source = format!(
        r#"component App:
{states}  derive left = `{}{}`
  derive right = `{}#112233`
  action next:
{writes}  view:
    column:
      button "Next" press=next
      view background-color=(left + right)
"#,
        " ".repeat(512),
        holes(0),
        holes(6),
    );
    let (_temp, request) = fixture(&source);
    refused(&request, "expression probe exceeded its work budget");
}

fn nested_cards(baked: bool, second: &str) -> String {
    let (input, binding, first) = if baked {
        (
            "  resource viewport = exactViewport() as shape Facts\n",
            "",
            "viewport.arrangementAvailable",
        )
    } else {
        ("", " width=size", "false")
    };
    format!(
        r#"routes nav:
  home "/" render=build
  other "/other" render=build

type Facts = {{ arrangementAvailable: bool }}

component App:
{input}  state size = 20
  action grow:
    size = size + 1
  view:
    column:
      text top(nav).name{binding}
      if {first}:
        Frame():
          button "First fill" press=grow
      {second}:
        Frame():
          button "Second fill" press=grow

component Frame:
  slot
  view:
    column:
      Card()
      Card()
      children

component Card:
  state picks = 0
  action pick:
    picks = picks + 1
  view:
    column:
      text picks.toString()
      button "Pick" press=pick
"#
    )
}

#[test]
fn pruned_calls_settle_only_unreachable_factories_and_slot_fills() {
    for (baked, second, live) in [
        (false, "if false", 0),
        (false, "if true", 2),
        (true, "else", 2),
    ] {
        let source = nested_cards(baked, second);
        let (_temp, mut request) = fixture(&source);
        request.development = false;
        let mut census = crate::census::Census::default();
        let site = crate::prepare_recorded(&request, &mut census).unwrap();
        let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
        assert_eq!(html.contains("Pick"), live != 0);
        assert!(!html.contains("First fill"));
        assert_eq!(html.contains("Second fill"), live != 0);
        if !baked && live != 0 {
            use crate::component_factories::component_dom;
            for (file, name) in [("index.html", "home"), ("other/index.html", "other")] {
                let html = std::str::from_utf8(&site.files[file]).unwrap();
                component_dom::run(
                    &component_dom::extract_scripts(html),
                    &format!(
                        r#"
buttons(root)[0].onclick(ev());
const actual = walk(root).join(" ");
if (actual !== "{name} 1 Pick 0 Pick Second fill") throw Error(actual);
"#
                    ),
                );
            }
        }
        // The two cards share one handler. Each fill has its own handler.
        let count = |class: &str| {
            census
                .emitted
                .iter()
                .filter(|(key, classes)| key.starts_with("handler ") && classes.contains(class))
                .count()
        };
        assert_eq!(count("script"), live);
        assert_eq!(count("build"), 3 - live);
    }
}

#[test]
fn each_route_counts_only_the_component_calls_left_after_baking() {
    let source = nested_cards(true, r#"if top(nav).name == "other""#);
    let compiled = contract::compile_at_tier(&source, contract::ComponentTier::Frames).unwrap();
    let plan = Plan::new(&compiled);
    assert_eq!(plan.component_defs.len(), 2);
    assert_eq!(plan.baked_arms().len(), 1);
    assert!(dead_length_arms(&plan).is_empty());
    for (url, handlers) in [("/", 0), ("/other", 2)] {
        let mut selected = plan.selection();
        selected.facts.route_arms =
            Some(crate::regions::selection(&plan, &plan.boot(url).unwrap()));
        assert_eq!(crate::regions::handler_count(&selected), handlers, "{url}");
    }
}

#[test]
fn two_live_calls_adopt_their_own_frame_before_the_first_press() {
    use crate::component_factories::component_dom;

    let source = nested_cards(false, "if true").replacen("if false:", "if true:", 1);
    let (_temp, mut request) = fixture(&source);
    request.development = false;
    let site = crate::prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files["index.html"]).unwrap();
    component_dom::run(
        &component_dom::extract_scripts(html),
        r#"
// Reopen the rendered document with the definition keys used in cold markup.
const column = root.firstElementChild;
const [, first, second] = column.children;
first.dataset.k = second.dataset.k = first.dataset.k.match(/^n\d+/)[0];
root.appendChild(cur);
new Function(activation)();
if (root.firstElementChild !== column || column.children.length !== 3 ||
    column.children[1] !== first || column.children[2] !== second)
  throw Error('activation replaced or duplicated a frame');
buttons(second)[0].onclick(ev());
if (walk(column).join(' ') !== 'home 0 Pick 0 Pick First fill 1 Pick 0 Pick Second fill')
  throw Error(walk(column));
"#,
    );
}

const ROUTE_PRESS: &str = r#"routes nav:
  home "/" render=build
  about "/about" render=build
component App:
  state shown = false
  action show:
    shown = true
  view:
    column:
      button "Show" press=show
      if shown:
"#;

#[test]
fn route_stack_string_lengths_refuse_at_the_property() {
    for view in [
        r#"text "Visible" width=(first(stack(nav))?.name ?? "50%")"#,
        r#"text "Visible" width=top(nav).name"#,
        r#"text "Visible" width=(first(stack(nav).slice(0, 1))?.name ?? "50%")"#,
        "for visit in stack(nav) key=visit.id:\n          text visit.name width=visit.tab",
        r#"match first(stack(nav)):
          some(row):
            text "Visible" width=`${row.name.toString()}px`
          none:
            text "Empty""#,
    ] {
        let source = format!("{ROUTE_PRESS}        {view}\n");
        let (_temp, mut request) = fixture(&source);
        for development in [false, true] {
            request.development = development;
            let d = refused(&request, "replace the unbounded result with literal arms");
            assert!(d.fixes[0].title.contains("choose between literal lengths"));
            let at = d.range.unwrap();
            assert_eq!(&source[at.start..at.end], "width", "{view}");
        }
    }
}

#[test]
fn route_stack_reads_follow_the_document_on_a_local_press() {
    use crate::component_factories::component_dom;
    let source = format!(
        r#"{ROUTE_PRESS}        if stack(nav).length > 0:
          text (first(stack(nav))?.name ?? "missing") width=(stack(nav).length == 1 ? "50%" : "25%")
          for visit in stack(nav) key=visit.id:
            text visit.name width=(visit.id + 10)
"#
    );
    let (_temp, mut request) = fixture(&source);
    request.development = false;
    let site = crate::prepare(&request).unwrap();
    for (file, visits, width) in [
        ("index.html", "['home']", "50%"),
        ("about/index.html", "['home', 'about']", "25%"),
    ] {
        let html = std::str::from_utf8(&site.files[file]).unwrap();
        component_dom::run(
            &component_dom::extract_scripts(html),
            &format!(
                r#"
const assert = require('node:assert/strict');
assert.deepEqual(walk(root), ['Show']);
buttons(root)[0].onclick(ev());
assert.deepEqual(walk(root), ['Show', 'home', ...{visits}]);
assert.match(root.firstElementChild.children[1].getAttribute('style'), /width:{width};/);
"#
            ),
        );
    }
}

#[test]
fn route_stack_depth_alone_on_a_local_press() {
    let source = format!("{ROUTE_PRESS}        text depth(nav).toString()\n");
    run_route_document(
        &source,
        "index.html",
        "/",
        r#"
buttons(root)[0].onclick(ev());
require('node:assert/strict').deepEqual(walk(root), ['Show', '1']);
"#,
    );
}

fn run_route_document(source: &str, file: &str, path: &str, check: &str) {
    use crate::component_factories::component_dom;
    let (_temp, mut request) = fixture(source);
    request.development = false;
    let site = crate::prepare(&request).unwrap();
    let html = std::str::from_utf8(&site.files[file]).unwrap();
    let setup = format!(
        "(()=>{{const location=new URL('https://example.org{path}'),history={{replaceState(){{}},pushState(){{}}}};"
    );
    let js = component_dom::extract_scripts(html).replacen("(()=>{", &setup, 1);
    component_dom::run(&js, check);
}

#[test]
fn route_stack_reads_use_the_opened_url() {
    let shell = r#"routes nav:
  home "/" render=build
    item "/items/:id" render=request
component App:
  view:
    text stack(nav).length.toString()
"#;
    run_route_document(
        shell,
        "routes/1.html",
        "/items/1",
        "require('node:assert/strict').deepEqual(walk(root), ['2']);",
    );
}

#[test]
fn route_stack_reads_follow_a_move_in_the_same_press() {
    let source = ROUTE_PRESS.replace(
        "shown = true",
        "shown = true\n    nav = go(nav, \"/about\")",
    ) + "        text stack(nav).length.toString()\n";
    run_route_document(
        &source,
        "index.html",
        "/",
        r#"
buttons(root)[0].onclick(ev());
require('node:assert/strict').deepEqual(walk(root), ['Show', '2']);
"#,
    );
}

#[test]
fn route_stack_operations_in_unused_bodies_cost_no_release_bytes() {
    let publish = |declarations: &str, label: &str| {
        let source = ROUTE_PRESS
            .replace("  action show:", &format!("{declarations}  action show:"))
            + &format!("        text {label}\n");
        let (_temp, mut request) = fixture(&source);
        request.development = false;
        crate::prepare(&request).unwrap().files
    };
    let label = r#""Visible""#;
    let plain = publish("", label);
    for declaration in [
        "  derive unused = stack(nav)\n",
        "  derive unused = depth(nav)\n",
        "  derive unused = stack(nav)\n  action ignored:\n    nav = go(nav, \"/about\")\n",
        "  action ignored:\n    let count = stack(nav).length\n",
    ] {
        assert!(publish(declaration, label) == plain, "{declaration}");
    }
    let live = "  derive visits = stack(nav)\n";
    let label = r#"(first(visits)?.name ?? "missing")"#;
    let unused = format!("{live}  action ignored:\n    nav = go(nav, \"/about\")\n");
    assert!(publish(live, label) == publish(&unused, label));
}

fn refused_width(source: &str) {
    let (_temp, mut request) = fixture(source);
    let check = crate::check_source(&request.app.join("app.contract"), source);
    let builds = [false, true].map(|development| {
        request.development = development;
        crate::prepare(&request).err().unwrap_or_default()
    });
    for findings in std::iter::once(check).chain(builds) {
        assert_eq!(findings.len(), 1, "{findings:?}");
        let d = &findings[0];
        assert_eq!(d.id, "web.static-required");
        let at = d.range.as_ref().unwrap();
        assert_eq!(&source[at.start..at.end], "width");
        assert!(d.fixes[0].title.contains("choose between literal lengths"));
    }
}

#[test]
fn route_stack_names_cannot_supply_a_static_width() {
    let root = r#"routes nav:
  home "/" render=build
  about "/about" render=build
component App:
  view:
"#;
    let source = format!("{root}    text \"Visible\" width=(first(stack(nav))?.name ?? \"50%\")\n");
    refused_width(&source);
    refused_width(&format!(
        r#"{root}    column:
      for visit in stack(nav) key=visit.id:
        text "Visible" width=visit.name
"#
    ));
    refused_width(&format!(
        r#"{root}    column:
      match first(stack(nav)):
        some(row):
          text "Visible" width=row.name
        none:
          text "Empty"
"#
    ));

    let fixed = source.replace(
        r#"(first(stack(nav))?.name ?? "50%")"#,
        r#"((first(stack(nav))?.name ?? "") == "home" ? "50%" : "20%")"#,
    );
    let (_temp, mut request) = fixture(&fixed);
    assert!(crate::check_source(&request.app.join("app.contract"), &fixed).is_empty());
    for development in [false, true] {
        request.development = development;
        let site = crate::prepare(&request).unwrap();
        for file in ["index.html", "about/index.html"] {
            let html = std::str::from_utf8(&site.files[file]).unwrap();
            assert!(html.contains("width:50%;"));
            assert!(development || !html.contains("<script"));
        }
    }
}

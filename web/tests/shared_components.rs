//! A component that the page's script holds once must draw and act like its expanded copies.

use exact_static_web::{build, Build};

#[path = "support/component_dom.rs"]
mod component_dom;

/// Calls spelled `Name#1(...)` share `Name` in one build. In the other each call has its own copy
/// of every component, and a component with one call is always expanded.
struct Case {
    name: &'static str,
    app: &'static str,
    components: &'static str,
    /// Factories in the script of the shared build.
    shared: usize,
}

const APP: &str = r#"{"name":"shared","id":"com.example.shared","app":{"id":"com.example.shared","name":"shared"}}"#;
const FORMA: &str = "forma shared\n\ntheme\n  ok = #16a34a\n  warn = #ef4444\n  paper = light-dark(#ffffff, #101010)\n  ink = light-dark(#111111, #eeeeee)\n";

/// The page's tree with class names replaced by their declarations, before and after each press.
const TREE: &str = r#"
const css = process.argv[2];
const decls = new Map();
for (const [, name, body] of css.matchAll(/\.(e[0-9a-z]+)\{([^{}]*)\}/g)) decls.set(name, body);
function tree(n) {
  const style = new Map();
  const put = s => { for (const d of (s || '').split(';')) if (d) { const i = d.indexOf(':'); style.set(d.slice(0, i), d.slice(i + 1)); } };
  const attrs = [];
  for (const [k, v] of n.attributes) {
    if (k === 'class') for (const c of v.split(' ')) put(decls.get(c) || ('unknown-' + c + ':1'));
    else if (k !== 'style' && !k.startsWith('data-exact')) attrs.push(k + '=' + v);
  }
  put(n.attributes.get('style'));
  const keys = n.children.map(c => c._k ?? c.dataset.k).filter(Boolean);
  if (new Set(keys).size !== keys.length) throw Error('two siblings have one key: ' + keys);
  return [n.localName, attrs.sort().join(' '), [...style].map(d => d.join(':')).sort().join(';'), n.textContent, n.children.map(tree)];
}
console.log(JSON.stringify(tree(root)));
const count = buttons(root).length;
for (let i = 0; i < 2 * count; i++) {
  const all = buttons(root);
  const b = all[(i * 5 + 1) % all.length];
  if (b.onclick) b.onclick(ev());
  advance((i + 1) * 1000);
  console.log(b.textContent + ' ' + JSON.stringify(tree(root)));
}
"#;

/// Declarations of the components, each name followed by `suffix`.
fn copied(components: &str, suffix: &str) -> String {
    let mut out = components.to_owned();
    for name in components
        .lines()
        .filter_map(|l| l.strip_prefix("component "))
        .map(|l| l.split(['(', ':']).next().unwrap())
    {
        out = out.replace(&format!("{name}("), &format!("{name}{suffix}("));
        out = out.replace(
            &format!("component {name}:"),
            &format!("component {name}{suffix}:"),
        );
    }
    out
}

/// The published site and its page, or the reasons that it has none.
fn built(source: &str) -> Result<(tempfile::TempDir, String), String> {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    write("app.json", APP);
    write("app.forma", FORMA);
    write("app.contract", source);
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    write("assets/a.svg", &picture(4));
    write("assets/b.svg", &picture(6));
    let done = build(&Build {
        app: dir.path().to_path_buf(),
        out: dir.path().join("dist"),
        development: false,
        fragment: None,
    });
    if done.exit_code != 0 {
        let reasons: Vec<_> = done.findings.iter().map(|f| f.message.as_str()).collect();
        return Err(reasons.join("\n"));
    }
    let html = std::fs::read_to_string(dir.path().join("dist/index.html")).unwrap();
    Ok((dir, html))
}

fn page(source: &str) -> (tempfile::TempDir, String) {
    built(source).unwrap_or_else(|why| panic!("{why}\n{source}"))
}

fn picture(size: u8) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}"/>"#)
}

fn drawn(html: &str) -> String {
    let css: String = (html.split("<style").skip(1))
        .map(|s| {
            s.split_once('>')
                .unwrap()
                .1
                .split("</style>")
                .next()
                .unwrap()
        })
        .collect();
    let checks = TREE.replace("process.argv[2]", &serde_json::to_string(&css).unwrap());
    component_dom::run(&component_dom::extract_scripts(html), &checks)
}

fn check(case: &Case) {
    let mut shared = case.app.to_owned();
    let mut expanded = case.app.to_owned();
    let mut copies = String::new();
    for i in 1.. {
        let mark = format!("#{i}(");
        if !case.app.contains(&mark) {
            break;
        }
        shared = shared.replace(&mark, "(");
        expanded = expanded.replace(&mark, &format!("Copy{i}("));
        copies.push_str(&copied(case.components, &format!("Copy{i}")));
    }
    let (_dir, html) = page(&format!("{shared}{}", case.components));
    let (_dir, by_copies) = page(&format!("{expanded}{copies}"));
    let (a, b) = (drawn(&html), drawn(&by_copies));
    for (i, (a, b)) in a.lines().zip(b.lines()).enumerate() {
        assert_eq!(a, b, "{}: step {i}", case.name);
    }
    assert_eq!(a.lines().count(), b.lines().count(), "{}", case.name);
    let factories = (0..)
        .take_while(|i| html.contains(&format!("function _c{i}(")))
        .count();
    assert_eq!(factories, case.shared, "{}: shared bodies", case.name);
}

#[test]
fn a_loop_draws_the_shapes_of_a_shared_icon() {
    check(&Case {
        name: "icon",
        shared: 1,
        app: r##"component App:
  state more = false
  action flip:
    more = !more
  view:
    column:
      button "Flip" press=flip
      Strokes#1(paths=["M1 1h2", "M3 3h4"], size=16)
      Strokes#2(paths=(more ? ["M5 5h6", "M7 7h8"] : ["M5 5h6"]), size=20)
"##,
        components: r##"
component Strokes(paths: string[], size: number):
  view:
    svg width=size height=size viewBox="0 0 24 24" fill="none" stroke="currentColor":
      for d in paths key=d:
        path d=d
"##,
    });
}

#[test]
fn a_callers_text_picks_a_colour_and_a_gap() {
    check(&Case {
        name: "tints",
        shared: 2,
        app: r##"fn dotFill(ready: bool) -> string = ready ? "ok" : "warn"
fn paperOver(ready: bool) -> string = ready ? "light-dark(ink, paper)" : "paper"
component App:
  state ready = false
  action flip:
    ready = !ready
  view:
    column:
      button "Flip" press=flip
      Dot#1(fill=dotFill(ready))
      Dot#2(fill="light-dark(#ffffff, ink)")
      Dot#3(fill=(ready ? dotFill(true) : paperOver(ready)))
      Gap#1(space="4px", words=dotFill(ready))
      Gap#2(space=(ready ? "1rem" : "2px"), words="ink")
"##,
        components: r##"
component Dot(fill: string):
  view:
    view width=8 height=8 border-radius=999 background-color=fill aria-hidden=true

component Gap(space: string, words: string):
  view:
    column row-gap=space:
      text "One" color=words
      text "Two"
"##,
    });
}

#[test]
fn runs_draw_in_a_paragraph_and_outside_it() {
    check(&Case {
        name: "runs",
        shared: 3,
        app: r##"type Run = { text: string, href: string }
component App:
  state more = false
  action flip:
    more = !more
  view:
    column:
      button "Flip" press=flip
      text:
        Runs#1(runs=[Run(text="Hello ", href=""), Run(text="world", href="https://example.com/w")])
      text role="heading" aria-level=2 color="#ef4444":
        text "Before "
        Runs#2(runs=(more ? [Run(text="Click ", href=""), Run(text="here", href="https://example.com/h")] : [Run(text="there", href="https://example.com/t")]))
        Words#1(words=["one", "two"], loud=more)
        text " after"
      text:
        Words#2(words=(more ? ["three"] : []), loud=false)
      Words#3(words=["four", "five"], loud=more)
      row:
        Words#4(words=["six"], loud=true)
"##,
        components: r##"
component Runs(runs: Run[]):
  view:
    for r, i in runs key=i:
      if r.href != "":
        text r.text href=r.href
      else:
        text r.text

component Words(words: string[], loud: bool):
  view:
    for w in words key=w:
      text w font-weight=(loud ? 700 : 400)
"##,
    });
}

/// A picture's published path holds the hash of its bytes, which only a known name gives.
#[test]
fn each_call_shows_its_own_bundled_picture() {
    let case = Case {
        name: "pictures",
        shared: 0,
        app: r##"component App:
  state on = false
  action flip:
    on = !on
  view:
    column:
      button "Flip" press=flip
      Picture#1(name="a")
      Picture#2(name="b")
      if on:
        Picture#3(name="b")
        Picture#4(name="a")
"##,
        components: r##"
component Picture(name: string):
  view:
    image `assets/${name}.svg` width=8 height=8 alt=name
"##,
    };
    check(&case);
    let app = (1..=4).fold(case.app.to_owned(), |app, i| {
        app.replace(&format!("#{i}"), "")
    });
    let (dir, html) = page(&format!("{app}{}", case.components));
    let published: Vec<_> = (html.split(" src=\"/assets/").skip(1))
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    assert_eq!(published.len(), 2, "{html}");
    for (name, size) in published.iter().zip([4, 6]) {
        let bytes = std::fs::read_to_string(dir.path().join("dist/assets").join(name));
        assert_eq!(bytes.unwrap(), picture(size), "{name}");
    }
}

#[test]
fn a_link_holds_a_shared_icon_and_its_own_words() {
    check(&Case {
        name: "links",
        shared: 4,
        app: r##"component App:
  state on = false
  action flip:
    on = !on
  view:
    column:
      button "Flip" press=flip
      link href="https://example.com/a":
        Mark#1(size=(on ? 12 : 16))
        Words#1(title="First")
      link href="https://example.com/b" color="ok":
        Mark#2(size=20)
        Line#1(title=(on ? "Second" : "Other"))
      link href="https://example.com/c":
        Words#2(title=(on ? "Third" : "Fourth"))
      link href="https://example.com/d" aria-label="Fifth":
        Mark#3(size=8)
      link href="https://example.com/e":
        Line#2(title="Sixth")
      link href="https://example.com/f":
        Both#1(title="Seventh")
      link href="https://example.com/g":
        Both#2(title="Eighth")
      link href="https://example.com/h":
        text:
          Words#3(title="Ninth")
      link href="https://example.com/i":
        text:
          text "Tenth "
          Words#4(title=(on ? "on" : "off"))
      text:
        Words#5(title="Eleventh")
      text:
        Words#6(title="Twelfth")
"##,
        components: r##"
component Mark(size: number):
  view:
    svg width=size height=size viewBox="0 0 24 24" fill="none" stroke="currentColor":
      path d="M1 1h2"

component Words(title: string):
  view:
    text title

component Line(title: string):
  view:
    row:
      text title

component Both(title: string):
  view:
    row:
      Mark(size=4)
      text title
"##,
    });
}

#[test]
fn a_shared_body_can_have_any_number_of_roots() {
    check(&Case {
        name: "roots",
        shared: 3,
        app: r##"component App:
  state items = ["a", "b"]
  state on = false
  action flip:
    on = !on
  action more:
    items = on ? ["c", "a", "b"] : ["b", "a"]
  view:
    column:
      button "Flip" press=flip
      button "More" press=more
      Pair#1(name="x", on=on)
      text "Between"
      Pair#2(name="y", on=!on)
      for item, i in items key=item:
        Pair#3(name=item, on=(on && i == 0))
        Step#1(name=item)
        Rows#1(names=(on ? [item, "r"] : [item]))
      Step#2(name="last")
      Rows#2(names=[])
      Rows#3(names=items)
"##,
        components: r##"
component Pair(name: string, on: bool):
  view:
    if on:
      text name
      text "on"
    else:
      if name == "y":
        text "off y"

component Step(name: string):
  state count = 0
  action up:
    count = count + 1
  view:
    button `${name} up` press=up
    text `${name} ${count}`

component Rows(names: string[]):
  view:
    for n in names key=n:
      text n
"##,
    });
}

/// A page with routes writes short keys. A row of a shared body then starts with the key of its
/// call, or its field would lose its text when the calls move (`focus-controls-browser`).
#[test]
fn a_row_of_a_shared_body_has_the_key_of_its_call() {
    let (_dir, html) = page(
        r##"routes nav:
  home "/" render=build
  entry "/entries/:id" render=request

component App:
  state flip = false
  action change:
    flip = !flip
  view:
    column:
      if top(nav).name == "home":
        for name in (flip ? ["b", "a"] : ["a", "b"]) key=name:
          Rows(label=name)
        Rows(label="z")
      button "Change" press=change
      link "Next" href=path("entry", "next")

component Rows(label: string):
  view:
    for part in ["1", "2"] key=part:
      input aria-label=part testId=label
"##,
    );
    let body = html.split_once("function _c0(k,$p){").unwrap().1;
    assert!(body.starts_with("return [...each(k+':',"), "{body:.200}");
}

#[test]
fn a_shared_body_can_start_with_a_shared_body() {
    check(&Case {
        name: "nested",
        shared: 3,
        app: r##"component App:
  state on = false
  action flip:
    on = !on
  view:
    column:
      button "Flip" press=flip
      Card#1(title="One", on=on):
        text "First"
      Card#2(title="Two", on=!on):
        if on:
          text "Second"
      for n in ["a", "b"] key=n:
        Card#3(title=n, on=on):
          text n
"##,
        components: r##"
component Card(title: string, on: bool):
  slot
  view:
    Frame(wide=on):
      Title(title=title)
      children
      if on:
        Title(title="on")

component Frame(wide: bool):
  slot
  view:
    column width=(wide ? 200 : 100) role="listitem":
      children

component Title(title: string):
  view:
    text title role="heading" aria-level=3
"##,
    });
}

#[test]
fn a_popover_holds_the_bodies_that_a_body_starts_with() {
    check(&Case {
        name: "popovers",
        shared: 4,
        app: r##"component App:
  state on = false
  action flip:
    on = !on
  view:
    column:
      button "Flip" press=flip
      button "Open" popovertarget="one"
      Card#1(title="Plain", wide=on)
      Card#2(title="Plain too", wide=!on)
      Frame#1(wide=on, title="Frame")
      column id="one" popover="auto":
        Card#3(title="First", wide=on)
        Frame#2(wide=true, title="Second")
      column id="two" popover="auto":
        Card#4(title="Third", wide=on)
        Frame#3(wide=on, title="Fourth")
        row:
          Card#5(title="Fifth", wide=on)
"##,
        components: r##"
component Card(title: string, wide: bool):
  view:
    Frame(wide=wide, title=title)
    if wide:
      Title(title="wide")

component Frame(wide: bool, title: string):
  view:
    column width=(wide ? 200 : 100):
      Title(title=title)

component Title(title: string):
  view:
    text title role="heading" aria-level=3
"##,
    });
}

#[test]
fn a_child_keeps_its_state_in_the_rows_of_a_shared_body() {
    check(&Case {
        name: "state",
        shared: 2,
        app: r##"component App:
  state names = ["a", "b"]
  action more:
    names = ["c", "b", "a"]
  view:
    column:
      button "More" press=more
      List#1(names=names)
      for n in names key=n:
        List#2(names=[n, "z"])
"##,
        components: r##"
component List(names: string[]):
  state picked = ""
  action clear:
    picked = ""
  action pick(n: string):
    picked = n
  view:
    column:
      button `clear ${picked}` press=clear
      for n, i in names key=n:
        button n press=pick(n)
        Count(name=`${n}${i}`)

component Count(name: string):
  state count = 0
  action up:
    count = count + 1
  view:
    button `${name} ${count}` press=up
"##,
    });
}

#[test]
fn a_link_with_a_shared_icon_alone_needs_a_name() {
    let source = r##"component App:
  view:
    column:
      link href="https://example.com/a":
        Mark(size=1)
      link href="https://example.com/b":
        Mark(size=2)

component Mark(size: number):
  view:
    svg width=size height=size viewBox="0 0 24 24":
      path d="M1 1h2"
"##;
    let refused = built(source).unwrap_err();
    assert!(refused.contains("an image with no name"), "{refused}");
}

#[test]
fn a_function_of_an_argument_can_set_any_attribute() {
    check(&Case {
        name: "attributes",
        shared: 1,
        app: r##"fn move(wide: bool) -> string = wide ? "opacity 200ms ease" : "none"
fn shade(wide: bool) -> string = wide ? "0 1px 2px #00000033" : "none"
fn kind(wide: bool) -> string = wide ? "status" : "list"
fn named(wide: bool, title: string) -> string = wide ? title : "small"
component App:
  state wide = false
  action flip:
    wide = !wide
  view:
    column:
      button "Flip" press=flip
      Box#1(wide=wide, title="a")
      Box#2(wide=true, title="b")
      Box#3(wide=false, title="c")
"##,
        components: r##"
component Box(wide: bool, title: string):
  view:
    column transition=move(wide) box-shadow=shade(wide) aria-label=named(wide, title) testId=`${kind(wide)}-${title}`:
      text title font-weight=(wide ? 600 : 400)
"##,
    });
}

/// An expanded body folds the choice that its caller's constant makes, so it can hold a value that
/// no page computes. Sharing must not make such an app fail to build.
#[test]
fn constant_arguments_still_choose_a_value_that_no_page_computes() {
    let (mut failed, mut shown) = (vec![], 0);
    for (name, wide, narrow) in [
        ("padding", "4px 8px", "2px"),
        ("margin", "4px 8px", "2px"),
        ("border", "1px solid #ef4444", "2px dashed #16a34a"),
        ("border-radius", "4px 8px", "2px"),
        ("transition", "opacity 200ms ease", "none"),
        ("transform", "rotate(90deg)", "none"),
        ("box-shadow", "0 1px 2px #00000033", "none"),
        ("font", "700 1rem system-ui", "1rem serif"),
        ("animation", "none", "none 1s"),
        ("text-decoration", "underline", "none"),
        ("aspect-ratio", "16 / 9", "auto"),
        ("filter", "blur(2px)", "none"),
        ("mask-image", "linear-gradient(#000000, #00000000)", "none"),
        ("letter-spacing", "0.1em", "2px"),
        ("line-height", "1.5", "20px"),
        ("cursor", "pointer", "default"),
        ("z-index", "2", "1"),
        ("tabindex", "0", "-1"),
        (
            "background-image",
            "linear-gradient(#ffffff, #000000)",
            "none",
        ),
        ("grid-template-columns", "1fr 2fr", "1fr"),
        ("flex", "1 1 0px", "none"),
        ("inset", "0 1px", "0"),
        ("overflow", "hidden", "visible"),
        ("position", "relative", "static"),
        ("display", "grid", "flex"),
        ("gap", "4px 8px", "2px"),
        ("row-gap", "4px", "2px"),
        ("width", "50%", "10px"),
        ("background-color", "ok", "light-dark(ink, paper)"),
        ("role", "status", "list"),
        ("aria-live", "polite", "off"),
        ("aria-label", "Wide", "Narrow"),
    ] {
        for value in [
            "pick(wide)".to_owned(),
            format!("(wide ? {wide:?} : {narrow:?})"),
            "given".to_owned(),
        ] {
            let source = |mark: &str| {
                format!(
                    r##"fn pick(wide: bool) -> string = wide ? {wide:?} : {narrow:?}
component App:
  view:
    column:
      Box{mark}1(wide=true, given={wide:?})
      Box{mark}2(wide=false, given={narrow:?})
"##
                )
            };
            let components = format!(
                "\ncomponent Box(wide: bool, given: string):\n  view:\n    column {name}={value}:\n      text \"Words\"\n"
            );
            let apart = format!(
                "{}{}{}",
                source("Copy"),
                copied(&components, "Copy1"),
                copied(&components, "Copy2")
            );
            let shared = source("").replace("Box1(", "Box(").replace("Box2(", "Box(") + &components;
            match (built(&apart), built(&shared)) {
                (Ok(a), Ok(b)) if drawn(&a.1) != drawn(&b.1) => {
                    failed.push(format!("{name}={value} is drawn differently"));
                }
                (Ok(_), Err(why)) => failed.push(format!("{name}={value}: {why}")),
                (Ok(_), Ok(_)) => shown += 1,
                // The expanded copies are refused too.
                (Err(_), _) => {}
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert!(shown > 60, "only {shown} pages");
}

/// A page proves a reference only between elements of one body.
#[test]
fn an_id_and_its_reference_are_not_put_in_two_bodies() {
    check(&Case {
        name: "ids",
        shared: 2,
        app: r##"component App:
  state more = false
  action flip:
    more = !more
  view:
    column:
      button "Flip" press=flip
      Heading#1(title="Names", more=more)
      Heading#2(title="Fields", more=!more)
      Entry#1(title=(more ? "First" : "Front"), label="a-label")
      Entry#2(title="Back", label="b-label")
      text "Outside" id="c-label"
      Field#1(title="One", label="c-label")
      Field#2(title=(more ? "Two" : "Second"), label="c-label")
      Card#1(title=(more ? "Open" : "Closed")):
        text "Inside" id="d-label"
      Card#2(title="Last"):
        text "Nothing"
      input aria-labelledby="d-label"
"##,
        components: r##"
component Heading(title: string, more: bool):
  view:
    h2 title
    if more:
      text "More"

component Entry(title: string, label: string):
  view:
    column:
      Label(title=title, target=label)
      input aria-labelledby=label

component Label(title: string, target: string):
  view:
    h2 title id=target

component Field(title: string, label: string):
  view:
    h2 title
    input aria-labelledby=label

component Card(title: string):
  slot
  view:
    h2 title
    children
"##,
    });
}

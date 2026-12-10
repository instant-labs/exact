//! Emission and SSR projection tests for deferred view bodies (`defer="open"|"idle"|"shown"`).

use exact_plan::Value;
use exact_runner::{DataError, DataSource, Runner};
use exact_web::document::{before_root, project_for_js_with, project_tree, Writing};

struct NoData;
impl DataSource for NoData {
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource("none".into()))
    }
}

/// A popover's body built when first needed (`defer`): emitted in an `lv` closure, omitted from
/// the server-rendered HTML (both kernel and direct projection), with `defer` kept off the DOM.
#[test]
fn a_deferred_body_is_the_runtimes_to_build() {
    exact_web::link(exact_web_capabilities::ALL);
    let source = |menu: &str| {
        format!(
            "component App\n  view\n    column\n      button popovertarget=\"m\" \"open\"\n{menu}        text testId=\"item\" \"item\"\n"
        )
    };
    let plan = contract::compile(&source(
        "      column id=\"m\" popover=\"auto\" defer=\"open\" testId=\"menu\"\n",
    ))
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(out.js.contains(",\"open\",()=>{"), "{}", out.js);
    assert!(
        !out.js.contains("data-defer") && !out.js.contains("\"defer\""),
        "{}",
        out.js
    );
    let mut runner = Runner::boot(
        plan,
        NoData,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = project_for_js_with(&runner, "/", None).unwrap().root;
    let tree = runner.document_tree().unwrap();
    let direct = project_tree(&tree, &runner, Writing::at("/"))
        .unwrap()
        .0
        .root;
    for root in [&kernel, &direct] {
        let html = format!("{root}");
        assert!(html.contains("data-testid=\"menu\""), "{html}");
        assert!(
            !html.contains("item") && !html.contains("data-defer"),
            "{html}"
        );
    }
    for refused in [
        "      column defer=\"open\"\n",
        "      column id=\"m\" popover=\"auto\" defer=\"later\"\n",
    ] {
        assert!(contract::compile(&source(refused)).is_err(), "{refused}");
    }
}

/// Each deferred body is written once under its own plan node (`lv(e<node>, when, () => {…}, <node>)`)
/// even when components repeat or sit in conditional arms.
#[test]
fn each_deferred_body_keeps_its_own_node_out_of_shared_mounts() {
    exact_web::link(exact_web_capabilities::ALL);
    let plan = contract::compile(
        "component App\n  state on = true\n  view\n    column\n      Menu(name=\"a\")\n      Menu(name=\"b\")\n      if on\n        column\n          button popovertarget=\"c\" \"open c\"\n          column id=\"c\" popover=\"auto\" defer=\"open\"\n            text \"c\"\ncomponent Menu\n  props\n    name: string\n  view\n    column\n      button popovertarget=name \"open\"\n      column id=name popover=\"auto\" defer=\"open\"\n        text name\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    let elements: Vec<&str> = js
        .match_indices(",\"open\",()=>{")
        .map(|(at, _)| &js[js[..at].rfind('(').unwrap() + 1..at])
        .collect();
    assert_eq!(elements.len(), 3, "{js}");
    let mut nodes: Vec<&str> = elements
        .iter()
        .map(|e| {
            e.strip_prefix('e')
                .filter(|n| n.parse::<u32>().is_ok())
                .unwrap_or_else(|| panic!("{e}: {js}"))
        })
        .collect();
    for node in &nodes {
        assert!(js.contains(&format!("}},{node});")), "{node}: {js}");
    }
    nodes.sort();
    nodes.dedup();
    assert_eq!(nodes.len(), 3, "{js}");
}

/// A `defer="shown"` body is written into SSR HTML and recorded once in `Document::shown_views`;
/// a `defer="shown"` nested inside a `defer="open"` body is neither written nor recorded.
#[test]
fn a_shown_deferred_body_is_written_and_named() {
    exact_web::link(exact_web_capabilities::ALL);
    let plan = contract::compile(
        "component App\n  state items = [\"a\", \"b\"]\n  view\n    column\n      for item in items key=item\n        column testId=\"grid\" defer=\"shown\"\n          text testId=\"tile\" item\n      button popovertarget=\"m\" \"open\"\n      column id=\"m\" popover=\"auto\" defer=\"open\"\n        column defer=\"shown\"\n          text testId=\"inner\" \"inner\"\n",
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let at = out
        .js
        .find(",\"shown\",()=>{")
        .unwrap_or_else(|| panic!("{}", out.js));
    let node: u32 = out.js[..at][out.js[..at].rfind("lv(e").unwrap() + 4..]
        .parse()
        .unwrap_or_else(|_| panic!("{}", out.js));
    let mut runner = Runner::boot(
        plan,
        NoData,
        exact_kernel::Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let kernel = project_for_js_with(&runner, "/", None).unwrap();
    let tree = runner.document_tree().unwrap();
    let direct = project_tree(&tree, &runner, Writing::at("/")).unwrap().0;
    assert_eq!(before_root(&tree, runner.plan()).3, [node]);
    for document in [&kernel, &direct] {
        let html = &document.root;
        assert_eq!(html.matches("data-testid=\"tile\"").count(), 2, "{html}");
        assert!(
            !html.contains("inner") && !html.contains("data-exact-view"),
            "{html}"
        );
        assert_eq!(document.shown_views, [node], "{html}");
    }
}

#[test]
fn static_subtree_inside_deferred_shown_view_emits_st() {
    let plan = contract::compile(concat!(
        "component App\n  view\n    column\n",
        "      column testId=\"lazy\" defer=\"shown\"\n",
        "        section testId=\"card\" padding=12\n",
        "          h2 \"Heading\"\n",
        "          p \"Paragraph\"\n",
        "          text \"Caption\"\n",
    ))
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let at = out
        .js
        .find(",\"shown\",()=>{")
        .unwrap_or_else(|| panic!("{}", out.js));
    let body = &out.js[at..];
    assert!(
        body.contains("st(") && body.contains("data-testid=\\\"card\\\""),
        "expected st() inside defer=\"shown\" body:\n{body}"
    );
}

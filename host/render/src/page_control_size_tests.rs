use super::*;

#[test]
fn runtime_style_strips_deferred_control_size_font_size_inline() {
    use exact_web::document::{project_for_js_with, project_tree, NodeTables, Writing};
    let source = "\
style Compact
  -exact-control-size = \"small\"
style Plain
  opacity = 1
component App
  state dense = false
  view
    column
      input testId=\"media-12\" font-size=\"12px\" value=\"a\" aria-label=\"M\"
        @media (min-width: 600px)
          -exact-control-size = \"small\"
      select testId=\"cond-unset\" class=(dense ? Compact : Plain) font-size=\"unset\" value=\"a\" aria-label=\"C\"
        option \"A\" value=\"a\"
";
    let plan = contract::compile(source).unwrap();
    let tables = NodeTables::parse(
        br#"{"plan":"","sites":false,"media":{"1":1},"nodes":{"1":{"class":1,"attrs":[]},"2":{"class":2,"attrs":[]}}}"#,
    )
    .unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (mut host, _) = exact_runner::page::defer_media(true, || {
        exact_web::Host::boot(&plan.encode(), (), Default::default(), "/")
    })
    .unwrap();
    let doc = project_for_js_with(host.runner(), host.location(), Some(&tables)).unwrap();
    let tree = host.runner_mut().document_tree().unwrap();
    let (free, _) = project_tree(
        &tree,
        host.runner(),
        Writing {
            js_target: true,
            tables: Some(&tables),
            ..Writing::at(host.location())
        },
    )
    .unwrap();
    assert_eq!(free.root, doc.root);
    assert_eq!(free.held, doc.held);
    assert!(!doc.root.contains(" style=\""), "{}", doc.root);
    let shell = "<style>#exact-root#exact-root{.c1{font-size:max(var(--exact-control-floor,0px),12px);}.c2{opacity:1;font-size:max(var(--exact-control-floor,0px),1em);}.c3{--exact-control-authored-font-size:min(24px, infinity * (-16px + max(1rem, 16px)));font-size:max(var(--exact-control-floor,0px),var(--exact-control-authored-font-size));}}</style>";
    let (mut out_root, mut out_held) = (String::new(), String::new());
    for_runtime_pair(
        &mut out_root,
        &mut out_held,
        &doc.root,
        &doc.held,
        &classes(shell),
    );
    let math_html = "<input class=\"c3\" style=\"--exact-control-authored-font-size:min(24px, infinity * (-16px + max(1rem, 16px)));font-size:max(var(--exact-control-floor,0px),var(--exact-control-authored-font-size));\">";
    for_runtime(&mut out_root, math_html, &classes(shell));
    assert!(
        !out_root.contains("font-size:")
            && !out_root.contains("--exact-control-authored-font-size:")
            && !out_held.contains("font-size:")
            && !out_held.contains("--exact-control-authored-font-size:"),
        "deferred control-size font-size leaked: root={out_root} held={out_held}"
    );
}

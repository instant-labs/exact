//! Compiler and emitter contract tests enforcing strict CSP (`style-src-attr 'none'`),
//! zero `[style*=]` / `:has()` selectors in emitted CSS, and early hero image HTML/dimensions.

use exact_web::document::{project_for_js_with, NodeTables};

#[test]
fn served_html_emits_zero_inline_style_attributes_across_components() {
    let source = "\
component App
  state hot = true
  state items = [\"alpha\", \"beta\"]
  action flip
    hot = !hot
  view
    column padding=16 gap=8
      button \"Toggle\" press=flip background-color=(hot ? \"#112233\" : \"#445566\") color=\"#ffffff\" testId=\"btn\"
      text \"**Bold** and _italic_ and `code`\" markup=\"markdown\" testId=\"md\"
      list
        for item in items key=item
          row padding=8 opacity=(hot ? 1 : 0.5)
            text item
      svg width=24 height=24 viewBox=\"0 0 24 24\"
        path d=\"M0 0H24V24H0Z\" fill=(hot ? \"#ff0000\" : \"#0000ff\")
      image \"symbol:star\" width=16 height=16 color=\"#223344\"
";
    let plan = contract::compile(source).unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let tables = NodeTables::parse(out.nodes.as_bytes()).unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (host, _) = exact_web::Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();

    let js_doc = project_for_js_with(host.runner(), host.location(), Some(&tables)).unwrap();
    let bare_doc = host.document().unwrap();

    for (label, doc) in [("js", &js_doc), ("bare", &bare_doc)] {
        assert!(
            !doc.root.contains(" style=\""),
            "{label} root must emit zero inline style attributes:\n{}",
            doc.root
        );
        assert!(
            !doc.held.contains(" style=\""),
            "{label} held must emit zero inline style attributes:\n{}",
            doc.held
        );
    }
    assert!(
        js_doc.held.contains("<style data-exact-dyn>")
            && js_doc.held.contains("#exact-root#exact-root .xd1{"),
        "dynamic declarations must be interned into <style data-exact-dyn>:\n{}",
        js_doc.held
    );
    // Static classes in `nodes.json` must use content-addressed `c_<hex>` names.
    let parsed: serde_json::Value = serde_json::from_str(&out.nodes).unwrap();
    let mut saw_hashed = false;
    for entry in parsed["nodes"].as_object().unwrap().values() {
        if let Some(cls) = entry["class"].as_str() {
            assert!(
                cls.starts_with("c_") || cls.starts_with("ci_"),
                "expected content-addressed class name, got `{cls}`"
            );
            saw_hashed = true;
        }
    }
    assert!(saw_hashed, "expected at least one content-addressed class");
}

#[test]
fn base_sheets_and_emitted_css_contain_zero_style_attr_or_forbidden_has_selectors() {
    for (name, sheet) in [
        ("host/web/index.html", include_str!("../../web/index.html")),
        (
            "host/web/neutral.css",
            include_str!("../../web/neutral.css"),
        ),
    ] {
        for forbidden in [
            "[style*=",
            "[style$=",
            "[style^=",
            "[style=",
            ":has([style",
            "html:has(",
            ":root:has(",
            "body:has(",
        ] {
            assert!(
                !sheet.contains(forbidden),
                "{name} must not contain `{forbidden}` selector"
            );
        }
    }

    let source = "\
style Card
  padding = 12
  background-color = \"#ffffff\"
  :hover
    opacity = 0.9
  :active
    -exact-press-scale = 0.98

component App
  state open = false
  action toggle
    open = !open
  view
    column padding=16
      @media (min-width: 768px)
        padding = 32
      button class=Card press=toggle
        text \"Press\"
      if open
        text \"Shown\" color=\"#111111\"
";
    let plan = contract::compile(source).unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    for forbidden in ["[style", ":has("] {
        assert!(
            !out.css.contains(forbidden),
            "compiler-emitted CSS must not contain `{forbidden}`:\n{}",
            out.css
        );
    }
}

#[test]
fn hero_image_emits_literal_url_and_dimensions_in_compiled_output() {
    let source = "\
component App
  state cards = [\"a\", \"b\"]
  view
    column
      image \"assets/hero.webp\" width=640 height=360 alt=\"Hero banner\" testId=\"hero\"
      for card in cards key=card
        image \"assets/thumb.webp\" width=80 height=80 alt=card
";
    let plan = contract::compile(source).unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let tables = NodeTables::parse(out.nodes.as_bytes()).unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (host, _) = exact_web::Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    let doc = project_for_js_with(host.runner(), host.location(), Some(&tables)).unwrap();

    let hero = doc.hero_image.as_ref().expect("hero image detected");
    assert_eq!(hero.src, "assets/hero.webp");

    let at = doc.root.find("data-testid=\"hero\"").unwrap();
    let open =
        &doc.root[doc.root[..at].rfind('<').unwrap()..at + doc.root[at..].find('>').unwrap() + 1];
    assert!(open.starts_with("<img "), "{open}");
    assert!(
        open.contains("fetchpriority=\"high\"") || hero.priority_at.is_some(),
        "hero image must emit fetchpriority=\"high\" or record insertion offset: {open}"
    );
    assert!(
        open.contains("src=\"assets/hero.webp\""),
        "hero <img> must emit literal URL: {open}"
    );
    assert!(
        !open.contains("loading=\"lazy\""),
        "hero <img> must not be lazy-loaded: {open}"
    );
    assert!(
        !open.contains(" style=\""),
        "hero <img> must not emit inline style attribute: {open}"
    );

    // Hero dimensions must be declared in its static content-addressed class rule.
    let cls_start = open.find(" class=\"").expect("hero has static class") + 8;
    let cls_end = cls_start + open[cls_start..].find('"').unwrap();
    let hero_class = open[cls_start..cls_end]
        .split_whitespace()
        .find(|c| c.starts_with("c_"))
        .expect("hero has content-addressed static class");
    let rule_prefix = format!(".{hero_class}{{");
    let rule_rest = out
        .css
        .split_once(&rule_prefix)
        .expect("hero static class rule exists in emitted CSS")
        .1;
    let rule_body = &rule_rest[..rule_rest.find('}').unwrap()];
    assert!(
        rule_body.contains("width:640px;") && rule_body.contains("height:360px;"),
        "hero class rule must declare explicit width/height dimensions: {rule_body}"
    );
}

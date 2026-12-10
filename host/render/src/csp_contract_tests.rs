//! Render-layer contract tests enforcing strict CSP (`style-src-attr 'none'`),
//! zero served inline `style="..."` attributes, hoisted `.xdN` styles, and early
//! hero image preload + dimensions in rendered HTML.

use crate::csp::{extract_inline_style_hashes, resolve};
use crate::{page_with_rules, render};
use exact_web::document::Site;
use std::time::Duration;

struct Nothing;

impl exact_runner::DataSource for Nothing {
    fn query(
        &mut self,
        name: &str,
        _: &[exact_plan::Value],
    ) -> Result<exact_plan::Value, exact_runner::DataError> {
        Err(exact_runner::DataError::UnknownSource(name.into()))
    }
}

#[test]
fn rendered_page_enforces_strict_csp_zero_style_attrs_and_early_hero_html() {
    let source = "\
component App
  state accent = \"#2563eb\"
  view
    column padding=16
      image \"assets/hero.webp\" width=640 height=360 alt=\"Hero\" testId=\"hero\"
      text \"Welcome\" color=accent
";
    let plan = contract::compile(source).unwrap();
    let rendered = render(
        &plan,
        || Nothing,
        Default::default(),
        "/",
        &Site::default(),
        Duration::from_secs(5),
    )
    .unwrap();

    let shell = concat!(
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n",
        "<title>App</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n",
        "<link rel=\"modulepreload\" href=\"./app.js\">\n",
        "<style>body{margin:0}#exact-root#exact-root{.c_hero0001{width:640px;height:360px;}}</style>\n",
        "<div id=\"exact-root\"></div>\n",
        "<script type=\"module\" data-entry src=\"./app.js\"></script>\n"
    );
    let rules = r#"[["","body{margin:0}",[[]]]]"#;
    let html = page_with_rules(shell, rules, &rendered).unwrap();

    // Zero inline `style="..."` attributes anywhere in the served document.
    assert!(
        !html.contains(" style=\""),
        "rendered HTML must carry zero inline style attributes:\n{html}"
    );

    // Early `<style data-exact-page>`, hoisted `<style data-exact-dyn>`, and hero preload
    // must all land before `<div id="exact-root">`.
    let page_style_at = html
        .find("<style data-exact-page>")
        .expect("<style data-exact-page> emitted");
    let dyn_style_at = html
        .find("<style data-exact-dyn>")
        .expect("<style data-exact-dyn> emitted");
    let preload_tag =
        "<link rel=\"preload\" as=\"image\" href=\"assets/hero.webp\" fetchpriority=\"high\">";
    let preload_at = html.find(preload_tag).expect("hero preload emitted");
    let root_at = html
        .find("<div id=\"exact-root\">")
        .expect("#exact-root emitted");
    assert!(page_style_at < root_at, "{html}");
    assert!(dyn_style_at < root_at, "{html}");
    assert!(preload_at < root_at, "{html}");

    // Hero `<img>` carries literal URL, `fetchpriority="high"`, and its width/height declarations
    // are active before `#exact-root` via `<style data-exact-dyn>` (without inline `style=`).
    let hero_img_at = html
        .find("<img fetchpriority=\"high\"")
        .expect("hero img carries fetchpriority=high");
    assert!(hero_img_at > root_at, "{html}");
    let hero_end = hero_img_at + html[hero_img_at..].find('>').unwrap() + 1;
    let hero_tag = &html[hero_img_at..hero_end];
    assert!(hero_tag.contains("src=\"assets/hero.webp\""), "{hero_tag}");
    assert!(!hero_tag.contains(" style=\""), "{hero_tag}");

    let dyn_end = dyn_style_at + html[dyn_style_at..].find("</style>").unwrap();
    let dyn_body = &html[dyn_style_at..dyn_end];
    assert!(
        dyn_body.contains("width:640px;") && dyn_body.contains("height:360px;"),
        "hero intrinsic width/height declarations must be active in early <style data-exact-dyn>: {dyn_body}"
    );

    // Strict CSP policy extended with per-page `<style>` hashes admits every `<style>` element
    // in `html`, forbids `'unsafe-inline'`, and enforces `style-src-attr 'none'`.
    let dist =
        std::env::temp_dir().join(format!("exact-render-csp-contract-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dist);
    std::fs::create_dir_all(&dist).unwrap();
    let base = resolve("", &dist, shell, None).unwrap();
    let hashes = extract_inline_style_hashes(&html);
    assert!(
        hashes.len() >= 2,
        "expected page and dyn style hashes: {hashes:?}"
    );
    let policy = base.with_extra_style_hashes(&hashes);
    let enforce = policy.enforce.as_ref().unwrap();
    assert_eq!(
        enforce.get("style-src-attr").unwrap(),
        &vec!["'none'".to_owned()]
    );
    let style_elem = enforce.get("style-src-elem").unwrap();
    for hash in &hashes {
        assert!(
            style_elem.contains(hash),
            "style-src-elem missing hash {hash}: {style_elem:?}"
        );
    }
    let header = policy.enforce_header().unwrap();
    assert!(!header.contains("'unsafe-inline'"), "{header}");
    let _ = std::fs::remove_dir_all(&dist);
}

#[test]
fn base_sheets_contain_zero_style_attr_or_root_has_selectors() {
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
}

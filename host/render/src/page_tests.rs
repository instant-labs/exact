use super::*;

#[test]
fn a_js_pages_checkpoint_names_its_document_path() {
    let shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>Blog</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
    let js = Js::of(shell).unwrap();
    for (location, path) in [
        ("/", "/"),
        ("/site/docs", "/site/docs"),
        ("/site//docs/?q=guide", "/site/docs"),
        ("/books/a&b|c", "/books/a&amp;b%7Cc"),
    ] {
        let checkpoint = serde_json::json!({ "location": location }).to_string();
        let html = body_close_js(
            shell,
            &js,
            "",
            "0",
            exact_plan::ActivatePolicy::Interaction,
            "",
            (location, &checkpoint),
            None,
            None,
        );
        assert!(html.contains(&format!(" data-path=\"{path}\" ")), "{html}");
    }
}

/// A streamed page's head went before its render found the page's
/// scroller: the rest marks `<html>` with the one script the CSP admits.
#[test]
fn launch_image_preloads_are_stripped_from_rendered_js_pages() {
    let shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>App</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"preload\" as=\"image\" href=\"./launch-abc123.png\" media=\"(prefers-color-scheme: light)\" data-exact-launch>\n<link rel=\"preload\" as=\"image\" href=\"./launch-def456.png\" media=\"(prefers-color-scheme: dark)\" data-exact-launch>\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{margin:0}html:has(#exact-root:empty)::before{content:\"\"}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
    let js = Js::of(shell).unwrap();
    for preload in [true, false] {
        let head = head_js(shell, &js, "en", "ltr", preload, false, false);
        assert!(
            !head.contains("data-exact-launch"),
            "preload={preload}: {head}"
        );
        assert!(
            !head.contains("launch-abc123.png"),
            "preload={preload}: {head}"
        );
        assert!(
            !head.contains("launch-def456.png"),
            "preload={preload}: {head}"
        );
        assert_eq!(
            head.contains("modulepreload"),
            preload,
            "preload={preload}: {head}"
        );
    }
}

#[test]
fn a_streamed_page_marks_its_scroller_after_the_head() {
    let shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>Blog</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{margin:0}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
    let mut rendered = Rendered {
        document: exact_web::document::Document {
            lang: "en".into(),
            dir: "ltr".into(),
            root: "<div></div>".into(),
            held: String::new(),
            viewport_fit: None,
            interactive_widget: None,
            head: Default::default(),
            route_title: None,
            keyframes: String::new(),
            scroll_document: true,
            hero_image: None,
            shown_views: Vec::new(),
            controls: Vec::new(),
        },
        head: String::new(),
        checkpoint: "{}".into(),
        seed: None,
        digest: "0".into(),
        state: Default::default(),
        settled: crate::Settled::Complete,
        activate: exact_plan::ActivatePolicy::Inferred,
        wake: String::new(),
        runtime_form: false,
        chooses_scheme: false,
        persisted_state: (Vec::new(), Vec::new()),
        drew: false,
        failed: Vec::new(),
        settle_ms: 0.0,
        project_ms: 0.0,
    };
    let js = Js::of(shell).unwrap();
    let head = head_js(shell, &js, "en", "ltr", true, false, false);
    assert!(head.contains("<html lang=\"en\" dir=\"ltr\">"), "{head}");
    let mark = format!("<script>{}</script>", scroll_document_js());
    let rest = body_js(shell, &js, &rendered, false, false, None);
    assert!(rest.find(&mark).unwrap() < rest.find("<div id=\"exact-root\">").unwrap());
    assert!(!body_js(shell, &js, &rendered, false, true, None).contains(&mark));
    rendered.document.scroll_document = false;
    assert!(!body_js(shell, &js, &rendered, false, false, None).contains(&mark));
}

/// LLP 1048.000 D3: the app's `host.web.head`, which the build writes
/// after the shell's sheet, is in every page's head once, whether the
/// page carries the whole sheet or only its own rules, and whatever
/// its entries' text says: a script's text that spells the root, the
/// entry or a preload line is not taken for the shell's own.
#[test]
fn a_page_keeps_the_apps_head_entries_after_the_sheet() {
    let entries = concat!(
        "<script async src=\"https://a.example/t.js\"></script>\n<script>x('<style>p{}</style>')</script>\n",
        "<script>const r = '<div id=\"exact-root\"></div>', p = `<link rel=\"modulepreload\" href=\"./x.js\">\n`;</script>\n",
    );
    let shell = format!("<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>Blog</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{{margin:0}}</style>\n{entries}<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n");
    for rules in [None, Some("[]")] {
        let js = Js::of(&shell).unwrap();
        let js = match rules {
            Some(rules) => js.with_rules(rules).unwrap(),
            None => js,
        };
        for preload in [true, false] {
            let head = head_js(&shell, &js, "en", "ltr", preload, false, false);
            assert_eq!(head.matches(entries).count(), 1, "{head}");
            assert_eq!(head.contains("p{margin:0}"), rules.is_none(), "{head}");
        }
    }
}

/// The shell's root, entry and preloads are the ones outside every
/// script element: a script before the root (a `host.web.head` entry),
/// one after it, an `--inline` shell's bundle in the entry's place, or
/// all of them may spell the root, whole or only its opening tag, and
/// the page's document, the `portal` holder after it, and its checkpoint
/// still go in the shell's own.
#[test]
fn the_shells_places_are_outside_its_scripts() {
    let head = "<script>const r = '<div id=\"exact-root\"></div>';</script>\n";
    let svg =
        "<svg><script><![CDATA[const r = '<div id=\"exact-root\"></div>';]]></script></svg>\n";
    let after = "<script>const a = '<div id=\"exact-root\"';</script>\n";
    let external = "<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
    let inline = "<script type=\"module\" data-entry=\"./app.js\">const b = '<div id=\"exact-root\"></div>', c = '<div id=\"exact-root\"';</script>\n";
    for (head, after, entry) in [
        (head, "", external),
        (svg, "", external),
        ("", after, external),
        (head, after, external),
        ("", "", inline),
        (head, after, inline),
    ] {
        let shell = format!("<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>Blog</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{{margin:0}}</style>\n{head}<div id=\"exact-root\"></div>\n{after}{entry}");
        assert!(is_js(&shell), "{shell}");
        let js = Js::of(&shell).unwrap();
        let rendered = Rendered {
            document: exact_web::document::Document {
                lang: "en".into(),
                dir: "ltr".into(),
                root: "<p>PAGE</p>".into(),
                held: "<div data-exact-portals inert style=\"display:none\"><p>HELD</p></div>"
                    .into(),
                viewport_fit: None,
                interactive_widget: None,
                head: Default::default(),
                route_title: None,
                keyframes: String::new(),
                scroll_document: false,
                hero_image: None,
                shown_views: Vec::new(),
                controls: Vec::new(),
            },
            head: String::new(),
            checkpoint: "{}".into(),
            seed: None,
            digest: "0".into(),
            state: Default::default(),
            settled: crate::Settled::Complete,
            activate: exact_plan::ActivatePolicy::Inferred,
            wake: String::new(),
            runtime_form: false,
            chooses_scheme: false,
            persisted_state: (Vec::new(), Vec::new()),
            drew: false,
            failed: Vec::new(),
            settle_ms: 0.0,
            project_ms: 0.0,
        };
        let page = head_js(&shell, &js, "en", "ltr", false, false, false)
            + &body_js(&shell, &js, &rendered, false, false, None);
        for script in [head, after].into_iter().filter(|s| !s.is_empty()) {
            assert_eq!(page.matches(script).count(), 1, "{page}");
        }
        // The entry's place holds the checkpoint, which names the entry
        // for the capture script to load.
        assert!(!page.contains(entry), "{page}");
        assert!(page.contains(" data-entry=\"./app.js\""), "{page}");
        // The `portal` holder follows the root, as portal.js keeps it.
        let root = page
            .find(concat!(
                "<div id=\"exact-root\"><p>PAGE</p></div>",
                "<div data-exact-portals inert style=\"display:none\"><p>HELD</p></div>"
            ))
            .expect(&page);
        let checkpoint = "<script type=\"application/vnd.exact.checkpoint\"";
        assert_eq!(page.matches(checkpoint).count(), 1, "{page}");
        assert!(root < page.find(checkpoint).unwrap(), "{page}");
        assert!(head.is_empty() || page.find(head).unwrap() < root, "{page}");
    }
}

/// What only spells a script tag is not one: a title, a sheet, a
/// comment or an attribute value holding `<script` (an app named
/// "Learn <script> tags", a head entry's `meta`) leaves the shell's
/// root and entry where they are, and the shell a JavaScript one.
#[test]
fn a_script_tag_in_a_title_sheet_comment_or_attribute_is_not_one() {
    for title in ["Learn <script> tags", "Learn &lt;script> tags"] {
        let shell = format!("<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>{title}</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<!-- <script> -->\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p::after{{content:\"<script>\"}}</style>\n<meta name=\"x\" content=\"<script>\" data-y='<script>'>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n");
        assert!(is_js(&shell), "{shell}");
        let js = Js::of(&shell).unwrap();
        assert_eq!(
            &shell[js.at.root..js.at.root_end],
            "<div id=\"exact-root\"></div>"
        );
        assert_eq!(
            &shell[js.at.entry.clone()],
            "<script type=\"module\" data-entry src=\"./app.js\"></script>"
        );
        assert_eq!(preloads(&shell, &js.at).len(), 1, "{shell}");
    }
}

/// An element keeps inline only what its class does not carry: nothing for a static node, its bound rows
/// otherwise. A style with no class, or with a class the sheet lacks, stays whole: no class is guessed from it.
#[test]
fn a_classed_elements_style_is_what_its_class_lacks() {
    let shell =
        "<style>#exact-root#exact-root{.c1{overflow:hidden;}.c4{color:red;padding:8px;}}</style>";
    let root = concat!(
        "<div class=\"c1\" style=\"overflow:hidden;\"></div>",
        "<div style=\"color:blue;padding:8px;\" class=\"c4\"></div>",
        "<div style=\"overflow:hidden;\"></div>",
        "<div class=\"mine\" style=\"overflow:hidden;\"></div>",
    );
    let mut out = String::new();
    for_runtime(&mut out, root, &classes(shell));
    assert_eq!(
        out,
        concat!(
            "<div class=\"c1\"></div>",
            "<div style=\"color:blue;\" class=\"c4\"></div>",
            "<div style=\"overflow:hidden;\"></div>",
            "<div class=\"mine\" style=\"overflow:hidden;\"></div>",
        )
    );
}

/// LLP 1047.003 D6: the shell's preload of the TypeScript seam is the
/// shell's alone; a page's head keeps the entry's, at low priority.
#[test]
fn a_page_head_leaves_out_the_seams_preload() {
    let shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>Site</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<link rel=\"modulepreload\" href=\"./ts-data.js\" data-exact-asks>\n<style></style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
    let js = Js::of(shell).unwrap();
    let head = head_js(shell, &js, "en", "ltr", true, false, false);
    assert!(
        head.contains("<link rel=\"modulepreload\" href=\"./app.js\" fetchpriority=\"low\">\n"),
        "{head}"
    );
    assert!(!head.contains("ts-data.js"), "{head}");
}

/// LLP 1069.000 D2, LLP 1115.000 D4.6: a rendered page's `<html lang>`
/// comes from the plan (resolved table, else `Plan::manifest_lang()`,
/// defaulting to `"en"`), never from the shell's `<html lang>`.
#[test]
fn a_rendered_page_uses_the_plans_lang_over_the_shells() {
    let shell = "<!doctype html>\n<html lang=\"pt-BR\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>Olá</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<style></style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
    let js = Js::of(shell).unwrap();
    let head = head_js(shell, &js, "en", "ltr", true, false, false);
    assert!(head.contains("<html lang=\"en\" dir=\"ltr\">"), "{head}");
    let head = head_js(shell, &js, "", "ltr", true, false, false);
    assert!(head.contains("<html lang=\"en\" dir=\"ltr\">"), "{head}");
    let head = head_js(shell, &js, "fr", "ltr", true, false, false);
    assert!(head.contains("<html lang=\"fr\" dir=\"ltr\">"), "{head}");
    assert_eq!(lang_attr(""), "en");
    assert_eq!(lang_attr("pt-BR"), "pt-BR");
    assert_eq!(lang_attr("a\"b"), "a&quot;b");
}

#[test]
fn wasm_page_emits_exact_state_meta_only_for_persisted_slots() {
    let shell = concat!(
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n",
        "<title>Exact</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n",
        "<!-- Fetched in parallel -->\n",
        "<link rel=\"preload\" href=\"./app.wasm\" as=\"fetch\" crossorigin>\n",
        "<link rel=\"modulepreload\" href=\"./navigation.js\">\n",
        "<style></style>\n<div id=\"exact-root\"></div>\n",
        "<script type=\"module\" src=\"./glue.js\"></script>\n",
    );
    let mut rendered = Rendered {
        document: exact_web::document::Document {
            lang: "en".into(),
            dir: "ltr".into(),
            root: "<div></div>".into(),
            held: String::new(),
            viewport_fit: None,
            interactive_widget: None,
            head: Default::default(),
            route_title: None,
            keyframes: String::new(),
            scroll_document: false,
            hero_image: None,
            shown_views: Vec::new(),
            controls: Vec::new(),
        },
        head: "<title>App</title><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">".into(),
        checkpoint: "{}".into(),
        seed: None,
        digest: "0".into(),
        state: Default::default(),
        settled: crate::Settled::Complete,
        activate: exact_plan::ActivatePolicy::Interaction,
        wake: String::new(),
        runtime_form: false,
        chooses_scheme: false,
        persisted_state: (Vec::new(), Vec::new()),
        drew: false,
        failed: Vec::new(),
        settle_ms: 0.0,
        project_ms: 0.0,
    };
    let plain = page(shell, &rendered).unwrap();
    assert!(!plain.contains("meta name=\"exact-state\""), "{plain}");

    rendered.persisted_state = (vec!["tone".into()], vec!["draft".into()]);
    let with_state = page(shell, &rendered).unwrap();
    assert!(
        with_state.contains(
            "<meta name=\"exact-state\" content=\"exact.state.\" data-app=\"tone\" data-window=\"draft\">\n"
        ),
        "{with_state}"
    );

    let scoped_shell = shell.replace(
        "<title>Exact</title>\n",
        "<meta name=\"exact-state\" content=\"exact.app/com.exact.alpha/state.\">\n<title>Exact</title>\n",
    );
    let scoped_state = page(&scoped_shell, &rendered).unwrap();
    assert!(
        scoped_state.contains(
            "<meta name=\"exact-state\" content=\"exact.app/com.exact.alpha/state.\" data-app=\"tone\" data-window=\"draft\">\n"
        ),
        "{scoped_state}"
    );
    rendered.persisted_state = (Vec::new(), Vec::new());
    let scoped_plain = page(&scoped_shell, &rendered).unwrap();
    assert!(
        !scoped_plain.contains("meta name=\"exact-state\""),
        "{scoped_plain}"
    );
}

#[test]
fn only_a_page_that_does_not_wait_for_interaction_names_its_webmcp_tools_before_the_capture_script()
{
    use exact_plan::ActivatePolicy::{Idle, Inferred, Interaction, Never};
    let shell = |meta: &str| {
        format!("<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n{meta}<title>App</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{{margin:0}}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n")
    };
    let mut rendered = Rendered {
        document: exact_web::document::Document {
            lang: "en".into(),
            dir: "ltr".into(),
            root: "<div></div>".into(),
            held: String::new(),
            viewport_fit: None,
            interactive_widget: None,
            head: Default::default(),
            route_title: None,
            keyframes: String::new(),
            scroll_document: false,
            hero_image: None,
            shown_views: Vec::new(),
            controls: Vec::new(),
        },
        head: "<title>App</title>".into(),
        checkpoint: "{}".into(),
        seed: None,
        digest: "0".into(),
        state: Default::default(),
        settled: crate::Settled::Complete,
        activate: Inferred,
        wake: String::new(),
        runtime_form: false,
        chooses_scheme: false,
        persisted_state: (Vec::new(), Vec::new()),
        drew: false,
        failed: Vec::new(),
        settle_ms: 0.0,
        project_ms: 0.0,
    };
    for (meta, activate, named) in [
        (WEBMCP_META, Inferred, true),
        (WEBMCP_META, Idle, true),
        (WEBMCP_META, Never, false),
        (WEBMCP_META, Interaction, false),
        ("", Idle, false),
    ] {
        rendered.activate = activate;
        let html = page(&shell(meta), &rendered).unwrap();
        assert_eq!(
            html.matches(WEBMCP_META).count(),
            usize::from(named),
            "{activate:?}: {html}"
        );
        if named {
            assert!(
                html.find(WEBMCP_META) < html.find("<script>"),
                "{activate:?}: {html}"
            );
        }
    }
    let offering = shell(WEBMCP_META);
    let js = Js::of(&offering).unwrap();
    for preload in [true, false] {
        let head = head_js(&offering, &js, "en", "ltr", preload, false, false);
        assert_eq!(head.contains(WEBMCP_META), preload, "{head}");
    }
}

#[test]
fn preloads_early_sends_webmcp_head_for_undeclared_route_offering_web_tools() {
    use exact_plan::ActivatePolicy::{Idle, Interaction};
    let src = "routes nav\n  home \"/\" render=build\n  quiet \"/quiet\" render=build activate=interaction\ncomponent App\n  state n = 0\n  action ping\n    n = n + 1\n  tool ping writes \"Ping.\" = ping\n  view\n    text \"Hello\"\n";
    let plain = contract::compile(src).unwrap();
    assert!(!preloads_early(&plain, "/"));
    assert!(!preloads_early(&plain, "/quiet"));

    let mut with_tool = plain.clone();
    with_tool.set_tool_face(0, r#"{"doors":["web"]}"#);
    assert!(preloads_early(&with_tool, "/"));
    assert!(!preloads_early(&with_tool, "/quiet"));

    // Offering web tools must still infer `Idle` (not `Inferred`/eager) on the undeclared route.
    let (policy, wake) = crate::activation(
        &with_tool,
        "/",
        &Default::default(),
        &Default::default(),
        false,
        &Default::default(),
        true,
    );
    assert_eq!(policy, Idle);
    assert!(wake.is_empty());
    let (quiet_policy, _) = crate::activation(
        &with_tool,
        "/quiet",
        &Default::default(),
        &Default::default(),
        false,
        &Default::default(),
        true,
    );
    assert_eq!(quiet_policy, Interaction);

    let shell = format!("<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n{WEBMCP_META}<title>App</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{{margin:0}}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n");
    let js = Js::of(&shell).unwrap();
    let head = head_js(
        &shell,
        &js,
        "en",
        "ltr",
        preloads_early(&with_tool, "/"),
        false,
        false,
    );
    assert!(head.contains(WEBMCP_META), "{head}");
    assert!(head.contains("modulepreload"), "{head}");
}

#[test]
fn a_shown_deferred_body_preloads_its_module() {
    let shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>App</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
    let js = Js::of(shell)
        .unwrap()
        .with_views(r#"{"7":"view-e7-abc.js","9":"view-e9-def.js"}"#)
        .unwrap();
    let mut open = format!("<head></head>{}", root_open(shell));
    preload_views(&mut open, shell, &js, &[7]);
    assert_eq!(
        open,
        format!(
            "<head></head><link rel=\"modulepreload\" href=\"./view-e7-abc.js\" fetchpriority=\"low\">{}",
            root_open(shell)
        )
    );
    for views in [&[][..], &[8]] {
        let mut open = root_open(shell).to_string();
        preload_views(&mut open, shell, &js, views);
        assert_eq!(open, root_open(shell), "{views:?}");
    }
    for wrong in ["not json", r#"{"x":"view-e7-abc.js"}"#] {
        assert!(Js::of(shell).unwrap().with_views(wrong).is_err(), "{wrong}");
    }
}

/// A page drawn under a seed its server said names the seed on its checkpoint and carries the
/// checkpoint inline, past the size a server keeps for the page to fetch; an unseeded page names
/// none and its large checkpoint is fetched.
#[test]
fn a_seeded_page_names_its_seed_on_its_inline_checkpoint() {
    let shell = "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/\">\n<title>App</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n";
    let js = Js::of(shell).unwrap();
    let checkpoint = format!(
        "{{\"location\":\"/\",\"time\":1,\"logic\":null,\"answers\":[[\"a\",\"s\",[],\"{}\"]]}}",
        "x".repeat(1025)
    );
    let mut rendered = Rendered {
        document: exact_web::document::Document {
            lang: "en".into(),
            dir: "ltr".into(),
            root: "<p>PAGE</p>".into(),
            held: String::new(),
            viewport_fit: None,
            interactive_widget: None,
            head: Default::default(),
            route_title: None,
            keyframes: String::new(),
            scroll_document: false,
            hero_image: None,
            shown_views: Vec::new(),
            controls: Vec::new(),
        },
        head: String::new(),
        checkpoint: checkpoint.clone(),
        seed: Some(4_294_967_295.0),
        digest: "0".into(),
        state: Default::default(),
        settled: crate::Settled::Complete,
        activate: exact_plan::ActivatePolicy::Interaction,
        wake: String::new(),
        runtime_form: false,
        chooses_scheme: false,
        persisted_state: Default::default(),
        drew: false,
        failed: Vec::new(),
        settle_ms: 0.0,
        project_ms: 0.0,
    };
    let store = Checkpoints::default();
    let page = body_js(shell, &js, &rendered, false, false, Some(&store));
    assert!(
        page.contains(&format!(" data-seed=\"4294967295\">{checkpoint}</script>")),
        "{page}"
    );
    assert!(!page.contains("data-src"), "{page}");
    rendered.seed = None;
    let page = body_js(shell, &js, &rendered, false, false, Some(&store));
    assert!(!page.contains("data-seed"), "{page}");
    assert!(page.contains(" data-src=\"/.exact/checkpoint/"), "{page}");
    assert!(!page.contains(&checkpoint), "{page}");
}

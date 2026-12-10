//! @ref LLP 1121 D7 — the app's modes on the JS target: varying tokens as
//! custom properties, one rule per tuple, and the boundaries' attributes.

/// The JS target's output for an app directory holding `design` and `view`.
fn emitted(tag: &str, design: &str, view: &str) -> crate::emit::Output {
    let dir = std::env::temp_dir().join(format!("exact-web-js-modes-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.forma"), design).unwrap();
    std::fs::write(dir.join("app.contract"), view).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    out
}

const DESIGN: &str = "forma t\n\naxes\n  dark-style = black | dim  under scheme=dark\n\ntheme\n  surface.card = light-dark(#ffffff, #000000)\n    when dark-style=dim: light-dark(#ffffff, #15202b)\n  text.primary = light-dark(#0f1419, #e7e9ea)\n    when dark-style=dim: light-dark(#0f1419, #f7f9f9)\n  brand = #c8102e\n";

#[test]
fn a_varying_token_is_a_property_declared_by_each_tuples_rule() {
    let out = emitted(
        "rules",
        DESIGN,
        "component App\n  view\n    column background-color=\"surface.card\" color=\"text.primary\"\n      text \"a\" color=\"brand\"\n      text \"b\" text-shadow=\"0 1px 2px surface.card\"\n",
    );
    let css = &out.css;
    assert!(
        css.contains("background-color:var(--x-surface-card)"),
        "{css}"
    );
    assert!(css.contains("color:var(--x-text-primary)"), "{css}");
    assert!(
        css.contains("text-shadow:0px 1px 2px var(--x-surface-card);"),
        "{css}"
    );
    // A token that does not vary stays its value.
    assert!(
        css.contains("color:rgba(200,16,46,1)") || css.contains("#c8102eff"),
        "{css}"
    );
    let black = css
        .find(":root,[data-x-modes=\"dark-style=black\"]{")
        .expect(css);
    let dim = css.find("[data-x-modes=\"dark-style=dim\"]{").expect(css);
    assert!(black < dim, "{css}");
    assert!(
        css[black..dim].contains("--x-surface-card:light-dark(#ffffffff, #000000ff);"),
        "{css}"
    );
    assert!(
        css[dim..].contains("--x-surface-card:light-dark(#ffffffff, #15202bff);"),
        "{css}"
    );
    assert!(!css[black..].contains("--x-brand"), "{css}");
    // No sentinel is left in the page.
    assert!(!css.contains("#e1") && !css.contains("rgba(225,"), "{css}");
    assert!(
        out.js
            .contains("import{modes as $modes,Sx}from\"./modes.js\""),
        "{}",
        out.js
    );
    assert!(
        out.js
            .contains("$modes([[\"dark-style\",[\"black\",\"dim\"]]]"),
        "{}",
        out.js
    );
    // What a page rendered ahead wrote inline that the class names a token in.
    assert!(
        out.js.contains(":[\"background-color\",\"color\"]"),
        "{}",
        out.js
    );
}

#[test]
fn a_sentinel_moves_off_a_colour_the_app_writes() {
    let out = emitted(
        "sentinel",
        DESIGN,
        "component App\n  view\n    column background-color=\"#e10000\" color=\"surface.card\"\n      text \"a\" border-color=\"rgba(226, 0, 0, 1)\" border-width=1\n",
    );
    assert!(
        out.css.contains("background-color:rgba(225,0,0,1)"),
        "{}",
        out.css
    );
    assert!(out.css.contains("rgba(226,0,0,1)"), "{}", out.css);
    assert!(
        out.css.contains("color:var(--x-surface-card)"),
        "{}",
        out.css
    );
}

#[test]
fn a_boundary_carries_its_rows_and_pin_and_a_class_its_channels() {
    let out = emitted(
        "boundary",
        DESIGN,
        "component App\n  state pin: string = \"dark-style=dim\"\n  view\n    column color=\"text.primary\"\n      column -exact-mode=\"dark-style=black\" testId=\"black\"\n        text \"a\"\n      column color-scheme=\"light\" color=\"#123456\" testId=\"light\"\n        text \"b\"\n      column -exact-mode=pin testId=\"bound\"\n        text \"c\"\n",
    );
    let js = &out.js;
    assert!(
        js.contains("\"data-x-b\":\"0\",\"data-x-pin\":\"dark-style=black\""),
        "{js}"
    );
    // The Light card sets its own colour, from no token.
    assert!(js.contains("\"data-x-b\":\"1\""), "{js}");
    assert!(
        out.css
            .contains("color:rgba(18,52,86,1);color-scheme:light;display:block;--xi0:-1;"),
        "{}",
        out.css
    );
    assert!(
        out.css
            .contains("color:var(--x-text-primary);position:relative;--xi0:0;"),
        "{}",
        out.css
    );
    assert!(js.contains("P(") && js.contains(",\"data-x-pin\","), "{js}");
    assert!(js.contains("[\"color:var(--x-text-primary)\"]"), "{js}");
}

#[test]
fn a_bound_inherited_colour_says_whether_it_read_a_token() {
    let out = emitted(
        "bound",
        DESIGN,
        "component App\n  state c: string = \"text.primary\"\n  view\n    column color=c fill=c background-color=c\n      text \"a\"\n",
    );
    let js = &out.js;
    assert!(js.contains("Sx(S,"), "{js}");
    assert!(js.contains("\"color\",\"\","), "{js}");
    assert!(js.contains(",0);") && js.contains(",2);"), "{js}");
    // A row no boundary writes again is the plain binding.
    assert!(
        js.contains("S(e") && js.contains("\"background-color\""),
        "{js}"
    );
    // The theme map names a varying token's property, and says it read one.
    assert!(
        js.contains("\"text.primary\":\"var(--x-text-primary)\""),
        "{js}"
    );
    assert!(js.contains("$th=1"), "{js}");
}

#[test]
fn an_accent_naming_token_makes_an_authored_accent_a_boundary() {
    let design = "forma t\n\naxes\n  ink = tint | plain\n\ntheme\n  accent.mix = AccentColor\n    when ink=plain: #000000\n";
    let out = emitted(
        "accent",
        design,
        "component App\n  view\n    column color=\"accent.mix\"\n      column accent-color=\"#00ff00\" testId=\"tinted\"\n        text \"a\"\n",
    );
    assert!(
        out.css.contains("--x-accent-mix:var(--exact-accent"),
        "{}",
        out.css
    );
    assert!(out.js.contains("\"data-x-b\":\"127\""), "{}", out.js);
}

#[test]
fn a_plan_with_no_modes_loads_none() {
    let plan = contract::compile("theme\n  brand = \"#c8102e\"\n\ncomponent App\n  view\n    column color=\"brand\"\n      text \"a\"\n").unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(
        !out.js.contains("modes.js") && !out.js.contains("data-x-"),
        "{}",
        out.js
    );
    assert!(
        !out.css.contains("data-x-modes") && !out.css.contains("--xi"),
        "{}",
        out.css
    );
}

#[test]
fn a_bound_colour_on_a_boundary_is_the_runtimes_to_say() {
    let out = emitted(
        "bound-own",
        DESIGN,
        "component App\n  state c: string = \"#123456\"\n  view\n    column color=\"text.primary\"\n      column -exact-mode=\"dark-style=dim\" color=c testId=\"pin\"\n        text \"a\"\n",
    );
    // Its CSS sets no row: while the binding is unset the row is written again.
    assert!(
        out.js
            .contains("\"data-x-b\":\"0\",\"data-x-pin\":\"dark-style=dim\""),
        "{}",
        out.js
    );
    assert!(out.js.contains("Sx(S,"), "{}", out.js);
}

#[test]
fn an_accent_naming_its_own_token_names_no_property_on_a_boundary() {
    let design = "forma t\n\naxes\n  ink = tint | plain\n\ntheme\n  accent.mix = AccentColor\n    when ink=plain: #000000\n";
    let out = emitted(
        "accent-own",
        design,
        "component App\n  view\n    column\n      column accent-color=\"accent.mix\" testId=\"plain\"\n        text \"a\"\n      column accent-color=\"accent.mix\" -exact-mode=\"ink=plain\" testId=\"pinned\"\n        text \"b\"\n",
    );
    // Elsewhere it reads the token from above, and is no boundary.
    assert!(
        out.css
            .contains("accent-color:var(--x-accent-mix);--exact-accent:var(--x-accent-mix);"),
        "{}",
        out.css
    );
    assert!(
        out.js.contains("\"data-testid\":\"plain\"") && !out.js.contains("\"data-x-b\":\"127\""),
        "{}",
        out.js
    );
    // On a pin, which declares the token, the accent around stands.
    assert_eq!(
        out.css.matches("accent-color:var(--x-accent-mix);").count(),
        2,
        "{}",
        out.css
    );
    assert!(
        out.css
            .matches("--exact-accent:var(--x-accent-mix);")
            .count()
            == 1,
        "{}",
        out.css
    );
}

#[test]
fn each_varying_token_has_its_own_property() {
    let design = "forma t\n\naxes\n  ink = tint | plain\n\ntheme\n  a-b-2 = #000001\n    when ink=plain: #000002\n  a.b = #000003\n    when ink=plain: #000004\n  a-b = #000005\n    when ink=plain: #000006\n";
    let out = emitted(
        "names",
        design,
        "component App\n  view\n    column color=\"a-b-2\" background-color=\"a.b\" border-color=\"a-b\" border-width=1\n      text \"a\"\n",
    );
    let rule = &out.css[out.css.find(":root,").expect(&out.css)..];
    let props: Vec<&str> = rule[..rule.find('}').unwrap()]
        .split(['{', ';'])
        .filter_map(|d| d.split_once(':').map(|(p, _)| p))
        .filter(|p| p.starts_with("--x-"))
        .collect();
    assert_eq!(props.len(), 3, "{rule}");
    assert!(
        props
            .iter()
            .all(|p| props.iter().filter(|q| *q == p).count() == 1),
        "{rule}"
    );
}

#[test]
fn a_literal_clear_sets_no_row() {
    let out = emitted(
        "clear",
        DESIGN,
        "component App\n  view\n    column color=\"text.primary\"\n      column -exact-mode=\"dark-style=dim\" color=\"unset\" testId=\"pin\"\n        text \"a\"\n",
    );
    assert!(
        out.js
            .contains("\"data-x-b\":\"0\",\"data-x-pin\":\"dark-style=dim\""),
        "{}",
        out.js
    );
    assert_eq!(out.css.matches("--xi0:").count(), 1, "{}", out.css);
}

#[test]
fn a_pinned_accent_naming_its_token_declares_the_accent_where_the_token_is_a_colour() {
    let design = "forma t\n\naxes\n  ink = tint | plain\n\ntheme\n  accent.mix = AccentColor\n    when ink=plain: #000000\n";
    let out = emitted(
        "accent-rule",
        design,
        "component App\n  view\n    column accent-color=\"accent.mix\" -exact-mode=\"ink=plain\" testId=\"pinned\"\n      text \"b\"\n",
    );
    assert!(
        out.js.contains("\"data-x-accent\":\"--x-accent-mix\""),
        "{}",
        out.js
    );
    assert!(
        out.css.contains(
            "[data-x-modes=\"ink=plain\"][data-x-accent=\"--x-accent-mix\"]{--exact-accent:#000000ff}"
        ),
        "{}",
        out.css
    );
    assert!(
        !out.css
            .contains("[data-x-modes=\"ink=tint\"][data-x-accent"),
        "{}",
        out.css
    );
    assert!(
        out.js
            .contains(",[\"--x-accent-mix\"],{\"--x-accent-mix\":\"accent.mix\"});"),
        "{}",
        out.js
    );
}

/// LLP 1121 stage 4, commit 4: a development build makes every token a
/// property, varying or not, so the live table can set it in place; its
/// design names each one's CSS per tuple. A release build folds a token
/// that does not vary inline, as before.
#[test]
fn a_development_build_makes_every_token_a_property() {
    let view = "component App\n  view\n    column background-color=\"surface.card\"\n      text \"a\" color=\"brand\"\n";
    let dir = std::env::temp_dir().join(format!("exact-web-js-modes-dev-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.forma"), DESIGN).unwrap();
    std::fs::write(dir.join("app.contract"), view).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let release = crate::emit::emit(&plan, false, false).unwrap();
    let dev = crate::emit::emit(&plan, false, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!release.css.contains("--x-brand"), "{}", release.css);
    assert!(dev.css.contains("color:var(--x-brand)"), "{}", dev.css);
    let root = dev
        .css
        .find(":root,[data-x-modes=\"dark-style=black\"]{")
        .expect(&dev.css);
    assert!(
        dev.css[root..].contains("--x-brand:#c8102eff;"),
        "{}",
        dev.css
    );
    // The page knows the design it was built with: a batch's base.
    let digest = exact_runner::design::digest(&exact_runner::design::tokens(&plan));
    let structure = exact_runner::design::shape(&plan);
    assert!(
        dev.js.contains(&format!(",\"{digest}\",\"{structure}\");")),
        "{}",
        dev.js
    );
    assert!(!release.js.contains(&digest));
    let design = {
        let _every = crate::modes::every(true);
        crate::modes::design(&plan)
    };
    assert_eq!(design["digest"], digest);
    let brand = design["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "brand")
        .unwrap();
    assert_eq!(brand["prop"], "--x-brand");
    assert_eq!(brand["css"], serde_json::json!(["#c8102eff", "#c8102eff"]));
    assert_eq!(brand["accent"], serde_json::json!([false, false]));
    let card = design["tokens"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "surface.card")
        .unwrap();
    assert_eq!(card["css"][1], "light-dark(#ffffffff, #15202bff)");
}

/// LLP 1121 stage 5, commit 2: a development build makes each role
/// override live. A row naming an overridden role reads its sheet property
/// (`--exact-canvas-text`), declared in the root's tuple rule after the
/// theme's sheet; a role the kernel crosses reads it over its value; the
/// tint's override is its `--exact-accent` in the design. A release build
/// crosses the values, as before.
#[test]
fn a_development_build_makes_every_role_override_a_property() {
    let view = "component App\n  view\n    column\n      text \"a\" color=\"CanvasText\"\n      text \"b\" color=\"-exact-label\"\n";
    let dir = std::env::temp_dir().join(format!("exact-web-js-modes-roles-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  ink = #111111\n  CanvasText = ink\n  -exact-label = #222222\n  AccentColor = #0a7aff\n",
    )
    .unwrap();
    std::fs::write(dir.join("app.contract"), view).unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let release = crate::emit::emit(&plan, false, false).unwrap();
    let dev = crate::emit::emit(&plan, false, true).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        release.css.contains("color:rgba(17,17,17,1);"),
        "{}",
        release.css
    );
    let root = dev.css.find(":root,[data-x-modes=\"\"]{").expect(&dev.css);
    let theme = dev
        .css
        .find("--exact-canvas-text:#111111ff")
        .expect(&dev.css);
    assert!(
        theme < root,
        "the tuple rule follows the theme's sheet: {}",
        dev.css
    );
    assert!(
        dev.css[root..].contains("--exact-canvas-text:#111111ff;"),
        "{}",
        dev.css
    );
    assert!(
        dev.css.contains("color:var(--exact-canvas-text)"),
        "{}",
        dev.css
    );
    // A page rendered ahead drops its baked colour for the class's property.
    assert!(dev.js.contains(r#":["color"]"#), "{}", dev.js);
    let design = {
        let _every = crate::modes::every(true);
        crate::modes::design(&plan)
    };
    let row = |name: &str| {
        design["tokens"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap()
            .clone()
    };
    assert_eq!(row("CanvasText")["prop"], "--exact-canvas-text");
    assert_eq!(row("CanvasText")["css"], serde_json::json!(["#111111ff"]));
    assert_eq!(row("AccentColor")["prop"], "--exact-accent");
    assert_eq!(row("AccentColor")["css"], serde_json::json!(["#0a7affff"]));
    assert_eq!(row("AccentColor")["root"], true);
    assert_eq!(row("-exact-label")["prop"], "--exact-label");
    assert!(dev.css.contains("color:var(--exact-label);"), "{}", dev.css);
    assert!(
        release.css.contains("color:rgba(34,34,34,1);"),
        "{}",
        release.css
    );
}

/// The JS loop's design reader (`exact-web-js design`, a design text read
/// with no build) says the plan's structure, which its fast path compares:
/// it moves for what the plan keeps (theme2's ruling, LLP 1121 stage 5,
/// D7's retention) and only that. With a data crate beside the app every
/// token is kept, so an added one moves it; a first `when` on a kept token
/// moves it; in a plain app an unnamed token's add does not.
#[test]
fn the_design_readers_structure_moves_for_what_the_plan_keeps() {
    let design = "forma t\n\naxes\n  tone = warm | cool\n\ntheme\n  ink = #111111\n";
    let added = format!("{design}  spare = #222222\n");
    let varies = design.replace(
        "ink = #111111\n",
        "ink = #111111\n    when tone=cool: #0a7aff\n",
    );
    let read = |dir: &std::path::Path, text: &str| {
        let src = dir.join("app.contract");
        let path = contract::design_path(&src).unwrap();
        let (plan, _) = contract::with_design_text(&path, text.to_string(), || {
            contract::compile_path_all(&src, false)
        })
        .unwrap();
        let _every = crate::modes::every(true);
        crate::modes::design(&plan)["structure"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let app = |tag: &str, bound: bool| {
        let dir =
            std::env::temp_dir().join(format!("exact-web-js-reader-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("app.forma"), design).unwrap();
        std::fs::write(
            dir.join("app.contract"),
            "component App\n  view\n    text \"a\" color=\"ink\"\n",
        )
        .unwrap();
        if bound {
            std::fs::create_dir_all(dir.join("data")).unwrap();
            std::fs::write(
                dir.join("data/Cargo.toml"),
                "[package]\nname = \"t-data\"\n",
            )
            .unwrap();
        }
        dir
    };
    let bound = app("bound", true);
    let base = read(&bound, design);
    assert_ne!(read(&bound, &added), base, "a kept token added");
    assert_ne!(read(&bound, &varies), base, "a kept token starting to vary");
    let plain = app("plain", false);
    let base = read(&plain, design);
    assert_eq!(
        read(&plain, &added),
        base,
        "a token no view names is in no plan"
    );
    assert_ne!(read(&plain, &varies), base, "a kept token starting to vary");
    let _ = std::fs::remove_dir_all(bound);
    let _ = std::fs::remove_dir_all(plain);
}

/// @ref LLP 1121 D8 (stage 8 B): a node's `:hover` and `:focus-visible`
/// looks are the sheet's rules for its set, with a varying token as its
/// property; the node names its set; `:active` is the node's press paint, an
/// absolute opacity included; a node without looks has neither; with no
/// boundary on the page, a look's colour adds no rule for one.
#[test]
fn state_looks_are_sheet_rules_for_the_nodes_set() {
    let part = ":active\n          background-color = \"surface.card\"\n          opacity = 0.6\n          -exact-press-scale = 0.95\n        :hover\n          border-color = \"brand\"\n        :focus-visible\n          background-color = \"surface.card\"\n          color = \"brand\"\n";
    let view = format!("component App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    column\n      column testId=\"card\" press=go background-color=\"#ffffff\"\n        {part}        text \"c\"\n      column testId=\"same\" press=go\n        {part}        text \"d\"\n      column testId=\"plain\" press=go\n        text \"p\"\n      column testId=\"cleared\" press=go opacity=0.5\n        :hover\n          opacity = \"unset\"\n        text \"u\"\n");
    let out = emitted("looks", DESIGN, &view);
    assert_eq!(
        out.js.matches("\"data-exact-looks\":\"1\"").count(),
        2,
        "one set for both: {}",
        out.js
    );
    assert!(out.css.contains("--exact-press:0.95"), "{}", out.css);
    assert!(
        out.css.contains("--exact-press-opacity-to:0.6"),
        "the press's absolute opacity: {}",
        out.css
    );
    assert!(
        out.css
            .contains("--exact-press-background-color:var(--x-surface-card"),
        "a varying token stays its property: {}",
        out.css
    );
    let hover = out
        .css
        .find("[data-exact-looks=\"1\"]:hover")
        .expect("a hover rule");
    let focus = out
        .css
        .find("[data-exact-looks=\"1\"]:focus-visible")
        .expect("a focus rule");
    assert!(hover < focus, "{}", out.css);
    assert!(
        !out.css.contains("data-pressed"),
        "`:active` is no look: {}",
        out.css
    );
    assert!(
        !out.css.contains("#exact-root [data-exact-looks"),
        "a look sits under the shell's #exact-root press paint: {}",
        out.css
    );
    assert!(out.css.contains("var(--x-surface-card"), "{}", out.css);
    assert!(
        out.css.contains("opacity:unset!important"),
        "an explicit clear, as a static row's: {}",
        out.css
    );
    assert!(
        !out.css.contains("data-x-lc"),
        "a page with no boundary carries no rule for one: {}",
        out.css
    );
}

/// A look's `color` is its own rule's (CSS's `a:hover { color }`), a varying
/// token as its property, while the base keeps its own. It is also a rule for
/// the boundaries below that its colour reaches (`modes.js` marks them
/// `data-x-lc`), which write the colour around them again: the look's token,
/// so it resolves in the boundary's modes, the focus's after the hover's,
/// ranked below the boundary's own look and by position. A look with no
/// `color` has none.
#[test]
fn a_looks_color_is_its_rule_and_reaches_a_boundary_below() {
    let view = "component App\n  view\n    column\n      link href=\"/a\" color=\"surface.card\"\n        :hover\n          color = \"text.primary\"\n        :focus-visible\n          color = \"#123456\"\n        column -exact-mode=\"dark-style=dim\"\n          text \"a\"\n      link href=\"/b\"\n        :hover\n          background-color = \"surface.card\"\n        text \"b\"\n";
    let out = emitted("look-color-below", DESIGN, view);
    let css = out.css;
    let below = |at: &str| css.find(at).unwrap_or_else(|| panic!("{at} in {css}"));
    let on = ":not(:disabled,[disabled]:not([disabled=\"false\"]))";
    let own = &css[below(&format!("[data-exact-looks=\"1\"]:hover{on}{{"))..];
    assert!(
        own[..own.find('}').unwrap()].contains("color:var(--x-text-primary)!important"),
        "{own}"
    );
    assert!(out.js.contains("color:var(--x-surface-card"), "{}", out.js);
    // The holder ranks in `:where()`, and the nearest position repeats its
    // attribute most, so the boundary's own look and a nearer one win.
    let near = "[data-x-lc~=\"1:1\"]".repeat(3);
    let hover = below(&format!(
        ":where(:where(html:not([data-exact-input=touch])) [data-exact-looks=\"1\"]:hover{on}) {near},"
    ));
    below(&format!(
        ":where(:where(html:not([data-exact-input=touch])) [data-exact-looks=\"1\"]:hover{on}) [data-x-lc~=\"3:1\"]{{color:var(--x-text-primary)!important;}}"
    ));
    below(&format!(
        ":where([data-exact-looks=\"1\"][data-exact-held~=hover]{on}) [data-x-lc~=\"3:1\"]{{"
    ));
    let focus = below(&format!(
        ":where([data-exact-looks=\"1\"][data-exact-held~=focus-visible]{on}) [data-x-lc~=\"3:1\"]{{color:rgba(18,52,86,1)!important;}}"
    ));
    assert!(hover < focus, "{css}");
    assert!(!css.contains("[data-x-lc~=\"1:2\"]"), "{css}");
}

/// LLP 1121 stage 9 B: under a written token colour, a mode boundary below
/// writes the token again as its implied row, no author's, so the kernel's
/// symbol under the boundary takes no written colour; one beside it does.
/// So does one under a boundary whose own bound colour clears or is refused,
/// step after step; a written value there is said.
#[test]
fn a_mode_boundarys_implied_colour_is_not_authored() {
    let dir = std::env::temp_dir().join(format!("exact-web-js-modes-ink-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.forma"), DESIGN).unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  state ink = \"inherit\"\n  action paint(v: string)\n    ink = v\n  view\n    column color=\"text.primary\"\n      for v in [\"inherit\", \"unset\", \"currentcolor\", \"nope\", \"nada\", \"#ff0000\"] key=v\n        button v press=paint(v) testId=v\n      image \"symbol:star\" testId=\"beside\"\n      column -exact-mode=\"dark-style=dim\" testId=\"boundary\"\n        image \"symbol:star\" testId=\"under\"\n      column -exact-mode=\"dark-style=dim\" color=ink testId=\"bound\"\n        image \"symbol:star\" testId=\"bound-under\"\n",
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let (mut host, _) = exact_web::Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    let said = |host: &exact_web::Host<()>, id: &str| {
        let kernel = host.runner().kernel();
        let key = kernel.find_by_test_id(id)[0];
        kernel.node_by_key(key).unwrap().symbol_color_said()
    };
    assert!(said(&host, "beside"));
    assert!(
        !said(&host, "under"),
        "the boundary's implied row is no author's"
    );
    // A boundary whose own bound colour clears, or takes a value the row
    // refuses, keeps its implied row, one clear after another included; a
    // value its author wrote is said.
    let written = |v: &str| !matches!(v, "inherit" | "unset" | "currentcolor" | "nope" | "nada");
    let steps = [
        "unset",
        "currentcolor",
        "nope",
        "nada",
        "#ff0000",
        "inherit",
        "#ff0000",
        "unset",
    ];
    assert!(
        !said(&host, "bound-under"),
        "inherit at boot: its implied row"
    );
    for v in steps {
        let button = {
            let kernel = host.runner().kernel();
            kernel.node_by_key(kernel.find_by_test_id(v)[0]).unwrap().id
        };
        host.dispatch(button, exact_runner::Event::Press);
        assert_eq!(said(&host, "bound-under"), written(v), "after {v}");
    }
}

#[test]
fn when_contrast_more_emits_pure_css_media_query_and_composes_with_axes() {
    let contrast_only = r#"forma hi

theme
  surface.card = light-dark(#f0f0f0, #1c1c1e)
    when contrast=more: light-dark(#ffffff, #000000)
  brand = #c8102e
"#;
    let out = emitted(
        "contrast-only",
        contrast_only,
        "component App\n  view\n    column background-color=\"surface.card\"\n      text \"hi\" color=\"brand\"\n",
    );
    assert!(
        !out.js.contains("modes.js") && !out.js.contains("$modes("),
        "contrast-only release build needs zero modes.js runtime: {}",
        out.js
    );
    assert!(
        out.css.contains("background-color:var(--x-surface-card)"),
        "{}",
        out.css
    );
    assert!(
        out.css
            .contains(":root{--x-surface-card:light-dark(#f0f0f0ff, #1c1c1eff);}"),
        "{}",
        out.css
    );
    assert!(
        out.css.contains(
            "@media (prefers-contrast: more){:root{--x-surface-card:light-dark(#ffffffff, #000000ff);}}"
        ),
        "{}",
        out.css
    );

    let combined = r#"forma hi

axes
  dark-style = black | dim  under scheme=dark

theme
  surface.card = light-dark(#f0f0f0, #000000)
    when dark-style=dim: light-dark(#f0f0f0, #15202b)
    when contrast=more: light-dark(#ffffff, #000000)
    when dark-style=dim contrast=more: light-dark(#ffffff, #0a1018)
"#;
    let out = emitted(
        "contrast-with-axes",
        combined,
        "component App\n  view\n    column background-color=\"surface.card\"\n      text \"hi\"\n",
    );
    assert!(
        out.js
            .contains("$modes([[\"dark-style\",[\"black\",\"dim\"]]]"),
        "modes.js receives app axes only, never host trait contrast: {}",
        out.js
    );
    assert!(!out.js.contains("\"contrast\""), "{}", out.js);
    assert!(
        out.css
            .contains("@media (prefers-contrast: more){:root,[data-x-modes=\"dark-style=black\"]{"),
        "{}",
        out.css
    );
    assert!(
        out.css
            .contains("[data-x-modes=\"dark-style=dim\"]{--x-surface-card:"),
        "{}",
        out.css
    );
}

/// A side its pair names logically is written by its logical name, and a
/// token in its math is found there.
#[test]
fn a_logical_sides_token_math_is_found_under_its_logical_name() {
    let plan = contract::compile("theme\n  gutter = \"12px\"\n\ncomponent App\n  view\n    column direction=\"rtl\" padding-inline-start=\"calc(gutter * 2)\"\n      text \"a\"\n").unwrap();
    let dev = crate::emit::emit(&plan, false, true).unwrap();
    assert!(
        dev.css
            .contains("padding-inline-start:calc((var(--x-gutter)) * 2)"),
        "{}",
        dev.css
    );
}

/// An `@media` rule's later declaration of a side holds it, so a token in
/// the earlier one's math is not written back over it.
#[test]
fn a_rules_overridden_token_math_is_not_written_back() {
    for side in ["padding-inline-start", "padding-left"] {
        let plan = contract::compile(&format!("theme\n  gutter = \"12px\"\n\ncomponent App\n  view\n    column direction=\"rtl\"\n      @media (min-width: 900px)\n        {side}=\"calc(gutter * 2)\"\n        padding=12\n      text \"a\"\n")).unwrap();
        let dev = crate::emit::emit(&plan, false, true).unwrap();
        let media = &dev.css[dev.css.find("@media (min-width:900px)").expect(&dev.css)..];
        let media = &media[..media.find("}}").expect(media)];
        assert!(
            media.contains(&format!("{side}:12px")),
            "{side}: {}",
            dev.css
        );
        assert!(!media.contains("gutter"), "{side}: {}", dev.css);
    }
}

/// Token math (`calc(...)`) inside `:hover` and `:focus-visible` look rows
/// re-emits CSS `calc()` over the token's `var(--x-...)` instead of leaking
/// the folded sentinel length.
#[test]
fn look_row_token_math_emits_css_calc_over_var() {
    let plan = contract::compile(
        "theme\n  gap = \"2px\"\n\ncomponent App\n  state n = 0\n  action go\n    n = n + 1\n  view\n    main\n      view press=go role=\"button\" tabindex=0\n        :hover\n          text-decoration = \"underline\"\n          text-decoration-thickness = \"calc(gap * 2)\"\n        :focus-visible\n          outline = \"calc(gap * 2) solid AccentColor\"\n          outline-offset = \"calc(gap * 2)\"\n        text \"Go\"\n",
    )
    .unwrap();
    let dev = crate::emit::emit(&plan, false, true).unwrap();
    assert!(
        dev.css
            .contains("text-decoration-thickness:calc((var(--x-gap)) * 2)!important;"),
        "{}",
        dev.css
    );
    assert!(
        dev.css
            .contains("outline-width:calc((var(--x-gap)) * 2)!important;"),
        "{}",
        dev.css
    );
    assert!(
        dev.css
            .contains("outline-offset:calc((var(--x-gap)) * 2)!important;"),
        "{}",
        dev.css
    );
    assert!(!dev.css.contains("1400000"), "{}", dev.css);
}

/// Issue #3623: a shared field style with `:hover` and `:focus-visible` emits
/// one look bucket for both `input` and `select`, and an `appearance="none"`
/// control emits state looks as an author-styled box.
#[test]
fn a_shared_field_style_emits_hover_and_focus_looks_on_select_and_bare_controls() {
    let plan = contract::compile(
        r##"style Field
  border-radius=8
  :hover
    border-color="GrayText"
  :focus-visible
    border-color="AccentColor"

component App
  state kind = "a"
  state on = false
  action pick(x: string)
    kind = x
  action toggle(v: bool)
    on = v
  view
    main
      input class=Field aria-label="Name"
      select class=Field value=kind change=pick aria-label="Kind"
        option value="a"
          text "A"
        option value="b"
          text "B"
      input type="checkbox" appearance="none" checked=on change=toggle aria-label="Agree"
        :hover
          border-color="#ff0000"
        :checked
          background-color="#00ff00"
"##,
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(
        out.js.matches("\"data-exact-looks\":\"1\"").count() == 2,
        "input and select share one look rule bucket: {}",
        out.js
    );
    assert!(
        out.js.contains("\"data-exact-looks\":\"2\""),
        "appearance=\"none\" checkbox keeps its own hover look: {}",
        out.js
    );
    let hover = out
        .css
        .find("[data-exact-looks=\"1\"]:hover")
        .expect(&out.css);
    let focus = out
        .css
        .find("[data-exact-looks=\"1\"]:focus-visible")
        .expect(&out.css);
    assert!(hover < focus, "{}", out.css);
    assert!(
        out.css[hover..focus].contains("border-top-color:")
            && out.css[focus..].contains("border-top-color:")
            && out.css[focus..].contains("AccentColor"),
        "{}",
        out.css
    );
}

use super::*;

#[test]
fn a_native_buttons_cleared_display_matches_the_wasm_face() {
    let plan = contract::compile(
        r#"component App
  state visible = true
  view
    button appearance="auto" display=(visible ? "flex" : "none")
      text "Lock"
      image "symbol:lock"
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    let start = js.find("v=>v===\"none\"?\"none\":\"grid\"").unwrap();
    let arguments = js[start..].split("));").next().unwrap();
    let tree = include_str!("../../tree.js");
    let at = tree.find("export const mapped = ").unwrap() + "export const mapped = ".len();
    let mapped = &tree[at..at + tree[at..].find(";\n").unwrap()];
    let actual = run(
        &format!("v=>({mapped})(v,{arguments})"),
        &["", " \t", "flex", "none"],
    );
    let sites = crate::emit::Sites::new(&plan).unwrap();
    let (mut kernel, _) = static_tree(&plan, &sites).unwrap();
    let mut patch = exact_kernel::StyleProps::default();
    patch.written.set(StyleId::Display);
    kernel
        .apply(
            1,
            2,
            &[Op::SetStyle {
                id: 1,
                patch: Box::new(patch),
            }],
        )
        .unwrap();
    let css = exact_web::host::template::parts(&kernel, &plan, 1)
        .unwrap()
        .css;
    let display = css
        .split(';')
        .filter_map(|d| d.strip_prefix("display:"))
        .next_back()
        .unwrap();
    assert_eq!(display, "grid");
    assert_eq!(
        actual,
        serde_json::json!([display, display, display, "none"])
    );
}

#[test]
fn mapped_css_clears_leave_timeline_companions_absent() {
    let plan = contract::compile(
        "component App\n  state c = \"\"\n  view\n    view cursor=c animation-timeline=c testId=\"v\"\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    for (name, clear) in [
        ("\"cursor\"", true),
        ("\"--exact-animation-timeline\"", false),
        ("\"animation-play-state\"", false),
    ] {
        let at = js.find(name).unwrap_or_else(|| panic!("{name}:\n{js}"));
        let write = js[at..].split(";S").next().unwrap();
        assert!(write.contains("mapped(("), "{name}: {write}");
        assert_eq!(write.contains(",\"unset\")"), clear, "{name}: {write}");
    }
}

/// @ref LLP 1095 D4 — a bound colour naming a theme entry or an
/// overridden role writes the entry's CSS, as the literal path does.
#[test]
fn a_bound_theme_name_writes_its_entry() {
    let plan = contract::compile("theme\n  brand = \"#c8102e\"\n  ink = \"brand\"\n  -exact-secondary-label = \"light-dark(#111, #eee)\"\n  AccentColor = \"#00ff00\"\n\ncomponent App\n  state c: string = \"brand\"\n  view\n    column\n      text \"a\" color=c\n      text \"b\" color=\"light-dark(brand, #000)\"\n").unwrap();
    let values = [
        "brand",
        "ink",
        "-exact-secondary-label",
        "-Exact-Secondary-Label",
        "0 1px 2px brand",
        "BRAND",
        "CanvasText",
        "#123456",
        "AccentColor",
        "light-dark(brand, #000)",
        "light-dark(rgb(0 0 0 / calc((1))), brand)",
        "linear-gradient(brand, #000)",
    ];
    assert_eq!(
        run(&color_map(&plan), &values),
        serde_json::json!([
            "#c8102eff",
            "#c8102eff",
            "light-dark(#111111ff, #eeeeeeff)",
            "light-dark(#111111ff, #eeeeeeff)",
            "0 1px 2px #c8102eff",
            "BRAND",
            run(&SYSTEM_COLOR_MAP, &["CanvasText"])[0].clone(),
            "#123456",
            // The tint's role stays itself, under an authored accent too;
            // no name is read inside a colour function but a synthetic
            // token's, which the view wrote (LLP 1121 D3).
            run(&SYSTEM_COLOR_MAP, &["AccentColor"])[0].clone(),
            "light-dark(#c8102eff, #000000ff)",
            "light-dark(rgb(0 0 0 / calc((1))), brand)",
            "linear-gradient(#c8102eff, #000)"
        ])
    );
}

/// LLP 1121 D3 — a design's dotted name and a synthetic token's
/// expression, bound, read their folded colours as the kernel does.
#[test]
fn a_bound_design_name_and_synthetic_token_write_their_values() {
    let dir = crate::TestDir::new("exact-web-js-forma");
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  brand = #c8102e\n  surface.card = #000000\n",
    )
    .unwrap();
    std::fs::write(dir.join("app.contract"), "component App\n  state c: string = \"brand\"\n  view\n    column\n      text \"a\" color=c\n      text \"b\" color=\"light-dark(brand, surface.card)\"\n").unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let values = [
        "surface.card",
        "0 1px 2px surface.card",
        "light-dark(brand, surface.card)",
        "linear-gradient(light-dark(brand, surface.card), #fff)",
        "1.5px",
        "url(\"a/light-dark(brand, surface.card).png\") brand",
        "url(\"a\\\")light-dark(brand, surface.card).png\")",
        "/* \" */ brand /* \" */",
    ];
    assert_eq!(
        run(&color_map(&plan), &values),
        serde_json::json!([
            "#000000ff",
            "0 1px 2px #000000ff",
            "light-dark(#c8102eff, #000000ff)",
            "linear-gradient(light-dark(#c8102eff, #000000ff), #fff)",
            "1.5px",
            "url(\"a/light-dark(brand, surface.card).png\") #c8102eff",
            "url(\"a\\\")light-dark(brand, surface.card).png\")",
            "/* \" */ #c8102eff /* \" */"
        ])
    );
}

/// LLP 1095 D10 (#3188) — a token named as a `color-mix()` operand bound at
/// run time is its colour, so the browser mixes it as the native runner
/// does; a `light-dark()` half still names nothing (D1).
#[test]
fn a_token_in_a_bound_mix_writes_its_value() {
    let dir = crate::TestDir::new("exact-web-js-mix");
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  surface = light-dark(#ffffff, #1c1c1e)\n  surface.card = #000000\n  pale = hsl(120 0% 100%)\n  canvastext = hsl(120 0% 100%)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  state c: string = \"surface\"\n  view\n    column\n      text \"a\" color=c\n",
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let surface = "light-dark(#ffffffff, #1c1c1eff)";
    let values = [
        "color-mix(in srgb, #5a6a6f 9%, surface)",
        "Color-Mix(In sRGB, surface.card 9%, #5a6a6f)",
        "color-mix(surface, #5a6a6f)",
        "light-dark(color-mix(in srgb, #5a6a6f 30%, surface), #000)",
        "linear-gradient(90deg, color-mix(in srgb, #5a6a6f 30%, surface), #fff)",
        "color-mix(in srgb, color-mix(in oklab, surface 50%, white), black)",
        "color-mix(in srgb, #5a6a6f, light-dark(surface, #000))",
        "light-dark(surface, #000)",
        "color-mix(in srgb, rgb(1 2 3), url(surface))",
        "color-mix(in srgb, /* ( */ surface, red)",
        "color-mix(/* in srgb, */ in srgb /* , */, surface, red)",
        "color-mix(in srgb, rgb(1 2 3) /* ) */, surface) surface",
        "color-mix(in hsl, pale, red) pale",
        "color-mix(in hsl, red, CanvasText) CanvasText",
        "color-mix(in hsl, red, canvastext)",
        "linear-gradient(in hsl, pale, red) pale",
        "Repeating-Radial-Gradient(pale, surface 10px)",
        "linear-gradient(CanvasText, light-dark(pale, red))",
    ];
    assert_eq!(
        run(&color_map(&plan), &values),
        serde_json::json!([
            format!("color-mix(in srgb, #5a6a6f 9%, {surface})"),
            "Color-Mix(In sRGB, #000000ff 9%, #5a6a6f)",
            format!("color-mix({surface}, #5a6a6f)"),
            format!("light-dark(color-mix(in srgb, #5a6a6f 30%, {surface}), #000)"),
            format!("linear-gradient(90deg, color-mix(in srgb, #5a6a6f 30%, {surface}), #fff)"),
            format!("color-mix(in srgb, color-mix(in oklab, {surface} 50%, white), black)"),
            "color-mix(in srgb, #5a6a6f, light-dark(surface, #000))",
            "light-dark(surface, #000)",
            "color-mix(in srgb, rgb(1 2 3), url(surface))",
            format!("color-mix(in srgb, /* ( */ {surface}, red)"),
            format!("color-mix(/* in srgb, */ in srgb /* , */, {surface}, red)"),
            format!("color-mix(in srgb, rgb(1 2 3) /* ) */, {surface}) {surface}"),
            // A token whose bytes are not its value is written as the build
            // carried it in a mix, which reads its hue, and as the literal
            // path writes it elsewhere.
            "color-mix(in hsl, hsl(120 0% 100%), red) #ffffffff",
            // So is a role's override, in any case.
            "color-mix(in hsl, red, hsl(120 0% 100%)) #ffffffff",
            "color-mix(in hsl, red, hsl(120 0% 100%))",
            // A gradient's stop is the token's text, or a role's
            // override's, as the kernel reads one, so its hue is
            // interpolated.
            "linear-gradient(in hsl, hsl(120 0% 100%), red) #ffffffff",
            format!("Repeating-Radial-Gradient(hsl(120 0% 100%), {surface} 10px)"),
            "linear-gradient(hsl(120 0% 100%), light-dark(pale, red))",
        ])
    );
}

/// A bound gradient's stops are written as the kernel reads them under the
/// theme: the page's text, read with no theme, is the native gradient, a
/// role's override in either case included.
#[test]
fn a_bound_gradients_stops_are_what_the_kernel_reads() {
    let dir = crate::TestDir::new("exact-web-js-stops");
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  surface = light-dark(#ffffff, #1c1c1e)\n  pale = hsl(120 0% 100%)\n  veil = rgb(0 136 255 / 0.12)\n  canvastext = hsl(120 0% 100%)\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  state c: string = \"surface\"\n  view\n    column\n      text \"a\" color=c\n",
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let values = [
        "linear-gradient(in hsl, CanvasText, red)",
        "linear-gradient(in hsl, canvastext, red)",
        "linear-gradient(in hsl, pale, red)",
        "Radial-Gradient(pale, surface 10px)",
        "linear-gradient(90deg, veil, surface 40%, CanvasText)",
    ];
    let mapped: Vec<String> = serde_json::from_value(run(&color_map(&plan), &values)).unwrap();
    let read = |css: &str| exact_kernel::gradient::BackgroundImage::check(css).map(|g| g.css());
    for (value, web) in values.iter().zip(&mapped) {
        let native = {
            let _theme =
                exact_kernel::style::theme::bind(&exact_runner::bridge::theme_table(&plan));
            read(value)
        };
        assert!(native.is_ok(), "{value}: {native:?}");
        assert_eq!(read(web), native, "{value} is written {web}");
    }
}

/// A varying token whose bytes are not its value is its written text in
/// each tuple's rule, so a mix the browser makes over its property reads
/// what the build's fold reads (LLP 1095 D10).
#[test]
fn a_varying_written_token_is_its_text_in_each_rule() {
    let dir = crate::TestDir::new("exact-web-js-written");
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\naxes\n  palette = paper | night\n\ntheme\n  veil = rgb(0 136 255 / 0.12)\n    when palette=night: #000000\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("app.contract"),
        "component App\n  view\n    column background-color=\"veil\"\n",
    )
    .unwrap();
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    let css = crate::emit::emit(&plan, false, false).unwrap().css;
    assert!(css.contains("--x-veil:rgb(0 136 255 / 0.12);"), "{css}");
    assert!(css.contains("--x-veil:#000000ff;"), "{css}");
}

#[test]
fn a_bound_accent_role_leaves_the_inherited_accent_unset() {
    let writes = style_writes(StyleId::AccentColor as u16, false, true).unwrap();
    let values = ["AccentColor", " accentcolor ", "#5856d6", "auto", "inherit"];
    let maps: Vec<_> = writes
        .iter()
        .map(|write| {
            let map = format!(
                "v=>({})(({})(v))",
                write.map.unwrap(),
                SYSTEM_COLOR_MAP.as_str()
            );
            (write.name.as_str(), run(&map, &values))
        })
        .collect();
    assert_eq!(
        maps,
        vec![
            (
                "accent-color",
                serde_json::json!([
                    "var(--exact-accent, AccentColor)",
                    " var(--exact-accent, AccentColor) ",
                    "#5856d6",
                    "auto",
                    "inherit"
                ])
            ),
            (
                "--exact-accent",
                serde_json::json!([null, null, "#5856d6", "AccentColor", "inherit"])
            ),
            (
                "--exact-accent-said",
                serde_json::json!([null, null, null, "var(--exact-accent-design)", null])
            )
        ]
    );
}

#[test]
fn mapped_clears_and_invalid_values_keep_declarations_but_none_removes_them() {
    for (id, invalid) in [
        (StyleId::ZIndex, "2.5"),
        (StyleId::Cursor, "not-a-cursor"),
        (StyleId::ClipPath, "rect(0 0 10px 10px)"),
        (StyleId::ColorScheme, "orange"),
        (StyleId::CornerShape, "-apple-continuous"),
    ] {
        let writes = style_writes(id as u16, false, true).unwrap();
        let map = writes[0].map.unwrap();
        let script = format!("globalThis.exact={{journal:[],now:()=>0}};const m={map};console.log(JSON.stringify({{values:[null,'unset',{invalid:?}].map(m),journal:exact.journal}}))");
        let out = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
            .args(["-e", &script])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let observed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(
            observed["values"],
            serde_json::json!([null, "unset", "unset"]),
            "{id:?}"
        );
        assert_eq!(
            observed["journal"].as_array().unwrap().len(),
            1,
            "{id:?}: {observed}"
        );
    }
    // Bare `outline-style` clears (`""`, `"   "`, `"unset"`) and refusals (`"initial"`, `"solid"`)
    // return `null` (and `clear_css` is empty) so the inline declaration is removed rather than
    // setting `outline-style: unset` and hiding the UA `:focus-visible` ring.
    assert!(clear_css(StyleId::OutlineStyle, false, false).is_empty());
    let writes = style_writes(StyleId::OutlineStyle as u16, false, true).unwrap();
    let map = writes[0].map.unwrap();
    let script = format!("globalThis.exact={{journal:[],now:()=>0}};const m={map};console.log(JSON.stringify({{values:[null,'','   ','none','unset','initial','solid'].map(m),journal:exact.journal}}))");
    let out = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
        .args(["-e", &script])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let observed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        observed["values"],
        serde_json::json!([null, null, null, "none", null, null, null]),
    );
    assert_eq!(
        observed["journal"].as_array().unwrap().len(),
        2,
        "{observed}"
    );
}

#[test]
fn grid_refusals_keep_declarations_but_absent_values_remove_them() {
    let cases: Vec<_> = [
        (StyleId::GridTemplateColumns, "40px 1fr", "subgrid [rails]"),
        (StyleId::GridTemplateRows, "1in 1fr", "repeat(10001, 1px)"),
        (StyleId::GridColumn, "1 / span 2", "10001"),
        (StyleId::GridRow, "1 / span 2", "span 10001"),
        (StyleId::GridAutoFlow, "row dense", "inherit"),
        (StyleId::JustifyItems, "center", "left legacy"),
    ]
    .into_iter()
    .map(|(id, valid, refused)| {
        let writes = style_writes(id as u16, false, true).unwrap();
        (writes[0].map.unwrap(), valid, refused)
    })
    .collect();
    let script = format!(
        r#"import {{ mock }} from 'bun:test';
import {{ strict as assert }} from 'node:assert';
const journal = [];
mock.module('./rt.js', () => ({{ normal: (_, v) => v, say: line => journal.push(line) }}));
const {{ gridValue }} = await import('./grid.js');
for (const [source, valid, refused] of {}) {{
  const map = eval(`(${{source}})`);
  assert.equal(map(null), null);
  assert.equal(map(undefined), undefined);
  assert.equal(map(valid), valid);
  for (const value of [refused, '']) {{
const before = journal.length;
assert.equal(map(value), 'unset', source);
assert.equal(journal.length, before + 1);
assert.ok(journal.at(-1).startsWith('unset '));
assert.ok(journal.at(-1).includes(JSON.stringify(value)));
  }}
}}"#,
        serde_json::to_string(&cases).unwrap()
    );
    let out = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
        .args(["-e", &script])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn balanced_wrap_writes_the_same_property_for_bound_values() {
    let writes = style_writes(StyleId::TextWrapStyle as u16, false, true).unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].name, "text-wrap-style");
    assert_eq!(writes[0].unit, "");
    assert_eq!(writes[0].map, None);
}

/// LLP 1019 D12: WebKit's and Chromium's name, bound or not.
#[test]
fn bound_font_smoothing_writes_the_prefixed_property() {
    let writes = style_writes(StyleId::FontSmoothing as u16, false, true).unwrap();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].name, "-webkit-font-smoothing");
    assert_eq!(writes[0].map, None);
    assert_eq!(writes[1].name, "-moz-osx-font-smoothing");
    assert!(writes[1].map.unwrap().contains("grayscale"));
}

/// LLP 1093 §5: bound `box-decoration-break` writes both the `-webkit-` and
/// unprefixed CSS properties.
#[test]
fn bound_box_decoration_break_writes_both_spellings() {
    let writes = style_writes(StyleId::BoxDecorationBreak as u16, false, true).unwrap();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].name, "-webkit-box-decoration-break");
    assert_eq!(writes[0].map, None);
    assert_eq!(writes[1].name, "box-decoration-break");
    assert_eq!(writes[1].map, None);
}

/// The write of `property` on the node with test id `v` in `view`, a view
/// line under `state s = ""`.
fn bound_write(view: &str, property: &str) -> String {
    let source = format!("component App\n  state s = \"\"\n  view\n    {view}\n");
    let js = crate::emit::emit(&contract::compile(&source).unwrap(), false, false)
        .unwrap()
        .js;
    let at = js
        .find(&format!(",\"{property}\","))
        .unwrap_or_else(|| panic!("no {property} write:\n{js}"));
    js[at..].split(";S").next().unwrap().to_string()
}

/// A cleared row writes `unset` for each property a value writes, as
/// css.rs's clear does: the stroke shorthand for its two longhands, Firefox's
/// font smoothing beside WebKit's, and a bare button's copy of its padding.
/// (A write with no map is `unset` by rt.js `cssText`.)
#[test]
fn a_blank_clears_every_property_its_value_writes() {
    for (view, property) in [
        ("text \"a\" -webkit-text-stroke=s", "-webkit-text-stroke"),
        (
            "text \"a\" -webkit-font-smoothing=s",
            "-moz-osx-font-smoothing",
        ),
        (
            "button appearance=\"none\" padding-left=s\n      text \"a\"",
            "--exact-padding-left",
        ),
    ] {
        let write = bound_write(view, property);
        assert!(
            write.contains("mapped(") && write.contains(",\"unset\"))"),
            "{property}: {write}"
        );
    }
}

/// A bound size on a native button is the author's while it is declared, a
/// clear included, as the kernel's written bit says a literal one
/// (element.rs `data-exact-said`).
#[test]
fn a_native_buttons_cleared_width_stays_said() {
    let write = bound_write(
        "button appearance=\"auto\" width=s\n      text \"a\"",
        "data-exact-width",
    );
    assert!(write.contains("return v==null?null:\"\""), "{write}");
}

/// LLP 1104 D3: a bound `::placeholder` colour writes css.rs's
/// private property, which index.html's `::placeholder` rule reads.
#[test]
fn a_bound_placeholder_colour_writes_the_private_property() {
    let writes = style_writes(StyleId::PlaceholderColor as u16, false, true).unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].name, "--exact-placeholder-color");
    let map = writes[0].map.unwrap();
    assert_eq!(
        run(
            &format!("v=>({map})(JSON.parse(v))"),
            &["null", "\"unset\"", "\"#123456\""]
        ),
        serde_json::json!([null, "initial", "#123456"])
    );
}

/// LLP 1035.001 D11: a bound `::backdrop` colour writes the private property
/// that neutral.css's `::backdrop` rule reads; cleared, the scrim returns.
#[test]
fn a_bound_backdrop_colour_writes_the_private_property() {
    let writes = style_writes(StyleId::BackdropColor as u16, false, true).unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].name, "--exact-backdrop-color");
    let map = writes[0].map.unwrap();
    assert_eq!(
        run(
            &format!("v=>({map})(JSON.parse(v))"),
            &["null", "\"unset\"", "\"#123456\""]
        ),
        serde_json::json!([null, "initial", "#123456"])
    );
    // And its filter, the property neutral.css's `::backdrop` rule reads
    assert_eq!(
        css_property(StyleId::BackdropPartFilter),
        "--exact-backdrop-filter"
    );
}

#[test]
fn a_bound_tint_clear_restores_the_symbol_role() {
    let writes = style_writes(StyleId::TintColor as u16, false, true).unwrap();
    assert_eq!(writes[0].name, "--exact-tint");
    let map = writes[0].map.unwrap();
    assert_eq!(
        run(
            &format!("v=>({map})(JSON.parse(v))"),
            &["null", "\"unset\"", "\"#123456\""]
        ),
        serde_json::json!([
            null,
            "var(--exact-symbol, var(--exact-accent, AccentColor))",
            "#123456"
        ])
    );
}

#[test]
fn a_bound_text_decoration_color_maps_currentcolor_and_unset_to_decoration_current() {
    let writes = style_writes(StyleId::TextDecorationColor as u16, false, true).unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].name, "text-decoration-color");
    let map = writes[0].map.unwrap();
    assert_eq!(
        run(
            &format!("v=>({map})(JSON.parse(v))"),
            &[
                "null",
                "\"currentcolor\"",
                "\"currentColor\"",
                "\"unset\"",
                "\"\"",
                "\"#0000ff\""
            ]
        ),
        serde_json::json!([
            null,
            "var(--exact-decoration-current,currentcolor)",
            "var(--exact-decoration-current,currentcolor)",
            "var(--exact-decoration-current,currentcolor)",
            "var(--exact-decoration-current,currentcolor)",
            "#0000ff"
        ])
    );
    assert_eq!(
        clear_css(StyleId::TextDecorationColor, false, false),
        "text-decoration-color:var(--exact-decoration-current,currentcolor);"
    );
}

/// The role's CSS, as the literal path writes it, in the web's column, which
/// [`SYSTEM_COLOR_MAP`] is built in.
pub(crate) fn role(name: &str) -> String {
    exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
    let id = exact_kernel::COLOR_ROLES
        .iter()
        .position(|r| r.name == name)
        .unwrap();
    let mut css = String::new();
    exact_kernel::gradient::color_css(&mut css, exact_kernel::ColorValue::Role(id as u8));
    css
}

/// `SYSTEM_COLOR_MAP` run by Bun over each value.
fn mapped(values: &[&str]) -> Vec<String> {
    serde_json::from_value(run(SYSTEM_COLOR_MAP.as_str(), values)).unwrap()
}

/// `map` run by Bun over each value.
pub(crate) fn run(map: &str, values: &[&str]) -> serde_json::Value {
    let script = format!(
        "import {{cssNames}} from {:?};console.log(JSON.stringify({}.map({map})))",
        concat!(env!("CARGO_MANIFEST_DIR"), "/regions.js"),
        serde_json::to_string(values).unwrap(),
    );
    let out = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
        .args(["-e", &script])
        .output()
        .expect("bun runs the map (the repo pins it)");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

/// LLP 1115 D3: a bound text style is written as css.rs writes a
/// literal one; a number is left for the row's `px`.
#[test]
fn a_bound_text_style_is_its_rem() {
    let out = run(
        TEXT_STYLE_MAP.as_str(),
        &[
            "-exact-title1",
            " -Apple-System-Headline ",
            "1.5rem",
            "-exact-nope",
            "min(-exact-subheadline, 14px)",
            "clamp(12px, calc(-exact-title-1 / 2), 31px)",
        ],
    );
    assert_eq!(
        out,
        serde_json::json!([
            "1.6875rem",
            "1rem",
            "1.5rem",
            "-exact-nope",
            "min(0.875rem, 14px)",
            "clamp(12px, calc(1.6875rem / 2), 31px)"
        ])
    );
}

/// LLP 1069.011.001 D8: a bound control size writes what css.rs writes for
/// the literal one, and a clear (`null`) writes nothing.
#[test]
fn a_bound_control_size_writes_the_literal_declarations() {
    let writes = style_writes(StyleId::ControlSize as u16, false, true).unwrap();
    let values = ["mini", "small", "medium", "large", "unset", "", "null"];
    let mapped: Vec<_> = writes
        .iter()
        .map(|w| {
            run(
                &format!("v=>({})(v==='null'?null:v)", w.map.unwrap()),
                &values,
            )
        })
        .collect();
    for (i, value) in values.into_iter().enumerate() {
        let bound: String = writes
            .iter()
            .zip(&mapped)
            .filter_map(|(w, out)| out[i].as_str().map(|v| format!("{}:{v};", w.name)))
            .collect();
        let mut style = exact_kernel::StyleProps::default();
        if matches!(value, "unset" | "") {
            style.written.set(StyleId::ControlSize);
            assert_eq!(
                bound, "--exact-control-font-size:initial;--exact-touch-floor:initial;",
                "{value}"
            );
        } else if value != "null" {
            let size = exact_kernel::StyleValue::Text(value.into());
            style.set_dynamic(StyleId::ControlSize, &size).unwrap();
        }
        assert_eq!(bound, exact_web::css::css_text(&style, &[]).0, "{value}");
    }
}

/// Bound `font-size` on a `-exact-control-size` `select`/`input` applies the kernel's
/// `StyleId::FontSize` validation and numeric normalization before clamping to `--exact-control-floor`.
#[test]
fn control_font_size_matches_the_kernel_validation_and_normalization() {
    let cases: &[(&str, bool)] = &[
        ("0", true),
        ("-0", true),
        ("0.0", true),
        ("14", false),
        ("12px", true),
        ("12PX", true),
        ("-0px", true),
        ("-4px", false),
        ("0.875rem", true),
        ("1.5em", true),
        ("2ch", true),
        ("1lh", true),
        ("5vw", true),
        ("200%", false),
        ("12pt", false),
        ("1in", false),
        ("medium", false),
        ("x-small", false),
        ("revert", false),
        ("initial", false),
        ("bogus", false),
        ("var(--missing)", false),
        ("calc(10px + var(--missing))", false),
        ("env(safe-area-inset-top)", false),
        ("-exact-subheadline", true),
        ("min(-exact-body, 20px)", true),
        ("min(20px, -exact-body)", true),
        ("min(-exact-body, 0px)", false),
        ("calc(-exact-body + 2px)", false),
        ("calc(0px / 0)", true),
        ("calc(nan * 1px)", true),
        ("calc(1rem + 0px / 0)", true),
        ("min(1rem, calc(0px / 0))", true),
        ("calc(1px / 0 - 1rem / 0)", true),
        ("calc(1rem / 0 - 1px / 0)", true),
        ("calc(-1px / 0 + 1rem / 0)", true),
        ("calc(-1px / 0 - -1rem / 0)", true),
        ("calc(1px / 0 - 1vw / 0)", true),
        ("calc((1rem - 16px) / 0)", true),
        ("min(24px, calc((max(1rem, 16px) - 16px) / 0))", true),
        ("min(24px, calc((1rem - 16px) / 0))", true),
        ("calc(max(1px, 1rem / 0) - 1px / 0)", true),
        ("min(24px, calc(1px / 0 - 1rem / 0))", true),
        ("clamp(12px, calc(1px / 0 - 1rem / 0), 24px)", true),
        ("min(24px, 1rem / 0)", true),
        ("calc(1px / 0 + 1rem / 0)", true),
        ("calc(-1px / 0 - 1rem / 0)", true),
        ("min(24px, 1px / -0)", true),
        ("calc(-0px)", true),
        ("calc(1px / -0)", true),
        ("min(24px, 1px / (-1 * 0))", true),
        ("calc(-10px)", true),
        ("calc(1px / 0)", true),
        ("calc(-1px / 0)", true),
        ("calc(-5vw)", true),
        ("calc(-2rem)", true),
        ("calc(1rem - 2rem)", true),
        ("calc(1rem + 2px)", true),
        ("calc(10px + 2px)", true),
        ("calc(1in / 4)", true),
        ("calc(2ch + 4px)", true),
        ("calc(1lh + 2px)", true),
        ("calc(10% + 2px)", false),
        ("calc(1em + 2px)", false),
        ("calc(10px+2px)", false),
        ("clamp(10px, 2vw, 20px)", true),
        ("max(10px, 2vw)", true),
        ("min(10px, 20px)", true),
        ("min(1rem, 20px)", true),
        ("2dvw", true),
        ("3cqi", true),
    ];
    let inputs: Vec<&str> = cases.iter().map(|(s, _)| *s).collect();
    let script = format!(
        "import {{mock}} from 'bun:test';mock.module('./rt.js',()=>({{invalidStyle:()=>{{}}}}));\
         const {{parseControlFontSize}}=await import('./control-font-size.js');const T={};const out={}.map(v=>parseControlFontSize(v,v,T));\
         const extras=[parseControlFontSize(null,null,T),parseControlFontSize(12,12,T),parseControlFontSize(-0,-0,T),\
         parseControlFontSize(-2,-2,T),parseControlFontSize(NaN,NaN,T),parseControlFontSize(Infinity,Infinity,T),\
         parseControlFontSize('','' ,T),parseControlFontSize('unset','unset',T),parseControlFontSize('inherit','inherit',T),\
         parseControlFontSize('type.caption','var(--x-type-caption-size)',T)];\
         console.log(JSON.stringify({{out,extras}}))",
        *TEXT_STYLE_TABLE,
        serde_json::to_string(&inputs).unwrap(),
    );
    let output = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
        .args(["-e", &script])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("bun runs parseControlFontSize");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let parsed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    for (i, (raw, expect_ok)) in cases.iter().enumerate() {
        let value = exact_kernel::StyleValue::Text((*raw).into());
        let mut style = exact_kernel::StyleProps::default();
        let kernel_ok = style.set_dynamic(StyleId::FontSize, &value).is_ok();
        assert_eq!(kernel_ok, *expect_ok, "kernel expectation for {raw:?}");
        let got_ok = parsed["out"][i]["ok"].as_bool().unwrap();
        let got_authored = parsed["out"][i]["authored"].as_str();
        let got_css = parsed["out"][i]["css"].as_str().unwrap();
        assert_eq!(got_ok, kernel_ok, "JS ok vs kernel for {raw:?}: {got_css}");
        if kernel_ok {
            let k_css = exact_web::css::css_text_relative(&style, &[]).0;
            let k_clamped = exact_web::css::control_size::clamp_font_size(&k_css);
            let k_authored = k_clamped
                .split(';')
                .find_map(|d| d.strip_prefix("--exact-control-authored-font-size:"));
            let k_val = k_clamped
                .split(';')
                .find_map(|d| d.strip_prefix("font-size:"))
                .unwrap_or_else(|| panic!("no font-size in {k_clamped:?} for {raw:?}"));
            assert_eq!(got_authored, k_authored, "authored math parity for {raw:?}");
            assert_eq!(got_css, k_val, "clamped CSS parity for {raw:?}");
        } else {
            assert_eq!(got_authored, None, "invalid authored for {raw:?}");
            assert_eq!(
                got_css, "max(var(--exact-control-floor,0px),1em)",
                "invalid fallback for {raw:?}"
            );
        }
    }
    assert_eq!(
        parsed["extras"],
        serde_json::json!([
            {"ok": true, "authored": null, "css": null},
            {"ok": true, "authored": null, "css": "max(var(--exact-control-floor,0px),12px)"},
            {"ok": true, "authored": null, "css": "max(var(--exact-control-floor,0px),0px)"},
            {"ok": false, "authored": null, "css": "max(var(--exact-control-floor,0px),1em)"},
            {"ok": false, "authored": null, "css": "max(var(--exact-control-floor,0px),1em)"},
            {"ok": false, "authored": null, "css": "max(var(--exact-control-floor,0px),1em)"},
            {"ok": true, "authored": null, "css": "max(var(--exact-control-floor,0px),1em)"},
            {"ok": true, "authored": null, "css": "max(var(--exact-control-floor,0px),1em)"},
            {"ok": true, "authored": null, "css": "max(var(--exact-control-floor,0px),1em)"},
            {"ok": true, "authored": null, "css": "max(var(--exact-control-floor,0px),var(--x-type-caption-size))"},
        ])
    );
}

#[test]
fn a_computed_transition_is_checked_as_an_authors() {
    // LLP 1081 D5: the new tint becomes the property the browser
    // animates; the old spelling, the host's own name (behind a comment
    // too) and any old name are dropped, as the native parser refuses
    // them; the physics spring stays with the engine.
    let values = [
        "-exact-tint-color 1s",
        "tint-color 1s, opacity 1s",
        "/**/--exact-tint 1s",
        "opacity 1s -exact-spring(1, 2, 3), scale 1s",
        "press-scale 1s",
        "animation-trigger 1s, --exact-π 1s",
    ];
    assert_eq!(
        run(
            &transition_map(&transition_entries(&transition_spring()), false, false),
            &values
        ),
        serde_json::json!([
            "--exact-tint 1s",
            "opacity 1s",
            "none",
            "scale 1s",
            "none",
            "none"
        ])
    );
}

#[test]
fn bound_spring_transitions_match_the_static_css_writer() {
    exact_kernel::style::link_all();
    assert_spring_transitions(
        &transition_map(&transition_entries(&transition_spring()), false, false),
        false,
    );
}

pub(crate) fn assert_spring_transitions(map: &str, pressed: bool) {
    let expected = |value: &str| {
        let mut style = exact_kernel::StyleProps::default();
        style
            .set_dynamic(
                StyleId::Transition,
                &exact_kernel::StyleValue::Text(value.into()),
            )
            .unwrap();
        if pressed {
            style
                .set_dynamic(StyleId::PressScale, &exact_kernel::StyleValue::Number(0.9))
                .unwrap();
        }
        let css = exact_web::css::css_text(&style, &[]).0;
        css.split("transition:")
            .nth(1)
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string()
    };
    let values = [
        "color -exact-spring()",
        "font-weight -exact-spring(100, 20, 1)",
        "font-stretch -exact-spring(100, 30, 1) 0s 125ms",
        "color -exact-spring() 0s 100000008s",
        "background-color -exact-spring(250, 3, 0.01)",
        "fill -exact-spring(250, 300, 100)",
        "stroke -exact-spring(1, 0, 1)",
        "border-color -exact-spring(180, 14, 1)",
        "-exact-tint-color -exact-spring(0.001, 0.0002, 0.00001)",
        "all -exact-spring() 0s 0.1s",
        "-exact-spring(100, 20, 1)",
        "color 0.25s ease 0s, color -exact-spring()",
        "all -exact-spring(), color 0.25s ease 0s",
        "translate -exact-spring(), scale -exact-spring(), rotate -exact-spring(), opacity -exact-spring(), height -exact-spring()",
        // #49: in any ASCII case, as motion reads it.
        "COLOR -EXACT-SPRING(100, 20, 1)",
        "All -Exact-Spring() 0S 100MS",
        "Background-Color -exact-spring(250, 3, 0.01), Opacity 0.25S Ease 0S",
    ];
    let actual = run(map, &values);
    for (i, value) in values.iter().enumerate() {
        assert_eq!(actual[i], expected(value), "{value}");
    }
    let values: Vec<_> = [0.0001, 0.1, 1.0, 100.0, 10000.0]
        .into_iter()
        .flat_map(|mass: f64| {
            [0.0, 0.1, 0.5, 1.0, 1.5, 4.0].map(move |ratio| {
                let stiffness = 120.0 * mass;
                let damping = 2.0 * (stiffness * mass).sqrt() * ratio;
                format!("color -exact-spring({stiffness}, {damping}, {mass})")
            })
        })
        .chain(
            [-96, 87, 90]
                .map(|exponent| format!("color -exact-spring() 0s {}s", 2.0_f64.powi(exponent))),
        )
        .collect();
    let actual = run(map, &values.iter().map(String::as_str).collect::<Vec<_>>());
    for (i, value) in values.iter().enumerate() {
        assert_eq!(actual[i], expected(value), "{value}");
    }
}

/// LLP 1034 §8: a bound `color-scheme` writes `light` or `dark`, and a
/// bound `normal` (or an invalid value) retains an unset declaration.
#[test]
fn a_bound_color_scheme_is_light_dark_or_unset() {
    let writes = style_writes(StyleId::ColorScheme as u16, false, true).unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].name, "color-scheme");
    assert_eq!(
        run(
            writes[0].map.unwrap(),
            &["light", "dark", "normal", "light dark"]
        ),
        serde_json::json!(["light", "dark", "unset", "unset"])
    );
}

#[test]
fn a_bound_role_is_its_css_whole_or_inside_a_composite_value() {
    let (orange, label, fill) = (role("system-orange"), role("secondary-label"), role("fill"));
    assert_eq!(
        mapped(&[
            " -exact-secondary-label ",
            "-Exact-System-Orange",
            "linear-gradient(-exact-system-orange, #fff)",
            "radial-gradient(circle,-exact-fill 0%,-exact-system-orange 100%)",
            "0 1px 2px -exact-system-orange, inset 0 0 4px -apple-system-secondary-label",
            "1px -apple-system-orange",
        ]),
        [
            format!(" {label} "),
            orange.clone(),
            format!("linear-gradient({orange}, #fff)"),
            format!("radial-gradient(circle,{fill} 0%,{orange} 100%)"),
            format!("0 1px 2px {orange}, inset 0 0 4px {label}"),
            format!("1px {orange}"),
        ]
    );
}

#[test]
fn a_role_name_inside_another_token_stays_as_written() {
    let values = [
        "context-fill",
        "var(--exact-label,#000)",
        "url(label.png)",
        "url(\"fill (1).png\"), linear-gradient(red, blue)",
        "image-set(\"background.png\" 1x)",
        "url(#fill)",
        "#label",
        "fill-rule",
        "labels",
        "background2",
        "fill(1)",
        "/* label */ red",
        // An Exact role's bare name is no colour (LLP 1081 D2).
        "system-orange",
        "linear-gradient(secondary-label, fill)",
    ];
    assert_eq!(mapped(&values), values);
}

#[test]
fn a_bound_platform_color_is_admitted_only_as_a_plan_literal() {
    let literal = "-exact-platform-color(ios webJsTestColor, #010203)";
    let gradient =
        "linear-gradient(-exact-platform-color(ios webJsTestColor, #010203), -exact-system-orange)";
    let mut plan = exact_plan::Plan::default();
    plan.strings
        .extend([literal.to_string(), gradient.to_string()]);
    let mut css = String::new();
    exact_kernel::gradient::color_css(
        &mut css,
        exact_kernel::ColorValue::parse_light_dark(literal).unwrap(),
    );
    assert!(!css.contains("platform-color"), "{css}");
    let map = color_map(&plan);
    assert_eq!(
        run(
            &map,
            &[
                literal,
                gradient,
                "-exact-platform-color(ios webJsOtherColor, #010203)",
                "linear-gradient(-exact-platform-color(ios webJsTestColor, #010203), #fff)",
                " -exact-platform-color(ios webJsTestColor, #010203)",
                "-exact-secondary-label"
            ]
        ),
        serde_json::json!([
            css,
            format!("linear-gradient({css}, {})", role("system-orange")),
            "unset",
            "unset",
            "unset",
            role("secondary-label"),
        ])
    );
    // A plan without one writes the plain map.
    assert_eq!(color_map(&exact_plan::Plan::default()), *SYSTEM_COLOR_MAP);
}

/// A bound side is the side its author wrote: `margin-left` stays
/// `margin-left`, not the logical `margin-inline-start` css.rs writes for a
/// side only the sheet set, so right to left it stays on the left, as the
/// kernel and the wasm target keep it (s13c's restyle line read it there);
/// one only the sheet binds is that logical side still.
#[test]
fn a_bound_side_is_written_as_its_author_wrote_it() {
    use exact_kernel::StyleId;
    for (row, name, sheets) in [
        (StyleId::MarginLeft, "margin-left", "margin-inline-start"),
        (StyleId::MarginRight, "margin-right", "margin-inline-end"),
        (StyleId::PaddingLeft, "padding-left", "padding-inline-start"),
        (StyleId::PaddingRight, "padding-right", "padding-inline-end"),
    ] {
        assert_eq!(
            super::style_row(row as u16, true),
            Ok((name.to_string(), "px".to_string())),
            "{row:?}"
        );
        // One only the sheet binds mirrors, as its static row does.
        assert_eq!(
            super::style_row(row as u16, false),
            Ok((sheets.to_string(), "px".to_string())),
            "{row:?}"
        );
    }
}

#[test]
fn bound_basic_clips_reach_css() {
    let writes = style_writes(StyleId::ClipPath as u16, false, true).unwrap();
    let values = [
        "polygon(0% 25%, 100% 0%, 50% 100%)",
        "inset(4px round 8px)",
        "circle(30%)",
        "ellipse(30% 40%)",
    ];
    assert_eq!(
        run(writes[0].map.unwrap(), &values),
        serde_json::json!(values)
    );
}

#[test]
fn computed_basic_clip_admission_matches_the_kernel() {
    exact_kernel::style::link_all();
    let values = [
        "circle()",
        "ellipse()",
        "circle(30% at right bottom)",
        "ellipse(closest-side farthest-side at 25% 60%)",
        "inset(4px round 8px)",
        "inset(10% 20% 30% 5px round 8px 20% 3px / 10% 5px)",
        "polygon(0 0)",
        "polygon(evenodd,0 0,100% 0,0 100%)",
        "polygon(0 0,)",
        "polygon(1 0)",
        "circle(-2px)",
        "circle(1em)",
        "circle(calc(10% + 1px))",
        "circle(10% at left right)",
        "circle(10% at top 20px)",
        "inset(0 round -1px)",
        "inset(1pxround 2px)",
        "inset(0 round 1px / 2px / 3px)",
        "circle(1.px)",
        "circle(1e39px)",
    ];
    let map = style_writes(StyleId::ClipPath as u16, false, true).unwrap()[0]
        .map
        .unwrap();
    let actual = run(map, &values);
    let expected: Vec<_> = values
        .iter()
        .map(|s| {
            if exact_kernel::clip::ClipPath::parse(s).is_some() {
                *s
            } else {
                "unset"
            }
        })
        .collect();
    assert_eq!(actual, serde_json::json!(expected));
}

#[test]
fn svg_children_emit_basic_clip_css_on_both_web_targets() {
    for tag in [
        "rect width=100 height=80",
        "g",
        "text \"Hello\"",
        "svg x=40 y=30",
    ] {
        let plan = contract::compile(&format!(
            "component App\n  view\n    svg\n      {tag} clip-path=\"inset(25%)\"\n"
        ))
        .unwrap();
        let output = crate::emit::emit(&plan, false, false).unwrap();
        assert!(output.css.contains("clip-path:inset(25%"), "{}", output.css);
        let sites = crate::emit::Sites::new(&plan).unwrap();
        let (kernel, _) = static_tree(&plan, &sites).unwrap();
        let css = exact_web::host::template::parts(&kernel, &plan, 2)
            .unwrap()
            .css;
        assert!(css.contains("clip-path:inset(25%"), "{css}");
    }
}

#[test]
fn llp_1123_rows_write_nothing_on_the_js_target() {
    // @ref LLP 1123 D17 — the forms the browser has no counterpart for, as on the web host
    let prefixes = [
        "SafeAreaIgnore",
        "AdditionalSafeArea",
        "SafeAreaPadding",
        "SafeAreaBar",
        "LayoutMargin",
        "ScrollContentInset",
        "ScrollVerticalIndicatorInsets",
        "ScrollHorizontalIndicatorInsets",
        "ScrollInsetAdjustment",
        "ScrollIndicatorAdjustment",
        "SafeAreaTrack",
        "SafeAreaAspectFit",
        "ScrollEdgeEffectSoft",
        "ScrollEdgeEffectHard",
        "ScrollEdgeEffectHidden",
        "SafeAreaReach",
        "SafeAreaExtend",
    ];
    let rows: Vec<_> = exact_kernel::StyleId::ALL
        .iter()
        .filter(|id| prefixes.iter().any(|p| format!("{id:?}").starts_with(p)))
        .collect();
    assert_eq!(rows.len(), 46);
    for id in rows {
        assert!(
            style_writes(*id as u16, false, true).unwrap().is_empty(),
            "{id:?}"
        );
    }
}

#[test]
fn a_class_that_writes_opacity_carries_the_dim_exclusion_marker() {
    let plan = contract::compile(
        r#"component App
  state dimmed = false
  action toggle
    dimmed = not dimmed
  view
    column
      view press=toggle opacity=1 testId="opaque"
      view press=toggle opacity=0.5 testId="faded"
      view press=toggle opacity=(dimmed ? 0.5 : 1) testId="bound"
      view press=toggle testId="unsaid"
"#,
    )
    .unwrap();
    let sites = crate::emit::Sites::new(&plan).unwrap();
    let parts = crate::style::project(&plan, &sites, &mut Vec::new()).unwrap();
    let marked: Vec<_> = parts
        .iter()
        .flatten()
        .filter(|part| part.props.contains_key("data-exact-opacity"))
        .map(|part| part.props.get("data-testid").unwrap().as_str())
        .collect();
    // A bound opacity is the element's own style, which the dim check reads directly.
    assert_eq!(marked, ["opaque", "faded"]);
}

/// The static tree holds no bound `popover`, so its node's implied position
/// (LLP 1074 T1) is asked for as a popover's; a box that binds none keeps
/// `position: relative`.
#[test]
fn a_bound_popovers_implied_position_is_written_as_a_popovers() {
    let plan = contract::compile(
        r#"component App
  state on = false
  view
    column
      column id="drawer" popover=(on ? some("auto") : none) backdrop-filter="blur(8px)" testId="drawer"
        view position="absolute" top=8 right=8 width=20 height=20
      column id="placed" popover=(on ? some("auto") : none) position="relative" backdrop-filter="blur(8px)" testId="placed"
        view position="absolute" top=8 right=8 width=20 height=20
      column backdrop-filter="blur(8px)" testId="box"
        view position="absolute" top=8 right=8 width=20 height=20
"#,
    )
    .unwrap();
    let sites = crate::emit::Sites::new(&plan).unwrap();
    let parts = crate::style::project(&plan, &sites, &mut Vec::new()).unwrap();
    let css = |id: &str| {
        let part = parts
            .iter()
            .flatten()
            .find(|part| part.props.get("data-testid").map(String::as_str) == Some(id));
        part.unwrap().css.clone()
    };
    let held = "position:var(--exact-popover-position,relative);";
    assert!(css("drawer").contains(held), "{}", css("drawer"));
    for id in ["placed", "box"] {
        assert!(css(id).contains("position:relative;"), "{}", css(id));
    }
}

#[test]
fn anchor_insets_map_to_top_and_bottom_and_refuse_dynamic_style_row() {
    use exact_kernel::{StyleId, StyleProps, StyleValue};
    assert_eq!(super::css_property(StyleId::AnchorTop), "top");
    assert_eq!(super::css_property(StyleId::AnchorBottom), "bottom");
    assert!(super::style_row(StyleId::AnchorTop as u16, true).is_err());
    assert!(super::style_row(StyleId::AnchorBottom as u16, true).is_err());

    let mut s = StyleProps::default();
    s.set_dynamic(
        StyleId::AnchorTop,
        &StyleValue::Text("anchor(bottom)".into()),
    )
    .unwrap();
    let (css, skipped) = exact_web::css::css_text_relative(&s, &[]);
    assert!(skipped.is_empty(), "{skipped:?}");
    assert!(css.contains("top:anchor(bottom);"), "{css}");
    assert!(css.contains("position-anchor:auto;"), "{css}");
}

#[test]
fn computed_font_family_string_error_suggests_style_classes() {
    let msg = super::style_binding_error(
        4,
        exact_runner::bridge::BridgeError::StyleKind {
            style: exact_kernel::StyleId::FontFamily,
            value: exact_plan::Value::str("Inter, sans-serif"),
        },
    );
    assert!(
        msg.contains("computed `font-family`") && msg.contains("`style` classes"),
        "{msg}"
    );
}

#[test]
fn bound_animation_range_matches_kernel_parser_and_journals_once() {
    exact_kernel::timeline::link();
    let writes = style_writes(StyleId::AnimationRange as u16, false, true).unwrap();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0].name, "--exact-animation-range");
    assert_eq!(writes[1].name, "animation-range");
    let primary = writes[0].map.unwrap();
    let silent = writes[1].map.unwrap();
    let inputs = [
        serde_json::Value::Null,
        serde_json::json!(""),
        serde_json::json!("   "),
        serde_json::json!("unset"),
        serde_json::json!(" UNSET "),
        serde_json::json!("normal"),
        serde_json::json!("normal normal"),
        serde_json::json!("0%"),
        serde_json::json!("0% 100%"),
        serde_json::json!("normal 100%"),
        serde_json::json!("0% normal"),
        serde_json::json!("0px 300px"),
        serde_json::json!("0 300px"),
        serde_json::json!("normal 300px"),
        serde_json::json!("exit"),
        serde_json::json!("exit -100% exit 0%"),
        serde_json::json!("entry 10% cover"),
        serde_json::json!("ENTRY-CROSSING 20px exit-crossing"),
        serde_json::json!("contain 0"),
        serde_json::json!("ENTRY 10PX"),
        serde_json::json!("10Px 20PX"),
        serde_json::json!("0.3px 10px"),
        // Invalid values refused by the kernel:
        serde_json::json!("0 100"),
        serde_json::json!("1em"),
        serde_json::json!("1em 2em"),
        serde_json::json!("5.px"),
        serde_json::json!("0px 5.px"),
        serde_json::json!("1.%"),
        serde_json::json!("10px 10px"),
        serde_json::json!("exit 0% exit 0%"),
        serde_json::json!("100%"),
        serde_json::json!("contain 50"),
        serde_json::json!("10 20px"),
        serde_json::json!("a b"),
        serde_json::json!("1px 2px 3px"),
        serde_json::json!("entry exit cover"),
        serde_json::json!("1e39px 2px"),
        serde_json::json!(42),
    ];
    let script = format!(
        r#"globalThis.exact={{journal:[],now:()=>0}};
const p={primary},s={silent};
const out=({inputs}).map(v=>{{
  const before=exact.journal.length;
  const a=p(v),b=s(v);
  return {{a,b,logged:exact.journal.slice(before)}};
}});
console.log(JSON.stringify(out));"#,
        inputs = serde_json::to_string(&inputs[..]).unwrap()
    );
    let out = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
        .args(["-e", &script])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let observed: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout).unwrap();
    for (input, got) in inputs.iter().zip(&observed) {
        let (expected_css, expected_invalid) = match input {
            serde_json::Value::Null => (serde_json::Value::Null, false),
            serde_json::Value::String(text) => {
                if exact_kernel::StyleValue::text_unsets(text, StyleId::AnimationRange) {
                    (serde_json::Value::Null, false)
                } else {
                    match exact_kernel::timeline::AnimationRange::parse(text) {
                        Some(r) if r.0.is_some() => (serde_json::json!(r.css()), false),
                        Some(_) => (serde_json::Value::Null, false),
                        None => (serde_json::Value::Null, true),
                    }
                }
            }
            _ => (serde_json::Value::Null, true),
        };
        assert_eq!(got["a"], expected_css, "primary for {input:?}");
        assert_eq!(got["b"], expected_css, "silent for {input:?}");
        let logged = got["logged"].as_array().unwrap();
        if expected_invalid {
            assert_eq!(
                logged.len(),
                1,
                "expected 1 journal line for {input:?}: {got}"
            );
            assert!(
                logged[0]
                    .as_str()
                    .unwrap()
                    .contains("invalid animation-range value"),
                "{got}"
            );
        } else {
            assert!(logged.is_empty(), "unexpected journal for {input:?}: {got}");
        }
    }
}

#[test]
fn a_bound_position_area_admits_only_schema_names_and_clears() {
    let writes = style_writes(StyleId::PositionArea as u16, false, true).unwrap();
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].name, "position-area");
    let map = writes[0].map.expect("position-area guard map");
    let runner = format!(
        "v=>{{const j=[];globalThis.exact={{journal:j,now:()=>0}};return [({map})(v),j.length]}}"
    );
    let inputs: &[serde_json::Value] = &[
        serde_json::Value::Null,
        serde_json::json!(""),
        serde_json::json!(" \t "),
        serde_json::json!("unset"),
        serde_json::json!(" UNSET "),
        serde_json::json!("none"),
        serde_json::json!("bottom"),
        serde_json::json!("  BOTTOM\t SPAN-RIGHT  "),
        serde_json::json!("block-end span-inline-end"),
        serde_json::json!("BLOCK-START  INLINE-START"),
        // Unadmitted CSS strings and non-strings must reject with journal + unset.
        serde_json::json!("self-inline-start"),
        serde_json::json!("span-right bottom"),
        serde_json::json!("inherit"),
        serde_json::json!("bottom span-right extra"),
        serde_json::json!("top\u{00a0}left"),
        serde_json::json!("bloc\u{212a}-end"),
        serde_json::json!("bogus"),
        serde_json::json!(42),
    ];
    let got: Vec<(serde_json::Value, usize)> = {
        let script = format!(
            "const f={runner},xs={};console.log(JSON.stringify(xs.map(f)));",
            serde_json::to_string(inputs).unwrap()
        );
        let out = std::process::Command::new("bun")
            .args(["-e", &script])
            .output()
            .expect("bun runs position-area guard");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert_eq!(
        got,
        vec![
            (serde_json::Value::Null, 0),
            (serde_json::json!("unset"), 0),
            (serde_json::json!("unset"), 0),
            (serde_json::json!("unset"), 0),
            (serde_json::json!("unset"), 0),
            (serde_json::json!("none"), 0),
            (serde_json::json!("bottom"), 0),
            (serde_json::json!("bottom span-right"), 0),
            (serde_json::json!("block-end span-inline-end"), 0),
            (serde_json::json!("block-start inline-start"), 0),
            (serde_json::json!("unset"), 1),
            (serde_json::json!("unset"), 1),
            (serde_json::json!("unset"), 1),
            (serde_json::json!("unset"), 1),
            (serde_json::json!("unset"), 1),
            (serde_json::json!("unset"), 1),
            (serde_json::json!("unset"), 1),
            (serde_json::json!("unset"), 1),
        ]
    );
}

/// A static `animation` and exit take their keyframes as the runner gives
/// them: keyframes that animate opacity make the node a stacking context of
/// the host's policy, as the render host decides it (`paint_order::own_from`),
/// and keyframes of colour alone do not.
#[test]
fn a_static_animations_keyframes_decide_its_paint_policy() {
    let plan = contract::compile(
        "keyframes fade\n  from opacity=0\n\nkeyframes glow\n  from background-color=\"#2563eb\"\n\ncomponent App\n  view\n    column\n      view animation=\"fade 150ms ease-out\" testId=\"fade\"\n      view animation=\"glow 150ms\" testId=\"glow\"\n      view -exact-exit-animation=\"fade 150ms\" testId=\"exit\"\n",
    )
    .unwrap();
    let sites = crate::emit::Sites::new(&plan).unwrap();
    let parts = project(&plan, &sites, &mut Vec::new()).unwrap();
    let policy = |test_id: &str| {
        let parts = parts
            .iter()
            .flatten()
            .find(|p| p.props.get("data-testid").map(String::as_str) == Some(test_id))
            .unwrap_or_else(|| panic!("no {test_id}"));
        parts.props["data-exact-f"].parse::<u32>().unwrap() & 4 != 0
    };
    assert!(policy("fade"));
    assert!(!policy("glow"));
    assert!(policy("exit"));
}

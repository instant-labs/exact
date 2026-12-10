//! The JS target's row emitter (rows.rs): style writes, presence declarations and press timing.
#[test]
fn logical_list_rows_emit_metered_region_subjects_as_expressions() {
    let plan = contract::compile(
        r#"component App
  state items = [1, 2, 3]
  view
    list virtualized=true height=200
      for n in items key=n
        column
          if n == 2
            for m in [n] key=m
              text `${m}`
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    let script = format!(
        "new Bun.Transpiler({{loader:'js'}}).transformSync({})",
        serde_json::to_string(&js).unwrap()
    );
    let result = std::process::Command::new("bun")
        .args(["--eval", &script])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn data_names_added_by_attribute_and_canvas_writers_are_reserved() {
    let plan = contract::compile(
            "component App\n  view\n    canvas bitmap-width=16 bitmap-height=16 color-space=\"display-p3\" color-type=\"float16\"\n",
        )
        .unwrap();
    let mut attrs = Vec::new();
    for node in plan.nodes.iter() {
        attrs.extend(crate::style::canvas_bitmap(&plan, &node).unwrap());
    }
    let mut props = exact_kernel::SortedMap::default();
    props.insert("src".into(), "app:/movie.mp4".into());
    props.insert("poster".into(), "app:/poster.png".into());
    props.insert("autofocus".into(), "false".into());
    for tag in ["img", "video", "audio", "iframe", "input"] {
        attrs.extend(super::attributes(tag, &props, None).0);
    }
    let names: std::collections::BTreeSet<_> = attrs
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| name.starts_with("data-"))
        .collect();
    let mut picture = exact_kernel::SortedMap::default();
    picture.insert("src".into(), "swatch:red".into());
    let picture_attrs = super::attributes("img", &picture, None).0;
    assert!(picture_attrs.contains(&("decoding".into(), "async".into())));
    assert!(
        !picture_attrs.iter().any(|(name, _)| name == "src"),
        "a package's scheme is never fetched"
    );
    let names: std::collections::BTreeSet<_> = names
        .into_iter()
        .chain(picture_attrs.iter().map(|(n, _)| n.as_str()))
        .filter(|name| name.starts_with("data-"))
        .collect();
    for name in [
        "data-app-poster",
        "data-color-space",
        "data-color-type",
        "data-exact-picture",
    ] {
        assert!(names.contains(name), "writer did not emit {name}");
    }
    let mut unreserved = Vec::new();
    for name in names {
        let source = format!("component App\n  view\n    column {name}=\"x\"\n");
        match contract::compile(&source) {
            Err(error) if error.id == "lower-data-word" => {}
            _ => unreserved.push(name),
        }
    }
    assert!(unreserved.is_empty(), "not reserved: {unreserved:?}");
}

#[test]
fn the_page_ignores_literal_and_bound_apple_frame_options() {
    let source = r#"component App
  state z = 2
  state allowed = true
  state scheduling = "throttle"
  view
    column
      iframe apple.magnification=z apple.allowsMagnification=allowed apple.allowsBackForwardNavigationGestures=allowed apple.inactiveSchedulingPolicy=scheduling
      iframe apple.magnification=4 apple.allowsMagnification=true apple.allowsBackForwardNavigationGestures=true apple.inactiveSchedulingPolicy="none"
"#;
    let js = crate::emit::emit(&contract::compile(source).unwrap(), false, false)
        .unwrap()
        .js;
    for name in [
        "appleMagnification",
        "appleAllowsMagnification",
        "appleAllowsBackForwardNavigationGestures",
        "appleInactiveSchedulingPolicy",
    ] {
        assert!(!js.contains(name), "{name}: {js}");
    }
}

/// LLP 1116.003 D7: a page has no pad bar, so `keyboardDoneButton` is left
/// off the page whether it is written or bound.
#[test]
fn keyboard_done_button_is_left_off_the_page() {
    let plan = contract::compile(
        "component App\n  state own = true\n  action flip\n    own = !own\n  view\n    column\n      input type=\"tel\" keyboardDoneButton=false aria-label=\"Phone\"\n      input type=\"tel\" keyboardDoneButton=own aria-label=\"Code\"\n      button \"Flip\" press=flip\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(!js.contains("keyboardDoneButton"), "{js}");
}

#[test]
fn a_literal_data_frame_is_shown_by_its_sandbox() {
    // A literal opaque sandbox decides here; a bound one, in rt.js `P`,
    // which is handed the source (no attribute until then); a
    // same-origin one refuses it.
    let attrs = |sandbox: Option<&str>| {
        let mut props = exact_kernel::SortedMap::default();
        props.insert("src".to_string(), "data:text/html,hi".to_string());
        if let Some(s) = sandbox {
            props.insert("sandbox".to_string(), s.to_string());
        }
        let (attrs, _, _) = super::attributes("iframe", &props, None);
        attrs.into_iter().find(|(k, _)| k == "src").map(|a| a.1)
    };
    assert_eq!(attrs(Some("allow-scripts")).unwrap(), "data:text/html,hi");
    assert_eq!(
        attrs(Some("allow-scripts allow-same-origin")).unwrap(),
        "about:blank"
    );
    assert_eq!(attrs(None), None);
    let plan = contract::compile(
        r#"component App
  state sandbox = "allow-scripts"
  view
    column
      iframe "data:text/html,a" sandbox=sandbox
      iframe "data:text/html,b" sandbox="allow-scripts allow-same-origin"
      iframe "https://e.dev/c"
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(js.contains(",\"src\",()=>\"data:text/html,a\")"), "{js}");
    assert!(!js.contains("()=>\"data:text/html,b\""), "{js}");
    assert!(!js.contains("()=>\"https://e.dev/c\""), "{js}");
    // Each frame grants its guest fullscreen (LLP 1020.002 D5).
    assert_eq!(js.matches(r#""allow":"fullscreen *""#).count(), 3, "{js}");
}

#[test]
fn a_pressed_nodes_computed_transition_is_checked_as_an_authors() {
    exact_kernel::style::link_all();
    // LLP 1081 D5, as `style`'s map, then `scale` moved to the press's
    // `--exact-scale`.
    let map = crate::style::transition_map(
        &crate::style::transition_entries(&crate::style::transition_spring()),
        true,
        false,
    );
    assert_eq!(
        crate::style::tests::run(
            &map,
            &[
                "-exact-tint-color 1s",
                "tint-color 1s, opacity 1s",
                "/**/--exact-tint 1s",
                "opacity 1s -exact-spring(1, 2, 3), scale 1s",
                "press-scale 1s",
                "animation-trigger 1s, --exact-π 1s",
            ]
        ),
        serde_json::json!([
            "--exact-tint 1s",
            "opacity 1s",
            "none",
            "--exact-scale 1s,scale 0s,--exact-scale 1s,--exact-scale-y 1s",
            "none",
            "none"
        ])
    );
    crate::style::tests::assert_spring_transitions(&map, true);
}

use crate::style::{
    color_map,
    tests::{role, run},
};

/// A bound `filter` (LLP 1095 D1) is written through the colour map:
/// the emitted binding wraps its value in `color_map(plan)`, a module
/// constant every colour site shares (`$cm`), which turns
/// a role into its CSS, an admitted `-exact-platform-color()` literal into its
/// fallback, and refuses one the plan does not hold.
#[test]
fn a_bound_filter_goes_through_the_colour_map() {
    let literal = "drop-shadow(0px 2px 4px -exact-platform-color(ios webJsFilterColor, #010203))";
    let source = format!(
        r#"component App
  state on = false
  action flip
    on = !on
  view
    column
      button press=flip testId="flip"
        text "Flip"
      text "Shadow" filter=(on ? "{literal}" : "drop-shadow(0px 2px 4px -exact-system-orange)")
"#
    );
    let plan = contract::compile(&source).unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    let map = color_map(&plan);
    assert!(
        map.contains("webJsFilterColor"),
        "the plan admits the literal"
    );
    assert!(
        js.contains(&format!("const $cm={map};\n")) && js.contains(",\"filter\",\"\",()=>mapped(("),
        "the bound filter is not mapped:\n{js}"
    );
    // One constant, however many sites; none where no site maps a colour.
    assert_eq!(js.matches("const $cm=").count(), 1);
    let plain = contract::compile(
        "component App\n  state on = false\n  view\n    text \"Plain\" opacity=(on ? 0.5 : 1)\n",
    )
    .unwrap();
    let plain = crate::emit::emit(&plain, false, false).unwrap().js;
    assert!(
        plain.contains("\"opacity\"") && !plain.contains("$cm"),
        "{plain}"
    );
    assert_eq!(
        run(
            &map,
            &[
                "drop-shadow(0px 2px 4px -exact-system-orange)",
                literal,
                "drop-shadow(0px 2px 4px -exact-platform-color(ios webJsOtherColor, #010203))",
            ]
        ),
        serde_json::json!([
            format!("drop-shadow(0px 2px 4px {})", role("system-orange")),
            "drop-shadow(0px 2px 4px #010203ff)",
            "unset",
        ])
    );
}

/// A grouped row whose flag is bound chooses between two metrics as it
/// runs (LLP 1115.002 D6): the page, which keeps no kernel, reads each
/// name as its value in the web's column, as the kernel reads a literal
/// one. A number takes the row's `px`, a role goes on through the colour
/// map, and a metric with no row on the web unsets the row.
#[test]
fn a_bound_metric_is_its_value_in_the_webs_column() {
    let plan = contract::compile(
        r#"component App
  state gone = false
  action flip
    gone = !gone
  view
    list appearance="auto" flex=1
      section
        button press=flip destructive=gone testId="row"
          if gone
            image "symbol:sf/trash"
          text "Remove"
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(
        !js.contains("\"-exact-grouped-") || js.contains("Object.hasOwn(M,v)?M[v]:v"),
        "a metric's name is bound and nothing reads it:\n{js}"
    );
    let named = |row: &str| {
        let binding = plan
            .bindings
            .iter()
            .find(|b| {
                b.kind == exact_plan::BindingKind::Style
                    && exact_kernel::StyleId::from_bit(b.id as u32)
                        .is_some_and(|id| id.name() == row)
                    && crate::style::literal(&plan, plan.code(b.expr)).is_none()
                    && crate::style::metric_map(&plan, plan.code(b.expr)).is_some()
            })
            .unwrap_or_else(|| panic!("no bound {row} names a metric"));
        crate::style::metric_map(&plan, plan.code(binding.expr)).unwrap()
    };
    // The row's content starts at its inset, the row spanning its card
    // (LLP 1084 D7).
    assert_eq!(
        run(
            &named("padding_left"),
            &[
                "-exact-grouped-row-inset",
                "-exact-grouped-button-padding-start",
                "12px"
            ]
        ),
        serde_json::json!([16, 16, "12px"])
    );
    // Red when destructive, by its role; the label's colour is no metric.
    assert_eq!(
        run(
            &named("text_color"),
            &["-exact-grouped-destructive-color", "-exact-label"]
        ),
        serde_json::json!(["-exact-system-red", "-exact-label"])
    );
    // The Mac's push button's margin is no row on the web.
    assert_eq!(
        run(
            &named("margin_left"),
            &["-exact-grouped-button-margin-inline", "unset"]
        ),
        serde_json::json!([null, "unset"])
    );
}

/// A bound `column-count` of 0 is CSS `auto` (LLP 1093 §1), as css.rs
/// writes the row. The JS target must write that string: `setProperty`
/// rejects `"0"`, the inline declaration drops, a class rule stays, and
/// the journal records the refusal. Toggling 2 then 0 computes `auto`.
#[test]
fn a_bound_column_count_of_zero_computes_to_auto() {
    let plan = contract::compile(
        r#"component App
  state n = 2
  action auto
    n = 0
  view
    view column-count=n testId="flow"
      view
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    let marker = "\"column-count\",\"";
    let at = js
        .find(marker)
        .unwrap_or_else(|| panic!("no column-count write:\n{js}"));
    let rest = &js[at + marker.len()..];
    let (unit, after) = rest.split_once('"').expect("unit");
    let map = after.strip_prefix(",()=>mapped(").and_then(|mapped| {
        let (_, map) = mapped.split_once(")(),")?;
        map.split_once(",\"unset\")").map(|(m, _)| m.to_string())
    });
    let map_src = map.unwrap_or_else(|| "v=>v".into());
    let script = format!(
            "const map={map_src};const unit={unit:?};const write=v=>{{const m=map(v);return m==null?null:typeof m===\"number\"?m+unit:String(m)}};console.log(JSON.stringify([write(0),write(2),write(null)]))"
        );
    let bun = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
        .args(["-e", &script])
        .output()
        .expect("bun");
    assert!(
        bun.status.success(),
        "{}",
        String::from_utf8_lossy(&bun.stderr)
    );
    let written: serde_json::Value = serde_json::from_slice(&bun.stdout).unwrap();
    assert_eq!(
        written,
        serde_json::json!(["auto", "2", null]),
        "column-count write unit={unit:?} map={map_src}\n{js}"
    );
    let dir = std::env::temp_dir().join(format!("exact-column-count-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let page = dir.join("col.html");
    let cursor_writes =
        crate::style::style_writes(exact_kernel::StyleId::Cursor as u16, false, true).unwrap();
    let cursor_map = cursor_writes[0].map.unwrap();
    let html = format!(
        r#"<!doctype html><meta charset="utf-8"><style>#flow{{column-count:3;width:320px}}button{{cursor:default}}</style><div id="flow">column</div><div style="cursor:grab"><button id="cursor">Cursor</button></div><pre id="out"></pre><script>
const journal=[];globalThis.exact={{journal,now:()=>0}};
function css(e,prop,unit,v){{const t=v==null?null:typeof v==="number"?v+unit:String(v);if(t==null){{e.style.removeProperty(prop);return}}e.style.removeProperty(prop);e.style.setProperty(prop,t);if(!e.style.getPropertyValue(prop))journal.push(`unset ${{prop}}: ${{JSON.stringify(v)}} is not a value it takes`)}}
const map={map_src};const unit={unit:?};const flow=document.getElementById("flow");
const apply=v=>css(flow,"column-count",unit,map(v));
apply(2);const after2=getComputedStyle(flow).columnCount;const journal2=journal.slice();journal.length=0;
apply(0);const after0=getComputedStyle(flow).columnCount;
const journal0=journal.slice();journal.length=0;
const cursorMap={cursor_map},cursor=document.getElementById("cursor");
const cursors=["pointer","inherit","unset","not-a-cursor",null].map(v=>{{css(cursor,"cursor","",cursorMap(v));return getComputedStyle(cursor).cursor}});
document.getElementById("out").textContent=JSON.stringify({{after2,after0,journal2,journal0,inline:flow.style.getPropertyValue("column-count"),cursors,cursorJournal:journal}});
</script>"#
    );
    std::fs::write(&page, html).unwrap();
    // Use the same provisioned browser carrier as the app proofs. Chrome's
    // --dump-dom can stay alive indefinitely on Linux even after the script ran.
    let browser_script = format!(
        r#"
import {{ chromium }} from 'playwright-core';
const browser = await chromium.launch({{executablePath: process.env.CHROME, headless: true, args: ['--no-sandbox', '--disable-dev-shm-usage']}});
try {{
  const page = await browser.newPage();
  await page.goto({});
  process.stdout.write(await page.locator('#out').textContent());
}} finally {{ await browser.close(); }}
"#,
        serde_json::to_string(&format!("file://{}", page.display())).unwrap()
    );
    let result = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
        .args(["--eval", &browser_script])
        .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .output()
        .expect("Bun runs the provisioned browser");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let computed: serde_json::Value =
        serde_json::from_slice(&result.stdout).expect("computed styles");
    assert_eq!(computed["after2"], "2", "{computed}");
    assert_eq!(computed["after0"], "auto", "{computed}");
    assert_eq!(computed["journal2"], serde_json::json!([]), "{computed}");
    assert_eq!(computed["journal0"], serde_json::json!([]), "{computed}");
    assert_eq!(computed["inline"], "auto", "{computed}");
    assert_eq!(
        computed["cursors"],
        serde_json::json!(["pointer", "grab", "grab", "grab", "default"]),
        "{computed}"
    );
    assert_eq!(
        computed["cursorJournal"].as_array().unwrap().len(),
        1,
        "{computed}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A computed corner given a list (`10px 20px`, `10px / 20px`) is
/// refused whole with a journal line, as the kernel refuses it; a calc
/// is one value.
#[test]
fn a_computed_corner_list_is_refused_as_the_kernel_refuses_it() {
    let plan = contract::compile(
            "component App\n  state r = \"10px 20px\"\n  view\n    view border-top-left-radius=r testId=\"c\"\n",
        )
        .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(
        js.contains("unset border-top-left-radius: ") && js.contains(",say,"),
        "{js}"
    );
    let map = crate::style::corner_list(exact_kernel::StyleId::BorderRadiusTopLeft);
    let script = format!(
            "const journal=[];const say=l=>journal.push(l);const m={map};console.log(JSON.stringify({{out:[\"10px 20px\",\"10px/20px\",\"calc(10px + 2px)\",\"12px\",8,null].map(m),journal:journal.length}}))"
        );
    let bun = std::process::Command::new(std::env::var("BUN").unwrap_or_else(|_| "bun".into()))
        .args(["-e", &script])
        .output()
        .expect("bun");
    assert!(
        bun.status.success(),
        "{}",
        String::from_utf8_lossy(&bun.stderr)
    );
    let got: serde_json::Value = serde_json::from_slice(&bun.stdout).unwrap();
    assert_eq!(
        got,
        serde_json::json!({"out": ["unset", "unset", "calc(10px + 2px)", "12px", 8, null], "journal": 2})
    );
}

/// A native button's bound cap is marked, as its bound size is, so the
/// neutral look's touch-screen tab keeps its padding even (neutral.css).
#[test]
fn a_native_button_marks_a_bound_cap() {
    let plan = contract::compile(
        "component App\n  state n = 0\n  view\n    button max-height=(n + 40)\n      text \"Go\"\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(js.contains("\"data-exact-max-height\""), "{js}");
}

/// A native button's face reads its gap and direction from custom properties on the button itself, which the
/// sheet resets on each button (index.html), so a bound row writes them there and on no other element: not on a
/// button that holds its own content or whose appearance is `none`, which has no face.
#[test]
fn only_a_native_button_writes_its_face_rows() {
    let js = |node: &str, child: &str| {
        let source = format!(
            "component App\n  state g = 8\n  state d = \"row\"\n  view\n    {node}\n{child}"
        );
        crate::emit::emit(&contract::compile(&source).unwrap(), false, false)
            .unwrap()
            .js
    };
    let button = js("button \"Go\" buttonStyle=\"bordered\" gap=g", "");
    for face in ["--exact-button-row-gap", "--exact-button-column-space"] {
        assert!(button.contains(face), "{face}: {button}");
    }
    for other in ["column", "button", "button appearance=\"none\""] {
        let js = js(
            &format!("{other} gap=g flex-direction=d"),
            "      text \"Go\"\n",
        );
        assert!(js.contains("\"row-gap\"") && js.contains("\"flex-direction\""));
        assert!(!js.contains("--exact-button-"), "{other}: {js}");
    }
}

/// An image's sizing mark is there while any of its sizing rows holds a value, so its bound sizing rows share
/// one binding that asks them all, and a literal sizing row, which holds one always, leaves none to write.
#[test]
fn an_image_sets_its_sizing_mark_once_from_all_its_bound_rows() {
    let js = |image: &str| {
        let source = format!(
            "component App\n  state ar = 2\n  state on = false\n  view\n    image {image} flex-grow=(on ? 1 : none)\n"
        );
        crate::emit::emit(&contract::compile(&source).unwrap(), false, false)
            .unwrap()
            .js
    };
    let both = js("\"assets/x.png\" aspect-ratio=ar");
    let bound = "\"data-symbol-sized\",";
    assert_eq!(both.matches(bound).count(), 1, "{both}");
    let mark = both.split(bound).nth(1).unwrap();
    assert_eq!(
        mark.split(';').next().unwrap().matches("==null").count(),
        2,
        "{both}"
    );
    let literal = js("\"symbol:star\" aspect-ratio=1");
    assert!(
        literal.contains("\"data-symbol-sized\":") && !literal.contains(bound),
        "{literal}"
    );
}

/// A bound row's paint fact is kept on the element (tree.js `Pf`), under its binding's kind and row, and in no
/// attribute: a page is served none, so adopting one would write it.
#[test]
fn a_bound_paint_fact_is_no_attribute() {
    let plan = contract::compile(
        "component App\n  state off = false\n  state z = 2\n  view\n    column position=\"relative\"\n      button \"b\" disabled=off z-index=z\n",
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    let fact = format!(
        "\"{}-{}\",",
        exact_plan::BindingKind::Prop as u8,
        exact_kernel::PropId::Disabled as u16
    );
    let bound = js.split("Pf(").nth(1).unwrap_or_default();
    assert!(bound.contains(&fact), "{fact}: {js}");
    assert!(!js.contains("data-exact-f-"), "{js}");
    assert!(js.contains("\"data-exact-zi\""), "{js}");
}

/// LLP 1145 D6: `decoding` is emitted before `src` on static and dynamic
/// images; `decoding="sync"` suppresses `loading="lazy"` on repeated images.
#[test]
fn image_decoding_hint_precedes_src_and_sync_suppresses_lazy() {
    let plan = contract::compile(
        r#"component App
  state mode = "sync"
  view
    column
      for name in ["a", "b"] key=name
        image `assets/${name}.png` decoding="sync"
      for name in ["c", "d"] key=name
        image `assets/${name}.png` decoding="auto"
      for name in ["e", "f"] key=name
        image "assets/static.png" decoding=mode
"#,
    )
    .unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    // Sync repeated image: decoding="sync", no loading="lazy".
    assert!(js.contains("\"decoding\":\"sync\""), "{js}");
    // Auto repeated image: decoding="auto" and loading="lazy" before src.
    assert!(
        js.contains("\"decoding\":\"auto\",\"loading\":\"lazy\""),
        "{js}"
    );
    // Dynamic decoding on repeated image with static src: decoding P runs before src P, with "lazy" fallback.
    let dec_pos = js.find("\"decoding\",").expect("dynamic decoding P");
    let src_pos = js[dec_pos..]
        .find("\"src\",")
        .expect("deferred static src P after dynamic decoding");
    assert!(js[dec_pos..dec_pos + src_pos].contains("\"lazy\""), "{js}");
    assert!(!js.contains("\"src\":\"assets/static.png\""), "{js}");
}

/// Emit CSS for the same retained viewport-relative `translate` kernel nodes
/// through both web targets (`exact_web::css::css_text` for wasm and
/// `exact_web::host::template::parts_with` + `presence_decls` for web-JS).
/// `host/web/tests/translate-sample.test.mjs` loads the printed JSON in Chromium.
#[test]
fn retained_viewport_translate_emits_web_wasm_and_js_targets() {
    use exact_kernel::style::relative::TranslateLength::{Points, Viewport};
    use exact_kernel::style::ViewportUnit::{self, Dvh, Vh, Vw};
    use exact_kernel::{NodeType, Op, StyleId, StyleProps, StyleValue, Vec2};

    exact_kernel::style::link_all();

    let box_with = |extra: &[(StyleId, StyleValue<'_>)]| {
        let mut style = StyleProps::default();
        for (id, value) in [
            (StyleId::PositionType, StyleValue::Text("absolute".into())),
            (StyleId::Left, StyleValue::Number(0.0)),
            (StyleId::Top, StyleValue::Number(0.0)),
            (StyleId::Width, StyleValue::Number(200.0)),
            (StyleId::Height, StyleValue::Number(100.0)),
        ]
        .iter()
        .chain(extra)
        {
            style.set_dynamic(*id, value).unwrap();
        }
        style
    };

    let mut transition_style = box_with(&[(
        StyleId::Transition,
        StyleValue::Text("translate 1s linear".into()),
    )]);
    transition_style
        .set_viewport_translate(StyleId::Translate, [Points(0.0), Viewport(Vh, 50.0)])
        .unwrap();

    let mut press_style = box_with(&[
        (StyleId::TranslatePercent, StyleValue::Text("10% 0".into())),
        (StyleId::TranslateZ, StyleValue::Text("0 0 20px".into())),
        (
            StyleId::PressTranslatePercent,
            StyleValue::Text("0 25%".into()),
        ),
    ]);
    press_style
        .set_viewport_translate(StyleId::Translate, [Points(0.0), Viewport(Vh, 50.0)])
        .unwrap();
    press_style
        .set_viewport_translate(
            StyleId::PressTranslate,
            [Viewport(Vw, 5.0), Viewport(Dvh, 10.0)],
        )
        .unwrap();

    let mut rem_press_style = box_with(&[]);
    let rem_tr = StyleValue::Text("calc(50% + 1rem - 4px) -0.5rem calc(2rem - 6px)".into());
    for id in [
        StyleId::Translate,
        StyleId::TranslatePercent,
        StyleId::TranslateZ,
    ] {
        rem_press_style.set_dynamic(id, &rem_tr).unwrap();
    }
    let rem_pt = StyleValue::Text("calc(1rem - 4px) 25%".into());
    for id in [StyleId::PressTranslate, StyleId::PressTranslatePercent] {
        rem_press_style.set_dynamic(id, &rem_pt).unwrap();
    }

    // Default web kernel has a 0x0 viewport, so resolved fallback pixels are 0px.
    let mut kernel = exact_web::host::template::kernel();
    let view = |id| Op::CreateView {
        id,
        node_type: NodeType::View,
    };
    kernel
        .apply(
            0,
            1,
            &[
                view(1),
                view(2),
                view(3),
                view(4),
                Op::SetChildren {
                    id: 1,
                    children: vec![2, 3, 4],
                },
                Op::AttachRoot { id: 1 },
                Op::SetStyle {
                    id: 2,
                    patch: Box::new(transition_style),
                },
                Op::SetStyle {
                    id: 3,
                    patch: Box::new(press_style),
                },
                Op::SetStyle {
                    id: 4,
                    patch: Box::new(rem_press_style),
                },
            ],
        )
        .unwrap();
    let zero = Vec2 { x: 0.0, y: 0.0 };
    assert_eq!(kernel.node(2).unwrap().style.translate, zero);
    assert_eq!(kernel.node(3).unwrap().style.translate, zero);
    assert_eq!(kernel.node(3).unwrap().style.press_translate, zero);

    let plan =
        contract::compile("component App\n  view\n    column\n      box\n      box\n      box\n")
            .unwrap();
    let emit_js = |id| {
        let mut class_css = exact_web::host::template::parts_with(
            &kernel,
            &plan,
            id,
            false,
            false,
            Default::default(),
        )
        .unwrap()
        .css;
        let inline_style = super::presence_decls(&mut class_css, &[]);
        serde_json::json!({ "classCss": class_css, "inlineStyle": inline_style })
    };
    let units: Vec<_> = ViewportUnit::ALL
        .into_iter()
        .filter(|u| !u.is_container())
        .map(|unit| {
            let mut style = StyleProps::default();
            style
                .set_viewport_translate(
                    StyleId::Translate,
                    [Viewport(unit, 12.5), Viewport(unit, -50.0)],
                )
                .unwrap();
            serde_json::json!({
                "unit": unit.name(),
                "wasm": exact_web::css::css_text(&style, &[]).0,
                "js": exact_web::css::css_text_relative(&style, &[]).0,
            })
        })
        .collect();

    let payload = serde_json::json!({
        "wasm": {
            "transition": exact_web::css::css_text(kernel.node(2).unwrap().style, &[]).0,
            "press": exact_web::css::css_text(kernel.node(3).unwrap().style, &[]).0,
            "remPress": exact_web::css::css_text(kernel.node(4).unwrap().style, &[]).0,
        },
        "js": { "transition": emit_js(2), "press": emit_js(3), "remPress": emit_js(4) },
        "units": units,
    });
    println!("VIEWPORT_TRANSLATE_EMISSION {payload}");
}

#[test]
fn active_transition_emits_press_timing_in_statically_and_dynamically() {
    let plan = contract::compile(
        r#"style Press
  transition = "translate 280ms cubic-bezier(0.34, 1.56, 0.64, 1)"
  :active
    translate = "0px 5px"
    transition = "translate 60ms ease-out"

component App
  state fast = true
  action toggle
    fast = !fast
  view
    column
      button class=Press press=toggle testId="static"
        text "Static"
      column press=toggle testId="dynamic"
        :active
          translate = "0px 5px"
          transition = (fast ? "translate 60ms ease-out" : none)
        text "Dynamic"
"#,
    )
    .unwrap();
    let output = crate::emit::emit(&plan, false, false).unwrap();
    // Static `:active transition` stays in the node's static class beside `--exact-press-timing`
    // (isolated from descendants via `@property { inherits: false }` in `index.html`).
    assert!(
        output.css.contains(
            r#"--exact-press-timing:{"translate":[280.0,0.0,"cubic-bezier(0.34,1.56,0.64,1)"]};"#
        ),
        "{}",
        output.css
    );
    assert!(
        output
            .css
            .contains(r#"--exact-press-timing-in:{"translate":[60.0,0.0,"ease-out"]};"#),
        "{}",
        output.css
    );
    assert!(
        !output
            .js
            .contains(r#"--exact-press-timing-in:{\"translate\":[60.0,0.0,\"ease-out\"]};"#),
        "static press timing must remain in CSS class rather than inline style:\n{}",
        output.js
    );
    // Dynamic `:active transition` writes `--exact-press-timing-in` reactively with `{}` clear fallback.
    assert!(
        output.js.contains(",\"--exact-press-timing-in\",\"\",()=>")
            && output.js.contains(",\"{}\")"),
        "{}",
        output.js
    );
}

/// A side its author wrote logically (LLP 1001 §1) is written as that
/// logical property, bound or not, so the browser places it by the
/// direction as the kernel does.
#[test]
fn a_logical_side_is_written_as_its_logical_property() {
    let plan = contract::compile(
        "component App\n  state wide = false\n  view\n    column direction=\"rtl\"\n      text \"a\" margin-inline-end=(wide ? 12 : 4) padding-inline-start=(wide ? 8 : 2) padding-inline-end=6 testId=\"bound\"\n",
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    for side in ["margin-inline-end", "padding-inline-start"] {
        assert!(
            out.js.contains(&format!("\"{side}\"")),
            "{side}: {}",
            out.js
        );
    }
    for side in ["margin-right", "padding-left", "padding-right"] {
        assert!(
            !out.js.contains(&format!("\"{side}\"")),
            "{side}: {}",
            out.js
        );
    }
    assert!(out.css.contains("padding-inline-end:6px"), "{}", out.css);
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
}

#[test]
fn rem_translate_and_active_translate_emit_in_web_js() {
    let plan = contract::compile(
        r#"component App
  state on = false
  action flip
    on = not on
  view
    main
      view press=flip role="switch" aria-checked=on width="2.5rem" height="1.5rem" testId="sw"
        :active
          translate = (on ? "calc(1rem - 4px) 0px" : "0.25rem 0px")
        view width="1.125rem" height="1.125rem" testId="thumb" translate=(on ? "calc(1rem - 4px) 0px" : "0px 0px")
      view press=flip testId="static" translate="calc(50% + 1rem - 4px) -0.5rem calc(2rem - 6px)"
        :active
          translate = "calc(1rem - 4px) 25%"
"#,
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    // Dynamic `:active translate` uses `pressTranslateParts` (handles calc() and 2D limit),
    // dynamic `translate` normalizes through `translateValue`, and paint `POLICY` reuses `pressTranslateParts`.
    assert!(out.js.contains("pressTranslateParts"), "{}", out.js);
    assert!(out.js.contains("translateValue"), "{}", out.js);
    assert!(
        out.js.contains("(pressTranslateParts)(v)!=null"),
        "{}",
        out.js
    );
    assert!(out.js.contains("calc(1rem - 4px) 0px"), "{}", out.js);
    // Static rem translate and press translate keep authored rem in emitted CSS/inline style.
    let combined = format!("{}\n{}", out.css, out.js);
    assert!(
        combined.contains("calc(1rem + -4px + 50%) -0.5rem calc(2rem + -6px)"),
        "{combined}"
    );
    assert!(
        combined.contains("--exact-press-x:calc(1rem + -4px)"),
        "{combined}"
    );
}

#[test]
fn viewport_translate_and_active_translate_emit_in_web_js() {
    let plan = contract::compile(
        r#"component App
  state open = false
  action toggle
    open = not open
  view
    main
      view press=toggle testId="dyn" translate=(open ? "0 calc(50svh - 25%)" : "0 50vh")
        :active
          translate = (open ? "5vw 10dvh" : "0 10vh")
      view press=toggle testId="static" translate="1rem calc(50svh - 25%)"
        :active
          translate = "5vw calc(10dvh + 25%)"
"#,
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert!(out.js.contains("pressTranslateParts"), "{}", out.js);
    assert!(out.js.contains("translateValue"), "{}", out.js);
    assert!(out.js.contains("0 calc(50svh - 25%)"), "{}", out.js);
    let combined = format!("{}\n{}", out.css, out.js);
    assert!(combined.contains("1rem calc(50svh + -25%)"), "{combined}");
    assert!(
        combined.contains("--exact-press-x:5vw")
            && combined.contains("--exact-press-y:calc(10dvh + 25%)"),
        "{combined}"
    );
}

#[test]
fn computed_active_transition_alone_validates_on_web_js() {
    let plan = contract::compile(
        r#"component App
  state timing = "translate 60ms ease-out"
  action invalidate
    timing = "translate bogus"
  view
    column press=invalidate testId="timing-only"
      :active
        transition = timing
      text "Timing only"
"#,
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    assert!(
        out.js.contains("invalid press-transition value") && out.js.contains("$parseTransition"),
        "{}",
        out.js
    );
}

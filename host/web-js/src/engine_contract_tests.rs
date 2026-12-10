//! Compiler tests verifying `docs/web-engine-contract.md` invariants on generated JS:
//! monomorphic state/row/record shapes, zero emitted `delete` operators, and hero `<img>`
//! preload-scanner attributes.

/// Records construct dense positional arrays in declared field order regardless of the
/// order fields are written at call sites, keeping V8 Maps and JSC Structures monomorphic.
#[test]
fn emitted_records_and_state_shapes_are_monomorphic_without_delete() {
    let source = r#"shape Item
  id: number
  label: string
  active: bool

component App
  state count = 0
  state query = ""
  state items = [Item(label="first", active=true, id=1), Item(active=false, id=2, label="second")]
  action rename
    items = [Item(id=1, label=query, active=true)]
  view
    column
      text `${count}`
      for item in items key=item.id
        text `${item.id}: ${item.label}`
"#;
    let plan = contract::compile(source).unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;

    assert!(
        !js.contains("delete "),
        "emitted JS must not mutate object shapes with `delete`: {js}"
    );
    // State slots emit in deterministic slot index order via fixed `sig(...)` factories.
    let s0 = js.find("const s_0=").expect("s_0 state slot");
    let s1 = js.find("const s_1=").expect("s_1 state slot");
    let s2 = js.find("const s_2=").expect("s_2 state slot");
    assert!(s0 < s1 && s1 < s2, "state slots out of order: {js}");
    // Records emit dense positional tuples `[id, label, active]` indexed positionally (`[0]`, `[1]`),
    // never out-of-order object literals that create polymorphic hidden classes.
    assert!(
        js.contains("[1,\"first\",!0]") && js.contains("[2,\"second\",!1]"),
        "expected canonical positional record tuples in declared field order: {js}"
    );
    assert!(
        js.contains("[0]") && js.contains("[1]"),
        "expected positional field reads on compiled records: {js}"
    );
}

/// Hero `<img>` elements emit `decoding` ahead of literal `src` and preserve explicit
/// dimensions so Blink and WebKit preload scanners discover the request in early HTML.
#[test]
fn hero_image_emits_decoding_before_literal_src_and_dimensions() {
    let source = r#"component App
  view
    column
      image "https://example.com/hero.webp" width=640 height=360 decoding="sync"
"#;
    let plan = contract::compile(source).unwrap();
    let emitted = crate::emit::emit(&plan, false, false).unwrap();
    let dec = emitted
        .js
        .find("\"decoding\":\"sync\"")
        .expect("decoding attribute");
    let src = emitted
        .js
        .find("\"src\":\"https://example.com/hero.webp\"")
        .expect("literal src attribute");
    assert!(
        dec < src,
        "decoding must precede src for browser preload/decode ordering: {}",
        emitted.js
    );
    assert!(
        emitted.css.contains("width:640px") && emitted.css.contains("height:360px"),
        "expected explicit hero dimensions in static stylesheet: {}",
        emitted.css
    );
}

//! The web host's element projection (LLP 1007.001): a lone plain text is
//! its box's text content.

use exact_runner::Event;
use exact_web::Host;

/// The same projection supplies live batches and pre-rendered HTML. The
/// browser owns the frame; native fields carry no host-authored dimensions.
#[test]
fn native_fields_step_out_of_the_reset_in_batches_and_documents() {
    let plan = contract::compile(include_str!(
        "../../../web-js/conformance/native-fields.contract"
    ))
    .unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (host, first) = Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    let document = host.document().unwrap().root;
    for name in [
        "plain",
        "password",
        "search",
        "email",
        "number",
        "multiline",
        "padded",
        "disabled",
        "inherited",
        "inherited-area",
        "bare",
        "devolved",
        "markdown",
    ] {
        let kernel = host.runner().kernel();
        let key = kernel.find_by_test_id(name)[0];
        let id = kernel.node_by_key(key).unwrap().id;
        let op = first
            .split("{\"op\":\"create\",")
            .find(|op| op.starts_with(&format!("\"id\":{id},")))
            .unwrap()
            .split("{\"op\":")
            .next()
            .unwrap();
        let native = !matches!(name, "bare" | "devolved" | "markdown");
        assert_eq!(op.contains("\"data-native\":\"\""), native, "{op}");
        let tag = document
            .split(&format!("data-testid=\"{name}\""))
            .next()
            .unwrap()
            .rsplit('<')
            .next()
            .unwrap();
        assert_eq!(tag.contains("data-native"), native, "{name}: {tag}");
        if matches!(name, "plain" | "password" | "multiline") {
            let css = op.split("\"css\":\"").nth(1).unwrap();
            assert!(!css.contains("width:") && !css.contains("height:"), "{css}");
        }
    }
}

fn view_with_test_id(host: &Host<caltrain_data::Caltrain>, test_id: &str) -> u32 {
    let k = host.runner().kernel();
    let key = k.find_by_test_id(test_id)[0];
    k.node_by_key(key).unwrap().id
}

#[test]
fn a_mount_projects_text_folds_with_the_final_handlers() {
    let plan = contract::compile(
        r#"component App
  state shown = false
  action show
    shown = not shown
  view
    column
      button press=show testId="show"
        text "Show"
      if shown
        column testId="handled"
          text "Press" press=show
        column testId="plain"
          text "Plain"
"#,
    )
    .unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (mut host, _) = Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    for _ in 0..2 {
        let kernel = host.runner().kernel();
        let show = kernel
            .node_by_key(kernel.find_by_test_id("show")[0])
            .unwrap()
            .id;
        let batch = host.dispatch(show, Event::Press);
        let kernel = host.runner().kernel();
        for (name, folded) in [("handled", false), ("plain", true)] {
            let id = kernel
                .node_by_key(kernel.find_by_test_id(name)[0])
                .unwrap()
                .id;
            let create = batch
                .split("{\"op\":\"create\",")
                .find(|op| op.starts_with(&format!("\"id\":{id},")))
                .unwrap()
                .split("{\"op\":")
                .next()
                .unwrap();
            assert_eq!(create.contains("display:block;"), folded, "{create}");
            assert!(
                !batch.contains(&format!("\"op\":\"style\",\"id\":{id},")),
                "{batch}"
            );
        }
        host.dispatch(show, Event::Press);
    }
}

/// A text that is its box's only child, with nothing of its own, is the box's
/// text content (LLP 1007.001): its element makes no box. One with a test id,
/// a row of its own, a sibling or a handler keeps its box, and a sibling that
/// arrives later takes the fold back. A block button folds its label at any
/// height (Chrome centres a block button's line boxes as the kernel centres
/// its text, LLP 1001 §1); a flex one only where its height is its text's.
/// Under a box that restricts touch the folded text is an inline box.
#[test]
fn a_lone_plain_text_is_its_boxs_text_content() {
    let plan = contract::compile(
        r##"component App
  state more = false
  action grow
    more = not more
  view
    column
      button appearance="none" press=grow testId="grow"
        text "Grow"
      button appearance="none" testId="named"
        text "x" testId="label"
      button appearance="none" testId="styled"
        text "x" color="#ff0000"
      column testId="pair"
        text "a"
        if more
          text "b"
      button appearance="none" testId="tall" height=48
        text "t"
      row
        button appearance="none" testId="stretched"
          text "s"
      row align-items=(more ? "stretch" : "center")
        button appearance="none" testId="flips" display="flex" flex-direction="column"
          text "f"
      row touch-action="none"
        button appearance="none" testId="touchy"
          text "p"
"##,
    )
    .unwrap();
    let (mut host, first) = Host::boot(
        &plan.encode(),
        caltrain_data::Caltrain,
        Default::default(),
        "/",
    )
    .unwrap();
    let k = host.runner().kernel();
    let child = |test_id: &str| {
        let key = k.find_by_test_id(test_id)[0];
        k.node_by_key(key).unwrap().children()[0]
    };
    let css = |batch: &str, id: u32| {
        let at = batch.find(&format!("\"id\":{id},"))?;
        let op = &batch[at..];
        let op = &op[..op.find("{\"op\"").unwrap_or(op.len())];
        op.split("\"css\":\"")
            .nth(1)
            .map(|c| c[..c.find('"').unwrap()].to_owned())
    };
    let (grow, named, styled, pair) = (
        child("grow"),
        child("named"),
        child("styled"),
        child("pair"),
    );
    assert_eq!(
        css(&first, grow).as_deref(),
        Some("display:contents;"),
        "{first}"
    );
    assert!(!css(&first, named).unwrap().contains("contents"), "{first}");
    assert!(
        !css(&first, styled).unwrap().contains("contents"),
        "{first}"
    );
    assert!(css(&first, pair).unwrap().contains("contents"), "{first}");
    // Its button lays it out as a block, with no anonymous item around it.
    let button = view_with_test_id(&host, "grow");
    assert!(
        css(&first, button).unwrap().ends_with("display:block;"),
        "{first}"
    );
    let named_button = view_with_test_id(&host, "named");
    assert!(
        !css(&first, named_button)
            .unwrap()
            .ends_with("display:block;"),
        "{first}"
    );
    // A block button centres its line boxes as the kernel centres its text,
    // whatever its height; a flex column folds only at its text's height.
    let (tall, stretched, flips) = (child("tall"), child("stretched"), child("flips"));
    assert!(css(&first, tall).unwrap().contains("contents"), "{first}");
    assert!(
        css(&first, stretched).unwrap().contains("contents"),
        "{first}"
    );
    assert!(css(&first, flips).unwrap().contains("contents"), "{first}");
    // Under `touch-action: none` a folded text is an inline box: Chrome keeps
    // no effective touch action for a `display: contents` element's text.
    assert_eq!(
        css(&first, child("touchy")).as_deref(),
        Some("display:inline;"),
        "{first}"
    );
    // A second text arrives: the first is a box again.
    let grown = host.dispatch(view_with_test_id(&host, "grow"), Event::Press);
    assert!(
        !css(&grown, pair).expect("restyled").contains("contents"),
        "{grown}"
    );
    let pair_box = view_with_test_id(&host, "pair");
    assert!(
        !css(&grown, pair_box)
            .expect("restyled")
            .ends_with("display:block;"),
        "{grown}"
    );
    // The row comes to stretch its button: the button's text is a box again.
    assert!(
        !css(&grown, flips).expect("restyled").contains("contents"),
        "{grown}"
    );
    assert!(
        !css(&grown, view_with_test_id(&host, "flips"))
            .expect("restyled")
            .ends_with("display:block;"),
        "{grown}"
    );
}

/// Both live wasm projection and SSR HTML emit `data-exact-anchor-inset`,
/// `top:anchor(bottom)`, `position-anchor:auto;`, and `flip-block` for literal
/// block anchor insets (including bound `popover`), while bound `anchor()`
/// strings are stripped from CSS and journaled on boot and action updates.
#[test]
fn popover_anchor_inset_projects_css_and_refuses_bound_queries_on_wasm() {
    let src = r#"fn edge(): string = "ANCHOR(bottom)"
component App
  state enabled = false
  state dynTop = "10px"
  action poison
    dynTop = "\\61 nchor(top)"
  view
    column
      column id="card" testId="card" popover="auto" left=14 right=14 top="anchor(bottom)" position-try-fallbacks="flip-block"
        text "hello"
      column id="bound" testId="bound" popover=(enabled ? some("auto") : none) left=14 right=14 bottom="anchor(top)"
      box testId="from-fn" position="fixed" top=edge()
      for v in ["8px", "anchor(bottom)"] key=v
        box testId=v position="fixed" top=v
      box testId="from-state" position="fixed" top=dynTop
      button "Poison" testId="poison" press=poison
"#;
    let plan = contract::compile(src).unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (mut host, first) = Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    let doc = host.document().unwrap().root;
    let create_op = |batch: &str, id: u32| -> String {
        batch
            .split("{\"op\":\"create\",")
            .find(|op| op.starts_with(&format!("\"id\":{id},")))
            .unwrap()
            .split("{\"op\":")
            .next()
            .unwrap()
            .to_string()
    };
    let id_of = |host: &Host<()>, name: &str| {
        let k = host.runner().kernel();
        k.node_by_key(k.find_by_test_id(name)[0]).unwrap().id
    };
    let css_of = |batch: &str, id: u32| -> Option<String> {
        let parsed: serde_json::Value = serde_json::from_str(batch).unwrap();
        parsed
            .as_array()
            .or_else(|| parsed["ops"].as_array())?
            .iter()
            .rev()
            .find(|op| op["id"] == id && op["css"].is_string())
            .and_then(|op| op["css"].as_str().map(str::to_owned))
    };
    let card_id = id_of(&host, "card");
    let card_css = css_of(&first, card_id).expect("card css");
    assert!(card_css.contains("top:anchor(bottom);"), "{card_css}");
    assert!(card_css.contains("position-anchor:auto;"), "{card_css}");
    assert!(
        card_css.contains("position-try-fallbacks:flip-block;"),
        "{card_css}"
    );
    assert!(
        create_op(&first, card_id).contains("\"data-exact-anchor-inset\":\"\""),
        "{first}"
    );
    // Bound popover still receives `data-exact-anchor-inset` before opening.
    let bound_id = id_of(&host, "bound");
    assert!(
        create_op(&first, bound_id).contains("\"data-exact-anchor-inset\":\"\""),
        "{first}"
    );
    assert!(
        css_of(&first, bound_id)
            .expect("bound css")
            .contains("bottom:anchor(top);"),
        "{first}"
    );
    // SSR HTML carries the marker and CSS without leaking bound anchor queries.
    assert!(doc.contains("data-exact-anchor-inset"), "{doc}");
    assert!(!doc.contains("ANCHOR(bottom)"), "{doc}");
    // Bound anchor queries never reach CSS and are journaled.
    for id_name in ["from-fn", "anchor(bottom)"] {
        let vid = id_of(&host, id_name);
        assert!(
            !css_of(&first, vid).unwrap_or_default().contains("anchor"),
            "{id_name}: {first}"
        );
    }
    let boot_refusals = host
        .runner()
        .journal()
        .filter(|l| l.contains(exact_kernel::position_try::anchor::BOUND_ANCHOR))
        .count();
    assert_eq!(boot_refusals, 2);
    let poisoned = host.dispatch(id_of(&host, "poison"), Event::Press);
    let state_id = id_of(&host, "from-state");
    assert!(
        !css_of(&poisoned, state_id)
            .unwrap_or_default()
            .contains("anchor"),
        "{poisoned}"
    );
    let total_refusals = host
        .runner()
        .journal()
        .filter(|l| l.contains(exact_kernel::position_try::anchor::BOUND_ANCHOR))
        .count();
    assert_eq!(total_refusals, 3);
}

#[test]
fn logical_position_area_emits_authored_css_on_web_wasm() {
    let src = r#"component App
  view
    column
      button "Open" popovertarget="menu"
      column id="menu" testId="menu" popover="auto" position-area="block-end span-inline-end"
        text "Item"
"#;
    let plan = contract::compile(src).unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (host, first) = Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    let doc = host.document().unwrap();
    assert!(
        first.contains("position-area:block-end span-inline-end;"),
        "{first}"
    );
    assert!(
        doc.held
            .contains("position-area:block-end span-inline-end;"),
        "{}",
        doc.held
    );
}

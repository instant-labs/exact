//! A page with `portal` as the render host's kernel serves it to this runtime
//! (LLP 1013.002 D7): what `portal.js` makes of the same plan, which a render
//! under Bun serves (`host/web-js/portal-adoption.test.mjs` compares the two).

use exact_web::document::{project_for_js, project_for_js_with, Document, NodeTables};

fn strip_dyn_style(html: &str) -> String {
    let mut out = html.to_string();
    while let Some(start) = out.find("<style data-exact-dyn>") {
        let end = out[start..]
            .find("</style>")
            .map(|n| start + n + "</style>".len())
            .expect("closed <style data-exact-dyn>");
        out.replace_range(start..end, "");
    }
    out
}

/// `html`'s tags, with only the attributes placement writes and names, and
/// its comments; no text.
fn skeleton(html: &str) -> String {
    let html = strip_dyn_style(html);
    const KEPT: [&str; 5] = [
        "id",
        "data-testid",
        "data-exact-portal",
        "data-exact-portal-press",
        "data-exact-portals",
    ];
    let mut out = String::new();
    let mut rest = html.as_str();
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            let end = comment.find("-->").expect("a closed comment");
            out.push_str(&rest[..4 + end + 3]);
            rest = &comment[end + 3..];
            continue;
        }
        let end = rest.find('>').expect("a closed tag");
        let tag = &rest[1..end];
        rest = &rest[end + 1..];
        // Its name and attributes: a space outside a quoted value ends one.
        let mut parts = vec![String::new()];
        let mut quoted = false;
        for c in tag.chars() {
            match c {
                ' ' if !quoted => parts.push(String::new()),
                '"' => {
                    quoted = !quoted;
                    parts.last_mut().unwrap().push(c);
                }
                c => parts.last_mut().unwrap().push(c),
            }
        }
        out.push('<');
        out.push_str(&parts[0]);
        for attr in &parts[1..] {
            if KEPT.contains(&attr.split('=').next().unwrap_or_default()) {
                out.push(' ');
                out.push_str(attr);
            }
        }
        out.push('>');
    }
    out
}

/// The document the render host's kernel writes for `source`, in the form
/// this runtime adopts.
fn served(source: &str) -> Document {
    let plan = contract::compile(source).unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let tables = NodeTables::parse(out.nodes.as_bytes()).unwrap();
    let (host, _) = exact_web::Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    project_for_js_with(host.runner(), host.location(), Some(&tables)).unwrap()
}

#[test]
fn the_render_host_serves_a_mover_where_it_is_shown_and_a_placeholder_where_it_is_declared() {
    let page = served(
        r#"component App
  state rows = ["a", "b"]
  view
    column
      box id="dock"
        text "Dock"
        for r in rows key=r
          text r
      column id="home"
        column portal="dock" testId="docked"
          text "Docked"
        for r in rows key=r
          box portal="nowhere" testId=`parked-${r}`
            text "parked"
          box portal="dock" testId=`row-${r}`
            text "row"
        for r in rows key=r
          box portal="" testId=`stays-${r}`
            text "stays"
"#,
    );
    // In `#dock`, after its own children and its list's anchors, the movers it
    // shows, in declaration order. At each declaration, its placeholder after
    // the anchors before it; a row of one mover is bracketed, as the runtime's
    // anchor beside it makes it two nodes, and one shown where it is declared
    // follows its placeholder. The hidden ones are in the holder that follows
    // the root.
    let want = concat!(
        r#"<div><div id="dock"><div></div><!--e s1:a s1:b--><div></div><div></div><!--/e-->"#,
        r#"<div data-testid="docked" data-exact-portal="5"><div></div></div>"#,
        r#"<div data-testid="row-a" data-exact-portal="9 s1:a"><div></div></div>"#,
        r#"<div data-testid="row-b" data-exact-portal="9 s1:b"><div></div></div></div>"#,
        r#"<div id="home"><!--portal 5-->"#,
        r#"<!--e s1:a s1:b--><!--r--><!--portal 7 s1:a--><!--portal 9 s1:a--><!--/r-->"#,
        r#"<!--r--><!--portal 7 s1:b--><!--portal 9 s1:b--><!--/r--><!--/e-->"#,
        r#"<!--e s1:a s1:b--><!--r--><!--portal 11 s1:a-->"#,
        r#"<div data-testid="stays-a" data-exact-portal="11 s1:a"><div></div></div><!--/r-->"#,
        r#"<!--r--><!--portal 11 s1:b-->"#,
        r#"<div data-testid="stays-b" data-exact-portal="11 s1:b"><div></div></div><!--/r--><!--/e-->"#,
        r#"</div></div>"#,
    );
    let held = concat!(
        r#"<div data-exact-portals>"#,
        r#"<div data-testid="parked-a" data-exact-portal="7 s1:a"><div></div></div>"#,
        r#"<div data-testid="parked-b" data-exact-portal="7 s1:b"><div></div></div></div>"#,
    );
    assert!(!page.root.contains("data-portal="), "{}", page.root);
    assert_eq!(skeleton(&page.root), want, "{}", page.root);
    assert_eq!(skeleton(&page.held), held, "{}", page.held);
}

#[test]
fn a_root_a_list_child_and_a_mover_placed_in_its_own_parent_are_served_as_portal_js_places_them() {
    let page = served(
        r#"component App
  state n = 0
  action count
    n = n + 1
  view
    column portal="" testId="page"
      box id="dock"
      column id="home" press=count
        box portal="home" testId="own"
        text "After" testId="after"
        box portal="dock" testId="away"
      list
        text "first"
        box portal="" testId="item"
        for r in ["x"] key=r
          box portal="" testId="row"
"#,
    );
    // The root follows its placeholder. `portal` places a mover in its own
    // declaration parent after that parent's other children, as in any
    // destination; a list's child, which stays, follows its placeholder in
    // its item, and a list's row of one such child is that item alone, with
    // no anchors of its own. A mover whose declaration takes presses is
    // marked so.
    let want = concat!(
        r#"<!--portal 0-->"#,
        r#"<div data-testid="page" data-exact-portal="0"><div id="dock">"#,
        r#"<div data-testid="away" data-exact-portal="5" data-exact-portal-press></div></div>"#,
        r#"<div id="home"><!--portal 3--><div data-testid="after"></div><!--portal 5-->"#,
        r#"<div data-testid="own" data-exact-portal="3" data-exact-portal-press></div></div>"#,
        r#"<div><div><div></div></div><div><!--portal 8-->"#,
        r#"<div data-testid="item" data-exact-portal="8"></div></div>"#,
        r#"<!--e s1:x--><div><!--portal 9 s1:x-->"#,
        r#"<div data-testid="row" data-exact-portal="9 s1:x"></div></div><!--/e-->"#,
        r#"</div></div>"#,
    );
    assert_eq!(skeleton(&page.root), want, "{}", page.root);
    assert_eq!(strip_dyn_style(&page.held), "");
}

#[test]
fn the_holder_takes_its_movers_in_declaration_order_and_none_of_them_scrolls_the_page() {
    let page = served(
        r#"component App
  view
    column
      list virtualized=true appearance="none" height=120 estimated-item-height=40
        column
          box portal="nowhere" testId="fixed"
            scroll document height=100
              text "Parked scroller"
        for r in ["v"] key=r
          column height=40
            box portal="nowhere" testId="row"
"#,
    );
    // A virtualized list's fixed children come before its rows in
    // declaration order, as in its document, though the runner reaches its
    // rows first. A page scroller in hiding is not the page's.
    let held = concat!(
        r#"<div data-exact-portals>"#,
        r#"<div data-testid="fixed" data-exact-portal="3"><div><div></div></div></div>"#,
        r#"<div data-testid="row" data-exact-portal="7 s1:v"></div></div>"#,
    );
    assert_eq!(skeleton(&page.held), held, "{}", page.held);
    assert!(!page.scroll_document, "{}", page.held);
    assert!(page.held.contains("data-exact-offpage"), "{}", page.held);
}

#[test]
fn a_mover_has_the_tags_of_its_declaration_and_a_box_in_a_button_cannot_receive() {
    let page = served(
        r#"component App
  state n = 0
  state target = "inner"
  action count
    n = n + 1
  view
    column
      box id="dock"
      button press=count
        column
          box id="inner"
          box portal="dock" testId="out"
            text "Out"
      box portal=target testId="in"
        text "In"
"#,
    );
    // `portal.js` builds a mover at its declaration: one declared in a button
    // is a `<span>` in `#dock`. No box inside a `<button>` can receive moved
    // content (D3), so `in` is parked in the holder.
    let want = concat!(
        r#"<div><div id="dock">"#,
        r#"<span data-testid="out" data-exact-portal="5" data-exact-portal-press><span></span></span></div>"#,
        r#"<button><span><span id="inner"></span><!--portal 5--></span></button>"#,
        r#"<!--portal 7--></div>"#,
    );
    let held = r#"<div data-exact-portals><div data-testid="in" data-exact-portal="7"><div></div></div></div>"#;
    assert_eq!(skeleton(&page.root), want, "{}", page.root);
    assert_eq!(skeleton(&page.held), held, "{}", page.held);
}

#[test]
fn project_for_js_without_tables_still_writes_portal_anchors_and_holder() {
    let plan = contract::compile(
        r#"component App
  state n = 0
  action count
    n = n + 1
  view
    column
      box id="dock"
      column press=count
        box portal="dock" testId="moved"
          text "Moved"
        box portal="nowhere" testId="parked"
          text "Parked"
"#,
    )
    .unwrap();
    exact_web::link(exact_web_capabilities::ALL);
    let (host, _) = exact_web::Host::boot(&plan.encode(), (), Default::default(), "/").unwrap();
    let page = project_for_js(host.runner(), host.location()).unwrap();
    assert_eq!(
        skeleton(&page.root),
        concat!(
            r#"<div><div id="dock">"#,
            r#"<div data-testid="moved" data-exact-portal="3" data-exact-portal-press><div></div></div></div>"#,
            r#"<div><!--portal 3--><!--portal 5--></div></div>"#,
        ),
        "{}",
        page.root
    );
    assert_eq!(
        skeleton(&page.held),
        r#"<div data-exact-portals><div data-testid="parked" data-exact-portal="5" data-exact-portal-press><div></div></div></div>"#,
        "{}",
        page.held
    );
}

#[test]
fn portal_page_marks_only_portal_and_destination_lists_sync() {
    let plan = contract::compile(
        r#"component App
  state rows = ["a", "b"]
  view
    column
      box id="dock"
      column testId="plain"
        for r in rows key=r
          text r
      column testId="dest"
        for r in rows key=r
          box id=`d-${r}`
      column testId="mover"
        for r in rows key=r
          box portal="dock"
            text r
      box portal="dock" testId="inside"
        for r in rows key=r
          text r
"#,
    )
    .unwrap();
    let out = crate::emit::emit(&plan, false, false).unwrap();
    let sync_calls = out.js.matches(",1,void 0,void 0,1);").count();
    assert_eq!(sync_calls, 3, "expected 3 sync each calls in:\n{}", out.js);
    assert!(
        out.js.contains(",1,void 0,void 0,void 0,"),
        "expected plain list to omit sync flag in:\n{}",
        out.js
    );
}

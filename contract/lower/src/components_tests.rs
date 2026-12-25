//! Admission unit tests for compiled-once components (`contract/lower/src/components.rs`).

use super::*;
use std::time::Instant;

fn admission_work(components: usize, calls: usize, repetitions: usize) -> AdmissionWork {
    let mut source = String::from("component App\n  view\n    column\n");
    for i in 0..components {
        for gap in 1..=calls {
            source += &format!("      Badge{i}(gap={gap})\n");
        }
    }
    for i in 0..components {
        source += &format!(
            "component Badge{i}\n  props\n    gap: number\n  view\n    text \"Badge\" margin-top=gap margin-bottom=(gap + 1)\n"
        );
    }
    let file = contract_syntax::parse(&source).unwrap();
    let checked = contract_types::check(&file, crate::is_module_tag).unwrap();
    assert_eq!(checked.expanded.instances.len(), 1 + components * calls);
    let mut work = AdmissionWork::default();
    let start = Instant::now();
    for _ in 0..repetitions {
        let prepared = prepare(&checked, false, &mut work);
        assert_eq!(
            prepared.as_ref().map(|p| p.defs.len()),
            (calls >= 2).then_some(components)
        );
    }
    println!(
        "{components} components with {calls} calls each: {work:?} in {:?}",
        start.elapsed()
    );
    work
}

fn bounded(work: &AdmissionWork, expanded_nodes: usize, has_candidates: bool) -> bool {
    work.walks == usize::from(has_candidates)
        && work.nodes == if has_candidates { expanded_nodes } else { 0 }
}

#[test]
fn expanded_style_admission_walks_at_most_once() {
    for components in [8, 64] {
        for calls in [1, 2] {
            let expanded_nodes = 1 + components * calls;
            assert!(bounded(
                &admission_work(components, calls, 1),
                expanded_nodes,
                calls == 2
            ));
        }
    }
}

fn designed(source: &str, design: Option<&str>) -> contract_syntax::File {
    let mut file = contract_syntax::parse(source).unwrap();
    file.design = design.map(|text| contract_syntax::DesignSource {
        path: "app.forma".into(),
        home: "app.forma".into(),
        text: text.into(),
        source_id: 1,
        bindable: false,
        package: None,
        root: None,
    });
    file
}

/// The components admission keeps compiled once, and its work.
fn kept(file: &contract_syntax::File) -> (Vec<String>, AdmissionWork) {
    let checked = contract_types::check(file, crate::is_module_tag).unwrap();
    let mut work = AdmissionWork::default();
    let prepared = prepare(&checked, true, &mut work);
    let kept = prepared.map_or_else(Vec::new, |p| {
        p.defs
            .into_keys()
            .map(|(name, ctx)| ctx.def_name(&name))
            .collect()
    });
    (kept, work)
}

const CHOOSING: &str = "component App\n  view\n    column\n      Badge(on=true)\n      Badge(on=false)\ncomponent Badge\n  props\n    on: bool\n  view\n    text \"Badge\" color=(on ? \"ink\" : \"accent\") margin-top=(on ? \"pad\" : \"4px\") -exact-mode=(on ? \"density=compact\" : \"density=roomy\")\n";
const CHOOSING_DESIGN: &str = "forma app\n\naxes\n  density = compact | roomy\n\ntheme\n  ink = #112233\n  accent = #445566\n  pad = 8px\n";
const OTHER_DESIGN: &str =
    "forma other\n\naxes\n  size = small | large\n\ntheme\n  gap.big = 24px\n";

#[test]
fn a_component_choosing_its_designs_tokens_and_modes_stays_compiled_once() {
    let file = designed(CHOOSING, Some(CHOOSING_DESIGN));
    assert_eq!(kept(&file).0, ["Badge"]);
    // Another design bound in its own context changes nothing for `file`.
    let other = designed(
        "component App\n  view\n    text \"x\"\n",
        Some(OTHER_DESIGN),
    );
    let mut other_cx = crate::cx::LowerCx::default();
    crate::theme::bind_axes(&mut other_cx, &other);
    let _scope = crate::theme::lint_scope(&mut other_cx, &other);
    assert_eq!(kept(&file).0, ["Badge"]);
}

#[test]
fn optional_tints_can_choose_literal_colors_but_the_payload_needs_the_caller() {
    let source = r##"type Viewport = { width: number }
component App:
  view:
    column:
      Label(tint=some("#123456"))
      Label(tint=none)
component Label(tint: string?, t: number = 1):
  resource vp = exactViewport() as shape Viewport
  derive fill = match tint { case some(t) => t, case none => "#abcdef" }
  view:
    column:
      text `${vp.width}` color=fill
"##;
    let retained = |src: &str| kept(&contract_syntax::parse(src).unwrap()).0;
    assert!(retained(source).is_empty());
    let literal = source.replace("=> t,", "=> \"#123456\",");
    assert_eq!(retained(&literal), ["Label"]);
    let arm = literal.replace(
        "      text `${vp.width}` color=fill",
        "      match tint:\n        some(t):\n          text \"Label\" color=t\n        case none",
    );
    assert_eq!(retained(&arm), ["Label"]);
}

#[test]
fn admission_reads_no_measures_an_earlier_design_left() {
    let source = "component App\n  view\n    column\n      Badge(on=true)\n      Badge(on=false)\ncomponent Badge\n  props\n    on: bool\n  view\n    text \"Badge\" margin-top=(on ? \"gap.big\" : \"4px\")\n";
    let file = designed(source, None);
    assert!(kept(&file).0.is_empty());
    let other = designed(
        "component App\n  view\n    text \"x\"\n",
        Some(OTHER_DESIGN),
    );
    let mut other_cx = crate::cx::LowerCx::default();
    let _scope = crate::theme::lint_scope(&mut other_cx, &other);
    assert!(crate::theme::measure_named(&other_cx, "gap.big").is_some());
    assert!(kept(&file).0.is_empty());
    let mut file_cx = crate::cx::LowerCx::default();
    let _none = crate::theme::lint_scope(&mut file_cx, &file);
    assert!(crate::theme::measure_named(&file_cx, "gap.big").is_none());
}

#[test]
fn admission_folds_the_design_only_for_a_shared_component() {
    let fonts = "font \"Bundled\"\n  400 = \"assets/fixture.ttf\"\n";
    let once = format!("{fonts}component App\n  view\n    column\n      Badge(weight=400)\n      Other()\ncomponent Badge\n  props\n    weight: number\n  view\n    text \"Badge\" font-weight=weight\ncomponent Other\n  view\n    text \"Other\"\n");
    let (kept_once, work) = kept(&designed(&once, Some(CHOOSING_DESIGN)));
    assert!(kept_once.is_empty());
    assert_eq!(work.foldings, 0);
    let shared = once.replace("      Other()\n", "      Badge(weight=700)\n");
    let (_, work) = kept(&designed(&shared, Some(CHOOSING_DESIGN)));
    assert_eq!(work.foldings, 1);
}

#[test]
fn admission_checks_each_distinct_expanded_style_value_once() {
    let checks = |values: &[&str]| {
        let mut source =
            String::from("enum Size = Small | Large\ncomponent App\n  view\n    column\n");
        for value in values {
            source += &format!("      Badge(gap={value})\n");
        }
        source += "component Badge\n  props\n    gap: number\n  view\n    text \"Badge\" margin-top=gap\n";
        let (names, work) = kept(&contract_syntax::parse(&source).unwrap());
        assert_eq!(names, ["Badge"]);
        work.style_checks
    };
    assert_eq!(checks(&["4"; 64]), 1);
    assert_eq!(checks(&["4", "8", "4", "8", "12"]), 3);
    // The same operands with different match patterns must not share a check.
    let small = "(match Size.Small { case Small => 4, case Large => 8 })";
    let large = "(match Size.Small { case Large => 4, case Small => 8 })";
    assert_eq!(checks(&[small, small, large]), 2);
}

#[test]
fn expanded_styles_share_checks_only_within_a_declaration() {
    let source = r#"type Viewport = { width: number }
component App
  state gap = 1
  view
    column
      Badge(n=gap)
      Card()
      Card()
      Tile()
      Tile()
component Card
  state gap = 2
  resource vp = exactViewport() when gap > 0 as shape Viewport
  mutation save as shape number
  view
    column
      Badge(n=gap)
      Badge(n=vp.width)
      Badge(n=(match save { case some(n) => n, case none => 0 }))
component Tile
  state gap = 3
  view
    column
      Badge(n=gap)
component Badge(n: number)
  view
    text "Badge" margin-top=n margin-bottom=(n + 1)
"#;
    let (names, work) = kept(&contract_syntax::parse(source).unwrap());
    assert_eq!(names, ["Badge"]);
    assert_eq!(
        work.style_checks, 10,
        "two attributes read three states, a resource and a mutation"
    );
}

#[test]
fn admission_indexes_distinct_style_values() {
    let work = admission_work(1, 64, 1);
    assert_eq!(work.style_checks, 128);
    assert!(work.style_probes <= 64, "{work:?}");
}

#[test]
fn admission_checks_a_later_invalid_value_for_each_attribute() {
    let source = r#"component App
  view
    column
      Badge(n=2)
      Badge(n=2)
      Badge(n=0)
component Badge
  props
    n: number
  view
    text "Badge" margin-top=n widows=n
"#;
    // Zero is a valid margin. The minimum for widows is one.
    let (names, work) = kept(&contract_syntax::parse(source).unwrap());
    assert_eq!(work.style_checks, 4);
    assert!(names.is_empty());
}

#[test]
fn a_repeated_expanded_style_admission_walk_exceeds_its_bound() {
    for components in [8, 64] {
        let work = admission_work(components, 2, 2);
        assert_eq!(work.walks, 2);
        assert!(!bounded(&work, 1 + components * 2, true));
    }
}

fn lower_with_census(
    source: &str,
    design: Option<&str>,
    tier: crate::ComponentTier,
    capture_census: bool,
) -> (exact_plan::Plan, Option<crate::FramingCensus>) {
    let options = crate::LowerOptions {
        capture_framing_census: capture_census,
        ..crate::LowerOptions::default()
    };
    lower_with_options(source, design, tier, options)
}

fn lower_with_options(
    source: &str,
    design: Option<&str>,
    tier: crate::ComponentTier,
    options: crate::LowerOptions,
) -> (exact_plan::Plan, Option<crate::FramingCensus>) {
    let file = designed(source, design);
    let checked = contract_types::check(&file, crate::is_module_tag).unwrap();
    let analysis = contract_analyze::check(&checked).unwrap();
    let mut capture = crate::LowerCapture::default();
    let (plan, _) = crate::lower_all_with_options(
        &checked,
        &analysis,
        None,
        false,
        crate::Profile::default(),
        None,
        tier,
        options,
        Some(&mut capture),
    )
    .unwrap();
    (plan, capture.framing_census)
}

#[test]
fn repeated_component_uses_the_default_only_for_an_omitted_prop() {
    let source = r#"component App
  view
    column
      Badge()
      Badge(label="Sale")

component Badge(label: string = "New")
  view
    text label
"#;
    let lower = |src| lower_with_census(src, None, crate::ComponentTier::Frames, false).0;
    let plan = lower(source);
    assert_eq!(plan.component_defs.len(), 1);
    assert_eq!(plan.component_uses.len(), 2);
    let explicit = source
        .replace("Badge()", r#"Badge(label="New")"#)
        .replace(r#" = "New""#, "");
    assert_eq!(plan, lower(&explicit));
}

#[test]
fn a_shared_body_admits_an_own_role_and_an_element_command() {
    let source = r#"component App
  view
    column
      Field(id="a")
      Field(id="b")

component Field(id: string)
  action go
    focus(id)
  view
    row role="region" aria-label=id
      input id=id aria-label=id
      button press=go appearance="none"
        text id
"#;
    let reason = |src: &str| {
        let (plan, census) = lower_with_census(src, None, crate::ComponentTier::Frames, true);
        let reason = census.unwrap().components[0].rejection_reason.clone();
        assert_eq!(
            plan.component_defs.len(),
            usize::from(reason.is_none()),
            "{src}"
        );
        reason
    };
    for role in [
        "img",
        "log",
        "none",
        "presentation",
        "progressbar",
        "region",
        "separator",
    ] {
        assert_eq!(reason(&source.replace("region", role)), None, "{role}");
    }
    for command in [
        "blur(id)",
        "selectText(id)",
        "setSelectionRange(id, 0, 1)",
        r#"setSelectionRange(id, 0, 1, "forward")"#,
    ] {
        assert_eq!(
            reason(&source.replace("focus(id)", command)),
            None,
            "{command}"
        );
    }
    for command in ["focus()", "blur()", "openURL(id)"] {
        assert_eq!(
            reason(&source.replace("focus(id)", command)).as_deref(),
            Some("incomplete-types-or-impure-action"),
            "{command}"
        );
    }
    assert_eq!(
        reason(&source.replace("region", "tab")).as_deref(),
        Some("placed-or-ambient-attr")
    );
}

#[test]
fn an_untyped_action_prop_called_with_no_arguments_is_shared() {
    let source = r#"component App
  state taps = 0
  action add(step: number)
    taps = taps + step
  view
    column
      text `${taps}`
      Retry(label="A", retry=add(2))
      Retry(label="B", retry=add(5))

component Retry(label: string, retry: action)
  view
    button press=retry appearance="none"
      text label
"#;
    let unbound = |src: &str| src.replace("add(2)", "add").replace("add(5)", "add");
    let direct = unbound(source)
        .replace("add(step: number)", "add")
        .replace("taps + step", "taps + 1");
    let local = source.replace(
        "  view\n    button press=retry",
        "  action tap\n    retry()\n  view\n    button press=tap",
    );
    let lower = |src: &str| lower_with_census(src, None, crate::ComponentTier::Frames, false).0;
    for src in [source, &direct, &local] {
        let plan = lower(src);
        assert_eq!(plan.component_defs.len(), 1);
        assert_eq!(plan.component_uses.len(), 2);
        assert_eq!(
            plan,
            lower(&src.replace("retry: action", "retry: action()"))
        );
    }

    // A press can supply a MouseEvent even when the handler binds no arguments.
    let mixed = source
        .replace(
            "  action add",
            "  action click(e: MouseEvent)\n    taps = taps + e.detail\n  action add",
        )
        .replace(
            "    column",
            r#"    column
      Retry(label="C", retry=click)"#,
        );
    let plan = lower(&mixed);
    assert!(plan.takes_mouse_record());
    assert_eq!(plan.component_uses.len(), 2);
    assert!(plan
        .component_use_actions
        .iter()
        .all(|a| a.curried.len == plan.action(a.target).params.len));

    for src in [
        source.replace(
            "    button press=retry",
            r#"    column
      Child(label=label, retry=retry)
component Child(label: string, retry: action)
  view
    button press=retry"#,
        ),
        unbound(source).replace("press=retry", "press=retry(2)"),
        unbound(&local).replace("retry()", "retry(2)"),
        unbound(source)
            .replace("press=retry", "hover=retry")
            .replace("step: number", "step: bool")
            .replace("taps + step", "step ? 1 : 0"),
    ] {
        let (_, census) = lower_with_census(&src, None, crate::ComponentTier::Frames, true);
        assert_eq!(
            census.unwrap().components[0].rejection_reason.as_deref(),
            Some("incomplete-types-or-impure-action"),
            "{src}"
        );
    }
}

// A shared body's width query read `@exact_rm` through the `Ref::Resource(u32::MAX)`
// placeholder and panicked when the root's own `exactViewport()` answered the query.
#[test]
fn a_shared_body_reads_the_root_viewport_behind_a_width_query() {
    let source = r#"type Viewport = { width: number }
component App
  resource viewport = exactViewport() as shape Viewport
  view
    column
      Badge(label="A")
      Badge(label="B")

style Wide
  opacity=1
  @media (max-width: 744.9px)
    opacity=0.5

component Badge(label: string)
  view
    row
      text(label, class=Wide)
"#;
    let lower = |src| lower_with_census(src, None, crate::ComponentTier::Frames, false).0;
    assert_eq!(lower(source).component_defs.len(), 1);
    // Without an authored viewport the queries read a synthetic one on the root.
    let synthetic = source.replace(
        "  resource viewport = exactViewport() as shape Viewport\n",
        "",
    );
    assert_eq!(lower(&synthetic).component_defs.len(), 1);
}

/// The plan of a routed app, and how many elements carry a `navigationKey`.
fn routed(source: &str) -> (exact_plan::Plan, usize) {
    let plan = lower_with_census(source, None, crate::ComponentTier::Frames, false).0;
    let keys = (plan.bindings.iter())
        .filter(|b| b.kind == exact_plan::BindingKind::Prop)
        .filter(|b| b.id == exact_kernel_style::PropId::NavigationKey as u16)
        .count();
    (plan, keys)
}

/// The root element of a page carries its visit's key. A body that several pages share
/// would lose it.
#[test]
fn the_root_of_a_page_stays_out_of_a_shared_body() {
    let routes = |home: &str, far: &str| {
        format!(
            "routes nav\n  home \"/\" {home}\n  far \"/far\" {far}\n  notfound Lost\n\
             component App\n  view\n    column\n      outlet\n\
             component Lost\n  view\n    text \"Lost\"\n"
        )
    };
    let page = "component Page\n  view\n    column\n      text \"Page\"\n      text \"Text\"\n";
    let frame =
        "component Frame\n  slot\n  view\n    column\n      text \"Title\"\n      children\n\
                 component Badge\n  view\n    column\n      text \"One\"\n      text \"Two\"\n";
    let using = |name: &str, body: &str| format!("component {name}\n  view\n    {body}\n");
    let home = using("Home", "Page()");
    let far = using("Far", "Page()");
    let fill = "Frame()\n      Badge()\n      Badge()";
    let filled = [using("Home", fill), using("Far", fill)].concat();
    // Eight calls of one component let the checks keep it unexpanded.
    let many = "Frame()\n      Badge()\n      Badge()\n      Badge()\n      Badge()";
    let often = [using("Home", many), using("Far", many)].concat();
    let shell = "component Shell\n  slot\n  view\n    Pass()\n      children\n\
                 component Pass\n  slot\n  view\n    children\n";
    let passed = [
        using("Home", "Shell()\n      Page()"),
        using("Far", "Shell()\n      Page()"),
    ];
    let named = "component Panel\n  slot\n  slot body\n  view\n    @body\n";
    let body = "Panel()\n      @body\n        Page()";
    let bodies = [using("Home", body), using("Far", body)].concat();
    for (source, uses) in [
        (format!("{}{page}", routes("Page", "Page")), 0),
        (format!("{}{page}{home}{far}", routes("Home", "Far")), 0),
        (format!("{}{frame}{filled}", routes("Home", "Far")), 4),
        (format!("{}{frame}{often}", routes("Home", "Far")), 8),
        (
            format!("{}{page}{shell}{}", routes("Home", "Far"), passed.concat()),
            0,
        ),
        (format!("{}{page}{named}{bodies}", routes("Home", "Far")), 0),
    ] {
        let (plan, keys) = routed(&source);
        // One on each of the three pages, and one on the app's root.
        assert_eq!(keys, 4, "{source}");
        assert_eq!(plan.component_uses.len(), uses, "{source}");
    }
}

/// Neither a keyed frame, a field called `stack` nor a list of the visits is a page.
#[test]
fn only_a_page_leaves_its_shared_body() {
    let keyed = r#"routes nav
  home "/" Home
  item "/items/:id" Item
  far "/far/:id" Far
component App
  view
    column
      outlet
component Home
  view
    text "Home"
component Item(id: string)
  view
    Editor() key=id
component Far(id: string)
  view
    Editor() key=id
component Editor
  state count = 0
  view
    column
      text `${count}`
"#;
    assert_eq!(routed(keyed).0.component_uses.len(), 2);
    let listed = r#"type Deck = { stack: string[] }
routes nav
  home "/" Home
  far "/far" Far
component App
  state deck: Deck = Deck(stack=["a", "b"])
  view
    column
      for card in deck.stack key=card
        Crumb(name=card)
      row
        for e in stack(nav) key=e.id
          Crumb(name=e.name)
      outlet
component Crumb(name: string)
  view
    column
      text name
component Home
  view
    text "Home"
component Far
  view
    text "Far"
"#;
    assert_eq!(routed(listed).0.component_uses.len(), 2);
}

/// A page component that does not read the router can be copied into a keyed frame.
#[test]
fn a_page_component_stands_in_a_keyed_frame() {
    let source = r#"routes nav
  home "/" Home
  notfound Lost
component App
  state selected = "a"
  view
    column
      Card(name=selected) key=selected
      outlet
component Home
  view
    text "Home"
component Lost
  view
    column role="note"
      text "Lost"
component Card(name: string)
  state count = 0
  view
    column
      text `${name} ${count}`
      Lost()
"#;
    assert_eq!(routed(source).0.component_uses.len(), 1);
}

/// A record's field called `stack` is not the router's, also around an inline component.
#[test]
fn a_field_called_stack_draws_no_pages() {
    let source = r#"type Deck = { stack: string[] }
routes nav
  home "/" Home
  far "/far" Far
component App
  state deck: Deck = Deck(stack=["a", "b"])
  view
    column
      for card in deck.stack key=card
        Crumb(name=card)
      outlet
component Crumb(name: string)
  view
    column
      text name
component Home
  view
    with style(color="red")
      Crumb(name="Home")
component Far
  view
    text "Far"
"#;
    // One on each page, and one on the app's root.
    assert_eq!(routed(source).1, 3);
}

/// A component that a route names reads the app's router wherever it stands, also in the
/// label that a shared caller merges from it.
#[test]
fn a_page_component_reads_the_router_at_its_other_uses() {
    let source = r#"routes nav
  home "/" Name
  both "/both" Both
  notfound Name
component App
  view
    column
      outlet
component Both
  view
    column
      Name()
      Name()
      Summary()
      Summary()
component Summary
  view
    column a11y-merge=true
      Name()
component Name
  STATE
  view
    column
      text top(nav).name
"#;
    for state in ["", "state count = 0"] {
        let (plan, _) = routed(&source.replace("STATE", state));
        assert_eq!(plan.component_uses.len(), 0, "{state}");
    }
}

#[test]
fn framing_census_is_off_by_default_and_reports_stages_reasons_and_counts() {
    let design = "forma app\n\ntheme\n  brand = #2563eb\n";
    let src = r##"component App
  view
    column
      ShellIcon(size=16, color="#ef4444")
      ShellIcon(size=16, color="brand")
      ShellIcon(size=16, color="light-dark(#111111, #eeeeee)")
      ShellIcon(size=16, color="currentColor")
      Counter(label="A")
      Counter(label="B")
      CondIcon(filled=true)
      CondIcon(filled=false)
      Solo(label="one")

component ShellIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24" color=color
      path d="M2 2h20v20H2z" fill="currentColor"

component Counter
  props
    label: string
  state count = 0
  action inc
    count = count + 1
  view
    button appearance="none" press=inc
      text `${label}:${count}`

component CondIcon
  props
    filled: bool
  view
    svg width=16 height=16 viewBox="0 0 24 24"
      if filled
        path d="M2 2h20v20H2z" fill="currentColor"
      else
        path d="M4 4h16v16H4z" fill="none" stroke="currentColor"

component Solo
  props
    label: string
  view
    text label
"##;
    // Off by default (P9): no census captured.
    let (_plan_off, census_off) =
        lower_with_census(src, Some(design), crate::ComponentTier::Frames, false);
    assert!(census_off.is_none());

    // Opt-in census captures every component's stage, span, reason, context counts, and totals.
    let (plan, census) = lower_with_census(src, Some(design), crate::ComponentTier::Frames, true);
    let census = census.expect("opt-in framing census captured");
    assert_eq!(census.plan_nodes, plan.nodes.len());
    assert_eq!(census.total_compiled_uses, plan.component_uses.len());
    assert!(!census.used_entry_fallback);
    assert_eq!(census.final_defs, vec!["Counter", "ShellIcon"]);

    let by_name = |name: &str| {
        census
            .components
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("missing census entry for {name}"))
    };

    let icon = by_name("ShellIcon");
    assert_eq!(icon.stage, crate::FramingStage::Display);
    assert_eq!(icon.rejection_reason, None);
    assert_eq!(icon.final_defs, vec!["ShellIcon"]);
    assert_eq!(icon.remaining_inline_uses, 0);
    assert_eq!(icon.context_counts.get("default"), Some(&4));
    assert!(icon.span.line > 1);

    let counter = by_name("Counter");
    assert_eq!(counter.stage, crate::FramingStage::Frame);
    assert_eq!(counter.rejection_reason, None);
    assert_eq!(counter.final_defs, vec!["Counter"]);
    assert_eq!(counter.remaining_inline_uses, 0);
    assert_eq!(counter.context_counts.get("default"), Some(&2));

    let cond = by_name("CondIcon");
    assert_eq!(cond.stage, crate::FramingStage::Fallback);
    assert_eq!(cond.rejection_reason.as_deref(), Some("conditional-svg"));
    assert!(cond.final_defs.is_empty());
    assert_eq!(cond.remaining_inline_uses, 2);

    let solo = by_name("Solo");
    assert_eq!(solo.stage, crate::FramingStage::Fallback);
    assert_eq!(solo.rejection_reason.as_deref(), Some("single-use"));
    assert_eq!(solo.remaining_inline_uses, 1);

    // JSON serialization round-trips cleanly.
    let json: serde_json::Value = serde_json::from_str(&census.to_json_string()).unwrap();
    assert_eq!(json["plan_nodes"].as_u64(), Some(plan.nodes.len() as u64));
    assert_eq!(json["remaining_inline_uses"].as_u64(), Some(3));

    // Inline tier records tier-inline cleanly.
    let (_inline_plan, inline_census) =
        lower_with_census(src, Some(design), crate::ComponentTier::Inline, true);
    let inline_census = inline_census.unwrap();
    assert!(inline_census.final_defs.is_empty());
    assert!(inline_census
        .components
        .iter()
        .all(|c| c.stage == crate::FramingStage::Fallback
            && c.rejection_reason.as_deref() == Some("tier-inline")));
}

#[test]
fn svg_tint_admission_accepts_direct_svg_and_path_tint_and_keeps_others_strict() {
    let design = "forma app\n\ntheme\n  brand = #2563eb\n";
    let src = r##"component App
  state on = false
  state dyn_tint = "#ef4444"
  view
    column
      SvgIcon(size=16, color="#ef4444")
      SvgIcon(size=16, color="brand")
      SvgIcon(size=16, color=(on ? "#16a34a" : "#64748b"))
      SvgIcon(size=16, color=dyn_tint)
      PathIcon(size=16, color="#111111")
      PathIcon(size=16, color="brand")
      VarIcon(size=16, color="#ef4444")
      VarIcon(size=16, color="light-dark(var(--brand), #ffffff)")
      FillIcon(size=16, tint="#ef4444")
      FillIcon(size=16, tint="#2563eb")
      DerivedTintIcon(size=16, color="#ef4444")
      DerivedTintIcon(size=16, color="#2563eb")
      TextTint(label="a", color="#ef4444")
      TextTint(label="b", color="#2563eb")

component SvgIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24" color=color
      path d="M2 2h20v20H2z" fill="currentColor"

component PathIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24"
      path d="M2 2h20v20H2z" color=color fill="currentColor"

component VarIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24" color=color
      path d="M2 2h20v20H2z" fill="currentColor"

component FillIcon
  props
    size: number
    tint: string
  view
    svg width=size height=size viewBox="0 0 24 24"
      path d="M2 2h20v20H2z" fill=tint

component DerivedTintIcon
  props
    size: number
    color: string
  derive resolved = color
  view
    svg width=size height=size viewBox="0 0 24 24" color=resolved
      path d="M2 2h20v20H2z" fill="currentColor"

component TextTint
  props
    label: string
    color: string
  view
    text label color=color
"##;
    let (plan, census) = lower_with_census(src, Some(design), crate::ComponentTier::Frames, true);
    let census = census.unwrap();
    assert_eq!(
        census.final_defs,
        vec!["PathIcon", "SvgIcon"],
        "unexpected census: {census:#?}"
    );
    assert_eq!(plan.component_uses.len(), 5);

    let by_name = |name: &str| census.components.iter().find(|c| c.name == name).unwrap();
    let svg_icon = by_name("SvgIcon");
    assert_eq!(svg_icon.stage, crate::FramingStage::Display);
    assert_eq!(svg_icon.remaining_inline_uses, 1);
    assert_eq!(svg_icon.context_counts.get("default"), Some(&3));
    assert_eq!(svg_icon.context_counts.get("unproved_tint"), Some(&1));

    let path_icon = by_name("PathIcon");
    assert_eq!(path_icon.stage, crate::FramingStage::Display);
    assert_eq!(path_icon.remaining_inline_uses, 0);

    let var_icon = by_name("VarIcon");
    assert_eq!(var_icon.stage, crate::FramingStage::Fallback);
    assert_eq!(var_icon.remaining_inline_uses, 2);

    for strict in ["FillIcon", "DerivedTintIcon", "TextTint"] {
        let entry = by_name(strict);
        assert_eq!(entry.stage, crate::FramingStage::Fallback, "{strict}");
        assert_eq!(
            entry.rejection_reason.as_deref(),
            Some("literal-input"),
            "{strict} must keep strict literal-input rejection"
        );
    }
}

/// A native target draws its vectors, tints and paragraphs from expanded bodies.
#[test]
fn only_a_page_shares_what_its_script_alone_can_hold() {
    let design = "forma app\n\ntheme\n  brand = #2563eb\n";
    let src = r##"fn tint(on: bool) -> string = on ? "brand" : "#ef4444"
component App
  state on = false
  view
    column
      Strokes(paths=["M1 1h2", "M3 3h4"])
      Strokes(paths=["M5 5h6"])
      Dot(fill=tint(on))
      Dot(fill="brand")
      Pair(name="a")
      Pair(name="b")
      Heading(name="a")
      Heading(name="b")
      Outer(name="a")
      Outer(name="b")
      text
        Runs(words=["a"])
      text
        Runs(words=["b", "c"])
      link href="https://example.com/a"
        Mark(size=1)
        text "One"
      link href="https://example.com/b"
        Mark(size=2)
        text "Two"

component Strokes(paths: string[])
  view
    svg width=8 height=8 viewBox="0 0 24 24"
      for d in paths key=d
        path d=d

component Dot(fill: string)
  view
    view width=8 height=8 background-color=fill

component Pair(name: string)
  view
    text name
    text "and"

component Heading(name: string)
  view
    text name role="heading"

component Outer(name: string)
  view
    Inner(name=name)

component Inner(name: string)
  view
    row
      text name

component Runs(words: string[])
  view
    for w in words key=w
      text w

component Mark(size: number)
  view
    svg width=size height=size viewBox="0 0 24 24"
      path d="M1 1h2"
"##;
    let shared = |web_target| {
        let options = crate::LowerOptions {
            capture_framing_census: true,
            web_target,
            ..crate::LowerOptions::default()
        };
        let tier = crate::ComponentTier::Frames;
        lower_with_options(src, Some(design), tier, options)
            .1
            .unwrap()
            .final_defs
    };
    assert_eq!(shared(false), ["Inner"]);
    assert_eq!(
        shared(true),
        ["Dot", "Heading", "Inner", "Mark", "Outer", "Pair", "Runs$run", "Strokes"]
    );
}

#[test]
fn a_page_expands_what_the_native_rules_expand_if_it_holds_an_id() {
    let src = r##"component App
  view
    column
      Heading(name="Plain", id="a")
      Heading(name="Other", id="b")
      Holder(name="Held")
      Holder(name="Too")
      Card(name="One")
        text "Inside" id="c"
      Card(name="Two")
      Opener(name="Open", menu="c")
      Opener(name="Shut", menu="c")
      Free(name="Three")
      Free(name="Four")
      Row(id="d")
      Row(id="e")

component Heading(name: string, id: string)
  view
    text name role="heading" id=id

component Holder(name: string)
  view
    text name role="heading"
    Heading(name=name, id="f")

component Card(name: string)
  slot
  view
    text name role="heading"
    children

component Opener(name: string, menu: string)
  view
    text name role="heading"
    text name aria-describedby=menu

component Free(name: string)
  view
    text name role="heading"

component Row(id: string)
  view
    row
      text "Native" id=id
"##;
    let shared = |web_target| {
        let options = crate::LowerOptions {
            capture_framing_census: true,
            web_target,
            ..crate::LowerOptions::default()
        };
        let tier = crate::ComponentTier::Frames;
        lower_with_options(src, None, tier, options)
            .1
            .unwrap()
            .final_defs
    };
    assert_eq!(shared(false), ["Row"]);
    assert_eq!(shared(true), ["Free", "Row"]);
}

#[test]
fn selective_nested_parent_fallback_preserves_siblings_and_depth_boundary() {
    let src = r##"component App
  state dyn_tint = "#ef4444"
  view
    column
      Wrapper(label="bad1")
      Wrapper(label="bad2")
      BadTintParent(tint=dyn_tint)
      BadTintParent(tint="#2563eb")
      GoodCard(title="one")
      GoodCard(title="two")
      Badge(label="root1")
      Badge(label="root2")
      ShellIcon(size=16, color="#111111")
      ShellIcon(size=16, color="#222222")

component Badge
  props
    label: string
  view
    text label

component ShellIcon
  props
    size: number
    color: string
  view
    svg width=size height=size viewBox="0 0 24 24" color=color
      path d="M2 2h20v20H2z" fill="currentColor"

component Wrapper(label: string)
  view
    row
      BadButtonParent(label=label)

component BadButtonParent
  props
    label: string
  view
    button
      Badge(label=label)

component BadTintParent
  props
    tint: string
  view
    row
      ShellIcon(size=16, color=tint)

component GoodCard
  props
    title: string
  state open = false
  action toggle
    open = !open
  view
    column
      button appearance="none" press=toggle
        Badge(label=title)
      if open
        ShellIcon(size=16, color="#16a34a")
"##;
    let (_plan, census) = lower_with_census(src, None, crate::ComponentTier::Frames, true);
    let census = census.unwrap();
    assert_eq!(census.final_defs, vec!["Badge", "GoodCard", "ShellIcon"]);
    let by_name = |name: &str| census.components.iter().find(|c| c.name == name).unwrap();
    assert_eq!(
        by_name("Wrapper").rejection_reason.as_deref(),
        Some("nested-dag-pruned")
    );
    assert_eq!(
        by_name("BadButtonParent").rejection_reason.as_deref(),
        Some("nested-parent-uncovered-body-site")
    );
    assert_eq!(
        by_name("BadTintParent").rejection_reason.as_deref(),
        Some("nested-parent-uncovered-body-site")
    );
    assert_eq!(by_name("GoodCard").stage, crate::FramingStage::Frame);
    assert_eq!(by_name("Badge").stage, crate::FramingStage::Display);
    assert_eq!(by_name("ShellIcon").stage, crate::FramingStage::Display);

    // Depth 16 vs depth 17 boundary: depth 16 compiles all 16 defs; depth 17 prunes D0 and keeps 16.
    let chain = |depth: usize| -> String {
        let mut s = String::from(
            "component App\n  view\n    column\n      D0(label=\"a\")\n      D0(label=\"b\")\n",
        );
        for i in 0..depth {
            if i + 1 < depth {
                s.push_str(&format!(
                    "component D{i}\n  props\n    label: string\n  view\n    column\n      D{}(label=label)\n",
                    i + 1
                ));
            } else {
                s.push_str(&format!(
                    "component D{i}\n  props\n    label: string\n  view\n    text label\n"
                ));
            }
        }
        s
    };
    let (p16, c16) = lower_with_census(&chain(16), None, crate::ComponentTier::Frames, true);
    assert_eq!(p16.component_defs.len(), 16);
    assert_eq!(c16.unwrap().final_defs.len(), 16);

    let (p17, c17) = lower_with_census(&chain(17), None, crate::ComponentTier::Frames, true);
    let c17 = c17.unwrap();
    assert_eq!(p17.component_defs.len(), 16);
    let d0 = c17.components.iter().find(|c| c.name == "D0").unwrap();
    assert_eq!(d0.stage, crate::FramingStage::Fallback);
    assert_eq!(d0.rejection_reason.as_deref(), Some("nested-dag-pruned"));
}

#[test]
fn expanded_style_refusals_deduplicates_lifted_identifiers_across_instances() {
    let src = r#"component App
  view
    column
      Chip(label="a")
      Chip(label="b")
      Chip(label="c")
      Chip(label="d")
      Chip(label="e")
      Chip(label="f")

component Chip
  props
    label: string
  state active = false
  derive w = active ? 120 : 80
  action toggle
    active = !active
  view
    button appearance="none" press=toggle width=(w + 4)
      text label
"#;
    let file = contract_syntax::parse(src).unwrap();
    let checked = contract_types::check(&file, crate::is_module_tag).unwrap();
    let mut work = AdmissionWork::default();
    let prepared = prepare_with_expanded_tier(
        &file,
        &checked.types,
        &checked.expanded,
        true,
        (true, false),
        None,
        &mut work,
    );
    assert_eq!(prepared.unwrap().defs.len(), 1);
    assert_eq!(work.style_checks, 1);
}

#[test]
fn local_id_belongs_to_one_component() {
    let source = r#"component App:
  view:
    column:
      Entry(title="Front")
      Entry(title="Back")

component Entry(title: string):
  derive fieldID = localId("field")
  action edit:
    focus(fieldID)
  view:
    column:
      input id=fieldID aria-label=title
      button "Edit" press=edit
"#;
    let (plan, _) = lower_with_census(source, None, crate::ComponentTier::Frames, false);
    assert_eq!(plan.component_uses.len(), 2);
    lower_with_census(source, None, crate::ComponentTier::Inline, false);
    let keyed = source.replace(r#"Entry(title="Back")"#, r#"Entry(title="Back") key="b""#);
    lower_with_census(&keyed, None, crate::ComponentTier::Frames, false);
    let routed = source.replace(
        "component App:",
        r#"routes nav:
  home "/" HomePage

component App:
  view:
    column:
      outlet

component HomePage:"#,
    );
    lower_with_census(&routed, None, crate::ComponentTier::Frames, false);
    let tools = format!(
        r#"{source}
preview "Entry":
  for row in ["a", "b"] key=row:
    Entry(title="Front")
assert Entry(title="Front"):
  expect title === "Front"
"#
    );
    lower_with_census(&tools, None, crate::ComponentTier::Frames, false);
    let placeholders = routed.replace(
        "routes nav:\n  home \"/\" HomePage",
        r#"routes nav pending=HomePage:
  home "/" split HomePage width=240 minWidth=600 empty=HomePage:
    child "/c" Detail
component Detail:
  view:
    text "Detail""#,
    );
    lower_with_census(&placeholders, None, crate::ComponentTier::Frames, false);
    for (from, to, hint) in [
        ("localId(\"field\")", "localId(title)", "literal"),
        ("localId(\"field\")", "localId(\"\")", "nonempty"),
        (
            "  action edit:",
            "  derive other = localId(\"field\")\n  action edit:",
            "once",
        ),
        ("id=fieldID ", "", "id=fieldID"),
        (
            "input id=fieldID",
            "for key in [1, 2] key=key:\n        input id=fieldID",
            "loop",
        ),
        (
            "input id=fieldID aria-label=title\n      button \"Edit\" press=edit",
            r#"Frame():
        input id=fieldID aria-label=title
      button "Edit" press=edit
component Frame:
  slot
  view:
    text "Loading""#,
            "id=fieldID",
        ),
        (
            "input id=fieldID aria-label=title\n      button \"Edit\" press=edit",
            r#"Frame():
        input id=fieldID aria-label=title
component Frame:
  slot
  view:
    column:
      children
      children"#,
            "slot",
        ),
        (
            "input id=fieldID aria-label=title\n      button \"Edit\" press=edit",
            r#"Frame():
        @body(id=fieldID):
          input aria-label=title
component Frame(@body: view):
  view:
    column:
      @body"#,
            "private",
        ),
        ("button \"Edit\"", "button \"Edit\" id=fieldID", "once"),
        (
            "button \"Edit\" press=edit",
            "Other(target=fieldID)\n\ncomponent Other(target: string):\n  view:\n    text target",
            "private",
        ),
        (
            "  action edit:",
            "  derive copy = fieldID\n  action edit:",
            "private",
        ),
    ] {
        let changed = source.replace(from, to);
        let error = contract_syntax::parse(&changed).unwrap_err();
        assert!(
            error.message.contains("localId") && error.message.contains(hint),
            "{error:?}"
        );
    }
}

#[test]
fn local_id_keeps_list_row_roots() {
    let source = r#"component App:
  state marked = ""
  action move(item: string, before: string?):
    marked = item
  action remove(id: string):
    marked = id
  view:
    column:
      list virtualized=true height=200:
        for x in ["a", "b"] key=x:
          column:
            Entry(title=x)
      list id="tiles" display="grid" grid-template-columns="100px 100px" reorderdrop=move:
        for x in ["a", "b"] key=x:
          column width=100 height=100 reorderFor="tiles":
            Entry(title=x)
      list flex=1:
        for x in ["a", "b"] key=x:
          row delete=remove(x):
            Entry(title=x)

component Entry(title: string):
  derive fieldID = localId("field")
  view:
    input id=fieldID aria-label=title
"#;
    let (plan, _) = lower_with_census(source, None, crate::ComponentTier::Frames, false);
    assert!(plan.strings.iter().any(|s| s == "exact-swipe-delete"));
}

#[test]
fn local_id_keeps_a_keyed_wrapper_and_independent_slots() {
    let src = r#"component App:
  state selected = "a"
  view:
    column:
      Frame() key=selected:
        Entry()
component Frame:
  slot
  view:
    column:
      children
component Entry:
  derive fieldID = localId("field")
  view:
    Layout():
      @head:
        text "Title"
      @body:
        input id=fieldID aria-label="Title"
component Layout(@head: view, @body: view):
  view:
    column:
      @head
      @body
"#;
    lower_with_census(src, None, crate::ComponentTier::Frames, false);
    for change in ["", "      @body\n      @body\n"] {
        let err = contract_syntax::parse(&src.replace("      @body\n", change)).unwrap_err();
        assert_eq!(err.id, "syntax-local-id");
    }
}

#[test]
fn local_id_does_not_capture_an_action_or_record() {
    for src in [
        r#"component App:
  state label = ""
  action localId(x: string):
    label = x
  view:
    button "Save" press=localId("x")
"#,
        r#"type localId = { value: string }
component App:
  derive item = localId(value="hello")
  view:
    text item.value
"#,
    ] {
        lower_with_census(src, None, crate::ComponentTier::Frames, false);
    }
}

#[test]
fn preview_checks_the_key_in_the_row_scope() {
    for key in ["missing", "[row]"] {
        let src = format!(
            r#"component App:
  view:
    text "Here"
preview "List":
  for row in ["a"] key={key}:
    text row
"#
        );
        let file = contract_syntax::parse(&src).unwrap();
        assert!(contract_types::check(&file, crate::is_module_tag).is_err());
    }
}

#[test]
fn a_call_around_the_page_scroller_stays_inline() {
    for (word, shared) in [("document", 2), ("document=true", 2), ("document=false", 3)] {
        let source = format!(
            r#"component App:
  view:
    column height="100%":
      Frame():
        scroll {word} flex=1 min-height=0:
          column:
            Frame():
              text "One"
            Frame():
              text "Two"
component Frame:
  slot
  view:
    column flex=1 min-height=0:
      children
"#
        );
        let (plan, _) = lower_with_census(&source, None, crate::ComponentTier::Frames, false);
        assert_eq!(plan.component_uses.len(), shared, "{word}");
    }
}

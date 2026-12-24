use super::*;

#[test]
fn select_detects_unauthored_and_authored_tablists() {
    for (target, handler, keys) in [
        (r#""pane""#, "keyup=remember", Keys::Guarded),
        (r#""pane""#, "", Keys::Panels),
        (r#""hint""#, "", Keys::Tabs),
        (r#""""#, "", Keys::Tabs),
        (r#"(key == "a" ? "hint" : "tip")"#, "", Keys::Tabs),
        (r#"(key == "a" ? "pane" : "tip")"#, "", Keys::Panels),
    ] {
        let compiled = contract::compile(&format!(
            r#"component App:
  state key = ""
  action remember(value: string):
    key = value
  view:
    column:
      row role="tablist":
        button role="tab" aria-controls={target} {handler}:
          text key
      row role="tablist":
        button role="tab":
          text "Two"
      column role="tabpanel" id="pane"
      text "Help" role="tooltip" id="hint"
      text "Tip" role="tooltip" id="tip"
"#
        ))
        .unwrap();
        let selection = select(&Plan::new(&compiled));
        assert_eq!(
            selection.script.and_then(|s| s.keys),
            Some(keys),
            "{target}"
        );
        let authored = if handler.is_empty() {
            BTreeSet::new()
        } else {
            BTreeSet::from([1])
        };
        assert_eq!(selection.authored, authored);
    }
}

#[test]
fn recovery_is_selected_by_the_group_that_can_lose_its_stop() {
    let cases = [
        (
            "tablist",
            r#"button "One" role="tab" disabled=gone"#,
            Some(Keys::Roving),
        ),
        (
            "tablist",
            "if !gone:\n        button \"One\" role=\"tab\"",
            Some(Keys::Roving),
        ),
        (
            "toolbar",
            r#"button "One" tabindex=(gone ? -1 : 0)"#,
            Some(Keys::Roving),
        ),
        ("toolbar", r#"button "One""#, None),
        (
            "radiogroup",
            r#"button "One" role="radio""#,
            Some(Keys::Roving),
        ),
        (
            "menu",
            "button \"Open\"\n      button \"Save\"",
            Some(Keys::Roving),
        ),
        ("group", r#"button "One" disabled=gone tabindex=0"#, None),
    ];
    for (role, children, expected) in cases {
        let compiled = contract::compile(&format!(
            r#"component App:
  state gone = false
  action hide:
    gone = true
  view:
    row role="{role}":
      {children}
      button "Hide" press=hide
"#
        ))
        .unwrap();
        assert_eq!(
            select(&Plan::new(&compiled)).script.and_then(|s| s.keys),
            expected,
            "{role} {children}"
        );
    }
}

#[test]
fn a_tab_that_names_a_panel_and_can_leave_its_list_selects_replacement() {
    let first = r#"button "One" role="tab" aria-controls="panel""#;
    let other = r#"button "Two" role="tab" aria-controls="panel""#;
    let conditional =
        format!("if !gone:\n        column:\n          {first}\n      else:\n        {other}");
    for (list, tabs, expected) in [
        ("", conditional.clone(), true),
        (" keydown=remember", conditional, false),
        ("", format!("{first} disabled=gone"), false),
        ("", first.to_owned(), false),
        (
            "",
            "if !gone:\n        button \"One\" role=\"tab\"".into(),
            false,
        ),
        (
            "",
            "for name in [\"One\", \"Two\"] key=name:\n        Tab(name=name)".into(),
            true,
        ),
    ] {
        let compiled = contract::compile(&format!(
            r#"component App:
  state gone = false
  state key = ""
  action hide:
    gone = true
  action remember(value: string):
    key = value
  view:
    column:
      row role="tablist"{list}:
        {}
      column role="tabpanel" id="panel"
      button "Hide" press=hide
      text key

component Tab(name: string):
  view:
    button name role="tab" aria-controls="panel"
"#,
            tabs.replace('\n', "\n  ")
        ))
        .unwrap();
        let script = select(&Plan::new(&compiled)).script;
        assert_eq!(script.is_some_and(|s| s.replace), expected, "{list} {tabs}");
    }
}

#[test]
fn a_menu_with_one_item_selects_recovery_where_it_can_take_focus() {
    for (popover, expected) in [
        ("", None),
        (r#" popover="manual""#, None),
        (r#" popover="hint""#, None),
        (r#" popover=(kept ? "manual" : "hint")"#, None),
        (r#" popover="""#, Some(Keys::Menus)),
        (r#" popover="auto""#, Some(Keys::Menus)),
        (r#" popover="AUTO""#, Some(Keys::Menus)),
        (r#" popover=(kept ? "manual" : "auto")"#, Some(Keys::Menus)),
        (" popover=kind", Some(Keys::Menus)),
    ] {
        let compiled = contract::compile(&format!(
            r#"component App:
  state kept = false
  state kind = "auto"
  action keep:
    kept = true
    kind = "manual"
  view:
    column:
      button "Sort" press=keep popovertarget="sort"
      column id="sort" role="menu"{popover}:
        button "Name" role="menuitem" press=keep
"#
        ))
        .unwrap();
        assert_eq!(
            select(&Plan::new(&compiled)).script.and_then(|s| s.keys),
            expected,
            "{popover}"
        );
    }
}

#[test]
fn a_menu_button_keeps_the_arrows_that_a_keyup_action_hears_on_it() {
    let row = r#" role="toolbar""#;
    let (target, command) = (
        r#"popovertarget="sort""#,
        r#"commandfor="sort" command="toggle-popover""#,
    );
    for (toolbar, menu, button, kept) in [
        (format!("{row} keydown=remember"), target, "", false),
        (format!("{row} keyup=remember"), target, "", true),
        (" keyup=remember".into(), target, "", false),
        (row.into(), target, " keydown=remember", false),
        (row.into(), target, " keyup=remember", true),
        (String::new(), target, " keyup=remember", true),
        (String::new(), command, " keyup=remember", true),
    ] {
        let compiled = contract::compile(&format!(
            r#"component App:
  state key = ""
  action remember(value: string):
    key = value
  view:
    column:
      row{toolbar}:
        button "Sort" {menu}{button}
        button "Hide" popovertarget="sort" popovertargetaction="hide" keyup=remember
        button "Info" popovertarget="info" keyup=remember
        button "Filter" commandfor="filter" command="show-modal" keyup=remember
      column id="info" popover="auto":
        text "Details"
      dialog id="filter" aria-label="Filter":
        text "Filter"
      column id="sort" role="menu" popover="auto":
        button "Name" role="menuitem"
      text key
"#
        ))
        .unwrap();
        let plan = Plan::new(&compiled);
        let selection = select(&plan);
        assert!(selection.authored.is_empty());
        let opener = selection.guarded_openers.iter().map(|id| {
            let names = |prop| props::direct(&plan, *id as usize, prop);
            names(PropId::Popovertarget).or(names(PropId::Commandfor))
        });
        assert!(
            opener.eq(kept.then_some(Some("sort"))),
            "{toolbar} {menu}{button}"
        );
    }
}

#[test]
fn a_selected_arm_takes_precedence_without_changing_the_cached_guard() {
    let compiled = contract::compile(
        r#"component App:
  view:
    column:
      if false:
        row role="tablist":
          button "One" role="tab"
          button "Two" role="tab"
"#,
    )
    .unwrap();
    let plan = Plan::new(&compiled);
    assert_eq!(select_arms(&plan, BTreeMap::new()).script, None);
    let selected = BTreeMap::from([(0, 0)]);
    let script = select_arms(&plan, selected).script;
    assert_eq!(script.and_then(|s| s.keys), Some(Keys::Tabs));
    assert_eq!(select_arms(&plan, BTreeMap::new()).script, None);
}

#[test]
fn only_an_automatic_menu_popover_selects_the_menu_exit() {
    for (child, expected) in [
        (r#"text "Docs""#, None),
        (
            "text:\n        text \"Docs\" href=\"/docs\"",
            Some((None, true)),
        ),
        (r#"input aria-label="Find""#, Some((None, true))),
        (
            "row role=\"toolbar\":\n        button \"Bold\"",
            Some((None, true)),
        ),
    ] {
        let text = format!(
            "component App:\n  view:\n    column role=\"menu\" id=\"menu\" popover=\"auto\":\n      {child}\n"
        );
        let script = select(&Plan::new(&contract::compile(&text).unwrap())).script;
        assert_eq!(script.map(|s| (s.keys, s.menu)), expected, "{child}");
    }
    for (menu, expected) in [
        (r#"popover="auto""#, Some((Some(Keys::Menus), true))),
        (r#"popover="manual""#, None),
        (r#"popover="hint""#, None),
        (r#"popover="auto" keydown=key"#, Some((None, true))),
        ("", None),
    ] {
        let compiled = contract::compile(&format!(
            r#"component App:
  state last = ""
  action key(value: string):
    last = value
  view:
    column role="menu" id="menu" {menu}:
      button "Save"
      text last
"#
        ))
        .unwrap();
        let script = select(&Plan::new(&compiled)).script;
        assert_eq!(script.map(|s| (s.keys, s.menu)), expected, "{menu}");
    }
}

#[test]
fn a_toolbar_keeps_the_arrows_of_a_shared_menu_button() {
    let source = r#"component App:
  state key = ""
  action remember(value: string):
    key = value
  view:
    column:
      row role="toolbar" keyup=remember:
        Tool(name="Sort")
        Tool(name="Order")
      column id="menu" role="menu" popover="auto":
        button "Name" role="menuitem"
      text key
component Tool:
  props:
    name: string
  view:
    button name popovertarget="menu"
"#;
    let compiled = contract::compile(source).unwrap();
    assert!(!compiled.component_uses.is_empty(), "the button is shared");
    let plan = Plan::new(&compiled);
    let selection = select(&plan);
    let marked = |id: &u32| {
        let role = props::direct(&plan, *id as usize, PropId::AccessibilityRole);
        role == Some("toolbar") && selection.marker(*id) == Some("data-exact-keyup")
    };
    assert!(selection.guarded_openers.iter().any(marked));
}

#[test]
fn a_menu_of_a_shared_component_selects_the_menu_entry_and_exit() {
    let source = r#"component App:
  view:
    column role="menu" id="menu" popover="auto":
      Item(name="Cut")
      Item(name="Copy")
component Item:
  props:
    name: string
  view:
    button name
"#;
    let compiled = contract::compile(source).unwrap();
    assert!(!compiled.component_uses.is_empty(), "the item is shared");
    let script = select(&Plan::new(&compiled)).script;
    let expected = Script {
        keys: Some(Keys::Menus),
        menu: true,
        fieldset: false,
        replace: false,
        press: false,
    };
    assert_eq!(script, Some(expected));

    let labels = contract::compile(&source.replace("button name", "text name")).unwrap();
    assert!(!labels.component_uses.is_empty());
    assert_eq!(select(&Plan::new(&labels)).script, None);
}

#[test]
fn a_menu_leaves_its_arrows_to_a_shared_item_that_hears_them() {
    for keys in [
        "keydown=hears",
        "keyup=hears",
        r#"keydown=hears popovertarget="menu" popovertargetaction="hide""#,
        r#"keydown=hears commandfor="menu" command="hide-popover""#,
        r#"keydown=hears popovertarget="details""#,
        r#"keyup=hears popovertarget="details""#,
    ] {
        let source = format!(
            r#"component App:
  state key = ""
  action remember(value: string):
    key = value
  view:
    column:
      column role="menu" id="menu" popover="auto":
        Item(name="Cut", hears=remember)
        Item(name="Copy", hears=remember)
      column id="details" popover="auto":
        text key
component Item:
  props:
    name: string
    hears: action(value: string)
  view:
    button name {keys}
"#
        );
        let compiled = contract::compile(&source).unwrap();
        assert!(!compiled.component_uses.is_empty(), "the item is shared");
        let plan = Plan::new(&compiled);
        let selection = select(&plan);
        let script = selection.script.expect("Tab closes the menu");
        assert!(script.menu);
        assert_eq!(script.keys, None, "{keys}");
    }
}

#[test]
fn only_a_reachable_non_native_press_selects_widget_keys() {
    for (body, wanted) in [
        (r#"button "Add" press=pick"#, false),
        (r#"link "Open" href="/" press=pick"#, false),
        (r#"text "Add" role="button""#, false),
        (
            "if false:\n        text \"Add\" role=\"button\" press=pick",
            false,
        ),
        (r#"text "Add" role="button" press=pick"#, true),
        (r#"text "▸" aria-hidden=true press=pick"#, true),
    ] {
        let app = contract::compile(&format!(
            "component App:\n  state n = 0\n  action pick:\n    n = n + 1\n  view:\n    column:\n      {body}\n"
        )).unwrap();
        let script = select(&Plan::new(&app)).script;
        assert_eq!(script.is_some_and(|s| s.press), wanted, "{body}");
    }
}

#[test]
fn only_changing_slot_members_need_focus_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.contract");
    let button = r#"button "One" role="tab""#;
    let link = r#"link "One" role="tab" href="https://example.com/""#;
    for (place, first, outlet, expected) in [
        ("legend", button, "children", Keys::Tabs),
        ("column", button, "children", Keys::Roving),
        ("column", link, "children", Keys::Tabs),
        (
            "legend",
            "if show:\n              button \"One\" role=\"tab\"",
            "children",
            Keys::Roving,
        ),
        ("legend", button, "if open:\n        children", Keys::Roving),
    ] {
        let source = format!(
            r#"component App:
  state show = true
  view:
    fieldset disabled=true:
      {place}:
        row role="tablist":
          Panel(open=show):
            {first}
          Panel(open=true):
            link "Two" role="tab" href="https://example.com/"
component Panel:
  props:
    open: bool
  slot
  view:
    column:
      {outlet}
"#
        );
        std::fs::write(&path, source).unwrap();
        let (raw, _) = contract::compile_path_mapped_with_omissions(&path, false).unwrap();
        assert_eq!(raw.component_uses.len(), 2);
        let script = select(&Plan::new(&raw)).script.unwrap();
        assert_eq!(script.keys, Some(expected), "{place} {first} {outlet}");
    }
}

#[test]
fn nested_menu_calls_count_both_items_in_the_first_legend() {
    let source = r#"component App:
  view:
    column:
      fieldset disabled=true:
        legend:
          column role="menu":
            Pair(a="First", b="Second")
      Pair(a="Other", b="Last")
component Pair:
  props:
    a: string
    b: string
  view:
    column:
      Item(label=a)
      Item(label=b)
component Item:
  props:
    label: string
  view:
    button label
"#;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("app.contract");
    std::fs::write(&path, source).unwrap();
    let (raw, _) = contract::compile_path_mapped_with_omissions(&path, false).unwrap();
    assert_eq!(raw.component_defs.len(), 2);
    let script = select(&Plan::new(&raw)).script.expect("menu arrow keys");
    assert_eq!(script.keys, Some(Keys::Roving));
    assert!(script.fieldset);
}

#[test]
fn recovery_measures_a_group_after_its_frame_and_before_a_key() {
    let recovery = ["panels", "menus", "replace"].iter().fold(
        include_str!("tab-recovery.js").to_owned(),
        |script, part| crate::routes::select_template(&script, part, false),
    );
    let recovery = crate::control_emission::disabled_guard(&recovery, false);
    let harness = r#"
const listeners=new Map(),frames=[];
let observed,reads=0;
globalThis.requestAnimationFrame=fn=>frames.push(fn);
globalThis.setTimeout=()=>{throw Error('a timer moves a test clock')};
globalThis.getComputedStyle=n=>({display:n.boxless?'contents':'flex'});
globalThis.MutationObserver=class{constructor(fn){observed=fn}observe(){}};
const doc={activeElement:null,body:{}};
class Node{
    constructor(role,shows=true){Object.assign(this,{role,shows,nodeType:1,isConnected:true,parentNode:null,children:[],index:0,writes:0});}
    get tabIndex(){return this.index}
    set tabIndex(v){this.index=v;this.writes++}
    get childElementCount(){return this.children.length}
    get parentElement(){return this.parentNode?.nodeType===1?this.parentNode:null}
    add(...nodes){for(const n of nodes){n.parentNode=this;this.children.push(n)}return this}
    hasAttribute(){return false}
    getAttribute(){return null}
    matches(s){return s==='button,a[href]'||s==='[role=tab]'?this.role==='tab':s.includes('[role='+this.role+']')}
    closest(s){for(let n=this;n;n=n.parentNode)if(n.role&&!s.startsWith(':disabled')&&n.matches(s))return n;return null}
    contains(n){for(;n;n=n.parentNode)if(n===this)return true;return false}
    all(){return this.children.flatMap(n=>[n,...n.all()])}
    querySelectorAll(s){return this.all().filter(n=>n.matches(s))}
    checkVisibility(){reads++;if(this.boxless)return false;for(let n=this;n;n=n.parentNode)if(!n.shows)return false;return true}
    getClientRects(){reads++;return [{width:1,height:1}]}
    focus(){doc.activeElement=this}
}
const tab=()=>new Node('tab');
const shown=new Node('tablist').add(tab(),tab()),closed=new Node('tablist',false).add(tab(),tab());
const boxless=()=>Object.assign(new Node('tablist').add(tab(),tab()),{boxless:true});
const contents=boxless(),contentsClosed=boxless();
const root=new Node('page').add(shown,closed,contents,new Node('page',false).add(contentsClosed));
root.nodeType=9;
root.getRootNode=()=>doc;
root.addEventListener=(type,fn)=>listeners.set(type,fn);
const rules={tablist:{selector:'[role=tab]',direct:false,axis:'horizontal',entry:'aria-selected'}};
const stops=p=>p.children.map(n=>n.tabIndex).join();
const same=(got,want,what)=>{if(got!==want)throw Error(what+': '+got+', not '+want)};
"#;
    let check = r#"
same(reads,0,'layout reads as the page starts');
frames.shift()();
same(reads,0,'layout reads before the first frame is on screen');
frames.shift()();
same(stops(shown),'0,-1','the shown group has one stop');
same(stops(closed),'0,0','the closed group keeps its own');
same(stops(contents),'0,-1','a shown group with no box of its own has one stop');
same(stops(contentsClosed),'0,0','and one in a closed panel keeps its own');
same(closed.children[0].writes,0,'writes to the closed group');
observed([{target:shown.children[1],addedNodes:[],attributeName:'tabindex'}]);
same(frames.length,0,'its own write asks for no frame');
closed.shows=true;
listeners.get('toggle')({target:closed});
same(stops(closed),'0,0','the opened group waits for its frame');
listeners.get('keydown')();
same(stops(closed),'0,-1','a key measures the opened group first');
"#;
    let output = std::process::Command::new("bun")
        .args(["-e", &format!("{harness}\n{{{recovery}}}\n{check}")])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

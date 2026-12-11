//! What the emitted program says about a child's resources (LLP 1035.005.004).
use exact_runner::{Answer, DataError, DataSource, Store, Value};

/// Answers `subjectWorks(s)` at once with `s` baked, as a build's data does.
struct Built;

impl DataSource for Built {
    fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(name.into()))
    }
    fn answer(&mut self, _: &mut Store, name: &str, args: &[Value]) -> Result<Answer, DataError> {
        let arg = args.first().and_then(Value::as_str).unwrap_or("");
        match name {
            "subjectWorks" => Ok(Answer::Now(Value::record(vec![
                Value::Bool(true),
                Value::list(vec![Value::str(&format!("baked {arg}"))]),
            ]))),
            _ => Err(DataError::UnknownSource(name.into())),
        }
    }
}

const SCREENS: &str = "routes nav
  home \"/\"
  discover \"/discover\"

shape Subject
  ok: bool
  works: string[]

component App
  view
    main
      for e in stack(nav) key=e.id
        if e.name == \"discover\"
          Discover()
        else
          text \"Home\"

component Discover
  state subject = \"sf\"
  resource works = subjectWorks(subject) as shape Subject else empty(ok=true)
  action reload
    refresh works
  view
    column
      text works.works.join(\",\") testId=\"works\"
      button press=reload testId=\"reload\"
        text \"Reload\"
";

#[test]
fn grouped_subtitle_can_read_state_owned_by_its_arm() {
    let plan = contract::compile(
        r#"component App
  state show = true
  view
    list appearance="auto"
      section
        column
          text "Title"
          if show
            Detail()

component Detail
  state expanded = true
  view
    if expanded
      text "Supporting text"
"#,
    )
    .unwrap();
    crate::emit::emit(&plan, false, false).expect("the grouped list builds");
}

/// The row is an aggregate at the root; each instance makes its own request,
/// which its action refreshes, and its path follows the runner's.
#[test]
fn each_instance_makes_and_refreshes_its_own_request() {
    let plan = contract::compile(SCREENS).unwrap();
    let works = plan.str(plan.resources[0].name);
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(js.contains(&format!("const r_0=owned({works:?})")), "{js}");
    assert!(
        js.contains(&format!(
            ".r0=own(r_0,$path=>res({works:?},\"subjectWorks\""
        )),
        "{js}"
    );
    assert!(js.contains(r#"R($r["r0"])"#), "{js}");
    assert!(js.contains("\"/0=\"+rowPath($k)"), "{js}");
    assert!(js.contains("+\"/1:0\""), "{js}");
    assert_eq!(js.matches("const $q").count(), 2, "{js}");
}

/// A launch instance takes the bake's answer only while the boot builds it
/// (the runner's settlement.rs `launch`): an instance made later asks with
/// nothing compiled.
#[test]
fn a_launch_instance_takes_the_bakes_answer() {
    // At `/` the boot render makes no Discover, so the bake has nothing for it.
    let plan = contract::bake(contract::compile(SCREENS).unwrap(), Built).unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(!js.contains("baked sf"), "{js}");
    // Where it does, the instance takes the answer while the boot builds it.
    let first = SCREENS.replace(
        "home \"/\"\n  discover \"/discover\"",
        "discover \"/\"\n  home \"/home\"",
    );
    let plan = contract::bake(contract::compile(&first).unwrap(), Built).unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(
        js.contains("(booting()?[!0,[\"baked sf\"]]:void 0)"),
        "{js}"
    );
    assert!(js.contains("(booting()?[\"sf\"]:void 0)"), "{js}");
}

/// A store reader's instance takes the bake's answer only while the boot
/// makes it, though the emitter writes no arguments for it. The bake gives a
/// store-reading instance no answer (`bake_launch_answers`), so the test marks
/// a baked row a reader.
#[test]
fn a_store_readers_launch_instance_takes_the_bakes_answer_only_at_boot() {
    let first = SCREENS.replace(
        "home \"/\"\n  discover \"/discover\"",
        "discover \"/\"\n  home \"/home\"",
    );
    let mut plan = contract::bake(contract::compile(&first).unwrap(), Built).unwrap();
    let i = (plan.resources.iter())
        .position(|r| plan.str(r.name).starts_with("works"))
        .unwrap();
    plan.resources[i].reader = true;
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(
        js.contains("(booting()?[!0,[\"baked sf\"]]:void 0)"),
        "{js}"
    );
}

/// A plan with no child's resource emits no instance paths.
#[test]
fn a_plan_without_owners_names_no_instances() {
    let source = SCREENS.replace(
        "  resource works = subjectWorks(subject) as shape Subject else empty(ok=true)\n  action reload\n    refresh works\n",
        "",
    )
    .replace("works.works.join(\",\")", "subject")
    .replace("press=reload ", "");
    let js = crate::emit::emit(&contract::compile(&source).unwrap(), false, false)
        .unwrap()
        .js;
    assert!(!js.contains("$q"), "{js}");
    assert!(!js.contains("rowPath"), "{js}");
}

/// Each book screen owns its detection, whose `then` hands the lines to the
/// root's action, and a queued save that refreshes its own notes
/// (runner/tests/it/owned_sends.rs).
const BOOKS: &str = "routes nav
  list \"/\"
  book \"/book/:id\"

shape Lines
  lines: string[]

component App
  state shown = \"\"
  action showLines(lines: string[])
    shown = lines.join(\",\")
  view
    main
      text shown testId=\"shown\"
      for e in stack(nav) key=e.id
        if e.name == \"book\"
          Book(id=e.params.id, show=showLines)
        else
          text \"List\"

component Book
  props
    id: string
    show: action
  resource notes = notes(id) as shape Lines else empty()
  mutation detected as shape Lines then got
  mutation saved as shape Lines queue refreshes notes
  action detect
    send detected = detect(id)
  action got
    match detected
      case some(d)
        show(d.lines)
      case none
        show([])
  action save
    send saved = save(id)
  view
    column
      text (pending(detected) ? \"detecting\" : \"idle\") testId=`state-${id}`
      button press=detect testId=`detect-${id}`
        text \"Detect\"
      button press=save testId=`save-${id}`
        text \"Save\"
";

/// A child's mutation is a stub at the root; each instance makes its own,
/// after its state and requests, its slot, refreshes and `then` its own.
#[test]
fn each_instance_makes_its_own_mutations() {
    let plan = contract::compile(BOOKS).unwrap();
    let detected = plan.str(plan.mutations[0].name);
    let saved = plan.str(plan.mutations[1].name);
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(
        js.contains(&format!("const m_0=ownedMut({detected:?})")),
        "{js}"
    );
    assert!(
        js.contains(&format!("const m_1=ownedMut({saved:?})")),
        "{js}"
    );
    assert!(!js.contains("m_0.then"), "{js}");
    let (before, _) = js.split_once(".m0=ownMut(").unwrap();
    let owner = before.rsplit_once(';').unwrap().1;
    // Its `then` takes the instance, and no prop: `got` reads none.
    assert!(
        js.contains(&format!(
            ".m0=ownMut(m_0,n=>mut(n,{owner}[2],[],\"{{[s}}\"),a_2.t(()=>[{owner}]))"
        )),
        "{js}"
    );
    // The queue refreshes the instance's own notes.
    assert!(
        js.contains(&format!(
            "{owner}.m1=ownMut(m_1,n=>mut(n,{owner}[3],[{owner}.r0],\"{{[s}}\",1),0)"
        )),
        "{js}"
    );
    assert!(js.contains(r#"M($r["m0"],"detect""#), "{js}");
    assert!(js.contains(&format!(r#"{owner}["m0"].p()"#)), "{js}");
}

/// A use outside every region answers into a late root slot: its mutation is
/// the root's, declared after that slot, its `then` reading the root.
#[test]
fn a_use_outside_every_region_sends_as_the_root() {
    let source = BOOKS.replace(
        "      for e in stack(nav) key=e.id
        if e.name == \"book\"
          Book(id=e.params.id, show=showLines)
        else
          text \"List\"
",
        "      Book(id=\"9\", show=showLines)\n",
    );
    let plan = contract::compile(&source).unwrap();
    let js = crate::emit::emit(&plan, false, false).unwrap().js;
    assert!(!js.contains("ownMut"), "{js}");
    let slot = plan.mutations[0].slot.0;
    let declared = js.find(&format!("const s_{slot}=")).expect("the late slot");
    let detected = plan.str(plan.mutations[0].name);
    let made = js.find(&format!("const m_0=mut({detected:?}")).expect(&js);
    assert!(declared < made, "{js}");
    assert!(js.contains("m_0.then=a_2;"), "{js}");
}

/// Reply-taking `then` marks `mut(...,1)` for root, queue, child-in-region and
/// child-outside-region mutations while reusing `a_i` / `a_i.t(...)` unchanged.
#[test]
fn reply_taking_then_marks_mut_for_root_queue_and_owned_mutations() {
    let shared = r#"shape Ack
  ok: bool
  error: string

component App
  state err = ""
  mutation decided as shape Ack then capture
  mutation queued as shape Ack queue then capture
  action capture(r: Ack)
    if r.error != ""
      err = r.error
  action go
    send decided = doDecide()
    send queued = doQueue()
  view
    button press=go
      text err
"#;
    let js = crate::emit::emit(&contract::compile(shared).unwrap(), false, false)
        .unwrap()
        .js;
    assert!(
        js.contains(r#"const m_0=mut("decided",s_1,[],"{bs}",0,1);"#),
        "{js}"
    );
    assert!(
        js.contains(r#"const m_1=mut("queued",s_2,[],"{bs}",1,1);"#),
        "{js}"
    );
    assert!(js.contains("m_0.then=a_0;m_1.then=a_0;"), "{js}");

    let owned_reply = BOOKS.replace(
        "  action got\n    match detected\n      case some(d)\n        show(d.lines)\n      case none\n        show([])",
        "  action got(r: Lines)\n    show(r.lines)",
    );
    let owned_js = crate::emit::emit(&contract::compile(&owned_reply).unwrap(), false, false)
        .unwrap()
        .js;
    let (before, _) = owned_js.split_once(".m0=ownMut(").unwrap();
    let owner = before.rsplit_once(';').unwrap().1;
    assert!(
        owned_js.contains(&format!(
            ".m0=ownMut(m_0,n=>mut(n,{owner}[2],[],\"{{[s}}\",0,1),a_2)"
        )),
        "{owned_js}"
    );
    // Queue without reply keeps the 5-argument form.
    assert!(
        owned_js.contains(&format!(
            "{owner}.m1=ownMut(m_1,n=>mut(n,{owner}[3],[{owner}.r0],\"{{[s}}\",1),0)"
        )),
        "{owned_js}"
    );
}

/// A virtualized list inside a child component reads its enclosing instance's
/// owned resources and mutations in `inputs`, never the throwing root stubs.
#[test]
fn virtualized_list_row_inputs_read_owned_resources_on_their_instance() {
    let single = r#"shape Feed
  prefix: string

component App
  state show = true
  view
    column
      if show
        Screen()

component Screen
  resource feed = getFeed() as shape Feed else empty(prefix="")
  mutation save as shape Feed
  state ids = [1, 2]
  action run
    send save = saveFeed()
  view
    list virtualized=true height=200
      for x in ids key=x
        text `${feed.prefix}:${pending(feed)}:${failed(feed)}:${pending(save)}:${x}`
"#;
    let two_uses = single
        .replace("state show = true", "state a = true\n  state b = false")
        .replace(
            "      if show\n        Screen()",
            "      if a\n        Screen()\n      if b\n        Screen()",
        );
    for source in [single, &two_uses] {
        let plan = contract::compile(source).unwrap();
        for dev_reload in [false, true] {
            let js = crate::emit::emit(&plan, false, dev_reload).unwrap().js;
            let inputs_at = js.find("inputs:()=>[").unwrap_or_else(|| panic!("{js}"));
            let inputs_end = js[inputs_at..].find("],opaque:").unwrap() + inputs_at + 1;
            let inputs = &js[inputs_at..inputs_end];
            assert!(!inputs.contains("r_0"), "must not read root stub: {inputs}");
            assert!(!inputs.contains("r_1"), "must not read root stub: {inputs}");
            assert!(
                inputs.contains(r#"["r0"]()"#)
                    || inputs.contains(".r0()")
                    || inputs.contains("]()"),
                "expected owned resource read: {inputs}"
            );
            assert!(
                inputs.contains(".p()") && inputs.contains(".e()"),
                "expected pending/failed reads on owned resource/mutation: {inputs}"
            );
        }
    }
}

/// expo/exact#3608: a pure baked `else` row keeps its settled arguments `[]`
/// without importing `Failed`; a store-reading `else` row keeps `initial_args`
/// as `void 0` under `$reader(res,0)` so the device store is consulted at
/// launch (LLP 1018 D4 / LLP 1027 D4); an unresolved `else` emits the
/// corrected `Failed` diagnostic; and multi-route `BakedAnswers` emits `$baked`
/// lookup wrappers only when present.
#[test]
fn else_row_store_reader_parity_diagnostic_and_multi_route_answers() {
    let source = "component App
  resource shop = live() as shape string else seed()
  view
    text shop
";
    let unbaked = contract::compile(source).unwrap();
    let unbaked_js = crate::emit::emit(&unbaked, false, false).unwrap().js;
    assert!(
        unbaked_js.contains(
            r#"()=>{throw new Failed("shop#else answers later and has nothing to show; an `else` source must answer now, or use `else empty(…)`")}"#
        ),
        "{unbaked_js}"
    );
    assert!(!unbaked_js.contains("$baked"), "{unbaked_js}");

    struct Seed {
        reads_store: bool,
    }
    impl DataSource for Seed {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(
            &mut self,
            store: &mut Store,
            name: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            match name {
                "live" => Ok(Answer::Later(exact_runner::Request::get(
                    "https://example.test/live",
                ))),
                "seed" => {
                    if self.reads_store {
                        store.observe_external_read();
                        Ok(Answer::Now(Value::str("store-seed")))
                    } else {
                        Ok(Answer::Now(Value::str("pure-seed")))
                    }
                }
                _ => Err(DataError::UnknownSource(name.into())),
            }
        }
        fn grants(&self) -> &str {
            "net.fetch https://example.test\n"
        }
    }

    let pure_baked = contract::web_bake::bake(
        unbaked.clone(),
        || Ok(Seed { reads_store: false }),
        None,
        false,
    )
    .unwrap()
    .plan;
    let pure_js = crate::emit::emit(&pure_baked, false, false).unwrap().js;
    assert!(
        pure_js.contains(r#"res("shop#else","seed",()=>[],"pure-seed",[],"s",void 0,1)"#),
        "{pure_js}"
    );
    assert!(
        !pure_js.contains("Failed") && !pure_js.contains("$reader") && !pure_js.contains("$baked"),
        "{pure_js}"
    );

    let store_baked =
        contract::web_bake::bake(unbaked, || Ok(Seed { reads_store: true }), None, false)
            .unwrap()
            .plan;
    let store_js = crate::emit::emit(&store_baked, false, false).unwrap().js;
    assert!(
        store_js.contains(
            r#"$reader(res,0)("shop#else","seed",()=>[],"store-seed",void 0,"s",void 0,1)"#
        ),
        "{store_js}"
    );
    assert!(
        !store_js.contains("Failed") && !store_js.contains("$baked"),
        "{store_js}"
    );

    // Multi-route root and child answers emit `$baked` with both `(args, value)` pairs.
    let multi_src = "routes nav
  home \"/\"
  client \"/client\"

component App
  resource st = station(top(nav).name) as shape string
  view
    main
      for e in stack(nav) key=e.id
        column
          text st
          Shelf(name=e.name)

component Shelf
  props
    name: string
  resource info = shelfInfo(name) as shape string
  view
    text info
";
    struct Multi;
    impl DataSource for Multi {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            name: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            let route = args.first().and_then(Value::as_str).unwrap_or("");
            match (name, route) {
                ("station", "home") => Ok(Answer::Now(Value::str("San Francisco"))),
                ("station", "client") => Ok(Answer::Now(Value::str("Mountain View"))),
                ("shelfInfo", "home") => Ok(Answer::Now(Value::str("sf-shelf"))),
                ("shelfInfo", "client") => Ok(Answer::Now(Value::str("mv-shelf"))),
                _ => Err(DataError::UnknownSource(name.into())),
            }
        }
    }
    let multi_plan = contract::compile(multi_src).unwrap();
    let web_baked = contract::web_bake::bake(multi_plan, || Ok(Multi), None, false).unwrap();
    assert_eq!(web_baked.answers.rows.len(), 2);
    let multi_js =
        crate::emit::emit_with_answers(&web_baked.plan, false, false, Some(&web_baked.answers))
            .unwrap()
            .js;
    assert!(multi_js.contains("const $baked="), "{multi_js}");
    assert!(
        !multi_js.contains("Store.map.size") && !multi_js.contains("$opened"),
        "{multi_js}"
    );
    assert!(
        multi_js.contains(r#"[["home"],"San Francisco"],[["client"],"Mountain View"]"#),
        "{multi_js}"
    );
    assert!(
        multi_js.contains(r#"[["home"],"sf-shelf"],[["client"],"mv-shelf"]"#),
        "{multi_js}"
    );

    // Multi-route store-reading resource with declared `else`: `$baked` imports
    // `secretsOpened as $opened` from `./store-reader.js` and never touches `Store.map.size`.
    let reader_src = "routes nav
  home \"/\"
  client \"/client\"

component App
  resource feed = loadFeed(top(nav).name) as shape string else empty()
  view
    text feed
";
    struct StoreMulti;
    impl DataSource for StoreMulti {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(
            &mut self,
            store: &mut Store,
            name: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            let route = args.first().and_then(Value::as_str).unwrap_or("");
            match name {
                "loadFeed" => {
                    let _ = store.get("token");
                    Ok(Answer::Now(Value::from(format!("{route}:guest"))))
                }
                _ => Err(DataError::UnknownSource(name.into())),
            }
        }
        fn grants(&self) -> &str {
            "secret.keep token\n"
        }
    }
    let reader_baked = contract::web_bake::bake(
        contract::compile(reader_src).unwrap(),
        || Ok(StoreMulti),
        None,
        false,
    )
    .unwrap();
    let reader_js = crate::emit::emit_with_answers(
        &reader_baked.plan,
        false,
        false,
        Some(&reader_baked.answers),
    )
    .unwrap()
    .js;
    assert!(
        reader_js.contains(
            r#"import{reader as $reader,secretsOpened as $opened}from"./store-reader.js";"#
        ),
        "{reader_js}"
    );
    assert!(reader_js.contains("rd&&dc&&$opened()"), "{reader_js}");
    assert!(!reader_js.contains("Store.map.size"), "{reader_js}");

    // Locale-only `else seed(t("label"))` bakes every supported locale table
    // and keeps `export const wait=false;`, while `formatNumber(...)` (which
    // reads `#format`, varying by device regional format) emits `wait=true`.
    let dir = std::env::temp_dir().join(format!("exact-owned-locales-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("strings")).unwrap();
    std::fs::write(dir.join("strings/en.json"), r#"{"label":"Shop"}"#).unwrap();
    std::fs::write(dir.join("strings/fr.json"), r#"{"label":"Boutique"}"#).unwrap();
    struct LocaleSeed;
    impl DataSource for LocaleSeed {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            name: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            match name {
                "live" => Ok(Answer::Later(exact_runner::Request::get(
                    "https://example.test/live",
                ))),
                "seed" => Ok(Answer::Now(args[0].clone())),
                _ => Err(DataError::UnknownSource(name.into())),
            }
        }
        fn grants(&self) -> &str {
            "net.fetch https://example.test\n"
        }
    }
    let t_path = dir.join("t.contract");
    std::fs::write(
        &t_path,
        "routes nav\n  home \"/\"\n  client \"/client\"\ncomponent App\n  resource shop = live() as shape string else seed(t(\"label\"))\n  view\n    text shop\n",
    )
    .unwrap();
    let (t_plan, _) = contract::compile_path_all(&t_path, false).unwrap();
    let t_baked = contract::web_bake::bake(t_plan, || Ok(LocaleSeed), None, false).unwrap();
    let t_js = crate::emit::emit_with_answers(&t_baked.plan, false, false, Some(&t_baked.answers))
        .unwrap()
        .js;
    assert!(t_js.contains("export const wait=false;"), "{t_js}");
    assert!(
        t_js.contains(r#"[["Shop"],"Shop"],[["Boutique"],"Boutique"]"#),
        "{t_js}"
    );

    let fmt_path = dir.join("fmt.contract");
    std::fs::write(
        &fmt_path,
        "component App\n  resource shop = live() as shape string else seed(formatNumber(1234, \"decimal\"))\n  view\n    text shop\n",
    )
    .unwrap();
    let (fmt_plan, _) = contract::compile_path_all(&fmt_path, false).unwrap();
    let fmt_baked = contract::web_bake::bake(fmt_plan, || Ok(LocaleSeed), None, false).unwrap();
    let fmt_js =
        crate::emit::emit_with_answers(&fmt_baked.plan, false, false, Some(&fmt_baked.answers))
            .unwrap()
            .js;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(fmt_js.contains("export const wait=true;"), "{fmt_js}");
    assert!(multi_js.contains("export const wait=false;"), "{multi_js}");

    // An ambiguous 0-arg `else` deferred by `web_bake` emits `wait=true` even
    // when `BakedAnswers` is empty (`None`).
    let amb_plan = contract::compile(
        "routes nav\n  home \"/\"\n  client \"/client\"\ncomponent App\n  resource m = mark(top(nav).name) as shape string\n  resource shop = live() as shape string else seed()\n  view\n    column\n      text m\n      text shop\n",
    )
    .unwrap();
    #[derive(Default)]
    struct AmbSeed(String);
    impl DataSource for AmbSeed {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            name: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            match name {
                "mark" => {
                    self.0 = args[0].as_str().unwrap_or("").to_owned();
                    Ok(Answer::Now(Value::from(self.0.clone())))
                }
                "live" => Ok(Answer::Later(exact_runner::Request::get(
                    "https://example.test/live",
                ))),
                "seed" => Ok(Answer::Now(Value::from(self.0.clone()))),
                _ => Err(DataError::UnknownSource(name.into())),
            }
        }
        fn grants(&self) -> &str {
            "net.fetch https://example.test\n"
        }
    }
    let amb_baked =
        contract::web_bake::bake(amb_plan, || Ok(AmbSeed::default()), None, false).unwrap();
    let amb_js = crate::emit::emit(&amb_baked.plan, false, false).unwrap().js;
    assert!(amb_js.contains("export const wait=true;"), "{amb_js}");

    // Launch-scoped 0-arg `else` beside `/item/:id` gates cached boot answers on
    // `$launchOk()` and waits for Wasm on unmatched launches (`()=>!$launchOk()`).
    let scoped_plan = contract::compile(
        "routes nav\n  home \"/\"\n  item \"/item/:id\"\ncomponent App\n  resource m = mark(top(nav).name) as shape string\n  resource shop = live() as shape string else seed()\n  view\n    column\n      text m\n      text shop\n",
    )
    .unwrap();
    let scoped_baked =
        contract::web_bake::bake(scoped_plan, || Ok(AmbSeed::default()), None, false).unwrap();
    let scoped_js = crate::emit::emit_with_answers(
        &scoped_baked.plan,
        false,
        false,
        Some(&scoped_baked.answers),
    )
    .unwrap()
    .js;
    assert!(
        scoped_js.contains("export const wait=()=>!$launchOk();"),
        "{scoped_js}"
    );
    assert!(
        scoped_js.contains(r#"const $launchOk=()=>bakedLaunch(["/"],"#),
        "{scoped_js}"
    );
    assert!(scoped_js.contains("$launchOk()&&booting()"), "{scoped_js}");

    // Signed zero (`+0` vs `-0`): `$baked` looks up arguments with `eq` (not `equal`)
    // so `+0` and `-0` select their own baked answers.
    struct SignedZero;
    impl DataSource for SignedZero {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            name: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            match name {
                "sign" => {
                    let Value::Number(n) = args[0] else {
                        unreachable!()
                    };
                    Ok(Answer::Now(Value::str(if n.is_sign_negative() {
                        "negative"
                    } else {
                        "positive"
                    })))
                }
                _ => Err(DataError::UnknownSource(name.into())),
            }
        }
    }
    let zero_plan = contract::compile(
        "routes nav\n  home \"/\"\n  neg \"/neg\"\ncomponent App\n  resource s = sign(top(nav).name == \"neg\" ? -0 : 0) as shape string\n  view\n    text s\n",
    )
    .unwrap();
    let zero_baked = contract::web_bake::bake(zero_plan, || Ok(SignedZero), None, false).unwrap();
    let zero_js =
        crate::emit::emit_with_answers(&zero_baked.plan, false, false, Some(&zero_baked.answers))
            .unwrap()
            .js;
    assert!(zero_js.contains("e.find(([k])=>eq(k,v))"), "{zero_js}");
    assert!(
        zero_js.contains(r#"[[0],"positive"],[[(-0)],"negative"]"#),
        "{zero_js}"
    );

    // Preceding arg-taking Rust call (`remember(sin(24 / 13))`) beside 0-arg
    // `else seed()` puts both rows in `$baked` and emits `skipBaked` + `deferBoot`
    // miss deferral + `$defer` on `mount` (both when `remember` returns Now and Later).
    #[derive(Default)]
    struct FloatRem {
        saved: String,
        later: bool,
    }
    impl DataSource for FloatRem {
        fn query(&mut self, name: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(name.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            name: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            match name {
                "remember" => {
                    let n = match args.first() {
                        Some(Value::Number(n)) => *n,
                        _ => 0.0,
                    };
                    self.saved = format!("{n}");
                    if self.later {
                        Ok(Answer::Later(exact_runner::Request::get(
                            "https://example.test/rem",
                        )))
                    } else {
                        Ok(Answer::Now(Value::from(self.saved.clone())))
                    }
                }
                "live" => Ok(Answer::Later(exact_runner::Request::get(
                    "https://example.test/live",
                ))),
                "seed" => Ok(Answer::Now(Value::from(self.saved.clone()))),
                _ => Err(DataError::UnknownSource(name.into())),
            }
        }
        fn grants(&self) -> &str {
            "net.fetch https://example.test\n"
        }
    }
    let rem_plan = contract::compile(
        "component App\n  resource rem = remember(sin(24 / 13)) as shape string\n  resource shop = live() as shape string else seed()\n  view\n    column\n      text rem\n      text shop\n",
    )
    .unwrap();
    for later in [false, true] {
        let baked = contract::web_bake::bake(
            rem_plan.clone(),
            || {
                Ok(FloatRem {
                    later,
                    ..FloatRem::default()
                })
            },
            None,
            false,
        )
        .unwrap();
        let js = crate::emit::emit_with_answers(&baked.plan, false, false, Some(&baked.answers))
            .unwrap()
            .js;
        assert!(
            js.contains("export const wait=false;"),
            "later={later}: {js}"
        );
        assert!(js.contains(".skipBaked"), "later={later}: {js}");
        assert!(js.contains(".deferBoot"), "later={later}: {js}");
        assert!(js.contains(",$defer,$boot);"), "later={later}: {js}");
        if later {
            assert!(js.contains("[[[0.9623280528348428]]]"), "{js}");
        } else {
            assert!(
                js.contains(r#"[[[0.9623280528348428],"0.9623280528348428"]]"#),
                "{js}"
            );
        }
    }
}

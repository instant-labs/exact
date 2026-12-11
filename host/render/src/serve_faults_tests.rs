use super::*;

#[test]
fn render_faults_isolate_boots_refuse_hold_source_and_adopt_checkpoint() {
    #[allow(clippy::too_many_arguments)]
    fn render<D: DataSource + 'static, F: Fn() -> D>(
        plan: impl Into<exact_runner::Program>,
        data: &F,
        viewport: exact_runner::Viewport,
        location: &str,
        site: &Site,
        deadline: Duration,
        ids: Ids,
        projection: Projection,
        now_ms: f64,
        delivery: &exact_runner::delivery::Delivery,
        faults: Option<&exact_runner::runner::faults::Faults>,
        tables: Option<&exact_web::document::NodeTables>,
    ) -> Result<Rendered, String> {
        crate::render_with_faults_at(
            plan, data, viewport, location, site, deadline, ids, projection, now_ms, delivery,
            faults, tables, None,
        )
    }
    use exact_plan::Value;
    use exact_runner::{
        runner::faults::Faults, time::*, Answer, DataError, DataSource, Page, Request, Store,
    };
    const CHILD: &str = "EXACT_RENDER_ADOPT_CHILD";
    const CP_ENV: &str = "EXACT_RENDER_ADOPT_CP";
    const DIGEST_ENV: &str = "EXACT_RENDER_ADOPT_DIGEST";
    const EXPECT_ENV: &str = "EXACT_RENDER_ADOPT_EXPECT";
    struct LatePending(bool);
    impl DataSource for LatePending {
        fn ready(&self) -> bool {
            self.0
        }
        fn activate(&mut self) -> Result<(), DataError> {
            self.0 = true;
            Ok(())
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            Ok(Answer::Later(Request::get("https://example.invalid/feed")))
        }
    }
    struct Feed(bool);
    impl DataSource for Feed {
        fn ready(&self) -> bool {
            self.0
        }
        fn activate(&mut self) -> Result<(), DataError> {
            self.0 = true;
            Ok(())
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(
            &mut self,
            _: &mut Store,
            src: &str,
            args: &[Value],
        ) -> Result<Answer, DataError> {
            match (src, args.first().and_then(Value::as_str)) {
                ("feed", Some("a")) => Ok(Answer::Now(Value::str("REAL"))),
                ("feed", Some("b")) => Ok(Answer::Later(Request::get("https://example.invalid/b"))),
                ("feed", Some("c")) => Ok(Answer::Now(Value::str("CHILD"))),
                ("feed", Some("same")) => Ok(Answer::Now(Value::str("OK"))),
                ("detailSrc", _) => Ok(Answer::Now(Value::str("DETAIL"))),
                _ => unreachable!("unexpected {src} {args:?}"),
            }
        }
    }
    struct Three(bool, usize);
    impl DataSource for Three {
        fn ready(&self) -> bool {
            self.0
        }
        fn activate(&mut self) -> Result<(), DataError> {
            self.0 = true;
            Ok(())
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            let n = self.1;
            self.1 += 1;
            if n == 0 {
                Err(DataError::Failed(
                    exact_runner::failure::FailureCode::Error,
                    "boom".into(),
                    String::new(),
                ))
            } else {
                Ok(Answer::Now(Value::str("C")))
            }
        }
    }
    const SRC: &str = r#"shape Page
  onLine: bool
component App
  resource p = exactPage() as shape Page
  resource a = feed("a") as shape string
  resource b = feed("b") as shape string
  view
    text (p.onLine ? "ONLINE" : "OFFLINE") + ":A=" + a + ",B=" + b + ",pending=" + (pending(b) ? "true" : "false")
"#;
    const FAIL_SRC: &str = r#"component App
  resource feedRow = feed("a") as shape string
  resource detail = detailSrc("d") when failed(feedRow) as shape string
  resource other = feed("b") when failed(feedRow) as shape string
  view
    text (failed(feedRow) ? (pending(detail) ? "DETAIL PENDING" : detail) : feedRow) + "|other=" + (failed(other) ? "FAILED" : (pending(other) ? "PENDING" : other))
"#;
    const FAMILY_SRC: &str = r#"component App
  state items = ["k1", "k2"]
  resource rows = feed("same") for x in items key=x as shape string
  view
    text "F=" + (failed(rows) ? "true" : "false") + ",P=" + (pending(rows) ? "true" : "false") + ",0=" + (match rows.at(0) { case some(v) => v, case none => "?" }) + ",1=" + (match rows.at(1) { case some(v) => v, case none => "?" })
"#;
    const FAMILY3_SRC: &str = r#"component App
  state items = ["k1", "k2", "k3"]
  resource rows = feed("same") for x in items key=x as shape string
  view
    text "F=" + (failed(rows) ? "true" : "false") + ",0=" + (match rows.at(0) { case some(v) => v, case none => "?" }) + ",1=" + (match rows.at(1) { case some(v) => v, case none => "?" }) + ",2=" + (match rows.at(2) { case some(v) => v, case none => "?" })
"#;
    const OWNED_PAGE_SRC: &str = r#"shape Page
  onLine: bool
component App
  resource p = exactPage() as shape Page
  view
    column
      text (p.onLine ? "ONLINE:" : "OFFLINE:")
      Child()
component Child
  resource c = feed("c") as shape string
  view
    text c
"#;
    let plan = contract::compile(SRC).unwrap();
    let fail_plan = contract::compile(FAIL_SRC).unwrap();
    let family_plan = contract::compile(FAMILY_SRC).unwrap();
    let family3_plan = contract::compile(FAMILY3_SRC).unwrap();
    let owned_page_plan = contract::compile(OWNED_PAGE_SRC).unwrap();
    let mod_base = contract::compile(
        "component App\n  resource status = deviceStatus() as shape string\n  resource detail = detailSrc(\"d\") when failed(status) as shape string\n  view\n    text (failed(status) ? detail : status)\n",
    )
    .unwrap();
    let mod_sid = exact_plan::SourcesId(
        mod_base
            .sources
            .iter()
            .position(|s| mod_base.str(s.name) == "deviceStatus")
            .unwrap() as u32,
    );
    let mut mb = exact_plan::builder::PlanBuilder::from_plan(mod_base);
    mb.module(
        mod_sid,
        ("ext", "@fixture/ext"),
        "deviceStatus",
        false,
        false,
        "never",
        "",
        r#"{"default":"OK"}"#,
    );
    let module_plan = mb.finish().unwrap();
    let fetch_plan = contract::compile(
        "component App\n  resource a = fetchFeed() as shape string\n  resource other = otherSrc() as shape string\n  view\n    text (failed(a) ? \"A=FAIL\" : (pending(a) ? \"A=PENDING\" : a)) + \"|\" + (failed(other) ? \"O=FAIL\" : other)\n",
    )
    .unwrap();
    struct FetchOrOther;
    impl DataSource for FetchOrOther {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(&mut self, _: &mut Store, src: &str, _: &[Value]) -> Result<Answer, DataError> {
            match src {
                "fetchFeed" => Ok(Answer::Later(Request::get("https://api.example/feed"))),
                "otherSrc" => Ok(Answer::Now(Value::str("OTHER"))),
                _ => unreachable!("{src}"),
            }
        }
    }
    let vp: exact_runner::Viewport = Default::default();

    // Simulated driven browser boots run in a clean subprocess with explicit fixture and digest.
    if let Ok(case) = std::env::var(CHILD) {
        exact_web::link(exact_web_capabilities::ALL);
        let cp = std::env::var(CP_ENV).unwrap();
        let digest = std::env::var(DIGEST_ENV).unwrap();
        let expected = std::env::var(EXPECT_ENV).unwrap();
        let (root, batch) = match case.as_str() {
            "answer-once-late" | "answer-once-ready" => {
                let (host, batch) = exact_web::Host::boot_checkpoint(
                    &plan.encode(),
                    LatePending(case == "answer-once-ready"),
                    &cp,
                    &digest,
                    Vec::new(),
                    None,
                    vp,
                    "/",
                )
                .unwrap();
                (host.document().unwrap().root, batch)
            }
            "ready-fail" | "late-fail" => {
                let (mut host, batch) = exact_web::Host::boot_checkpoint(
                    &fail_plan.encode(),
                    Feed(case == "ready-fail"),
                    &cp,
                    &digest,
                    Vec::new(),
                    None,
                    vp,
                    "/",
                )
                .unwrap();
                let root = host.document().unwrap().root;
                assert!(
                    batch.contains("{\"op\":\"adopt\",\"adopted\":true}"),
                    "{case} adopt: {batch}"
                );
                assert!(
                    root.contains(&expected),
                    "{case} expected `{expected}` in {root}"
                );
                if case == "late-fail" {
                    let want_hits = if expected.contains("FAILED") { 2 } else { 1 };
                    assert!(
                        host.runner()
                            .faults()
                            .spec()
                            .contains(&format!("feed\t{want_hits}\t0\t{want_hits}\t1\t")),
                        "{case} remaining faults: {}",
                        host.runner().faults().spec()
                    );
                    host.runner_mut().data().activate().unwrap();
                    host.runner_mut().data_ready().unwrap();
                    let after = host.document().unwrap().root;
                    assert!(
                        after.contains(&expected),
                        "{case} after data_ready expected `{expected}` in {after}"
                    );
                }
                return;
            }
            "owned-page" => {
                let (host, batch) = exact_web::Host::boot_checkpoint(
                    &owned_page_plan.encode(),
                    Feed(true),
                    &cp,
                    &digest,
                    Vec::new(),
                    None,
                    vp,
                    "/",
                )
                .unwrap();
                let root = host.document().unwrap().root;
                assert!(
                    root.contains("OFFLINE:") && root.contains("CHILD"),
                    "{case}: {root}"
                );
                (root, batch)
            }
            "family3-ready" | "family3-late" => {
                let (mut host, batch) = exact_web::Host::boot_checkpoint(
                    &family3_plan.encode(),
                    Three(case == "family3-ready", 0),
                    &cp,
                    &digest,
                    Vec::new(),
                    None,
                    vp,
                    "/",
                )
                .unwrap();
                let root = host.document().unwrap().root;
                assert!(
                    batch.contains("{\"op\":\"adopt\",\"adopted\":true}"),
                    "{case} adopt: {batch}"
                );
                assert!(
                    root.contains(&expected),
                    "{case} expected `{expected}` in {root}"
                );
                if case == "family3-late" {
                    host.runner_mut().data().activate().unwrap();
                    host.runner_mut().data_ready().unwrap();
                    let after = host.document().unwrap().root;
                    assert!(
                        after.contains("F=true,0=A,1=,2=C"),
                        "{case} after data_ready expected `F=true,0=A,1=,2=C` in {after}"
                    );
                }
                return;
            }
            "module-fail" => {
                let (host, batch) = exact_web::Host::boot_checkpoint(
                    &module_plan.encode(),
                    Feed(true),
                    &cp,
                    &digest,
                    Vec::new(),
                    None,
                    vp,
                    "/",
                )
                .unwrap();
                let root = host.document().unwrap().root;
                assert!(
                    host.runner()
                        .faults()
                        .spec()
                        .contains("deviceStatus\t1\t0\t1\t1\t"),
                    "module-fail faults: {}",
                    host.runner().faults().spec()
                );
                (root, batch)
            }
            "fetch-only" | "fetch-plus-source" => {
                let (host, batch) = exact_web::Host::boot_checkpoint(
                    &fetch_plan.encode(),
                    FetchOrOther,
                    &cp,
                    &digest,
                    Vec::new(),
                    None,
                    vp,
                    "/",
                )
                .unwrap();
                let root = host.document().unwrap().root;
                assert!(root.contains(&expected), "{case}: {root}");
                assert!(
                    batch.contains("https://api.example/feed")
                        && host.runner().pending().len() == 1,
                    "{case} should ask fetchFeed live: pending={:?} batch={batch}",
                    host.runner().pending()
                );
                let fspec = host.runner().faults().spec();
                if case == "fetch-only" {
                    assert!(fspec.is_empty(), "{case}: {fspec}");
                } else {
                    assert!(
                        fspec.contains("https://api.example/feed\t1\t1\t0\t1\t")
                            && fspec.contains("otherSrc\t1\t0\t1\t1\t"),
                        "{case}: {fspec}"
                    );
                }
                return;
            }
            other => panic!("unexpected child case: {other}"),
        };
        assert!(
            batch.contains("{\"op\":\"adopt\",\"adopted\":true}"),
            "{case} adopt: {batch}"
        );
        assert!(
            root.contains(&expected),
            "{case} expected `{expected}` in {root}"
        );
        return;
    }

    let driven_digest = |r: &crate::Rendered, sources: &[&str]| -> String {
        let carried = r
            .state
            .faults
            .as_deref()
            .and_then(|s| Faults::parse_source_only(s).ok());
        let affected: Vec<String> = r
            .state
            .answers
            .iter()
            .enumerate()
            .filter(|(_, (_, src, _, _))| {
                sources.contains(&src.as_str())
                    && !carried.as_ref().is_some_and(|f| f.has_source_rule(src))
            })
            .map(|(k, _)| k.to_string())
            .collect();
        format!("{} driven:{}", r.digest, affected.join(","))
    };
    let assert_client_adopts = |case: &str,
                                r: &crate::Rendered,
                                spec: &str,
                                digest: &str,
                                expected: &str| {
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        for (k, _) in std::env::vars_os() {
            if k.to_string_lossy().starts_with("EXACT_AGENT") {
                cmd.env_remove(&k);
            }
        }
        cmd.args([
                "--exact",
                "serve::tests::faults_tests::render_faults_isolate_boots_refuse_hold_source_and_adopt_checkpoint",
            ])
            .env(CHILD, case)
            .env(CP_ENV, &r.checkpoint)
            .env(DIGEST_ENV, digest)
            .env(EXPECT_ENV, expected)
            .env("EXACT_AGENT", "1")
            .env("EXACT_AGENT_FAIL_FETCH", spec);
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "{case} child failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    };

    let s = Site {
        name: "T",
        origin: None,
        base: "/",
    };
    let dl = crate::DEADLINE;
    let (pk, d) = (Projection::Kernel, Default::default());
    let try_run = |ready, i, f: Option<&Faults>| {
        render(
            &plan,
            &|| LatePending(ready),
            vp,
            "/",
            &s,
            dl,
            i,
            pk,
            0.0,
            &d,
            f,
            None,
        )
    };

    // Direct renders refuse any `holdSource` table, armed or not.
    for armed in [1, 0] {
        let hold = Faults::parse(&format!(
            "feed\t-\t-\t0\t{armed}\t{{\"holdSource\":true}}\t0"
        ))
        .unwrap();
        let err = try_run(false, Ids::Runtime, Some(&hold)).err().unwrap();
        assert_eq!(
            err, "hold source is unavailable in a render",
            "armed={armed}"
        );
    }

    // Exhausted `times 1` answers do not reapply during checkpoint boot, and driven clients adopt.
    let once_spec = "feed\t1\t1\t0\t1\t{\"source\":true,\"answer\":\"ONCE\"}\t0";
    let once_fault = Faults::parse(once_spec).unwrap();
    for ready in [false, true] {
        let case = if ready {
            "answer-once-ready"
        } else {
            "answer-once-late"
        };
        for ids in [Ids::Any, Ids::Runtime] {
            let r = try_run(ready, ids, Some(&once_fault)).unwrap();
            let h = &r.document.root;
            assert!(
                r.state.pending == ["b"] && h.contains("ONLINE:A=ONCE,B=,pending=true"),
                "{case} {ids:?}: pending={:?} {h}",
                r.state.pending
            );
            if ids == Ids::Runtime {
                let driven = driven_digest(&r, &["feed"]);
                assert!(driven.ends_with(" driven:"), "{case}: {driven}");
                assert_client_adopts(
                    case,
                    &r,
                    once_spec,
                    &driven,
                    "ONLINE:A=ONCE,B=,pending=true",
                );
            }
        }
    }

    // Render fault isolation preserves caller launch facts (`Launch.page`) on both boots.
    let mut launch = Launch::NONE;
    launch.page = Some(PageFacts::new(|_| Page {
        on_line: false,
        ..Default::default()
    }));
    for ids in [Ids::Any, Ids::Runtime] {
        let r = launching_with(launch.clone(), || try_run(false, ids, None).unwrap());
        let h = &r.document.root;
        assert!(h.contains("OFFLINE:A=,B=,pending=true"), "{ids:?}: {h}");
    }

    // `fail source feed times 1` (and `times 2`) affects ready and late-ready sources alike,
    // preserves settled failures and remaining counts through projection, and driven ready boots adopt.
    let fail_spec = "feed\t1\t1\t0\t1\t{\"source\":true}\t0";
    let fail_once = Faults::parse(fail_spec).unwrap();
    for ready in [true, false] {
        for ids in [Ids::Any, Ids::Runtime] {
            let r = render(
                &fail_plan,
                &|| Feed(ready),
                vp,
                "/",
                &s,
                dl,
                ids,
                pk,
                0.0,
                &d,
                Some(&fail_once),
                None,
            )
            .unwrap();
            assert!(
                r.document.root.contains("DETAIL|other=PENDING"),
                "ready={ready} {ids:?}: {}",
                r.document.root
            );
            if ids == Ids::Runtime {
                let case = if ready { "ready-fail" } else { "late-fail" };
                let driven = driven_digest(&r, &["feed"]);
                assert_client_adopts(case, &r, fail_spec, &driven, "DETAIL|other=PENDING");
                let driven0 = format!("{} driven:0", r.digest);
                assert_client_adopts(case, &r, fail_spec, &driven0, "DETAIL|other=PENDING");
            }
        }
    }
    let fail2_spec = "feed\t2\t2\t0\t1\t{\"source\":true}\t0";
    let fail_twice = Faults::parse(fail2_spec).unwrap();
    for ready in [true, false] {
        for ids in [Ids::Any, Ids::Runtime] {
            let r = render(
                &fail_plan,
                &|| Feed(ready),
                vp,
                "/",
                &s,
                dl,
                ids,
                pk,
                0.0,
                &d,
                Some(&fail_twice),
                None,
            )
            .unwrap();
            assert!(
                r.document.root.contains("DETAIL|other=FAILED"),
                "times2 ready={ready} {ids:?}: {}",
                r.document.root
            );
            if ids == Ids::Runtime {
                let case = if ready { "ready-fail" } else { "late-fail" };
                let driven = driven_digest(&r, &["feed"]);
                assert_client_adopts(case, &r, fail2_spec, &driven, "DETAIL|other=FAILED");
            }
        }
    }

    // Two keyed family members with identical arguments keep their settled failure/answer split
    // across checkpoint projection for both `Now` and `Later` answers.
    for ids in [Ids::Any, Ids::Runtime] {
        let now = render(
            &family_plan,
            &|| Feed(true),
            vp,
            "/",
            &s,
            dl,
            ids,
            pk,
            0.0,
            &d,
            Some(&fail_once),
            None,
        )
        .unwrap();
        assert!(
            now.document.root.contains("F=true,P=false,0=,1=OK"),
            "family now {ids:?}: {}",
            now.document.root
        );
        let later = render(
            &family_plan,
            &|| LatePending(true),
            vp,
            "/",
            &s,
            dl,
            ids,
            pk,
            0.0,
            &d,
            Some(&fail_once),
            None,
        )
        .unwrap();
        assert!(
            later.document.root.contains("F=true,P=true,0=,1="),
            "family later {ids:?}: {}",
            later.document.root
        );
    }

    // Three keyed family members (`A`, failure, `C`) calling `feed("same")` keep all three by key.
    let ans_a_spec = "feed\t1\t1\t0\t1\t{\"source\":true,\"answer\":\"A\"}\t0";
    let ans_a = Faults::parse(ans_a_spec).unwrap();
    for ready in [true, false] {
        for ids in [Ids::Any, Ids::Runtime] {
            let r = render(
                &family3_plan,
                &|| Three(ready, 0),
                vp,
                "/",
                &s,
                dl,
                ids,
                pk,
                0.0,
                &d,
                Some(&ans_a),
                None,
            )
            .unwrap();
            let want = if !ready && ids == Ids::Runtime {
                "F=false,0=A,1=,2=C"
            } else {
                "F=true,0=A,1=,2=C"
            };
            assert!(
                r.document.root.contains(want),
                "family3 ready={ready} {ids:?}: {}",
                r.document.root
            );
            if ids == Ids::Runtime {
                let case = if ready {
                    "family3-ready"
                } else {
                    "family3-late"
                };
                let driven = driven_digest(&r, &["feed"]);
                assert_client_adopts(case, &r, ans_a_spec, &driven, want);
            }
        }
    }

    // Scripted `exactPage()` stays reused across secondary settlements (`boot_owned`, `build_every_tab`).
    let page_spec = "exactPage\t2\t2\t0\t1\t{\"source\":true,\"answer\":{\"onLine\":false}}\t0";
    let page_fault = Faults::parse(page_spec).unwrap();
    for ids in [Ids::Any, Ids::Runtime] {
        let r = render(
            &owned_page_plan,
            &|| Feed(true),
            vp,
            "/",
            &s,
            dl,
            ids,
            pk,
            0.0,
            &d,
            Some(&page_fault),
            None,
        )
        .unwrap();
        assert!(
            r.document.root.contains("OFFLINE:") && r.document.root.contains("CHILD"),
            "owned page {ids:?}: {}",
            r.document.root
        );
        if ids == Ids::Runtime {
            let driven = driven_digest(&r, &["exactPage"]);
            assert_client_adopts("owned-page", &r, page_spec, &driven, "OFFLINE:");
        }
    }

    // Non-driven client boots strip checkpoint fault fields, and production checkpoints omit them.
    let fail_rendered = render(
        &fail_plan,
        &|| Feed(false),
        vp,
        "/",
        &s,
        dl,
        Ids::Runtime,
        pk,
        0.0,
        &d,
        Some(&fail_once),
        None,
    )
    .unwrap();
    assert!(
        fail_rendered.checkpoint.contains("\"faults\"")
            && fail_rendered.checkpoint.contains("\"faultRows\"")
    );
    exact_web::link(exact_web_capabilities::ALL);
    let (plain_host, _) = exact_runner::time::with_launch_faults(Some(String::new()), || {
        exact_web::Host::boot_checkpoint(
            &fail_plan.encode(),
            Feed(false),
            &fail_rendered.checkpoint,
            &fail_rendered.digest,
            Vec::new(),
            None,
            vp,
            "/",
        )
        .unwrap()
    });
    assert!(plain_host.runner().faults().is_empty());
    assert!(plain_host.document().unwrap().root.contains("|other="));
    let prod = exact_runner::delivery::Delivery {
        production: true,
        ..Default::default()
    };
    let prod_rendered = render(
        &fail_plan,
        &|| Feed(false),
        vp,
        "/",
        &s,
        dl,
        Ids::Runtime,
        pk,
        0.0,
        &prod,
        Some(&fail_once),
        None,
    )
    .unwrap();
    for key in ["\"faults\"", "\"memberKeys\"", "\"faultRows\""] {
        assert!(
            !prod_rendered.checkpoint.contains(key),
            "production leaked {key}: {}",
            prod_rendered.checkpoint
        );
    }
    // Module source failed by `fail source deviceStatus times 1` stays failed on `Ids::Runtime` & driven boot.
    let mod_spec = "deviceStatus\t1\t1\t0\t1\t{\"source\":true}\t0";
    let mod_fault = Faults::parse(mod_spec).unwrap();
    for ids in [Ids::Any, Ids::Runtime] {
        let r = render(
            &module_plan,
            &|| Feed(true),
            vp,
            "/",
            &s,
            dl,
            ids,
            pk,
            0.0,
            &d,
            Some(&mod_fault),
            None,
        )
        .unwrap();
        assert!(
            r.document.root.contains("DETAIL") && !r.document.root.contains("OK"),
            "module {ids:?}: {}",
            r.document.root
        );
        if ids == Ids::Runtime {
            let driven = driven_digest(&r, &["deviceStatus"]);
            assert_client_adopts("module-fail", &r, mod_spec, &driven, "DETAIL");
        }
    }

    // `fail fetch ... times 1` emits no Fetch rule in `checkpoint.faults` and never freezes `a` in `faultRows`.
    let fetch_only_spec = "https://api.example/feed\t1\t1\t0\t1\t\t0";
    let fetch_only = Faults::parse(fetch_only_spec).unwrap();
    let r_fo = render(
        &fetch_plan,
        &|| FetchOrOther,
        vp,
        "/",
        &s,
        dl,
        Ids::Runtime,
        pk,
        0.0,
        &d,
        Some(&fetch_only),
        None,
    )
    .unwrap();
    assert!(
        !r_fo.checkpoint.contains("\"faults\"") && !r_fo.checkpoint.contains("\"faultRows\""),
        "fetch-only leaked faults: {}",
        r_fo.checkpoint
    );
    assert_client_adopts(
        "fetch-only",
        &r_fo,
        "",
        &format!("{} driven:", r_fo.digest),
        "A=PENDING|OTHER",
    );
    let mixed_spec =
        "https://api.example/feed\t1\t1\t0\t1\t\t0\notherSrc\t1\t1\t0\t1\t{\"source\":true}\t0";
    let mixed = Faults::parse(mixed_spec).unwrap();
    let r_mx = render(
        &fetch_plan,
        &|| FetchOrOther,
        vp,
        "/",
        &s,
        dl,
        Ids::Runtime,
        pk,
        0.0,
        &d,
        Some(&mixed),
        None,
    )
    .unwrap();
    let parsed_mx = exact_web::document::read_checkpoint(&r_mx.checkpoint).unwrap();
    assert!(
        !parsed_mx
            .faults
            .as_deref()
            .unwrap()
            .contains("https://api.example/feed")
            && parsed_mx.fault_rows.len() == 1
            && parsed_mx.fault_rows[0].answer.0 == "other",
        "mixed checkpoint: {parsed_mx:?}"
    );
    assert_client_adopts(
        "fetch-plus-source",
        &r_mx,
        mixed_spec,
        &format!("{} driven:", r_mx.digest),
        "A=PENDING|O=FAIL",
    );

    for bad in [
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faults":"bad\t0"}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faults":"https://api.example/feed\t1\t1\t0\t1\t\t0"}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faults":"feed\t-\t-\t0\t1\t{\"holdSource\":true}\t0"}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"memberKeys":[[0,"k"]]}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faultRows":[[["a","feed",[],"x"],null,true,false,false,false,["bad"],false,false]]}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faultRows":[[["a","feed",[],"x"],null,true,false,false,false,[[],"error","m",""],false,false]]}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faultRows":[[["a","feed",[],"x"],null,true,false,false,false,[[],"offline","m","overrun",true],false,false]]}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faultRows":[[["a","feed",[],"x"],null,true,false,false,false,[[],"error","m","other",true],false,false]]}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faultRows":[[["a","feed",[],"x"],null,false,false,true,false,null,false,true]]}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faultRows":[[["a","feed",[],"x"],null,false,true,true,true,null,false,true]]}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faultRows":[[["a","feed",[],"x"],null,true,false,false,false,null,false,true]]}"#,
        r#"{"location":"/","time":0,"logic":null,"answers":[],"pending":[],"faultRows":[[["a","feed",[],"x"],null,false,false,false,false,null,false,false]]}"#,
    ] {
        assert!(exact_web::document::read_checkpoint(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_projection_boot_asks_no_fault_row_again() {
    use exact_kernel::Kernel;
    use exact_plan::Value;
    use exact_runner::{Answer, DataError, DataSource, Request, ResourceChange, Runner, Store};
    /// `feed` waits (`true`, the render's) or answers at once.
    struct Feed(bool);
    impl DataSource for Feed {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            assert!(self.0, "projection boot must not ask feed again");
            Ok(Answer::Later(Request::get("https://example.invalid/feed")))
        }
    }
    exact_web::link(exact_web_capabilities::ALL);
    let plan = contract::compile(
        "component App\n  resource a = feed() as shape string\n  view\n    text `${pending(a) ? \"Pending\" : \"Settled\"}|${current(a) ? \"C\" : \"I\"}|${a}`\n",
    )
    .unwrap();
    let once = "feed\t1\t1\t0\t1\t{\"source\":true,\"answer\":\"FIXTURE\"}\t0";
    let mut runner = exact_runner::time::with_launch_faults(Some(once.into()), || {
        let (kernel, at) = (Kernel::with_monospace_on_demand(), Default::default());
        let data = crate::Anonymous::new(Feed(true));
        Runner::boot_at(plan.clone(), data, kernel, at, "/", 0., Default::default()).unwrap()
    });
    // The fixture's value stands while its refresh waits at the deadline.
    runner.changed(ResourceChange::Source("feed")).unwrap();
    assert_eq!(runner.pending().len(), 1);
    let checkpoint = exact_web::document::checkpoint(&runner, "/");
    let page = crate::Settling {
        runner,
        ctx: crate::render_ctx(None, "/", None),
        settled: crate::Settled::Deadline,
        checkpoint,
        clocked: false,
        failed: Vec::new(),
    };
    let site = Site {
        name: "T",
        origin: None,
        base: "/",
    };
    let (program, at, delivery) = (plan.into(), Default::default(), Default::default());
    let fresh = || Feed(false);
    let r = crate::written(
        &program,
        &fresh,
        page,
        None,
        at,
        "/",
        &site,
        Ids::Any,
        &delivery,
        None,
    );
    let r = r.unwrap();
    assert!(r.state.fault_rows[0].again, "{:?}", r.state);
    assert!(
        r.document.root.contains("Pending|C|FIXTURE"),
        "{}",
        r.document.root
    );

    // Projection also keeps pending and non-current state when `asked` differs from `answer.2`.
    let plan2 = contract::compile(
        "source argSrc() as shape string\n  url \"https://example.invalid/arg\"\ncomponent App\n  resource q = argSrc() as shape string\n  resource a = feed(q) as shape string\n  view\n    text `${pending(a) ? \"Pending\" : \"Settled\"}|${current(a) ? \"C\" : \"I\"}|${a}`\n",
    )
    .unwrap();
    let mut r2 = exact_runner::time::with_launch_faults(Some(once.into()), || {
        let (kernel, at) = (Kernel::with_monospace_on_demand(), Default::default());
        let data = crate::Anonymous::new(Feed(true));
        Runner::boot_at(plan2.clone(), data, kernel, at, "/", 0., Default::default()).unwrap()
    });
    let reqs = r2.take_requests();
    assert_eq!(reqs.len(), 1);
    r2.fulfill(
        reqs[0].ticket,
        exact_runner::Outcome::Response(exact_runner::Response {
            status: 200,
            headers: vec![],
            body: b"\"v2\"".to_vec(),
        }),
    )
    .unwrap();
    assert_eq!(r2.pending().len(), 1);
    let cp2 = exact_web::document::checkpoint(&r2, "/");
    let page2 = crate::Settling {
        runner: r2,
        ctx: crate::render_ctx(None, "/", None),
        settled: crate::Settled::Deadline,
        checkpoint: cp2,
        clocked: false,
        failed: Vec::new(),
    };
    let program2: exact_runner::Program = plan2.into();
    let proj2 = crate::written(
        &program2,
        &fresh,
        page2,
        None,
        at,
        "/",
        &site,
        Ids::Any,
        &delivery,
        None,
    )
    .unwrap();
    assert!(proj2.state.fault_rows[0].asked == Some(vec![Value::str("v2")]));
    assert!(
        proj2.document.root.contains("Pending|I|FIXTURE"),
        "{}",
        proj2.document.root
    );
}

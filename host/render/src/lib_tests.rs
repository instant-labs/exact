use super::*;

#[cfg(test)]
mod realm_tests {
    use super::*;
    use exact_runner::{Answer, DataError, Store};
    use std::sync::atomic::AtomicUsize;

    thread_local! {
        /// The sources this thread made.
        static MADE_SOURCES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// What this thread's sources were asked, in order, each by its number: `bind`, and `load` at its first
        /// `activate`.
        static ASKED: std::cell::RefCell<Vec<(usize, &'static str)>> = const { std::cell::RefCell::new(Vec::new()) };
        /// The app this thread's sources say they are.
        static APP: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") };
    }

    /// A source that names itself: its number, in the order made, and whether it has loaded.
    struct Counted(usize, bool);

    fn counted() -> Counted {
        Counted(MADE_SOURCES.replace(MADE_SOURCES.get() + 1), false)
    }

    fn asked() -> Vec<(usize, &'static str)> {
        ASKED.with(|asked| std::mem::take(&mut *asked.borrow_mut()))
    }

    impl DataSource for Counted {
        fn app_id(&self) -> &str {
            APP.get()
        }
        fn bind(&mut self, _: &Plan) {
            ASKED.with(|asked| asked.borrow_mut().push((self.0, "bind")));
        }
        fn activate(&mut self) -> Result<(), DataError> {
            if !std::mem::replace(&mut self.1, true) {
                ASKED.with(|asked| asked.borrow_mut().push((self.0, "load")));
            }
            Ok(())
        }
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            let n = format!("source-{}", self.0);
            match source {
                "post" | "emptyPost" => Ok(Answer::Now(Value::record(vec![
                    Value::str(&n),
                    Value::str(&n),
                ]))),
                "comments" => Ok(Answer::Now(Value::list(vec![]))),
                other => Err(DataError::UnknownSource(other.into())),
            }
        }
    }

    use exact_plan::Value;

    fn placeholder() -> Plan {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../contract/corpus/placeholder.contract"),
        )
        .unwrap();
        contract::compile(&src).unwrap()
    }

    const SITE: Site = Site {
        name: "Blog",
        origin: None,
        base: "/",
    };

    /// D10: a realm made ahead serves the next render, and only that one. It is bound to the plan before it
    /// loads, as a render's own is, and its render's boot binds it to that plan again. Each render's second
    /// source is the one its document boots from the checkpoint.
    #[test]
    fn a_realm_made_ahead_serves_one_render() {
        let plan = placeholder();
        let render = || {
            render(
                &plan,
                counted,
                Default::default(),
                "/post/7",
                &SITE,
                DEADLINE,
            )
            .unwrap()
            .document
            .root
        };
        make_realm(counted, &plan);
        let made = MADE_SOURCES.get() - 1;
        assert_eq!(asked(), [(made, "bind"), (made, "load")]);
        let first = render();
        assert!(first.contains(&format!(">source-{made}<")), "{first}");
        assert_eq!(asked(), [(made, "bind"), (made + 1, "bind")]);
        let second = render();
        assert!(!second.contains(&format!(">source-{made}<")), "{second}");
        assert_eq!(
            asked(),
            [(made + 2, "bind"), (made + 2, "load"), (made + 3, "bind")]
        );
        assert!(MADE.with(|m| m.borrow().is_none()));
        retire_renders();
        assert!(RETIRED.with(|r| r.borrow().is_empty()));
    }

    /// The identity gate comes first (LLP 1023 D5): no realm is made ahead for a plan that names another
    /// app, so its source is neither bound nor loaded, and the render refuses it at boot.
    #[test]
    fn no_realm_is_made_ahead_for_another_apps_plan() {
        let mut plan = placeholder();
        plan.app_id = "com.example.blog".into();
        APP.set("com.example.shop");
        make_realm(counted, &plan);
        assert!(MADE.with(|m| m.borrow().is_none()));
        let refused = render(
            &plan,
            counted,
            Default::default(),
            "/post/7",
            &SITE,
            DEADLINE,
        )
        .err()
        .expect("boot refuses another app's plan");
        assert!(refused.contains("AppMismatch"), "{refused}");
        assert_eq!(asked(), []);
        retire_renders();
    }

    static NUMBERED_SOURCES: AtomicUsize = AtomicUsize::new(0);

    /// A source that answers with its number, in the order made.
    struct Numbered(usize);

    fn numbered() -> Numbered {
        Numbered(NUMBERED_SOURCES.fetch_add(1, Ordering::SeqCst))
    }

    impl DataSource for Numbered {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::str(&format!("source-{}", self.0))))
        }
    }

    /// A realm made on a worker is its bake's: another bake's render on the
    /// same thread leaves it, and its own bake's next render takes it.
    #[test]
    fn a_realm_made_for_one_bake_serves_no_other() {
        let plan = contract::compile(
            "component App\n  resource row = row() as shape string\n  view\n    text row\n",
        )
        .unwrap();
        let site = Site::default();
        let render = || {
            render(&plan, numbered, Default::default(), "/", &site, DEADLINE)
                .unwrap()
                .document
                .root
        };
        with_bake("a", None, || make_realm(numbered, &plan));
        let made = format!(">source-{}<", NUMBERED_SOURCES.load(Ordering::SeqCst) - 1);
        let other = with_bake("b", None, render);
        assert!(!other.contains(&made), "{other}");
        assert!(
            MADE.with(|m| m.borrow().is_some()),
            "b's render left a's realm"
        );
        let own = with_bake("a", None, render);
        assert!(own.contains(&made), "{own}");
        assert!(MADE.with(|m| m.borrow().is_none()));
        retire_renders();
    }

    /// A bake's scope ends with what it wraps, one that panics too, and a
    /// scope inside another gives the outer one back.
    #[test]
    fn a_bake_scope_ends_with_its_render() {
        let files = |name: &str| Some(std::path::PathBuf::from(name));
        let inner = with_bake("a", files("/a/assets"), || {
            let inner = with_bake("b", files("/b/assets"), bake_scope);
            assert_eq!(bake_scope(), ("a".to_owned(), files("/a/assets")));
            inner
        });
        assert_eq!(inner, ("b".to_owned(), files("/b/assets")));
        let panicked = std::panic::catch_unwind(|| {
            with_bake("c", files("/c/assets"), || panic!("a render panics"))
        });
        assert!(panicked.is_err());
        assert_eq!(current_bake(), "");
        // The thread's own, not the process's, which another test may set.
        assert_eq!(executor::swap_assets(None), None);
    }

    #[test]
    fn a_worker_keeps_a_bounded_pool_and_drops_its_oldest() {
        let mut pool = Vec::new();
        for n in 0..KEPT_PER_WORKER + 2 {
            keep(&mut pool, n);
        }
        assert_eq!(pool.len(), KEPT_PER_WORKER);
        assert_eq!(
            (pool[0], pool[KEPT_PER_WORKER - 1]),
            (2, KEPT_PER_WORKER + 1)
        );
    }
}

#[cfg(test)]
mod fence_tests {
    use super::*;
    use exact_plan::Value;
    use exact_runner::{Answer, DataError, Dispatch, FailureKind, Outcome, Request, Store};
    use std::sync::atomic::AtomicUsize;
    /// The host work these tests hand out (LLP 1047.001 D12).
    struct TestWork;
    impl exact_runner::HostWork for TestWork {}

    static GOOD: AtomicUsize = AtomicUsize::new(0);

    /// `bad` asks for a continuation with an independent-HTTP opt-in, which
    /// the executor refuses; `good` for one it runs.
    struct Fenced;
    impl DataSource for Fenced {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            Ok(Answer::Later(match source {
                "bad" => Request::continuation::<TestWork>(1).independent_http(4096),
                _ => Request::continuation::<TestWork>(2),
            }))
        }
        fn continuation(&mut self, _: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
            Some(Box::new(|| Outcome::Storage(vec![])))
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            GOOD.fetch_add(1, Ordering::SeqCst);
            Ok(Answer::Now(Value::Number(1.)))
        }
    }

    static BURST: AtomicUsize = AtomicUsize::new(0);

    /// Each `rN` asks for work it runs at once.
    struct Burst;
    impl DataSource for Burst {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            let n: u64 = source[1..].parse().unwrap();
            Ok(Answer::Later(Request::continuation::<TestWork>(n + 1)))
        }
        fn continuation(&mut self, _: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
            Some(Box::new(|| Outcome::Storage(vec![])))
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            BURST.fetch_add(1, Ordering::SeqCst);
            Ok(Answer::Now(Value::Number(1.)))
        }
    }

    /// Eighteen asks with room for sixteen: the seventeenth is refused (the
    /// render is busy) and the eighteenth, held behind it, runs once a
    /// completion has made room, not refused at once against the full lane
    /// (Astra, round 2).
    #[test]
    fn a_burst_past_the_limit_refuses_one_and_runs_the_rest() {
        let mut src = String::from("component App\n");
        for n in 0..18 {
            src.push_str(&format!("  resource r{n} = r{n}() as shape number\n"));
        }
        src.push_str("  view\n    text \"x\"\n");
        let plan = contract::compile(&src).unwrap();
        let site = Site {
            name: "Burst",
            origin: None,
            base: "/",
        };
        let rendered = render(&plan, || Burst, Default::default(), "/", &site, DEADLINE).unwrap();
        assert_eq!(BURST.load(Ordering::SeqCst), 17, "all but the seventeenth");
        assert_eq!(rendered.settled, Settled::Busy);
    }

    static AGAINS: AtomicUsize = AtomicUsize::new(0);

    /// Each `rN` waits on shared work: every continuation is a re-ask
    /// (`Dispatch::Again`). `forever` never stops waiting.
    struct Waiting;
    impl DataSource for Waiting {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            let n: u64 = source[1..].parse().unwrap_or(0);
            Ok(Answer::Later(Request::continuation::<TestWork>(n + 1)))
        }
        fn dispatch(&mut self, _: u64, _: &Store) -> Dispatch {
            Dispatch::Again
        }
        fn parse(
            &mut self,
            _: &mut Store,
            source: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            if source == "forever" {
                return Ok(Answer::Later(Request::continuation::<TestWork>(9999)));
            }
            AGAINS.fetch_add(1, Ordering::SeqCst);
            Ok(Answer::Now(Value::Number(1.)))
        }
    }

    /// 150 waiting answers, past the re-ask markers' window of 128: each is
    /// settled with no work and the render completes, not busy (LLP 1041
    /// §8.4, amended 2026-10-09). An answer that never stops waiting keeps
    /// the render open until its deadline: a pending re-ask is not complete.
    #[test]
    fn re_asks_complete_a_render_and_one_still_waiting_meets_the_deadline() {
        let mut src = String::from("component App\n");
        for n in 0..150 {
            src.push_str(&format!("  resource r{n} = r{n}() as shape number\n"));
        }
        src.push_str("  view\n    text \"x\"\n");
        let plan = contract::compile(&src).unwrap();
        let site = Site {
            name: "Waiting",
            origin: None,
            base: "/",
        };
        let rendered = render(&plan, || Waiting, Default::default(), "/", &site, DEADLINE).unwrap();
        assert_eq!(AGAINS.load(Ordering::SeqCst), 150);
        assert_eq!(rendered.settled, Settled::Complete);
        let plan = contract::compile(
            "component App\n  resource f = forever() as shape number\n  view\n    text \"x\"\n",
        )
        .unwrap();
        let short = Duration::from_millis(300);
        let rendered = render(&plan, || Waiting, Default::default(), "/", &site, short).unwrap();
        assert_eq!(rendered.settled, Settled::Deadline);
    }

    const ENDINGS: [&str; 5] = ["down", "busy", "up", "missing", "gone"];

    /// Each source's request ends as its name says: a server's 503, 429 or
    /// 200, a 404, or a connection that failed.
    struct Ending;
    impl DataSource for Ending {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            _: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            let token = ENDINGS.iter().position(|name| *name == source).unwrap() as u64;
            Ok(Answer::Later(Request::continuation::<TestWork>(token)))
        }
        fn continuation(&mut self, token: u64) -> Option<Box<dyn FnOnce() -> Outcome + Send>> {
            let status = [503, 429, 200, 404, 0][token as usize];
            Some(Box::new(move || match status {
                0 => Outcome::Failed {
                    kind: FailureKind::Network,
                    message: "connection refused".into(),
                },
                status => Outcome::Response(exact_runner::Response {
                    status,
                    headers: Vec::new(),
                    body: Vec::new(),
                }),
            }))
        }
        // Every ending is shaped as data, as the site's sources shape theirs.
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            Ok(Answer::Now(Value::Number(1.)))
        }
    }

    /// A render names the resources whose requests failed, though their
    /// source shaped each failure as an answer: a 5xx, a 429 and a failed
    /// connection, never a 200 or a 404. A render with none names none.
    #[test]
    fn a_render_names_the_resources_whose_requests_failed() {
        let plan_of = |names: &[&str]| {
            let resources: String = names
                .iter()
                .map(|name| format!("  resource {name} = {name}() as shape number\n"))
                .collect();
            contract::compile(&format!(
                "component App\n{resources}  view\n    text \"x\"\n"
            ))
            .unwrap()
        };
        let site = Site {
            name: "Ending",
            origin: None,
            base: "/",
        };
        let rendered = render(
            &plan_of(&ENDINGS),
            || Ending,
            Default::default(),
            "/",
            &site,
            DEADLINE,
        )
        .unwrap();
        assert_eq!(rendered.settled, Settled::Complete);
        let mut failed = rendered.failed.clone();
        failed.sort();
        assert_eq!(failed, ["busy", "down", "gone"]);
        let rendered = render(
            &plan_of(&["up", "missing"]),
            || Ending,
            Default::default(),
            "/",
            &site,
            DEADLINE,
        )
        .unwrap();
        assert_eq!(rendered.status(false), 200);
        assert!(rendered.failed.is_empty(), "{:?}", rendered.failed);
    }

    /// The differential check says a page's status and names its failed
    /// resources, as a render does: two renders alike in drawing a missing
    /// page or the failures are not the page.
    #[test]
    fn a_compared_page_says_its_status_and_the_resources_whose_requests_failed() {
        let plan_of = |names: &[&str]| {
            let resources: String = names
                .iter()
                .map(|name| format!("  resource {name} = {name}() as shape number\n"))
                .collect();
            contract::compile(&format!(
                "component App\n{resources}  view\n    text \"x\"\n"
            ))
            .unwrap()
        };
        let compare = |names: &[&str], notfound| {
            let plan = plan_of(names);
            compare::location(
                &plan,
                &|| Ending,
                Default::default(),
                "/",
                notfound,
                &Site::default(),
                DEADLINE,
                None,
                &Default::default(),
                None,
            )
        };
        assert_eq!(
            compare(&ENDINGS, false),
            r#","same":true,"status":200,"settled":true,"failed":["busy","down","gone"]"#
        );
        assert_eq!(
            compare(&["up", "missing"], false),
            r#","same":true,"status":200,"settled":true,"failed":[]"#
        );
        assert_eq!(
            compare(&["up"], true),
            r#","same":true,"status":404,"settled":true,"failed":[]"#
        );
    }

    /// A refusal with nothing in flight before it fences the next request:
    /// the hand-out lifts the fence again, so the next one runs at once
    /// rather than at the deadline (review of the held ordered lane).
    #[test]
    fn a_request_fenced_with_nothing_in_flight_runs_without_waiting_for_the_deadline() {
        let plan = contract::compile(
            "component App\n  resource bad = bad() as shape number\n  resource good = good() as shape number\n  view\n    text \"x\"\n",
        )
        .unwrap();
        let site = Site {
            name: "Fenced",
            origin: None,
            base: "/",
        };
        let started = Instant::now();
        let rendered = render(&plan, || Fenced, Default::default(), "/", &site, DEADLINE).unwrap();
        assert!(started.elapsed() < DEADLINE / 2, "{:?}", started.elapsed());
        assert_eq!(GOOD.load(Ordering::SeqCst), 1, "good was answered");
        assert_eq!(rendered.settled, Settled::Busy);
    }

    /// A relative fetch uses the same base as the page, including in a pre-made realm.
    #[test]
    fn render_passes_page_base_to_fresh_and_premade_realms() {
        #[derive(Default)]
        struct UrlEcho(Option<String>);
        impl DataSource for UrlEcho {
            fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
                let base = url::Url::parse(self.0.as_deref().expect("page base")).unwrap();
                Ok(Value::str(base.join("data.json").unwrap().as_str()))
            }
            fn render_web(&mut self, render: Option<Arc<exact_runner::RenderWeb>>) {
                self.0 = render.and_then(|r| r.url.clone());
            }
        }
        assert_eq!(
            render_ctx(Some("https://site.test"), "//evil.test/x", None)
                .url
                .as_deref(),
            Some("https://site.test//evil.test/x")
        );
        let plan = contract::compile(
            "component App\n  resource o = o() as shape string\n  view\n    text o\n",
        )
        .unwrap();
        let site = Site {
            name: "Origin",
            origin: Some("https://site.test"),
            base: "/",
        };
        for (shell, expected) in [
            (Some(r#"<base href="/">"#), "/data.json"),
            (Some(r#"<base href="/release/">"#), "/release/data.json"),
            (Some("<base href='/release/'>"), "/release/data.json"),
            (Some("<base href='/guides&#47;'>"), "/guides/data.json"),
            (
                Some("<base href='/guides&sol;release&#x2f'>"),
                "/guides/release/data.json",
            ),
            (
                Some("<!-- <base href='/ignored/'> --><title><base href='/ignored/'></title><template><base href='/ignored/'></template><base target='_blank'><BASE data-x='>' HREF = ../release/><base href=/ignored/>"),
                "/release/data.json",
            ),
            (None, "/guides/data.json"),
        ] {
            make_realm(UrlEcho::default, &plan);
            let rendered = render_with_faults_at(
                &plan,
                &UrlEcho::default,
                Default::default(),
                "/guides/one?tab=2#top",
                &site,
                DEADLINE,
                Ids::Runtime,
                Projection::Kernel,
                0.0,
                &Default::default(),
                None,
                None,
                shell,
            )
            .unwrap();
            assert!(
                rendered
                    .document
                    .root
                    .contains(&format!(">https://site.test{expected}<")),
                "{}",
                rendered.document.root
            );
        }
        assert!(MADE.with(|m| m.borrow().is_none()));
    }
}

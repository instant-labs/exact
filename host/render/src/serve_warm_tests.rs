use super::*;

fn serve(dist: &Path, pages_only: bool) -> Serve {
    Serve {
        dist: dist.to_path_buf(),
        port: 0,
        name: String::new(),
        origin: None,
        deadline: Duration::from_secs(1),
        renders: 1,
        queue: 1,
        viewport: exact_runner::Viewport::default(),
        lifetime: Duration::ZERO,
        generations: None,
        inline_checkpoints: true,
        pages_only,
        server_timing: false,
    }
}

/// The seed a server draws for a request (`Exact-Seed`), a whole number below 2^32, and the page it asks for is
/// kept by no cache; any other value draws none.
#[test]
fn a_seed_the_server_drew_is_read_and_keeps_its_page_from_every_cache() {
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let ask = |head: &str| {
        let mut client = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        client.write_all(head.as_bytes()).unwrap();
        let (mut stream, _) = listener.accept().unwrap();
        read_request(&mut stream, Duration::from_secs(5)).unwrap()
    };
    let seeded = ask("GET /?q=a HTTP/1.1\r\nExact-Seed: 4294967295\r\n\r\n");
    assert_eq!(seeded.seed, Some(u32::MAX));
    assert!(
        seeded.no_store,
        "a seeded page is neither kept nor answered from what is kept"
    );
    let plain = ask("GET /?q=a HTTP/1.1\r\n\r\n");
    assert_eq!(plain.seed, None);
    assert!(!plain.no_store);
    for bad in ["-1", "4294967296", "7.5", "seven", ""] {
        let request = ask(&format!("GET / HTTP/1.1\r\nExact-Seed: {bad}\r\n\r\n"));
        assert_eq!(request.seed, None, "{bad:?}");
        assert!(!request.no_store, "{bad:?}");
    }
    let tagged = ask("GET /directory/google.com HTTP/1.1\r\nExact-Draw: tok-1\r\n\r\n");
    assert_eq!(tagged.draw.as_deref(), Some("tok-1"));
    assert!(
        tagged.no_store,
        "a draw-tagged page is neither kept nor answered from what is kept"
    );
    let empty = ask("GET /directory/google.com HTTP/1.1\r\nExact-Draw:   \r\n\r\n");
    assert_eq!(empty.draw, None);
    assert!(!empty.no_store);
}

/// A render booted under the drawn seed reads it and says it for its page to name, 0 too; an unseeded render says
/// none. The checkpoint's own text holds no seed either way.
#[test]
fn a_seeded_render_reads_its_seed_and_says_it_for_its_page() {
    struct Nothing;
    impl DataSource for Nothing {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
    }
    let plan = contract::compile(include_str!("../../web-js/conformance/time.contract")).unwrap();
    let site = crate::Site {
        name: "Time",
        origin: None,
        ..Default::default()
    };
    let render = || {
        crate::render(
            &plan,
            || Nothing,
            Default::default(),
            "/",
            &site,
            crate::DEADLINE,
        )
        .unwrap()
    };
    let drawn = seeded(Some(4_000_000_001), render);
    assert!(
        drawn.document.root.contains(" 4000000001<"),
        "{}",
        drawn.document.root
    );
    assert_eq!(drawn.seed, Some(4_000_000_001.0));
    // A drawn 0 is the server's draw too, which the runtime must take rather than draw its own.
    let zero = seeded(Some(0), render);
    assert_eq!(zero.seed, Some(0.0));
    let plain = seeded(None, render);
    assert!(
        plain.document.root.contains(" 0<"),
        "{}",
        plain.document.root
    );
    assert_eq!(plain.seed, None);
    for rendered in [&drawn, &zero, &plain] {
        assert!(
            rendered
                .checkpoint
                .starts_with("{\"location\":\"/\",\"time\":"),
            "{}",
            rendered.checkpoint
        );
    }
}

#[test]
fn a_draw_token_reaches_the_own_server_and_never_poisons_the_cache_or_next_render() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct OwnServerItem(Option<String>);
    impl DataSource for OwnServerItem {
        fn grants(&self) -> &str {
            "net.fetch self"
        }
        fn render_web(&mut self, render: Option<Arc<exact_runner::RenderWeb>>) {
            self.0 = render.and_then(|r| r.url.clone());
        }
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
        fn answer(
            &mut self,
            _: &mut exact_runner::Store,
            _: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_runner::Answer, exact_runner::DataError> {
            let base = url::Url::parse(self.0.as_deref().expect("a page")).unwrap();
            Ok(exact_runner::Answer::Later(exact_runner::Request::get(
                base.join("/api/item").unwrap().as_str(),
            )))
        }
        fn parse(
            &mut self,
            _: &mut exact_runner::Store,
            _: &str,
            _: &[exact_plan::Value],
            outcome: exact_runner::Outcome,
        ) -> Result<exact_runner::Answer, exact_runner::DataError> {
            let text = match outcome {
                exact_runner::Outcome::Response(r) if r.status == 200 => {
                    String::from_utf8_lossy(&r.body).into_owned()
                }
                _ => "unavailable".to_owned(),
            };
            Ok(exact_runner::Answer::Now(exact_plan::Value::str(&text)))
        }
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let seen_draws: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_server = Arc::clone(&seen_draws);
    let server_thread = std::thread::spawn(move || {
        for turn in 0..5 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut raw = Vec::new();
            let mut buf = [0u8; 512];
            while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
            }
            let text = String::from_utf8_lossy(&raw);
            let draw = text.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.trim()
                    .eq_ignore_ascii_case("exact-draw")
                    .then(|| value.trim().to_owned())
            });
            let response = match draw.as_deref() {
                Some("fail-tok") => {
                    "HTTP/1.1 503 Service Unavailable\r\ncontent-length: 4\r\nconnection: close\r\n\r\ndown"
                }
                Some("ok-tok") => {
                    "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\ndrawn"
                }
                None if turn == 0 => {
                    "HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nready"
                }
                None => {
                    "HTTP/1.1 200 OK\r\ncontent-length: 11\r\nconnection: close\r\n\r\nready-again"
                }
                Some(_) => {
                    "HTTP/1.1 400 Bad Request\r\ncontent-length: 3\r\nconnection: close\r\n\r\nbad"
                }
            };
            seen_server.lock().unwrap().push(draw);
            stream.write_all(response.as_bytes()).unwrap();
        }
    });

    let dir = std::env::temp_dir().join(format!("exact-render-draw-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("shell.html"),
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<title>Draw</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{margin:0}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n",
    )
    .unwrap();
    let plan = contract::compile(
        "routes nav\n  item \"/\" render=cached\n  plain \"/plain\" render=cached\ncomponent App\n  resource item = item() as shape string\n  view\n    column\n      if top(nav).name == \"item\" && item == \"unavailable\"\n        head status=503\n      text item\n",
    )
    .unwrap();
    // What a JavaScript build writes beside its shell, without which a
    // server of its pages does not start (files::js_site): no rules, no
    // deferred views, and no node's tables.
    std::fs::create_dir_all(dir.join(".gen")).unwrap();
    let nodes = serde_json::json!({
        "media": {},
        "nodes": {},
        "sites": false,
        "plan": exact_web::document::plan_digest(&plan),
    });
    for (name, text) in [
        ("page-style.json", "[]".to_owned()),
        ("views.json", "{}".to_owned()),
        ("nodes.json", nodes.to_string()),
    ] {
        std::fs::write(dir.join(".gen").join(name), text).unwrap();
    }
    let mut cfg = serve(&dir, false);
    cfg.lifetime = Duration::from_secs(60);
    let shared = Shared::load(cfg, plan, "net.fetch self", "the plan served").unwrap();
    let req = |draw: Option<&str>, revalidate: bool| Request {
        method: "GET".into(),
        target: "/".into(),
        if_none_match: None,
        revalidate,
        no_store: draw.is_some(),
        accepts: Accepts::default(),
        cdn: false,
        dictionary: None,
        navigate: false,
        keep: false,
        hints: Default::default(),
        faults: None,
        seed: None,
        page: crate::page_url::named("https://site.test/"),
        bake: None,
        draw: draw.map(str::to_owned),
    };

    let no_store = |response: &Response| {
        response
            .headers
            .iter()
            .any(|(n, v)| *n == "Cache-Control" && v == "no-store")
    };
    // The page's inline checkpoint (page.rs), whose location the runtime adopts.
    let checkpoint = |body: &str| -> String {
        let open = body
            .find("<script type=\"application/vnd.exact.checkpoint\"")
            .expect("an inline checkpoint");
        let script = &body[open..];
        let start = script.find('>').unwrap() + 1;
        let end = script.find("</script>").unwrap();
        script[start..end].to_owned()
    };

    crate::own_server::with_test_own_server(&addr, || {
        // 1. Warm the cacheable page with no draw token.
        let warm = respond(&req(None, false), &shared, &OwnServerItem::default, None);
        assert_eq!(warm.status, 200);
        let warm_body = String::from_utf8_lossy(&warm.body);
        assert!(warm_body.contains("ready"), "{warm_body}");
        assert!(
            warm.headers
                .iter()
                .any(|(n, v)| *n == "Cache-Control" && v.starts_with("public,")),
            "{:?}",
            warm.headers
        );

        // 2. A tagged draw whose own-server fetch fails bypasses the page cache, forwards Exact-Draw to
        //    --own-server, and answers no-store 503.
        let failed = respond(
            &req(Some("fail-tok"), false),
            &shared,
            &OwnServerItem::default,
            None,
        );
        assert_eq!(failed.status, 503);
        assert!(no_store(&failed), "{:?}", failed.headers);
        let failed_body = String::from_utf8_lossy(&failed.body);
        assert!(failed_body.contains("unavailable"), "{failed_body}");
        assert_eq!(seen_draws.lock().unwrap().len(), 2);

        // 3. A tagged draw whose fetch succeeds is no-store for its token alone (a 503 is no-store for its
        //    failure too), draws its own answer, and its checkpoint names the page's location, not the token.
        let drawn = respond(
            &req(Some("ok-tok"), false),
            &shared,
            &OwnServerItem::default,
            None,
        );
        assert_eq!(drawn.status, 200);
        assert!(no_store(&drawn), "{:?}", drawn.headers);
        let drawn_body = String::from_utf8_lossy(&drawn.body);
        assert!(drawn_body.contains("drawn"), "{drawn_body}");
        assert_eq!(seen_draws.lock().unwrap().len(), 3);
        for body in [&failed_body, &drawn_body] {
            let checkpoint = checkpoint(body);
            assert!(
                checkpoint.starts_with("{\"location\":\"/\","),
                "{checkpoint}"
            );
            assert!(!checkpoint.contains("-tok"), "{checkpoint}");
        }

        // 4. A subsequent untagged request still gets the cached ordinary page (no new fetch).
        let cached = respond(&req(None, false), &shared, &OwnServerItem::default, None);
        assert_eq!(cached.status, 200);
        let cached_body = String::from_utf8_lossy(&cached.body);
        assert!(
            cached_body.contains("ready") && !cached_body.contains("drawn"),
            "{cached_body}"
        );
        assert_eq!(seen_draws.lock().unwrap().len(), 3);

        // 5. Forcing a fresh untagged render on the pooled executor sends no leaked Exact-Draw.
        let fresh = respond(&req(None, true), &shared, &OwnServerItem::default, None);
        assert_eq!(fresh.status, 200);
        assert!(String::from_utf8_lossy(&fresh.body).contains("ready-again"));

        // 6. A tagged navigation on a route that cannot set head status flushes its head before its render
        //    (crate::stream) and is no-store from its first byte, as its buffered answer is.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut reader = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let mut out = listener.accept().unwrap().0;
        let navigation = Request {
            target: "/plain".into(),
            page: crate::page_url::named("https://site.test/plain"),
            navigate: true,
            ..req(Some("ok-tok"), false)
        };
        let flushed = respond(
            &navigation,
            &shared,
            &OwnServerItem::default,
            Some(&mut out),
        );
        assert!(flushed.streamed, "{:?}", flushed.headers);
        drop(out);
        let mut sent = Vec::new();
        reader.read_to_end(&mut sent).unwrap();
        let sent = String::from_utf8_lossy(&sent);
        let head = sent
            .split("\r\n\r\n")
            .find(|head| head.starts_with("HTTP/1.1 200 "))
            .unwrap_or_else(|| panic!("{sent}"));
        assert!(head.contains("\r\nCache-Control: no-store\r\n"), "{head}");
    });

    server_thread.join().unwrap();
    assert_eq!(
        *seen_draws.lock().unwrap(),
        vec![
            None,
            Some("fail-tok".to_owned()),
            Some("ok-tok".to_owned()),
            None,
            Some("ok-tok".to_owned()),
        ]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_server_that_answers_pages_only_compresses_no_file() {
    let dir = std::env::temp_dir().join(format!("exact-render-warm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".gen")).unwrap();
    std::fs::write(dir.join("app.js"), b"x").unwrap();
    std::fs::write(dir.join(".gen/server.js"), b"x").unwrap();
    let root = dir.canonicalize().unwrap();
    assert_eq!(serve(&dir, false).warmed(None), vec![root.join("app.js")]);
    assert_eq!(serve(&dir, true).warmed(None), Vec::<PathBuf>::new());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_mounted_site_serves_under_base_and_keeps_origin_root_exceptions() {
    struct Nothing;
    impl DataSource for Nothing {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
    }
    let dir = std::env::temp_dir().join(format!("exact-render-mounted-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".gen")).unwrap();
    std::fs::create_dir_all(dir.join(".well-known")).unwrap();
    std::fs::write(
        dir.join("shell.html"),
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/app/\">\n<title>Mounted</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{margin:0}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n",
    )
    .unwrap();
    std::fs::write(dir.join("routes.json"), r#"{"base":"/app/","routes":[]}"#).unwrap();
    std::fs::write(dir.join(".well-known/assetlinks.json"), "[]").unwrap();
    let plan = contract::compile(
        "routes nav\n  home \"/\" render=cached\n  item \"/item\" render=cached\ncomponent App\n  view\n    column\n      if top(nav).name == \"item\"\n        head title=\"Item\" canonical=\"/item\"\n      text `${top(nav).name}`\n",
    )
    .unwrap();
    let nodes = serde_json::json!({
        "media": {},
        "nodes": {},
        "sites": false,
        "plan": exact_web::document::plan_digest(&plan),
    });
    for (name, text) in [
        ("page-style.json", "[]".to_owned()),
        ("views.json", "{}".to_owned()),
        ("nodes.json", nodes.to_string()),
    ] {
        std::fs::write(dir.join(".gen").join(name), text).unwrap();
    }
    let mut cfg = serve(&dir, false);
    cfg.name = "Mounted".into();
    cfg.origin = Some("https://site.test".into());
    cfg.lifetime = Duration::from_secs(60);
    let shared = Shared::load(cfg, plan, "", "the plan served").unwrap();
    let get = |target: &str| Request {
        method: "GET".into(),
        target: target.into(),
        if_none_match: None,
        revalidate: false,
        no_store: false,
        accepts: Accepts::default(),
        cdn: false,
        dictionary: None,
        navigate: false,
        keep: false,
        hints: Default::default(),
        faults: None,
        seed: None,
        page: None,
        bake: None,
        draw: None,
    };
    let header = |response: &Response, name: &str| -> Option<String> {
        response
            .headers
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    };

    // Bare base redirects 308 to trailing slash, preserving query string.
    let bare = respond(&get("/app"), &shared, &|| Nothing, None);
    assert_eq!(bare.status, 308);
    assert_eq!(header(&bare, "Location").as_deref(), Some("/app/"));
    let bare_q = respond(&get("/app?x=1"), &shared, &|| Nothing, None);
    assert_eq!(bare_q.status, 308);
    assert_eq!(header(&bare_q, "Location").as_deref(), Some("/app/?x=1"));

    // Outside the mount returns 404.
    assert_eq!(
        respond(&get("/other"), &shared, &|| Nothing, None).status,
        404
    );
    assert_eq!(
        respond(&get("/application/"), &shared, &|| Nothing, None).status,
        404
    );

    // Origin-root exceptions stay accessible at /.
    let links = respond(
        &get("/.well-known/assetlinks.json"),
        &shared,
        &|| Nothing,
        None,
    );
    assert_eq!(links.status, 200);
    assert_eq!(links.body, b"[]");
    let robots = respond(&get("/robots.txt"), &shared, &|| Nothing, None);
    assert_eq!(robots.status, 200);
    let robots_body = String::from_utf8_lossy(&robots.body);
    assert!(robots_body.contains("Allow: /app/\n"), "{robots_body}");
    assert!(
        robots_body.contains("Sitemap: https://site.test/app/sitemap.xml\n"),
        "{robots_body}"
    );

    // Health and sitemap live under base.
    let health = respond(&get("/app/.exact/health"), &shared, &|| Nothing, None);
    assert_eq!((health.status, health.body.as_slice()), (200, &b"ok\n"[..]));
    let sitemap = respond(&get("/app/sitemap.xml"), &shared, &|| Nothing, None);
    assert_eq!(sitemap.status, 200);
    let sitemap_body = String::from_utf8_lossy(&sitemap.body);
    assert!(
        sitemap_body.contains("<loc>https://site.test/app/</loc>"),
        "{sitemap_body}"
    );
    assert!(
        sitemap_body.contains("<loc>https://site.test/app/item</loc>"),
        "{sitemap_body}"
    );

    // Non-canonical spelling re-prefixes base in Location.
    let canon = respond(&get("/app/a/../item"), &shared, &|| Nothing, None);
    assert_eq!(canon.status, 301);
    assert_eq!(header(&canon, "Location").as_deref(), Some("/app/item"));

    // Rendered page carries mounted canonical URL and mounted Use-As-Dictionary.
    let item = respond(&get("/app/item"), &shared, &|| Nothing, None);
    assert_eq!(item.status, 200);
    assert_eq!(
        header(&item, "Use-As-Dictionary").as_deref(),
        Some("match=\"/app/*\", match-dest=(\"document\")")
    );
    let item_body = String::from_utf8_lossy(&item.body);
    assert!(
        item_body.contains("href=\"https://site.test/app/item\""),
        "{item_body}"
    );

    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_route_with_head_status_buffers_navigation_while_sibling_streams_and_hashes_page_style() {
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};

    struct Nothing;
    impl DataSource for Nothing {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
    }
    let dir = std::env::temp_dir().join(format!("exact-render-status-csp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".gen")).unwrap();
    std::fs::write(
        dir.join("shell.html"),
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<title>Status</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>div{margin:0}.unused{color:red}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n",
    )
    .unwrap();
    let plan = contract::compile(
        "routes nav\n  home \"/\" render=cached\n  detail \"/detail\" render=request\ncomponent App\n  view\n    column\n      if top(nav).name == \"detail\"\n        head status=404\n      text `${top(nav).name}`\n",
    )
    .unwrap();
    let nodes = serde_json::json!({
        "media": {},
        "nodes": {},
        "sites": false,
        "plan": exact_web::document::plan_digest(&plan),
    });
    let rules = serde_json::json!([
        ["", "div{margin:0}", [["t:div"]]],
        ["", ".unused{color:red}", [["c:unused"]]],
    ]);
    for (name, text) in [
        ("page-style.json", rules.to_string()),
        ("views.json", "{}".to_owned()),
        ("nodes.json", nodes.to_string()),
    ] {
        std::fs::write(dir.join(".gen").join(name), text).unwrap();
    }
    let cfg = serve(&dir, false);
    let shared = Shared::load(cfg, plan, "", "the plan served").unwrap();
    assert!(shared.can_set_status);
    assert_eq!(shared.route_can_set_status, vec![false, true]);

    let nav = |target: &str| Request {
        method: "GET".into(),
        target: target.into(),
        if_none_match: None,
        revalidate: false,
        no_store: false,
        accepts: Accepts::default(),
        cdn: false,
        dictionary: None,
        navigate: true,
        keep: false,
        hints: Default::default(),
        faults: None,
        seed: None,
        page: None,
        bake: None,
        draw: None,
    };

    // Route binding `head status=404` buffers navigation and returns true HTTP 404.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut reader = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut out = listener.accept().unwrap().0;
    let detail = respond(&nav("/detail"), &shared, &|| Nothing, Some(&mut out));
    assert!(
        !detail.streamed,
        "status-bearing route must not early-flush"
    );
    assert_eq!(detail.status, 404);
    let body = String::from_utf8_lossy(&detail.body);
    assert!(
        body.contains("<style data-exact-page>div{margin:0}</style>"),
        "{body}"
    );
    detail.write(&mut out, false, &shared.csp, &shared.page_headers, false);
    drop(out);
    let mut wire = Vec::new();
    reader.read_to_end(&mut wire).unwrap();
    let wire = String::from_utf8_lossy(&wire);
    assert!(wire.starts_with("HTTP/1.1 404 Not Found\r\n"), "{wire}");
    let expected_hash = {
        use sha2::{Digest, Sha256};
        format!(
            "'sha256-{}'",
            exact_data::envelope::base64(&Sha256::digest(b"div{margin:0}"))
        )
    };
    let csp_line = wire
        .lines()
        .find(|line| line.starts_with("Content-Security-Policy: "))
        .unwrap_or_else(|| panic!("missing CSP header: {wire}"));
    assert!(
        csp_line.contains(&expected_hash),
        "buffered page <style> hash {expected_hash} missing from {csp_line}"
    );

    // Sibling route without `head status=` still early-flushes with Sheet::Whole.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut reader = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut out = listener.accept().unwrap().0;
    let home = respond(&nav("/"), &shared, &|| Nothing, Some(&mut out));
    assert!(
        home.streamed,
        "sibling route without head status should early-flush"
    );
    drop(out);
    let mut streamed_wire = Vec::new();
    reader.read_to_end(&mut streamed_wire).unwrap();
    let streamed_wire = String::from_utf8_lossy(&streamed_wire);
    assert!(
        streamed_wire.contains("HTTP/1.1 200 OK\r\n"),
        "{streamed_wire}"
    );
    assert!(
        streamed_wire.contains("<style>div{margin:0}.unused{color:red}</style>"),
        "early-flushed response must use Sheet::Whole: {streamed_wire}"
    );

    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn server_timing_is_opt_in_across_buffered_cached_and_streamed_responses() {
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};

    struct Nothing;
    impl DataSource for Nothing {
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::UnknownSource(source.into()))
        }
    }
    let dir = std::env::temp_dir().join(format!("exact-render-timing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(".gen")).unwrap();
    std::fs::write(
        dir.join("shell.html"),
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<title>Timing</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{margin:0}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n",
    )
    .unwrap();
    let plan = contract::compile(
        "routes nav\n  home \"/\" render=cached\ncomponent App\n  view\n    text \"hello\"\n",
    )
    .unwrap();
    let nodes = serde_json::json!({
        "media": {},
        "nodes": {},
        "sites": false,
        "plan": exact_web::document::plan_digest(&plan),
    });
    for (name, text) in [
        ("page-style.json", "[]".to_owned()),
        ("views.json", "{}".to_owned()),
        ("nodes.json", nodes.to_string()),
    ] {
        std::fs::write(dir.join(".gen").join(name), text).unwrap();
    }
    let req = |navigate: bool, revalidate: bool| Request {
        method: "GET".into(),
        target: "/".into(),
        if_none_match: None,
        revalidate,
        no_store: false,
        accepts: Accepts::default(),
        cdn: false,
        dictionary: None,
        navigate,
        keep: false,
        hints: Default::default(),
        faults: None,
        seed: None,
        page: None,
        bake: None,
        draw: None,
    };
    let timing = |resp: &Response| -> Option<String> {
        resp.headers
            .iter()
            .find(|(k, _)| *k == "Server-Timing")
            .map(|(_, v)| v.clone())
    };

    // Disabled by default.
    let mut off_cfg = serve(&dir, false);
    off_cfg.lifetime = Duration::from_secs(60);
    let off = Shared::load(off_cfg, plan.clone(), "", "the plan served").unwrap();
    assert!(timing(&respond(&req(false, false), &off, &|| Nothing, None)).is_none());

    // Enabled emits miss stages, cache hit, and early-flush head timing.
    let mut on_cfg = serve(&dir, false);
    on_cfg.lifetime = Duration::from_secs(60);
    on_cfg.server_timing = true;
    let on = Shared::load(on_cfg, plan, "", "the plan served").unwrap();

    let miss = respond(&req(false, false), &on, &|| Nothing, None);
    let miss_hdr = timing(&miss).expect("Server-Timing on miss");
    for part in [
        "cache;desc=\"miss\"",
        "exact-settle;dur=",
        "exact-project;dur=",
        "exact-style;dur=",
        "exact-total;dur=",
    ] {
        assert!(miss_hdr.contains(part), "missing {part} in {miss_hdr}");
    }

    let hit = respond(&req(false, false), &on, &|| Nothing, None);
    let hit_hdr = timing(&hit).expect("Server-Timing on hit");
    assert!(hit_hdr.contains("cache;desc=\"hit\""), "{hit_hdr}");
    assert!(hit_hdr.contains("exact-total;dur="), "{hit_hdr}");
    assert!(!hit_hdr.contains("exact-settle"), "{hit_hdr}");

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut reader = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let mut out = listener.accept().unwrap().0;
    let streamed = respond(&req(true, true), &on, &|| Nothing, Some(&mut out));
    assert!(streamed.streamed);
    drop(out);
    let mut wire = Vec::new();
    reader.read_to_end(&mut wire).unwrap();
    let wire = String::from_utf8_lossy(&wire);
    assert!(
        wire.contains("Server-Timing: exact-head;dur=")
            && wire.contains("exact-stream;desc=\"early\""),
        "{wire}"
    );

    std::fs::remove_dir_all(dir).unwrap();
}

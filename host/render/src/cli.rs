//! The render entry's command line, [`main`]: an app's pages as documents for the web build and the parity check, or
//! the server.
use super::*;

/// An app's pages as documents, for the web build and the parity check:
///
/// `<app>-render [--plan <app.plan>] [--viewport <w>x<h>] [--name <name>]
/// [--origin <url>] [--deadline <ms>] [--assets <dir>] [--own-server <origin>] [--shell <index.html>]
/// (--build | <location>…)`
///
/// renders each location with a fresh runner and executor at the page
/// viewport (the bake's 390 × 844 unless told) within the deadline (2 s
/// unless told), and prints one JSON line each: `location`, `notfound`,
/// `status` (503 when the deadline passed with requests in flight),
/// `settled`, `robots`, `root` (what `#exact-root` holds), `held` (the
/// `portal` holder after it), `head` (what `<head>` holds after the shell's
/// charset and base), `checkpoint`, `digest`, and with `--shell` the whole
/// `page` ([`page`]), or `error`.
/// `--compare` renders each location with a kernel and without one (LLP
/// 1048.004 D6) and prints `same`, or the first difference (`differs`), or
/// why the page has no kernel-free render (`direct`) — with `--shell` the
/// streamed page too; any difference fails the run. A JavaScript shell's
/// pages are composed with the build's `.gen/page-style.json` and
/// `.gen/nodes.json` beside it (LLP 1048.007 D4): without either the run
/// fails, naming the file. The plan rendered must be the one that build
/// compiled (its `app.plan`, or the plan `build.mjs --plan` was given),
/// differing at most in a bake's answers or, when either plan was built
/// without an `app.json`, in the app it names: for any other the run fails,
/// naming both plans ([`files::same_plan`]).
/// `--build` renders every location the plan declares `render=build`
/// (`exact_web::document::build_locations`) and every page a build route's
/// `pages=` source lists, and refuses a page whose render drew randomness:
/// its line holds an `error` naming its route instead (LLP 1048.000 D7). A
/// build's pages, and a `render=build` route's wherever it is named, are
/// rendered at clock zero: an unchanged page is the same bytes in every build.
/// `baked` is the app's own plan; the web build passes the one it extracted
/// from the shipped wasm instead. `data` makes the app's source: a fresh one
/// for each render (two per render, D6), for each enumeration, and for the
/// server's grants — so an entry is one call, `exact_render::main(PLAN, ||
/// …)`, with no wrapper to forward the source's methods.
///
/// `--own-server <origin>` is the server that started this host, an
/// `http://` origin on loopback: a render forwards its data module's plain
/// GET at the page's origin there, under `net.fetch self`, with no cookie
/// ([`serve_own_server`]); without it such a fetch is refused. A page is at
/// the URL its embedder names for it (`Exact-Page-Url`, served), else at its
/// location on `--origin`, else at none of its own (`page_url`).
///
/// `--assets <dir>` is the app's `assets/` as its web build writes them:
/// a render answers its data module's fetch of a rooted `/assets/<path>`
/// from there ([`serve_assets`]); `--serve` takes its dist's own unless told.
///
/// `--csp-json <dist> [--grants <path>] [--origin <url>]` prints the
/// structured Content-Security-Policy ([`CspPolicy`]) for `dist` as pretty
/// JSON to stdout.
///
/// `--serve <dist> [--port <n>] [--renders <n>] [--queue <n>] [--lifetime
/// <s>] [--generations <dir>] [--inline-checkpoints] [--pages-only]
/// [--server-timing]` is the
/// server instead ([`Server`]): the built web app on loopback, its plan the
/// dist's own `app.plan` unless `--plan` names one; `--generations` keeps builds at their
/// versioned URLs and sends deltas between them ([`Serve::generations`]);
/// `--inline-checkpoints` writes every page's checkpoint into it
/// ([`Serve::inline_checkpoints`]); `--pages-only` answers pages and no file,
/// for a server in front that serves the files ([`Serve::pages_only`]). A
/// JavaScript build with a route the server renders needs the same two files
/// in the dist, and the server does not start without them.
/// It prints `serving http://127.0.0.1:<port>/`, then a line per render.
pub fn main<D: DataSource + 'static>(baked: &[u8], data: fn() -> D) -> std::process::ExitCode {
    contract::output::blocking_output();
    main_with(
        baked,
        data,
        std::env::args().skip(1),
        &mut std::io::stdout(),
    )
}

/// [`main`] over `args`, the arguments after the program's name, writing its
/// JSON lines to `out`.
pub fn main_with<D: DataSource + 'static>(
    baked: &[u8],
    data: fn() -> D,
    args: impl IntoIterator<Item = String>,
    out: &mut impl std::io::Write,
) -> std::process::ExitCode {
    use std::process::ExitCode;
    let mut args = args.into_iter();
    let mut plan = baked.to_vec();
    let mut viewport = exact_runner::Viewport::default();
    let (mut name, mut origin) = (String::new(), None::<String>);
    let mut locations: Vec<(String, bool)> = Vec::new();
    let mut build = false;
    let mut strict_cache = std::env::var("EXACT_STRICT_CACHE").as_deref() == Ok("1");
    let mut compare = false;
    let mut deadline = DEADLINE;
    let mut shell = None::<String>;
    let mut site_base = String::from("/");
    // A JavaScript shell's places with the build's analyzed sheet, and its node tables (LLP 1048.007 D4).
    let mut js_site = None;
    let (mut serve, mut planned) = (None::<std::path::PathBuf>, false);
    let mut csp_json = None::<std::path::PathBuf>;
    let mut grants_path = None::<std::path::PathBuf>;
    let mut generations = None::<std::path::PathBuf>;
    let mut plan_path = None::<std::path::PathBuf>;
    let mut assets = None::<std::path::PathBuf>;
    let mut own_server = None::<String>;
    let mut inline_checkpoints = false;
    let mut pages_only = false;
    let mut server_timing = std::env::var("EXACT_TRACE").as_deref() == Ok("1");
    let (mut port, mut renders, mut queue, mut lifetime) = (0u16, 4usize, 32usize, 60u64);
    let usage = || {
        eprintln!("usage: render [--plan <app.plan>] [--viewport <w>x<h>] [--name <name>] [--origin <url>] [--deadline <ms>] [--assets <dir>] [--own-server <origin>] ([--shell <index.html>] [--compare] [--strict-cache] (--build | <location>…) | --csp-json <dist> [--grants <path>] [--origin <url>] | --serve <dist> [--port <n>] [--renders <n>] [--queue <n>] [--lifetime <s>] [--generations <dir>] [--inline-checkpoints] [--pages-only] [--server-timing])");
        ExitCode::from(2)
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--plan" => match args.next().map(|path| {
                plan_path = Some(path.clone().into());
                std::fs::read(path)
            }) {
                Some(Ok(bytes)) => {
                    plan = bytes;
                    planned = true;
                }
                Some(Err(e)) => {
                    eprintln!("render: --plan: {e}");
                    return ExitCode::FAILURE;
                }
                None => return usage(),
            },
            "--viewport" => {
                let size = args.next().and_then(|v| {
                    let (w, h) = v.split_once('x')?;
                    Some((w.parse().ok()?, h.parse().ok()?))
                });
                let Some((width, height)) = size else {
                    return usage();
                };
                viewport = exact_runner::Viewport::sized(width, height);
            }
            "--name" => match args.next() {
                Some(value) => name = value,
                None => return usage(),
            },
            "--origin" => match args.next() {
                Some(value) => origin = Some(value),
                None => return usage(),
            },
            "--deadline" => match args.next().and_then(|ms| ms.parse().ok()) {
                Some(ms) => deadline = Duration::from_millis(ms),
                None => return usage(),
            },
            "--shell" => match args.next().map(|path| {
                let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                let dir = std::path::Path::new(&path).parent().unwrap_or("".as_ref());
                site_base = files::base(dir)?;
                if page::is_js(&text) {
                    let (js, tables) = files::js_site(dir, &text)?;
                    js_site = Some((dir.to_path_buf(), (js.with_base(site_base.clone()), tables)));
                }
                Ok::<_, String>(text)
            }) {
                Some(Ok(text)) => shell = Some(text),
                Some(Err(e)) => {
                    eprintln!("render: --shell: {e}");
                    return ExitCode::FAILURE;
                }
                None => return usage(),
            },
            "--build" => build = true,
            "--strict-cache" => strict_cache = true,
            "--inline-checkpoints" => inline_checkpoints = true,
            "--pages-only" => pages_only = true,
            "--server-timing" => server_timing = true,
            "--compare" => compare = true,
            "--serve" => match args.next() {
                Some(dist) => serve = Some(dist.into()),
                None => return usage(),
            },
            "--csp-json" => match args.next() {
                Some(dist) => csp_json = Some(dist.into()),
                None => return usage(),
            },
            "--grants" => match args.next() {
                Some(path) => grants_path = Some(path.into()),
                None => return usage(),
            },
            "--assets" => match args.next() {
                Some(dir) => assets = Some(dir.into()),
                None => return usage(),
            },
            "--own-server" => match args.next() {
                Some(origin) => own_server = Some(origin),
                None => return usage(),
            },
            "--generations" => match args.next() {
                Some(dir) => generations = Some(dir.into()),
                None => return usage(),
            },
            "--port" | "--renders" | "--queue" | "--lifetime" => {
                let Some(n) = args.next().and_then(|n| n.parse::<u64>().ok()) else {
                    return usage();
                };
                match arg.as_str() {
                    "--port" => port = n.try_into().unwrap_or(0),
                    "--renders" => renders = n as usize,
                    "--queue" => queue = n as usize,
                    _ => lifetime = n,
                }
            }
            _ if arg.starts_with('/') => locations.push((arg, false)),
            _ => return usage(),
        }
    }
    if let Some(dist) = csp_json {
        let grants = if let Some(path) = grants_path {
            match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) => {
                    eprintln!("render: --grants {}: {e}", path.display());
                    return ExitCode::FAILURE;
                }
            }
        } else {
            if !planned {
                if let Ok(bytes) = std::fs::read(dist.join("app.plan")) {
                    plan = bytes;
                }
            }
            let decoded = match Plan::decode(&plan) {
                Ok(decoded) => decoded,
                Err(e) => {
                    eprintln!("render: the plan: {e}");
                    return ExitCode::FAILURE;
                }
            };
            exact_runner::grants::with_declared(data().grants(), &decoded)
        };
        let policy = match crate::page_csp(&grants, &dist, origin.as_deref()) {
            Ok(policy) => policy,
            Err(e) => {
                eprintln!("render: --csp-json: {e}");
                return ExitCode::FAILURE;
            }
        };
        let json = match serde_json::to_string_pretty(&policy) {
            Ok(json) => json,
            Err(e) => {
                eprintln!("render: --csp-json: {e}");
                return ExitCode::FAILURE;
            }
        };
        writeln!(out, "{json}").expect("render: the output");
        return ExitCode::SUCCESS;
    }
    if let (Some(dist), false) = (&serve, planned) {
        match std::fs::read(dist.join("app.plan")) {
            Ok(bytes) => plan = bytes,
            Err(e) => {
                eprintln!("render: {}/app.plan: {e}", dist.display());
                return ExitCode::FAILURE;
            }
        }
    }
    // The plan rendered, as a refused node table's error names it.
    let rendered = match (&plan_path, &serve) {
        (Some(path), _) => format!("--plan {}", path.display()),
        (None, Some(dist)) => dist.join("app.plan").display().to_string(),
        (None, None) => "the entry's own plan".into(),
    };
    if let Some(dist) = &serve {
        plan_path = Some(dist.join("app.plan"));
    }
    let delivery = match plan_path.as_deref().map(delivery::beside).transpose() {
        Ok(delivery) => delivery.unwrap_or_default(),
        Err(e) => {
            eprintln!("render: version: {e}");
            return ExitCode::FAILURE;
        }
    };
    let decoded = match Plan::decode(&plan) {
        Ok(decoded) => decoded,
        Err(e) => {
            eprintln!("render: the plan: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Some((dist, (_, tables))) = &js_site {
        if let Err(e) = files::same_plan(dist, tables, &decoded, &rendered) {
            eprintln!("render: --shell: {e}");
            return ExitCode::FAILURE;
        }
    }
    let js_site = js_site.map(|(_, site)| site);
    if let Some(dir) = assets.or_else(|| serve.as_ref().map(|dist| dist.join("assets"))) {
        serve_assets(dir);
    }
    if let Some(origin) = own_server {
        if let Err(why) = serve_own_server(&origin) {
            eprintln!("render: --own-server {why}");
            return ExitCode::FAILURE;
        }
    }
    if let Some(dist) = serve {
        let grants = exact_runner::grants::with_declared(data().grants(), &decoded);
        let config = Serve {
            dist,
            port,
            name,
            origin,
            deadline,
            renders,
            queue,
            viewport,
            lifetime: Duration::from_secs(lifetime),
            generations,
            inline_checkpoints,
            pages_only,
            server_timing,
        };
        let server = match Server::bind_named(config, decoded, &grants, &rendered) {
            Ok(server) => server,
            Err(e) => {
                eprintln!("render: serve: {e}");
                return ExitCode::FAILURE;
            }
        };
        return run_server(server, data);
    }
    // A build reports every refusal in its one run: it lists and renders every page, then fails
    let mut failed = false;
    if build {
        let cache_warnings = viewport::check_cache_vary(&decoded);
        for warning in &cache_warnings {
            eprintln!("render: warning: {warning}");
        }
        if strict_cache && !cache_warnings.is_empty() {
            eprintln!(
                "render: failing --build because --strict-cache / EXACT_STRICT_CACHE=1 is set"
            );
            failed = true;
        }
        let (found, refused) = build_locations(&decoded);
        locations.extend(found);
        // The not-found document's clash is its location's line, as a refused page's is
        if let Some((location, error)) = refused {
            failed = true;
            writeln!(
                out,
                "{{\"location\":{},\"error\":{}}}",
                json(&location),
                json(&error)
            )
            .expect("render: the output");
        }
        // @ref LLP 1048.000 D2 — and every page a build route's source lists. A refused value's line is its error
        for row in decoded
            .routes
            .iter()
            .filter(|r| r.render == RenderPolicy::Build)
        {
            // A route's pages are listed at the root of the page the host draws (`page_url`).
            let page = page_url::render_ctx(origin.as_deref(), "/", shell.as_deref());
            match pages(&decoded, data(), row, deadline, page) {
                Ok(listed) => {
                    locations.extend(listed.locations.into_iter().map(|l| (l, false)));
                    for (location, error) in listed.refused {
                        failed = true;
                        match location {
                            Some(location) => writeln!(
                                out,
                                "{{\"location\":{},\"error\":{}}}",
                                json(&location),
                                json(&error)
                            )
                            .expect("render: the output"),
                            None => eprintln!("render: {error}"),
                        }
                    }
                }
                Err(e) => {
                    eprintln!("render: {e}");
                    failed = true;
                }
            }
        }
    } else if locations.is_empty() {
        return usage();
    }
    let site = Site {
        name: &name,
        origin: origin.as_deref(),
        base: &site_base,
    };
    for (location, listed) in &locations {
        let route = route_at(&decoded, location);
        // The not-found document, or any location the router sends there.
        let notfound = *listed || route.is_some_and(|r| r.notfound);
        let mut line = format!("{{\"location\":{}", json(location));
        let active_tables = js_site.as_ref().map(|(_, tables)| tables);
        if compare {
            let fields = compare::location(
                &decoded,
                &data,
                viewport,
                location,
                notfound,
                &site,
                deadline,
                shell.as_deref(),
                &delivery,
                active_tables,
            );
            failed |= fields.starts_with(",\"same\":false");
            line.push_str(&fields);
            line.push('}');
            writeln!(out, "{line}").expect("render: the output");
            continue;
        }
        let ids = if js_site.is_some() {
            Ids::Any
        } else {
            Ids::Runtime
        };
        // @ref LLP 1048.000 D5, D7 — a page the build keeps is every reader's, whenever it was built: its clock reads
        // zero, as a launch's does, so its document and checkpoint hold no build time. Any other page is a request's,
        // rendered at this machine's date.
        let kept = build || route.is_some_and(|r| r.render == RenderPolicy::Build);
        let now_ms = if kept { 0.0 } else { render_time() };
        let rendered = render_with_faults_at(
            &decoded,
            &data,
            viewport,
            location,
            &site,
            deadline,
            ids,
            Projection::Kernel,
            now_ms,
            &delivery,
            None,
            active_tables,
            shell.as_deref(),
        )
        .and_then(|rendered| {
            let page = shell
                .as_deref()
                .map(|shell| match &js_site {
                    Some((js, _)) => Ok(page::page_with(shell, js, &rendered, None)),
                    None => page(shell, &rendered),
                })
                .transpose()?;
            Ok((rendered, page))
        });
        match rendered {
            // @ref LLP 1048.000 D7 / LLP 1195.000 D2.4 — refuse a render=build page whose render drew randomness or read the ambient clock
            Ok((rendered, _)) if build && rendered.drew => {
                failed = true;
                let route = route.map_or("", |r| decoded.str(r.name));
                let error = format!("route `{route}` is render=build, but its render drew randomness or read the ambient clock, and a page made at build would bake a build-time value for every reader (LLP 1069.005 D2, LLP 1195.000 D2.4). Declare the route render=request, rendered for each request, or render=client, rendered in the browser");
                let _ = write!(line, ",\"error\":{}", json(&error));
            }
            Ok((rendered, page)) => {
                let settled = rendered.settled == Settled::Complete;
                let status = rendered.status(notfound);
                let _ = write!(
                    line,
                    ",\"notfound\":{notfound},\"status\":{status},\"settled\":{settled},\"robots\":{}",
                    rendered
                        .document
                        .head
                        .robots
                        .as_deref()
                        .map_or_else(|| "null".into(), json)
                );
                for (field, value) in [
                    ("root", &rendered.document.root),
                    ("held", &rendered.document.held),
                    ("head", &rendered.head),
                    ("checkpoint", &rendered.checkpoint),
                    ("digest", &rendered.digest),
                ] {
                    let _ = write!(line, ",\"{field}\":{}", json(value));
                }
                if let Some(page) = &page {
                    let _ = write!(line, ",\"page\":{}", json(page));
                }
            }
            Err(error) => {
                failed = true;
                let _ = write!(line, ",\"error\":{}", json(&error));
            }
        }
        line.push('}');
        writeln!(out, "{line}").expect("render: the output");
    }
    shutdown_render_thread();
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

//! The server (LLP 1048.000 D10, D11): `<app>-render --serve <dist>`
//! renders a page per request, on loopback, from the built web app.
//!
//! A route declared `render=build`, `cached` or `request`, and any location
//! the router sends to its not-found route, is rendered with a new
//! runner and module realm (D10), then composed over the built shell
//! ([`crate::page`]), a JavaScript build's with the rules of its analyzed
//! sheet the page selects (LLP 1048.007 D4). A `client` route gets the
//! shell. Files in the public part of `dist/` are served as they are;
//! `/.exact/health` answers `ok`.
//! Renders run on a fixed set of workers behind a bounded queue: a request
//! that finds the queue full is a 503 at once. A failed render, or one that
//! panics, is a 500 and the server keeps serving. Each render prints one
//! line: location, status, time, answers, pending and bytes.
//! Successful `cached` pages are also kept at the origin for their public
//! lifetime, bounded to 64 locations and 32 MiB. Other routes render fresh.
//! A page whose render a resource failed for ([`crate::Rendered::failed`])
//! is `no-store` whatever its route, names those resources in its
//! `Exact-Failed` header, and is never kept.

use crate::encode::{self, Accepts, Variants};
use crate::files::{asset_shaped, percent_decode};
use crate::{page, render_with_faults_at, Ids, Projection, Rendered};
use exact_plan::{Plan, RenderPolicy};
use exact_runner::DataSource;
use exact_web::document::{canonical_location, route_at, Site};
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::io::{Read, Seek, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[path = "serve_faults.rs"]
mod faults;
#[path = "serve_files.rs"]
mod files;

#[path = "deferred.rs"]
pub(crate) mod deferred;
use deferred::{hex, Checkpoints};

/// The largest page the server sends (D10's bound on output bytes).
pub(crate) const MAX_PAGE: usize = 16 << 20;
const MAX_CACHED_PAGES: usize = 64;
const MAX_CACHE_BYTES: usize = 32 << 20;

/// How the server runs.
pub struct Serve {
    /// The built web app: its files, its shell (`shell.html`, or
    /// `index.html` when nothing renders at build) and its plan (`app.plan`).
    pub dist: PathBuf,
    /// The loopback port; 0 picks one.
    pub port: u16,
    /// The app's name: the title of a page whose head sets none.
    pub name: String,
    /// The origin canonical URLs are built from — never a request's `Host`.
    pub origin: Option<String>,
    /// Each render's deadline.
    pub deadline: Duration,
    /// Renders at once.
    pub renders: usize,
    /// Requests that may wait for a render before the server answers 503.
    pub queue: usize,
    /// The page viewport documents render at (D4).
    pub viewport: exact_runner::Viewport,
    /// A rendered route's shared-cache lifetime (`s-maxage`), until routes
    /// declare their own.
    pub lifetime: Duration,
    /// Retained builds for versioned URLs and delta dictionaries
    /// (LLP 1047.000 §9, LLP 1048.000 D10).
    pub generations: Option<PathBuf>,
    /// Every page carries its checkpoint inline, never one kept in this
    /// process for the page to fetch (`/.exact/checkpoint/<hash>.json`,
    /// deferred.rs): for a server behind another that keeps pages longer
    /// than this process keeps their checkpoints, or serves them from
    /// another process.
    pub inline_checkpoints: bool,
    /// A server in front serves every file of the dist, and sends this one
    /// pages only: it answers no file and compresses none as it binds.
    pub pages_only: bool,
    /// Emit `Server-Timing` headers on rendered responses (`--server-timing`
    /// or `EXACT_TRACE=1`).
    pub server_timing: bool,
}

impl Serve {
    /// The files compressed as the server binds, off the request path: every
    /// public file of the dist and the retained builds', none when a server
    /// in front serves them.
    fn warmed(&self, generations: Option<&crate::generations::Generations>) -> Vec<PathBuf> {
        if self.pages_only {
            return Vec::new();
        }
        let mut files = encode::files(&self.dist);
        if let Some(generations) = generations {
            files.extend(generations.files());
        }
        files
    }
}

/// A bound server, not yet serving.
pub struct Server {
    pool: Pool,
    shared: Shared,
}

/// Drains a running server (D10): it stops accepting, answers what it has
/// taken — the renders in flight included — and [`Server::run`] returns.
#[derive(Clone)]
pub struct Stopper(Arc<AtomicBool>, SocketAddr);

/// Moves every armed render deadline to now, for the deadline thread to fire
/// as it fires one that passes (LLP 1048.000 D10): the source call each
/// render is running, or its next, is stopped, and the render ends as one
/// stopped at its deadline does. For a test that ends a render once it has
/// seen what it waits for, not on the wall clock (docs/testing.md); it
/// reaches every render in the process.
#[doc(hidden)]
pub fn expire_renders() {
    let deadlines = crate::Deadlines::get();
    let now = std::time::Instant::now();
    for armed in &mut deadlines.armed.lock().unwrap().1 {
        armed.until = armed.until.min(now);
    }
    deadlines.changed.notify_one();
}

impl Stopper {
    /// Start draining: the flag, then a connection that wakes the blocking
    /// accept to read it.
    pub fn stop(&self) {
        self.0.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect_timeout(&self.1, Duration::from_millis(200));
    }
}

struct Shared {
    serve: Serve,
    plan: exact_runner::Program,
    delivery: exact_runner::delivery::Delivery,
    shell: String,
    /// A page's resolved CSP policy, used to extend `style-src-elem` on buffered renders.
    csp_policy: csp::CspPolicy,
    /// A page's startup CSP header lines, none when the app sends none (D11).
    csp: String,
    /// Whether any `head` node in the plan binds `status=`.
    can_set_status: bool,
    /// Per-route `head status=` reachability (indexed as `plan.routes`).
    route_can_set_status: Vec<bool>,
    /// The header lines a page adds beside its CSP: its `Permissions-Policy`
    /// (LLP 1069.008 D6), and the client hints it asks for and varies by
    /// (LLP 1048.006).
    page_headers: String,
    /// What of the viewport the plan reads (LLP 1048.006).
    reads: crate::viewport::Reads,
    pages: Mutex<VecDeque<CachedPage>>,
    checkpoints: Checkpoints,
    best: Arc<crate::best::Compressor>,
    variants: Variants,
    generations: Option<crate::generations::Generations>,
    /// The entry's `modulepreload`s, for a 103 ([`crate::stream::hint`]).
    hints: Vec<String>,
    /// The paths of the build's files named by their content (LLP 1153.004
    /// D6), which a client keeps for good.
    content: std::collections::HashSet<String>,
    /// The path of the auth callback page (`files::auth_callback`).
    auth_callback: String,
    /// The mount base path (`routes.json` `"base"`, default `"/"`).
    base: String,
    /// The shell is the JavaScript runtime's.
    js: bool,
    /// Build-time `data-exact-media` and media asset hash tables (JS builds).
    tables: exact_web::document::NodeTables,
    /// What a JavaScript shell's pages are composed from, with the build's
    /// analyzed sheet; none for another shell, or when no route renders.
    composed: Option<page::Js>,
    /// Its early head ([`page::head_js`]) with the entry's preloads and
    /// without, when the plan alone decides the pages' `lang` and `dir` (no
    /// locale slot, or one table at most): a page may then go in two parts.
    early: Option<[String; 2]>,
}

struct CachedPage {
    target: String,
    /// The viewport class it was rendered for (LLP 1048.006).
    class: String,
    created: Instant,
    response: Response,
    /// Its bodies at the best compression, made by a thread of their own;
    /// until then a hit is compressed as it is sent, as a render is.
    best: Arc<OnceLock<encode::Best>>,
    /// The SHA-256 of its body, in base64: the name a browser gives it when
    /// it holds the page as a dictionary.
    hash: String,
    /// Its body against each dictionary a browser named, by that dictionary's
    /// hash: made once, when first asked for (none when it didn't shrink).
    pairs: HashMap<String, Option<Vec<u8>>>,
}

impl CachedPage {
    #[cfg(test)]
    fn with_body(mut self, len: usize) -> CachedPage {
        self.response.body = vec![0; len];
        self
    }

    /// What it holds, as the cache's budget counts it: its body and every
    /// variant made of it.
    fn bytes(&self) -> usize {
        self.response.body.len()
            + self.best.get().map_or(0, encode::Best::bytes)
            + self.pairs.values().flatten().map(Vec::len).sum::<usize>()
    }
}

/// Whether `incoming` more bytes would take the pages past the budget.
fn over(pages: &VecDeque<CachedPage>, incoming: usize) -> bool {
    pages.iter().map(CachedPage::bytes).sum::<usize>() + incoming > MAX_CACHE_BYTES
}

impl Server {
    /// Bind `127.0.0.1:<port>` over `serve.dist`, with `plan` (the one the
    /// dist's wasm carries) and `grants` (the app's, for the pages' CSP).
    pub fn bind(serve: Serve, plan: Plan, grants: &str) -> std::io::Result<Server> {
        Self::bind_named(serve, plan, grants, "the plan served")
    }

    /// [`Server::bind`], where `rendered` is how a refused node table's error
    /// names `plan`: the path it was read from.
    pub fn bind_named(
        serve: Serve,
        plan: Plan,
        grants: &str,
        rendered: &str,
    ) -> std::io::Result<Server> {
        let shared = Shared::load(serve, plan, grants, rendered)?;
        let serve = &shared.serve;
        let pool = Pool::bind(serve.port, serve.renders, serve.queue, serve.deadline)?;
        Ok(Server { pool, shared })
    }

    /// Where it listens.
    pub fn addr(&self) -> SocketAddr {
        self.pool.addr()
    }

    /// What drains it.
    pub fn stopper(&self) -> Stopper {
        self.pool.stopper()
    }

    /// Serve until drained ([`Stopper`]). `data` makes each render's source.
    pub fn run<D: DataSource + 'static>(self, data: fn() -> D) -> std::io::Result<()> {
        self.pool.run(Arc::new(OneBake {
            shared: self.shared,
            data,
        }))
    }
}

/// What a server's workers do with the connections its [`Pool`] takes.
trait Work: Send + Sync + 'static {
    /// Answer one request on a connection: the stream, and whether it stays
    /// open for the client's next request ([`crate::stream::idle`]).
    fn handle(&self, stream: TcpStream) -> (TcpStream, bool);

    /// A worker is free and no connection waits: what it does ahead of its
    /// next request.
    fn idle(&self);
}

/// [`Server`]'s work: every request is its one bake's.
struct OneBake<D> {
    shared: Shared,
    data: fn() -> D,
}

impl<D: DataSource + 'static> Work for OneBake<D> {
    fn handle(&self, stream: TcpStream) -> (TcpStream, bool) {
        handle(stream, &self.shared, &self.data)
    }

    /// Its next render's realm, made while nothing waits.
    fn idle(&self) {
        crate::make_realm(self.data, &self.shared.plan);
    }
}

impl Shared {
    /// What a server over `serve.dist` holds for every request, with `plan`
    /// (the one the dist's wasm carries), `grants` (the app's, for the
    /// pages' CSP) and `rendered`, how a refused node table's error names
    /// `plan` ([`Server::bind_named`]).
    fn load(serve: Serve, plan: Plan, grants: &str, rendered: &str) -> std::io::Result<Shared> {
        let shell = shell_of(&serve.dist)?;
        let delivery = crate::delivery::beside(&serve.dist.join("app.plan"))?;
        let csp_policy = csp::resolve(grants, &serve.dist, &shell, serve.origin.as_deref())
            .map_err(std::io::Error::other)?;
        let csp = csp_policy.header_lines();
        let (can_set_status, route_can_set_status) = plan_head_flags(&plan);
        for warning in crate::viewport::check_cache_vary(&plan) {
            eprintln!("render: warning: {warning}");
        }
        let permissions = exact_runner::device::permissions_policy(grants);
        let js = page::is_js(&shell);
        let reads = if js {
            crate::viewport::Reads::of_code(&plan)
        } else {
            crate::viewport::Reads::of(&plan)
        };
        let mut page_headers = reads.headers();
        if !permissions.is_empty() && !invalid_header(&permissions) {
            page_headers.insert_str(0, &format!("Permissions-Policy: {permissions}\r\n"));
        }
        // The transport's first start in a process is slow (Apple's takes
        // seconds); pay it here, not in the first request.
        drop(crate::Executor::start(grants));
        let variants = Variants::default();
        let generations = match &serve.generations {
            Some(dir) => Some(crate::generations::Generations::open(
                dir,
                &std::fs::read(serve.dist.join("app.wasm"))?,
            )?),
            None => None,
        };
        variants.warm(serve.warmed(generations.as_ref()));
        let lang = (plan.locale.is_none() || plan.locales.len() <= 1).then(|| {
            plan.locales
                .first()
                .map_or((plan.manifest_lang(), "ltr"), |row| {
                    (plan.str(row.name), if row.rtl { "rtl" } else { "ltr" })
                })
        });
        let hints = crate::stream::preload_paths(&shell);
        // @ref LLP 1048.007 D4 — a rendered page carries its own rules of the build's analyzed sheet, whatever the
        // plan's locales; a site that renders a page and lacks the sheet or the node tables does not start.
        let base = crate::files::base(&serve.dist).map_err(std::io::Error::other)?;
        let renders = |r: &exact_plan::RoutesRow| r.notfound || r.render != RenderPolicy::Client;
        let (composed, tables) = if js && plan.routes.iter().any(renders) {
            let (at, tables) = crate::files::js_site(&serve.dist, &shell)
                .and_then(|site| {
                    crate::files::same_plan(&serve.dist, &site.1, &plan, rendered).map(|()| site)
                })
                .map_err(std::io::Error::other)?;
            (Some(at.with_base(base.clone())), tables)
        } else {
            Default::default()
        };
        let full = exact_runner::viewport_reads::Reads::of_code(&plan).reads("fullscreen");
        let early = lang.zip(composed.as_ref()).map(|((lang, dir), at)| {
            [true, false].map(|p| page::head_js(&shell, at, lang, dir, p, false, !p && full))
        });
        let content = crate::files::content_files(&serve.dist)
            .into_values()
            .map(|to| format!("/{to}"))
            .collect();
        let auth_callback = crate::files::auth_callback(&serve.dist);
        Ok(Shared {
            serve,
            plan: plan.into(),
            delivery,
            shell,
            csp_policy,
            csp,
            can_set_status,
            route_can_set_status,
            page_headers,
            reads,
            pages: Mutex::new(VecDeque::new()),
            checkpoints: Checkpoints::default(),
            best: Arc::default(),
            variants,
            generations,
            hints,
            content,
            auth_callback,
            base,
            js,
            tables,
            composed,
            early,
        })
    }
}

/// A bound listener, its workers and its queue: [`Server`] and
/// [`MultiServer`] take, answer and drain their connections alike.
struct Pool {
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    /// Renders at once.
    renders: usize,
    /// Requests that may wait for a render before the server answers 503.
    queue: usize,
    /// Each render's deadline, which bounds a drain.
    deadline: Duration,
}

impl Pool {
    /// Bind `127.0.0.1:<port>`; 0 picks one.
    fn bind(port: u16, renders: usize, queue: usize, deadline: Duration) -> std::io::Result<Pool> {
        Ok(Pool {
            listener: TcpListener::bind(("127.0.0.1", port))?,
            stop: Arc::new(AtomicBool::new(false)),
            renders,
            queue,
            deadline,
        })
    }

    fn addr(&self) -> SocketAddr {
        self.listener.local_addr().expect("a bound listener")
    }

    fn stopper(&self) -> Stopper {
        Stopper(self.stop.clone(), self.addr())
    }

    /// Serve until drained ([`Stopper`]): each worker answers its
    /// connections as `work` does.
    fn run(self, work: Arc<impl Work>) -> std::io::Result<()> {
        // The connections waiting, and how many workers are free to take one.
        let waiting = Arc::new((
            Mutex::new((VecDeque::<TcpStream>::new(), 0usize)),
            Condvar::new(),
        ));
        // Closing a connection waits on its peer: one thread does that for
        // every connection, and no worker or accept loop does (crate::linger).
        let closing = crate::linger::Linger::start()?;
        let http_cache = exact_executor::SharedHttpCache::new();
        for _ in 0..self.renders.max(1) {
            let (work, waiting, stop) = (work.clone(), waiting.clone(), self.stop.clone());
            let closer = closing.closer();
            let http_cache = http_cache.clone();
            std::thread::spawn(move || {
                crate::executor::set_http_cache(http_cache);
                let (state, ready) = &*waiting;
                let mut answered = None;
                // Its first render's realm, before any request.
                work.idle();
                loop {
                    // Free for the next request, and the last one's
                    // connection handed off to close, under one lock: a
                    // client that reads the end of its answer finds the
                    // worker free, and a drain that finds every worker free
                    // finds every answer handed off.
                    {
                        let mut state = state.lock().unwrap();
                        if let Some(stream) = answered.take() {
                            closer.close(stream);
                        }
                        state.1 += 1;
                    }
                    let stream = {
                        let mut state = state.lock().unwrap();
                        loop {
                            if let Some(stream) = state.0.pop_front() {
                                state.1 -= 1;
                                break stream;
                            }
                            // Drained: the worker ends, and its thread's
                            // executors with it (their workers count against
                            // the process's native-worker cap).
                            if stop.load(Ordering::SeqCst) {
                                drop(state);
                                crate::shutdown_render_thread();
                                return;
                            }
                            state = ready.wait(state).unwrap();
                        }
                    };
                    let (mut stream, mut keep) = work.handle(stream);
                    // A kept connection's next request: on this worker when
                    // no other connection waits, else behind the ones that
                    // do. Serving it at once let as many connections as
                    // there are workers take every render while the rest
                    // waited (RealWorld at concurrency 64, 12 renders: p95
                    // 2-3x the median).
                    answered = loop {
                        // The page is sent: the render's realm is dropped
                        // now, and the next one made while nothing waits.
                        crate::retire_renders();
                        if state.lock().unwrap().0.is_empty() {
                            work.idle();
                        }
                        if !keep || !crate::stream::idle(&stream, state, &stop) {
                            break Some(stream);
                        }
                        let mut waiting = state.lock().unwrap();
                        if waiting.0.is_empty() {
                            drop(waiting);
                            (stream, keep) = work.handle(stream);
                            continue;
                        }
                        waiting.0.push_back(stream);
                        ready.notify_one();
                        break None;
                    };
                }
            });
        }
        // Accepting blocks; a drain wakes it with a connection of its own
        // (`Stopper::stop`). It polled with a 10 ms sleep before, which an
        // idle macOS process's timer coalescing stretched to 60–70 ms before
        // a request was even accepted (measured, 2026-09-28).
        self.listener.set_nonblocking(false)?;
        // What a full queue answers, made once: plain text, which carries no
        // page's headers.
        let mut busy = Vec::new();
        Response::text(503, "busy\n")
            .header("Cache-Control", "no-store")
            .header("Retry-After", "1")
            .write(&mut busy, false, "", "", false);
        let closer = closing.closer();
        while !self.stop.load(Ordering::SeqCst) {
            let stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(_) => continue,
            };
            if self.stop.load(Ordering::SeqCst) {
                break;
            }
            // Headers and body are separate writes: without this, Nagle can
            // hold the body for the client's delayed ACK.
            let _ = stream.set_nodelay(true);
            // An accepted socket inherits the listener's mode on macOS.
            let _ = stream.set_nonblocking(false);
            let (state, ready) = &*waiting;
            let mut state = state.lock().unwrap();
            if state.0.len() >= state.1 + self.queue {
                drop(state);
                // Answered without reading its request: this thread never
                // waits on a peer, or a slow one would hold every accept.
                closer.refuse(stream, &busy);
                continue;
            }
            state.0.push_back(stream);
            ready.notify_one();
        }
        // Draining: no new connection is taken, and what was taken is
        // answered — within a render's deadline, twice over, and a margin.
        drop(self.listener);
        let renders = self.renders.max(1);
        let until = Instant::now() + self.deadline * 2 + Duration::from_secs(10);
        while Instant::now() < until {
            let state = waiting.0.lock().unwrap();
            if state.0.is_empty() && state.1 == renders {
                break;
            }
            drop(state);
            std::thread::sleep(Duration::from_millis(10));
        }
        waiting.1.notify_all();
        // Every answer is handed off: the closing thread takes each to its
        // end, within its hold, before the server returns.
        drop(closing);
        Ok(())
    }
}

/// The Content-Security-Policy a server over `dist` sends with each page,
/// for an app whose grants are `grants` and whose origin is `origin`
/// (`--origin`): for a site that serves the app's other documents itself,
/// so that every page of the app has one policy. It is the server's own
/// header ([`csp::headers`]): Exact's policy, the shell's head scripts by
/// hash, and the app's `host.web.csp`. An app that also asks for a
/// report-only policy (`host.web.cspReportOnly`) is refused, since this
/// names one header.
pub fn page_policy(grants: &str, dist: &Path, origin: Option<&str>) -> std::io::Result<String> {
    let policy = csp::page_csp(grants, dist, origin).map_err(std::io::Error::other)?;
    if policy.report_only.is_some() {
        return Err(std::io::Error::other(
            "a page policy is one Content-Security-Policy header, not Content-Security-Policy-Report-Only",
        ));
    }
    policy
        .enforce_header()
        .ok_or_else(|| std::io::Error::other("the app's host.web.csp turns its policy off"))
}

/// The dist's shell: `shell.html`, or `index.html` when nothing renders at
/// build.
pub(crate) fn shell_of(dist: &Path) -> std::io::Result<String> {
    ["shell.html", "index.html"]
        .iter()
        .find_map(|name| std::fs::read_to_string(dist.join(name)).ok())
        .ok_or_else(|| std::io::Error::other("the dist has no shell"))
}

/// The request fields that affect a response.
struct Request {
    method: String,
    target: String,
    if_none_match: Option<String>,
    revalidate: bool,
    no_store: bool,
    accepts: Accepts,
    /// A CDN forwarded it (RFC 8586's `CDN-Loop`): its response carries the
    /// surrogate keys.
    cdn: bool,
    /// The SHA-256 (base64) of the dictionary the browser holds for this URL
    /// (`Available-Dictionary`), which a kept page may be compressed against.
    dictionary: Option<String>,
    /// A browser's navigation (`Sec-Fetch-Dest: document`): a rendered page
    /// may go in two parts ([`crate::stream`]).
    navigate: bool,
    /// The client keeps the connection for its next request (HTTP/1.1's
    /// default, unless it said `Connection: close` or sent more than one).
    keep: bool,
    /// What it says of its reader's viewport (LLP 1048.006).
    hints: crate::viewport::Hints,
    faults: Option<String>,
    /// The page launch's seed its server drew for this request (`Exact-Seed`, a whole number below 2^32): the render
    /// boots under it, its checkpoint names it for the runtime that adopts the page (`data-seed`), and the page is
    /// neither kept nor answered from what is kept, since another request's draw is not this one's.
    seed: Option<u32>,
    /// The URL its server was asked for, as that server sees its scheme and host (`Exact-Page-Url`, an absolute
    /// `http(s):` URL, `page_url::named`): the page the render draws, whose origin is the page's own. Only the
    /// embedder in front of this loopback host sends it; without it the page is at `--origin`, or at none.
    page: Option<url::Url>,
    /// The bake it asks a host of many for (`Exact-Bake`, [`MultiServer`]): the key that host holds the bake under.
    /// Only the embedder in front of this loopback host sends it; a host of one bake reads it and does nothing with it.
    bake: Option<String>,
    /// An ephemeral draw token (`Exact-Draw`) from the embedder, forwarded only to `--own-server` on
    /// this render's fetches so the embedder can bind per-draw context without mutating the page URL
    /// or resource arguments. Kept out of every page cache.
    draw: Option<String>,
}

#[derive(Clone)]
struct Response {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
    file: Option<(Arc<std::fs::File>, u64)>,
    /// Already sent, as a flushed page is ([`crate::stream`]); what it holds
    /// is what a buffered render would have answered, for the origin's cache.
    streamed: bool,
    /// Per-page CSP header lines overriding `shared.csp` when buffered HTML
    /// adds inline `<style>` hashes (`style-src-elem`).
    csp: Option<String>,
}

impl Response {
    fn text(status: u16, body: &str) -> Response {
        Response {
            status,
            headers: vec![("Content-Type", "text/plain; charset=utf-8".into())],
            body: body.as_bytes().to_vec(),
            file: None,
            streamed: false,
            csp: None,
        }
    }

    fn header(mut self, name: &'static str, value: impl Into<String>) -> Response {
        self.headers.push((name, value.into()));
        self
    }

    /// `csp`: a page's CSP header lines (`csp::headers`); `page_headers`: the
    /// others it carries.
    fn write(
        &self,
        stream: &mut impl Write,
        head: bool,
        csp: &str,
        page_headers: &str,
        keep: bool,
    ) {
        let connection = if keep { "keep-alive" } else { "close" };
        // Header values can contain app data; refuse the entire response before
        // writing anything, including on the 304 path.
        if self.headers.iter().any(|(_, value)| invalid_header(value)) {
            Response::text(500, "invalid response header\n").write(stream, head, "", "", keep);
            return;
        }
        let reason = match self.status {
            200 => "OK",
            301 => "Moved Permanently",
            304 => "Not Modified",
            308 => "Permanent Redirect",
            400 => "Bad Request",
            404 => "Not Found",
            405 => "Method Not Allowed",
            410 => "Gone",
            500 => "Internal Server Error",
            503 => "Service Unavailable",
            _ => "",
        };
        let mut out = format!("HTTP/1.1 {} {reason}\r\n", self.status);
        let page = self
            .headers
            .iter()
            .any(|(name, value)| *name == "Content-Type" && value.starts_with("text/html"));
        // A 304 carries what updates the copy the client holds (RFC 9110
        // §15.4.5), nothing of the representation's own: its CSP, surrogate
        // keys and length are the stored response's already. Its `Vary` is
        // every one its 200 sends, a page's viewport `Vary` among them.
        if self.status == 304 {
            for (name, value) in &self.headers {
                if matches!(*name, "ETag" | "Cache-Control" | "Vary" | "Expires" | "Age") {
                    let _ = write!(out, "{name}: {value}\r\n");
                }
            }
            if page {
                for line in page_headers.split_inclusive("\r\n") {
                    if line.starts_with("Vary:") {
                        out.push_str(line);
                    }
                }
            }
            let _ = write!(out, "Connection: {connection}\r\n\r\n");
            let _ = stream.write_all(out.as_bytes());
            let _ = stream.flush();
            return;
        }
        for (name, value) in &self.headers {
            let _ = write!(out, "{name}: {value}\r\n");
        }
        // A page's policy. On a script's response a CSP would govern only a
        // worker made from it, and a module worker evaluates the module text
        // it verified against the receipt (LLP 1027.002 D2).
        if page {
            out.push_str(self.csp.as_deref().unwrap_or(csp));
            // A page's own code never reaches a device the app was not
            // granted: the same promise the CSP makes for `connect-src`.
            out.push_str(page_headers);
        }
        // A browser takes the last valid Referrer-Policy, so a response's own (the auth callback's) is the only one.
        if !self
            .headers
            .iter()
            .any(|(name, _)| *name == "Referrer-Policy")
        {
            out.push_str("Referrer-Policy: strict-origin-when-cross-origin\r\n");
        }
        let _ = write!(
            out,
            "X-Content-Type-Options: nosniff\r\nContent-Length: {}\r\nConnection: {connection}\r\n\r\n",
            self.file.as_ref().map_or(self.body.len() as u64, |(_, size)| *size)
        );
        let _ = stream.write_all(out.as_bytes());
        if !head {
            if let Some((file, size)) = &self.file {
                let _ = std::io::copy(&mut file.as_ref().take(*size), stream);
            } else {
                let _ = stream.write_all(&self.body);
            }
        }
        let _ = stream.flush();
    }
}

fn invalid_header(value: &str) -> bool {
    value
        .bytes()
        .any(|byte| byte == 0 || byte == b'\r' || byte == b'\n')
}

/// How long a request's head may take to arrive, from its worker's first
/// read of it.
const HEAD: Duration = Duration::from_secs(5);

/// Answer one request on a connection: the stream, and whether it stays
/// open for the client's next request ([`idle`]); the worker closes it.
fn handle<D: DataSource + 'static, F: Fn() -> D + Sync>(
    mut stream: TcpStream,
    shared: &Shared,
    data: &F,
) -> (TcpStream, bool) {
    let Some(request) = accept(&mut stream) else {
        return (stream, false);
    };
    answer(&request, &mut stream, shared, data);
    (stream, request.keep)
}

/// A connection's next request. A head that is not one is answered 400, in
/// plain text, which carries no page's headers, and is `None`: the worker
/// closes the connection.
fn accept(stream: &mut TcpStream) -> Option<Request> {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let request = read_request(stream, HEAD).ok();
    if request.is_none() {
        Response::text(400, "bad request\n").write(stream, false, "", "", false);
    }
    request
}

/// Answer `request` on its connection as `shared`'s app answers it, with
/// its renders' sources from `data`.
fn answer<D: DataSource + 'static, F: Fn() -> D + Sync>(
    request: &Request,
    stream: &mut TcpStream,
    shared: &Shared,
    data: &F,
) {
    let head = request.method == "HEAD";
    let response = if request.method != "GET" && !head {
        Response::text(405, "GET or HEAD\n").header("Allow", "GET, HEAD")
    } else {
        finish(respond(request, shared, data, Some(&mut *stream)), request)
    };
    if !response.streamed {
        response.write(
            stream,
            head,
            &shared.csp,
            &shared.page_headers,
            request.keep,
        );
    }
}

/// A response as the client accepts it (D11): a page, the sitemap or any
/// other body made for this request, compressed now — brotli, else gzip —
/// with the encoding in its ETag, and a 304 when the client holds that
/// representation. A dist file carries its own `Vary` and made variant.
/// The surrogate keys go only to a CDN, which purges by them; a browser
/// never reads them.
fn finish(mut response: Response, request: &Request) -> Response {
    if response.streamed {
        return response;
    }
    if !request.cdn {
        response
            .headers
            .retain(|(name, _)| !matches!(*name, "Surrogate-Key" | "Cache-Tag"));
    }
    let kind = response
        .headers
        .iter()
        .find(|(name, _)| *name == "Content-Type")
        .map_or("", |(_, value)| value.as_str());
    let made = response.headers.iter().any(|(name, _)| *name == "Vary");
    if response.status == 304 || response.file.is_some() || made || !encode::compressible(kind) {
        return response;
    }
    response.headers.push(("Vary", "Accept-Encoding".into()));
    if let Some((encoding, body)) = encode::now(&response.body, request.accepts) {
        encoded(&mut response, encoding.name(), body);
    }
    if response.status == 200
        && response.headers.iter().any(|(name, value)| {
            *name == "ETag" && encode::none_match(request.if_none_match.as_deref(), value)
        })
    {
        response.status = 304;
    }
    response
}

/// `body` as `response`'s content in `encoding`, which its ETag names. A page
/// compressed as it was sent and one made at the best share their tag: they
/// decode to the same bytes, and the server sends no ranges.
fn encoded(response: &mut Response, encoding: &'static str, body: Vec<u8>) {
    response.body = body;
    response.headers.push(("Content-Encoding", encoding.into()));
    for (name, value) in &mut response.headers {
        if *name == "ETag" {
            *value = format!("{}-{encoding}\"", value.trim_end_matches('"'));
        }
    }
}

/// Of `locations`, the ones a crawler may index, as the build's sitemap
/// keeps them: each is answered as a request is (a cached page from the
/// origin's cache), and a page that is gone, failed, or says `noindex` is
/// left out. A page at its deadline stays: it exists, and asks to be read
/// again. Renders run `--renders` at a time.
fn indexed<D: DataSource + 'static, F: Fn() -> D + Sync>(
    shared: &Shared,
    data: &F,
    locations: Vec<String>,
) -> Vec<String> {
    // Each batch's threads render what this one does: its bake, from its files.
    let (bake, assets) = crate::bake_scope();
    let keep = |location: &String| {
        let request = Request {
            method: "GET".into(),
            target: with_base(location, &shared.base),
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
        let response = crate::with_bake(&bake, assets.clone(), || {
            respond(&request, shared, data, None)
        });
        let noindex = response.headers.iter().any(|(name, value)| {
            *name == "X-Robots-Tag" && value.to_ascii_lowercase().contains("noindex")
        });
        matches!(response.status, 200 | 503) && !noindex
    };
    let mut kept = Vec::with_capacity(locations.len());
    for batch in locations.chunks(shared.serve.renders.max(1)) {
        let verdicts: Vec<bool> = std::thread::scope(|scope| {
            let running: Vec<_> = batch
                .iter()
                .map(|location| scope.spawn(move || keep(location)))
                .collect();
            running
                .into_iter()
                .map(|handle| handle.join().unwrap_or(false))
                .collect()
        });
        kept.extend(
            batch
                .iter()
                .zip(verdicts)
                .filter(|(_, keep)| *keep)
                .map(|(location, _)| location.clone()),
        );
    }
    kept
}

/// Read a request's head, `within` that long of now however its bytes are
/// paced: a timeout on each read alone lets a peer that sends a byte at a
/// time hold a worker for hours, and no render's deadline has begun.
fn robots_response(shared: &Shared) -> Response {
    // Neutral until hosting decides a crawler policy (LLP 1048 §9.9).
    let sitemap = shared
        .serve
        .origin
        .as_deref()
        .map_or(String::new(), |origin| {
            format!(
                "Sitemap: {}{}sitemap.xml\n",
                origin.trim_end_matches('/'),
                shared.base
            )
        });
    let lifetime = shared.serve.lifetime.as_secs();
    Response::text(
        200,
        &format!("User-agent: *\nAllow: {}\n{sitemap}", shared.base),
    )
    .header(
        "Cache-Control",
        format!("public, max-age=0, s-maxage={lifetime}"),
    )
}

fn respond<D: DataSource + 'static, F: Fn() -> D + Sync>(
    request: &Request,
    shared: &Shared,
    data: &F,
    early: Option<&mut TcpStream>,
) -> Response {
    let (raw_path, raw_query) = request
        .target
        .split_once('?')
        .map_or((request.target.as_str(), None), |(path, query)| {
            (path, Some(query))
        });
    // Do not reflect a URL spelling that browsers can reinterpret as an origin
    // into Location. Dot segments follow the canonicalizer; check escapes too.
    let safe = percent_decode(raw_path, true)
        .is_some_and(|decoded| !decoded.contains('\\') && !decoded.chars().any(char::is_control));
    if !safe {
        return Response::text(400, "bad path\n");
    }
    if shared.base != "/" {
        if raw_path == shared.base.trim_end_matches('/') {
            let location = match raw_query {
                Some(query) => format!("{}?{query}", shared.base),
                None => shared.base.clone(),
            };
            return Response::text(308, "moved\n")
                .header("Location", location)
                .header("Cache-Control", "no-store");
        }
        // Crawlers and deep-link association protocols discover these at origin root.
        if matches!(
            raw_path,
            "/.well-known/apple-app-site-association" | "/.well-known/assetlinks.json"
        ) {
            if !shared.serve.pages_only {
                if let Some(response) = files::response(request, shared, raw_path) {
                    return response;
                }
            }
            return Response::text(404, "not found\n").header("Cache-Control", "no-store");
        }
        if raw_path == "/robots.txt" {
            return robots_response(shared);
        }
    }
    let Some(target) = strip_base(&request.target, &shared.base) else {
        return Response::text(404, "not found\n").header("Cache-Control", "no-store");
    };
    let path = target.split_once('?').map_or(target, |(path, _)| path);
    if path == "/.exact/health" {
        return Response::text(200, "ok\n").header("Cache-Control", "no-store");
    }
    if let Some(response) = deferred::response(path, &shared.checkpoints) {
        return response;
    }
    // An authored route at a crawler file's path is the app's page, not the generated file.
    let crawler = matches!(path, "/robots.txt" | "/sitemap.xml")
        && !shared
            .plan
            .routes
            .iter()
            .any(|r| !r.notfound && canonical_location(shared.plan.str(r.pattern)) == path);
    if crawler && path == "/sitemap.xml" {
        return sitemap::sitemap(shared, data, &shared.base);
    }
    if crawler && path == "/robots.txt" {
        return robots_response(shared);
    }
    if !shared.serve.pages_only {
        if let Some(response) = files::response(request, shared, path) {
            return response;
        }
    }
    // One URL per page: any other spelling redirects to the canonical one.
    let canonical = canonical_location(target);
    if canonical != target {
        return Response::text(301, "moved\n")
            .header("Location", with_base(&canonical, &shared.base));
    }
    let route = route_at(&shared.plan, target);
    let policy = route.map(|r| r.render);
    let notfound = route.is_some_and(|r| r.notfound);
    let route_can_set_status = route
        .and_then(|r| {
            shared
                .plan
                .routes
                .iter()
                .position(|row| std::ptr::eq(row, r))
        })
        .and_then(|idx| shared.route_can_set_status.get(idx).copied())
        .unwrap_or(shared.can_set_status);
    // A file the dist doesn't have (a browser's `/favicon.ico`, an old
    // script) is a plain 404: the not-found document is for readers, and
    // rendering it cost 22 ms and 36 KB a visit (Interview's measurement).
    if notfound && asset_shaped(path) {
        return Response::text(404, "not found\n")
            .header("Cache-Control", "public, max-age=0, s-maxage=60");
    }
    if !notfound && matches!(policy, None | Some(RenderPolicy::Client)) {
        return Response {
            status: 200,
            headers: vec![
                ("Content-Type", "text/html; charset=utf-8".into()),
                ("Cache-Control", "no-cache".into()),
            ],
            body: shared.shell.clone().into_bytes(),
            file: None,
            streamed: false,
            csp: None,
        };
    }
    if policy != Some(RenderPolicy::Cached)
        || shared.serve.lifetime.is_zero()
        || request.no_store
        || faults::driven(request, shared)
    {
        return document(
            request,
            target,
            policy,
            notfound,
            route_can_set_status,
            shared,
            data,
            early,
        );
    }
    // A dictionary the browser holds and names itself (D11). A CDN's request
    // never gets one: the CDN would keep the body for browsers without it.
    let wanted = request
        .dictionary
        .as_deref()
        .filter(|_| !request.cdn && request.accepts.dcb());
    let class = shared.reads.class(&request.hints, shared.serve.viewport);
    let req_started = Instant::now();
    let against;
    {
        let mut pages = shared.pages.lock().unwrap();
        pages.retain(|page| page.created.elapsed() < shared.serve.lifetime);
        let page = if request.revalidate {
            None
        } else {
            pages
                .iter()
                .find(|page| page.target == request.target && page.class == class)
        };
        let Some(page) = page else {
            drop(pages);
            return render_kept(
                request,
                target,
                policy,
                notfound,
                route_can_set_status,
                wanted,
                shared,
                data,
                early,
            );
        };
        let mut response = page
            .response
            .clone()
            .header("Age", page.created.elapsed().as_secs().to_string());
        if shared.serve.server_timing {
            response.headers.push((
                "Server-Timing",
                format!(
                    "cache;desc=\"hit\", exact-total;dur={:.2}",
                    req_started.elapsed().as_secs_f64() * 1000.0
                ),
            ));
        }
        let dictionary = wanted.and_then(|hash| match page.pairs.get(hash) {
            Some(made) => Some(Err(made.clone())),
            None => pages
                .iter()
                .find(|kept| kept.hash == hash)
                .map(|kept| Ok(kept.response.body.clone())),
        });
        match dictionary {
            Some(Err(Some(body))) => {
                return dictionary_compressed(response, body, request, &shared.base)
            }
            Some(Ok(dictionary)) => against = (response, page.hash.clone(), dictionary),
            _ => return plain(response, page.best.get(), request, &shared.base),
        }
    }
    let (response, hash, dictionary) = against;
    pair(response, &hash, &dictionary, request, shared)
}

/// A miss on a kept route: render, keep the page, and send it as the other
/// kept pages go.
#[allow(clippy::too_many_arguments)]
fn render_kept<D: DataSource + 'static, F: Fn() -> D + Sync>(
    request: &Request,
    location: &str,
    policy: Option<RenderPolicy>,
    notfound: bool,
    route_can_set_status: bool,
    wanted: Option<&str>,
    shared: &Shared,
    data: &F,
    early: Option<&mut TcpStream>,
) -> Response {
    // Render without holding the cache lock. A concurrent miss may render too;
    // it never delays an unrelated route or holds a module realm in the cache.
    let unconditional = Request {
        method: request.method.clone(),
        target: request.target.clone(),
        if_none_match: None,
        revalidate: true,
        no_store: false,
        accepts: request.accepts,
        cdn: request.cdn,
        dictionary: None,
        navigate: request.navigate && request.if_none_match.is_none(),
        keep: request.keep,
        hints: request.hints,
        faults: request.faults.clone(),
        seed: request.seed,
        page: request.page.clone(),
        bake: request.bake.clone(),
        draw: request.draw.clone(),
    };
    let mut response = document(
        &unconditional,
        location,
        policy,
        notfound,
        route_can_set_status,
        shared,
        data,
        early,
    );
    // Keep no page sent `no-store`, such as one whose render drew randomness
    let unkept = response
        .headers
        .iter()
        .any(|(name, value)| *name == "Cache-Control" && value == "no-store");
    if response.status != 200 || response.body.len() > MAX_CACHE_BYTES || unkept {
        if response.status == 200 && identity(&response, request) {
            response.status = 304;
        }
        return response;
    }
    let hash = {
        use sha2::{Digest, Sha256};
        exact_data::envelope::base64(&Sha256::digest(&response.body))
    };
    let dictionary = {
        let mut pages = shared.pages.lock().unwrap();
        let class = shared.reads.class(&request.hints, shared.serve.viewport);
        pages.retain(|page| page.target != request.target || page.class != class);
        while pages.len() >= MAX_CACHED_PAGES || over(&pages, response.body.len()) {
            pages.pop_front();
        }
        // This response goes out compressed as it is sent; later hits get the
        // best, made here once, off every request's path.
        let best = Arc::new(OnceLock::new());
        shared.best.make(&best, response.body.clone());
        let dictionary = wanted.and_then(|wanted| {
            (wanted == hash).then(|| response.body.clone()).or_else(|| {
                pages
                    .iter()
                    .find(|kept| kept.hash == wanted)
                    .map(|kept| kept.response.body.clone())
            })
        });
        let mut cached_response = Response {
            streamed: false,
            ..response.clone()
        };
        cached_response
            .headers
            .retain(|(name, _)| *name != "Server-Timing");
        pages.push_back(CachedPage {
            target: request.target.clone(),
            class,
            created: Instant::now(),
            response: cached_response,
            best,
            hash: hash.clone(),
            pairs: HashMap::new(),
        });
        dictionary
    };
    if response.streamed {
        return response;
    }
    match dictionary {
        Some(dictionary) => pair(response, &hash, &dictionary, request, shared),
        None => plain(response, None, request, &shared.base),
    }
}

/// Say that a kept page may be a dictionary for the site's next documents
/// (Compression Dictionary Transport). A CDN's request doesn't hear it.
use crate::csp;
#[cfg(test)]
use csp::csp;

#[path = "serve_http.rs"]
mod http;
use http::*;
#[path = "serve_document.rs"]
mod document;
use document::{document, keys};
#[path = "serve_head_flags.rs"]
mod head_flags;
use head_flags::plan_head_flags;

#[cfg(test)]
#[path = "serve_tests.rs"]
mod tests;

#[path = "sitemap.rs"]
mod sitemap;

#[path = "multi.rs"]
mod multi;
pub use multi::{BakeSource, LoadedBake, MultiServe, MultiServer};

#[cfg(test)]
#[path = "serve_warm_tests.rs"]
mod warm_tests;

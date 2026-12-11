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
    fn load(
        serve: Serve,
        plan: Plan,
        grants: &str,
        rendered: &str,
    ) -> std::io::Result<Shared> {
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
fn read_request(stream: &mut TcpStream, within: Duration) -> Result<Request, ()> {
    let until = Instant::now() + within;
    let mut bytes = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(());
        }
        let _ = stream.set_read_timeout(Some(left));
        let n = stream.read(&mut chunk).map_err(|_| ())?;
        if n == 0 || bytes.len() + n > 128 << 10 {
            return Err(());
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    // Bytes past the head are a second request sent before this one's
    // answer (pipelining): answered by closing, as before keep-alive.
    let end = bytes.windows(4).position(|w| w == b"\r\n\r\n").ok_or(())? + 4;
    let pipelined = bytes.len() > end;
    let text = String::from_utf8(bytes).map_err(|_| ())?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().ok_or(())?.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (first.next(), first.next(), first.next(), first.next())
    else {
        return Err(());
    };
    if !version.starts_with("HTTP/1.")
        || !target.starts_with('/')
        || target.chars().any(char::is_control)
    {
        return Err(());
    }
    let headers: Vec<_> = lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(':'))
        .collect();
    let faults = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("x-exact-faults"));
    // A 64 KiB table expands in base64; ordinary request fields retain their 16 KiB bound.
    if end.saturating_sub(faults.map_or(0, |(name, value)| name.len() + value.len() + 3)) > 16 << 10
    {
        return Err(());
    }
    let faults = faults.map(|(_, value)| value.trim().to_string());
    let if_none_match = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("if-none-match"))
        .map(|(_, value)| value.trim().to_string());
    let revalidate = headers.iter().any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("cache-control")
            && value.split(',').any(|part| {
                matches!(
                    part.trim().to_ascii_lowercase().as_str(),
                    "no-cache" | "no-store" | "max-age=0"
                )
            })
    });
    let no_store = headers.iter().any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("cache-control")
            && value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("no-store"))
    });
    let accepts = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("accept-encoding"))
        .map_or_else(Accepts::default, |(_, value)| Accepts::parse(value));
    let cdn = headers
        .iter()
        .any(|(name, _)| name.trim().eq_ignore_ascii_case("cdn-loop"));
    // A structured field's byte sequence: `:<base64>:`.
    let dictionary = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("available-dictionary"))
        .and_then(|(_, value)| value.trim().strip_prefix(':')?.strip_suffix(':'))
        .map(str::to_string);
    let navigate = headers.iter().any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("sec-fetch-dest")
            && value.trim().eq_ignore_ascii_case("document")
    });
    let close = headers.iter().any(|(name, value)| {
        name.trim().eq_ignore_ascii_case("connection")
            && value
                .split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("close"))
    });
    let keep = version == "HTTP/1.1" && !close && !pipelined && matches!(method, "GET" | "HEAD");
    let seed = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("exact-seed"))
        .and_then(|(_, value)| value.trim().parse::<u32>().ok());
    let page = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("exact-page-url"))
        .and_then(|(_, value)| crate::page_url::named(value));
    let bake = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case("exact-bake"))
        .map(|(_, value)| value.trim())
        .filter(|key| !key.is_empty())
        .map(str::to_string);
    let draw = headers
        .iter()
        .find(|(name, _)| name.trim().eq_ignore_ascii_case(crate::own_server::DRAW_HEADER))
        .map(|(_, value)| value.trim())
        .filter(|token| !token.is_empty() && !token.chars().any(char::is_control))
        .map(str::to_string);
    Ok(Request {
        faults,
        keep,
        seed,
        page,
        bake,
        hints: crate::viewport::Hints::parse(&headers),
        method: method.to_string(),
        target: target.to_string(),
        if_none_match,
        revalidate,
        no_store: no_store || seed.is_some() || draw.is_some(),
        draw,
        accepts,
        cdn,
        dictionary,
        navigate: navigate && version == "HTTP/1.1",
    })
}

/// Strip `base` from an incoming request target, returning an app-relative
/// path and query beginning with `/`, or `None` when outside the mount.
fn strip_base<'a>(target: &'a str, base: &str) -> Option<&'a str> {
    if base == "/" {
        return Some(target);
    }
    target.starts_with(base).then(|| &target[base.len() - 1..])
}

/// Prefix an app-relative location with `base` (`/` leaves it unchanged).
fn with_base(location: &str, base: &str) -> String {
    if base == "/" {
        location.to_owned()
    } else {
        format!("{}{location}", base.trim_end_matches('/'))
    }
}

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
fn as_dictionary(response: &mut Response, request: &Request, base: &str) {
    if !request.cdn {
        response.headers.push((
            "Use-As-Dictionary",
            format!("match=\"{base}*\", match-dest=(\"document\")"),
        ));
    }
}

/// A kept page as `finish` sends it, or as its best variant once that is
/// made, whose 304 is decided here: `finish` leaves a response with its
/// `Vary` as it is.
fn plain(
    mut response: Response,
    best: Option<&encode::Best>,
    request: &Request,
    base: &str,
) -> Response {
    if let Some(tag) = held_tag(&response, request) {
        return not_modified(response, tag);
    }
    as_dictionary(&mut response, request, base);
    if let Some((encoding, body)) = best.and_then(|best| best.pick(request.accepts)) {
        response.headers.push(("Vary", "Accept-Encoding".into()));
        encoded(&mut response, encoding.name(), body.to_vec());
    }
    response
}

/// Of a kept page's encodings' tags, the one the request holds. They all
/// decode to the same bytes, so a client holding any has the page: a
/// browser back with a dictionary still gets its 304.
fn held_tag(response: &Response, request: &Request) -> Option<String> {
    let (_, tag) = response.headers.iter().find(|(name, _)| *name == "ETag")?;
    let tag = tag.trim_end_matches('"');
    ["", "-br", "-gzip", "-dcb"]
        .into_iter()
        .map(|coding| format!("{tag}{coding}\""))
        .find(|held| encode::none_match(request.if_none_match.as_deref(), held))
}

/// A 304 for a kept page the client holds as `tag`, which it keeps.
fn not_modified(mut response: Response, tag: String) -> Response {
    let vary = if tag.ends_with("-dcb\"") {
        "Accept-Encoding, Available-Dictionary"
    } else {
        "Accept-Encoding"
    };
    for (name, value) in &mut response.headers {
        if *name == "ETag" {
            value.clone_from(&tag);
        }
    }
    response.headers.push(("Vary", vary.into()));
    response.status = 304;
    response
}

/// Whether the request's `If-None-Match` is the page's own ETag, as a client
/// that took it uncompressed holds it.
fn identity(response: &Response, request: &Request) -> bool {
    response
        .headers
        .iter()
        .any(|(name, value)| *name == "ETag" && request.if_none_match.as_ref() == Some(value))
}

/// A kept page as `dcb` against the dictionary its request named, with its
/// own ETag and a `Vary` that names the dictionary.
fn dictionary_compressed(
    mut response: Response,
    body: Vec<u8>,
    request: &Request,
    base: &str,
) -> Response {
    if let Some(tag) = held_tag(&response, request) {
        return not_modified(response, tag);
    }
    response
        .headers
        .push(("Vary", "Accept-Encoding, Available-Dictionary".into()));
    encoded(&mut response, "dcb", body);
    as_dictionary(&mut response, request, base);
    response
}

/// `response`, a kept page whose hash is `page`, against `dictionary`, which
/// the request named: compressed now, as a page is as it is sent, and kept
/// beside the page's other variants, inside the cache's budget.
fn pair(
    response: Response,
    page: &str,
    dictionary: &[u8],
    request: &Request,
    shared: &Shared,
) -> Response {
    use sha2::{Digest, Sha256};
    let made = encode::against(
        &response.body,
        dictionary,
        &Sha256::digest(dictionary).into(),
    );
    {
        let mut pages = shared.pages.lock().unwrap();
        let named = request.dictionary.clone().unwrap_or_default();
        if let Some(kept) = pages
            .iter_mut()
            .find(|kept| kept.target == request.target && kept.hash == page)
        {
            kept.pairs.insert(named, made.clone());
        }
        while over(&pages, 0) {
            pages.pop_front();
        }
    }
    match made {
        Some(body) => dictionary_compressed(response, body, request, &shared.base),
        None => plain(response, None, request, &shared.base),
    }
}

/// Large assets bypass compression and memory caches. Hash in a fixed buffer
/// for a content validator, rewind, then copy to the socket in a fixed buffer.
/// As with every response, slow clients occupy one bounded worker until timeout.
fn stream_file(path: &Path, kind: &str, request: &Request) -> Option<Response> {
    use sha2::{Digest, Sha256};
    let mut file = std::fs::File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut hash = Sha256::new();
    let mut buffer = [0u8; 64 * 1024];
    let mut remaining = size;
    while remaining > 0 {
        let capacity = remaining.min(buffer.len() as u64) as usize;
        let count = file.read(&mut buffer[..capacity]).ok()?;
        if count == 0 {
            return None;
        }
        hash.update(&buffer[..count]);
        remaining -= count as u64;
    }
    file.rewind().ok()?;
    let etag = format!("\"{:x}\"", hash.finalize());
    let fresh = encode::none_match(request.if_none_match.as_deref(), &etag);
    Some(Response {
        status: if fresh { 304 } else { 200 },
        headers: vec![
            ("Content-Type", kind.into()),
            ("Cache-Control", "no-cache".into()),
            ("ETag", etag),
        ],
        body: Vec::new(),
        file: Some((Arc::new(file), size)),
        streamed: false,
        csp: None,
    })
}

/// Whether a query asks for agent mode: its first `agent`, as
/// `URLSearchParams.get` reads it, is empty or `1` (LLP 1069.007 D2).
fn asks_agent(query: &str) -> bool {
    url::form_urlencoded::parse(query.as_bytes())
        .find(|(key, _)| key == "agent")
        .is_some_and(|(_, value)| value.is_empty() || value == "1")
}

/// `render`, booting under the page launch's `seed` when its server drew one ([`Request::seed`]), else under the
/// render's default launch (seed 0).
fn seeded<T>(seed: Option<u32>, render: impl FnOnce() -> T) -> T {
    match seed {
        Some(seed) => exact_runner::time::launching_with(
            exact_runner::time::Launch {
                place: Some(exact_runner::time::Place {
                    seed: f64::from(seed),
                    ..Default::default()
                }),
                ..exact_runner::time::Launch::NONE
            },
            render,
        ),
        None => render(),
    }
}

#[allow(clippy::too_many_arguments)]
fn document<D: DataSource + 'static, F: Fn() -> D + Sync>(
    request: &Request,
    location: &str,
    policy: Option<RenderPolicy>,
    notfound: bool,
    route_can_set_status: bool,
    shared: &Shared,
    data: &F,
    early: Option<&mut TcpStream>,
) -> Response {
    let faults = match faults::launch(request, shared) {
        Ok(table) => table,
        Err(reply) => return reply,
    };
    let serve = &shared.serve;
    let started = Instant::now();
    // The reader's viewport, when the plan reads one (LLP 1048.006).
    let viewport = shared.reads.viewport(&request.hints, serve.viewport);
    let site = Site {
        name: &serve.name,
        origin: serve.origin.as_deref(),
        base: &shared.base,
    };
    let checkpoints = (faults.is_none() && deferred::kept(policy, serve.inline_checkpoints))
        .then_some(&shared.checkpoints);
    // @ref LLP 1071 D6 — the early flush (crate::stream): a browser's
    // navigation gets the page's head now; its rest follows the render.
    // Routes that bind `head status=` buffer so true 404/410/503 HTTP status
    // codes are returned rather than a committed 200 head.
    let js = shared.js && !notfound && !route_can_set_status && request.method == "GET";
    let preload = crate::page::preloads_early(&shared.plan, location);
    let mut early = early.filter(|_| js && faults.is_none());
    if let Some(out) = early.as_deref_mut().filter(|_| request.cdn && preload) {
        crate::stream::hint(out, &shared.hints);
    }
    let head = shared
        .early
        .as_ref()
        .zip(shared.composed.as_ref())
        .filter(|_| request.navigate && !request.cdn && request.if_none_match.is_none())
        .zip(early)
        .map(|((heads, at), out)| (at, heads[usize::from(!preload)].clone(), out));
    let mut flush = head.map(|(at, head, out)| {
        if preload {
            crate::stream::hint(out, &shared.hints);
        }
        // A page an embedder's `Exact-Draw` names is the reader's alone, as its
        // buffered answer says below; its head goes out before that answer.
        let cache = if policy == Some(RenderPolicy::Request) || request.draw.is_some() {
            "no-store"
        } else {
            "private, no-cache"
        };
        let early_headers = if serve.server_timing {
            format!(
                "{}Server-Timing: exact-head;dur={:.2}, exact-stream;desc=\"early\"\r\n",
                shared.page_headers,
                started.elapsed().as_secs_f64() * 1000.0
            )
        } else {
            shared.page_headers.clone()
        };
        let flush = crate::stream::Flush::open(
            out,
            &head,
            cache,
            request.accepts,
            &shared.csp,
            &early_headers,
            request.keep,
        );
        (flush, head, at)
    });
    // A flushed JavaScript page whose plan allows it is written from its
    // runner's instance tree and sent as it is written (LLP 1048.004).
    let mut streamed_body = false;
    // The page this render draws (`page_url`): the URL its embedder named, else this location at `--origin`,
    // with the embedder's `Exact-Draw` token for its requests to the own server.
    let drawn = crate::page_url::Drawing {
        url: request.page.clone(),
        draw: request.draw.clone(),
    };
    let rendered = seeded(request.seed, || crate::page_url::drawing(drawn, || std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut projection = Projection::Auto;
        if let Some((out, head, at)) = flush.as_mut() {
            let mut send = |bytes: &[u8]| out.send(bytes);
            let late = |activate: exact_plan::ActivatePolicy| !preload && crate::page::preloaded(activate);
            if let Some(page) = crate::direct::render_js(
                &shared.plan,
                data,
                viewport,
                location,
                &site,
                serve.deadline,
                &shared.delivery,
                &shared.shell,
                at,
                late,
                MAX_PAGE.saturating_sub(head.len()),
                checkpoints,
                Some(&shared.tables),
                &mut send,
            )? {
                streamed_body = true;
                return Ok((page.rendered, head.clone() + &page.body, 0.0));
            }
            // The direct writer requires a kernel; do not settle without one again.
            projection = Projection::Kernel;
        }
        // A JavaScript page drops the document's view ids (page::for_runtime).
        let ids = if shared.js { Ids::Any } else { Ids::Runtime };
        render_with_faults_at(
            &shared.plan,
            data,
            viewport,
            location,
            &site,
            serve.deadline,
            ids,
            projection,
            crate::render_time(),
            &shared.delivery,
            faults.as_ref(),
            shared.js.then_some(&shared.tables),
            Some(&shared.shell),
        )
        .and_then(|rendered| {
            let style_started = Instant::now();
            let html = match &flush {
                Some((_, head, at)) => {
                    let late = !preload && crate::page::preloaded(rendered.activate);
                    head.clone()
                        + &crate::page::body_js_whole(
                            &shared.shell,
                            at,
                            &rendered,
                            late,
                            false,
                            checkpoints,
                        )
                }
                None => match &shared.composed {
                    Some(at) => crate::page::page_with(&shared.shell, at, &rendered, checkpoints),
                    None => page::page_at(&shared.shell, &rendered, checkpoints)?,
                },
            };
            let style_ms = style_started.elapsed().as_secs_f64() * 1000.0;
            if html.len() > MAX_PAGE {
                return Err(format!("the page is {} bytes", html.len()));
            }
            Ok((rendered, html, style_ms))
        })
    }))))
    .unwrap_or_else(|_| Err("the render panicked".into()));
    let ms = started.elapsed().as_secs_f64() * 1000.0;
    let (rendered, html, mut style_ms) = match rendered {
        Ok(done) => done,
        Err(error) => {
            crate::log(format_args!(
                "render {location} 500 {ms:.1}ms error={error:?}"
            ));
            if let Some((mut flush, _, _)) = flush {
                flush.send(UNAVAILABLE_AFTER_HEAD.as_bytes());
                flush.end();
                return Response {
                    streamed: true,
                    ..Response::text(500, "")
                };
            }
            return Response {
                status: 500,
                headers: vec![
                    ("Content-Type", "text/html; charset=utf-8".into()),
                    ("Cache-Control", "no-store".into()),
                ],
                file: None,
                streamed: false,
                csp: None,
                body: b"<!doctype html>\n<title>Unavailable</title>\n<p>This page couldn't be rendered.</p>\n".to_vec(),
            };
        }
    };
    let status = rendered.status(notfound);
    crate::log(format_args!(
        "render {location} {status} {ms:.1}ms answers={} pending={} bytes={}{}",
        rendered.state.answers.len(),
        rendered.state.pending.len(),
        html.len(),
        match (flush.is_some(), streamed_body) {
            (true, true) => " flushed streamed",
            (true, false) => " flushed",
            _ => "",
        }
    ));
    let streamed = flush.is_some();
    if let Some((mut flush, head, _)) = flush.take() {
        if !streamed_body {
            flush.send(&html.as_bytes()[head.len()..]);
        }
        flush.end();
    }
    let kept = policy == Some(RenderPolicy::Cached)
        && !serve.lifetime.is_zero()
        && !request.no_store
        && !rendered.drew;
    let response_csp = if !streamed || kept {
        let hash_started = Instant::now();
        let extra = csp::extract_inline_style_hashes(&html);
        let out = if extra.is_empty() {
            None
        } else {
            let lines = shared
                .csp_policy
                .with_extra_style_hashes(&extra)
                .header_lines();
            (lines != shared.csp).then_some(lines)
        };
        style_ms += hash_started.elapsed().as_secs_f64() * 1000.0;
        out
    } else {
        None
    };
    let mut response = Response {
        status,
        headers: vec![("Content-Type", "text/html; charset=utf-8".into())],
        body: html.into_bytes(),
        file: None,
        streamed: false,
        csp: response_csp,
    };
    if !streamed && serve.server_timing {
        let cache_desc = if policy == Some(RenderPolicy::Cached) && !serve.lifetime.is_zero() {
            "miss"
        } else {
            "bypass"
        };
        let total_ms = started.elapsed().as_secs_f64() * 1000.0;
        response.headers.push((
            "Server-Timing",
            format!(
                "cache;desc=\"{cache_desc}\", exact-settle;dur={:.2}, exact-project;dur={:.2}, exact-style;dur={:.2}, exact-total;dur={:.2}",
                rendered.settle_ms, rendered.project_ms, style_ms, total_ms
            ),
        ));
    }
    let lifetime = serve.lifetime.as_secs();
    match status {
        503 => {
            response.headers.push(("Cache-Control", "no-store".into()));
            response.headers.push(("Retry-After", "1".into()));
        }
        // A page whose render drew randomness is the reader's alone, whatever
        // its status, as a draw is the device's (LLP 1069.005 D2); a page with a
        // failed resource or an embedder draw token is the reader's alone too,
        // so the next render asks again
        _ if rendered.drew || faults.is_some() || request.draw.is_some() || !rendered.failed.is_empty() => {
            response.headers.push(("Cache-Control", "no-store".into()));
        }
        404 | 410 => {
            response
                .headers
                .push(("Cache-Control", "public, max-age=0, s-maxage=60".into()));
        }
        _ if policy == Some(RenderPolicy::Request) => {
            response.headers.push(("Cache-Control", "no-store".into()));
        }
        _ => response.headers.push((
            "Cache-Control",
            format!("public, max-age=0, s-maxage={lifetime}, stale-while-revalidate={lifetime}"),
        )),
    }
    if let Some(robots) = &rendered.document.head.robots {
        response.headers.push(("X-Robots-Tag", robots.clone()));
    }
    // Said to whatever serves the page on (a site's server), which then keeps
    // nothing of it either.
    if !rendered.failed.is_empty() {
        response
            .headers
            .push((FAILED_HEADER, rendered.failed.join(" ")));
    }
    response.streamed = streamed;
    // A flushed page's head went out before the render: its headers are
    // sent, so what follows reaches only the origin's cache, which keeps a
    // flushed 200 of a cached route. A page nothing keeps skips it (the
    // page's SHA-256 was ~3% of RealWorld's CPU per page).
    if streamed && !kept {
        return response;
    }
    let keys = keys(&rendered);
    if !keys.is_empty() {
        response.headers.push(("Surrogate-Key", keys.join(" ")));
        response.headers.push(("Cache-Tag", keys.join(",")));
    }
    if status != 503 {
        let tag = format!("\"{}\"", &hex(&response.body)[..32]);
        if request.if_none_match.as_deref() == Some(tag.as_str()) {
            response.status = 304;
        }
        response.headers.push(("ETag", tag));
    }
    response
}

/// The header naming the resources a page's render failed to get
/// ([`Rendered::failed`]), space-separated; a page that carries it is
/// `no-store` and never kept at the origin.
pub(crate) const FAILED_HEADER: &str = "Exact-Failed";

/// What a flushed page's rest is when its render fails: the 500's text,
/// after the head ([`crate::stream`]).
const UNAVAILABLE_AFTER_HEAD: &str =
    "<title>Unavailable</title>\n<p>This page couldn't be rendered.</p>\n";

/// The surrogate keys (D11): each answer's source, and its source with a
/// digest of its arguments — `post` purges every post page, `post:<hex>`
/// the pages that showed that one.
fn keys(rendered: &Rendered) -> Vec<String> {
    let mut keys = Vec::new();
    for (_, source, args, _) in &rendered.state.answers {
        let bytes = exact_plan::Value::list(args.clone()).to_bytes();
        for key in [source.clone(), format!("{source}:{}", &hex(&bytes)[..16])] {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

use crate::csp;
#[cfg(test)]
use csp::csp;

/// Static scan of `head status=` reachability: returns `(any, per_route)` where
/// `any` is whether any `head` node in `plan` binds `PropId::HeadStatus`, and
/// `per_route[i]` is whether route `i` may reach such a node. Unknown guards
/// stay conservative (`true`) so early flush never commits a 200 head for a
/// route that might choose a non-200 status.
fn plan_head_flags(plan: &Plan) -> (bool, Vec<bool>) {
    let mut per_route = vec![false; plan.routes.len()];
    let mut any = false;
    let has_tabs = plan.routes.iter().any(|r| r.tab);
    for node in &plan.nodes {
        if node.node_type != exact_kernel::NodeType::Head as u8 {
            continue;
        }
        let sets_status = node.bindings.iter().any(|id| {
            let b = plan.binding(id);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel::PropId::HeadStatus as u16
        });
        if !sets_status {
            continue;
        }
        any = true;
        if plan.routes.is_empty() {
            continue;
        }
        let Some(router) = plan.router else {
            per_route.fill(true);
            continue;
        };
        let mut chain = Vec::new();
        let mut parent_node = node.parent;
        let mut parent_arm = node.arm;
        for _ in 0..=plan.nodes.len() + plan.regions.len() {
            if let Some(p) = parent_node {
                let nr = plan.node(p);
                parent_node = nr.parent;
                parent_arm = nr.arm;
            } else if let Some(a) = parent_arm {
                let r = plan.arm(a).region;
                chain.push((r, a));
                let rr = plan.region(r);
                parent_node = rr.parent;
                parent_arm = rr.arm;
            } else {
                break;
            }
        }
        for (route_idx, flag) in per_route.iter_mut().enumerate() {
            if *flag {
                continue;
            }
            if head_reachable_for_route(plan, router, route_idx, &chain, has_tabs) {
                *flag = true;
            }
        }
    }
    (any, per_route)
}

fn route_ancestors<'a>(plan: &'a Plan, route_idx: usize) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut cur = Some(route_idx);
    for _ in 0..plan.routes.len() {
        let Some(idx) = cur else { break };
        let row = &plan.routes[idx];
        out.push(plan.str(row.name));
        cur = row.parent.map(|p| p.0 as usize);
    }
    out
}

fn head_reachable_for_route(
    plan: &Plan,
    router: exact_plan::SlotsId,
    route_idx: usize,
    chain: &[(exact_plan::RegionsId, exact_plan::ArmsId)],
    has_tabs: bool,
) -> bool {
    let top_name = plan.str(plan.routes[route_idx].name);
    for (idx, &(region_id, arm_id)) in chain.iter().enumerate() {
        let region = plan.region(region_id);
        if region.kind != exact_plan::RegionKind::When {
            continue;
        }
        let want_true = match arm_id.0.checked_sub(region.arms.start) {
            Some(0) => true,
            Some(1) => false,
            _ => continue,
        };
        let reader_arm = chain.get(idx + 1).map(|&(_, a)| a);
        let stack_depth = (!has_tabs)
            .then(|| {
                chain[idx + 1..].iter().position(|&(enc_r, _)| {
                    let enc = plan.region(enc_r);
                    enc.kind == exact_plan::RegionKind::Each
                        && is_stack_of_router(plan, plan.code(enc.subject), router, 0)
                })
            })
            .flatten();
        let code = plan.code(region.subject);
        if let Some(depth) = stack_depth {
            let ancestors = route_ancestors(plan, route_idx);
            let possible = ancestors.iter().any(|&entry_name| {
                !matches!(
                    eval_route_guard(
                        plan,
                        router,
                        code,
                        reader_arm,
                        top_name,
                        Some((depth, entry_name)),
                        0,
                    ),
                    GuardVal::Bool(b) if b != want_true
                )
            });
            if !possible {
                return false;
            }
        } else if matches!(
            eval_route_guard(plan, router, code, reader_arm, top_name, None, 0),
            GuardVal::Bool(b) if b != want_true
        ) {
            return false;
        }
    }
    true
}

fn is_stack_of_router(
    plan: &Plan,
    code: &[u8],
    router: exact_plan::SlotsId,
    depth: u8,
) -> bool {
    use exact_plan::{Opcode as O, Stdlib};
    if depth > 8 {
        return false;
    }
    let Ok(insns) = exact_runner::vm::instructions(code).collect::<Result<Vec<_>, _>>() else {
        return false;
    };
    match insns.as_slice() {
        [a, b, c]
            if a.op == O::LoadSlot
                && a.args[0] == u64::from(router.0)
                && b.op == O::Call
                && Stdlib::from_wire(b.args[0] as u8) == Some(Stdlib::Stack)
                && c.op == O::Return =>
        {
            true
        }
        [a, b] if a.op == O::LoadDerive && b.op == O::Return => plan
            .derives
            .get(a.args[0] as usize)
            .is_some_and(|row| {
                row.owner.is_none()
                    && is_stack_of_router(plan, plan.code(row.body), router, depth + 1)
            }),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuardVal<'a> {
    Unknown,
    LocalBool(usize, bool),
    Router,
    Entry(&'a str),
    Str(&'a str),
    Bool(bool),
}

fn eval_route_guard<'a>(
    plan: &'a Plan,
    router: exact_plan::SlotsId,
    code: &[u8],
    reader_arm: Option<exact_plan::ArmsId>,
    top_name: &'a str,
    stack_entry: Option<(usize, &'a str)>,
    depth: u8,
) -> GuardVal<'a> {
    let Ok(insns) = exact_runner::vm::instructions(code).collect::<Result<Vec<_>, _>>() else {
        return GuardVal::Unknown;
    };
    let mut steps = 0usize;
    eval_route_guard_step(
        plan,
        router,
        &insns,
        0,
        reader_arm,
        top_name,
        stack_entry,
        depth,
        Vec::new(),
        Vec::new(),
        &mut steps,
    )
}

#[allow(clippy::too_many_arguments)]
fn eval_route_guard_step<'a>(
    plan: &'a Plan,
    router: exact_plan::SlotsId,
    insns: &[exact_runner::machine::Instruction],
    mut ip: usize,
    reader_arm: Option<exact_plan::ArmsId>,
    top_name: &'a str,
    stack_entry: Option<(usize, &'a str)>,
    depth: u8,
    mut stack: Vec<GuardVal<'a>>,
    mut locals: Vec<GuardVal<'a>>,
    steps: &mut usize,
) -> GuardVal<'a> {
    use exact_plan::Opcode as O;
    while ip < insns.len() {
        *steps += 1;
        if *steps > 256 {
            return GuardVal::Unknown;
        }
        let ins = insns[ip];
        ip += 1;
        match ins.op {
            O::Bool => stack.push(GuardVal::Bool(ins.args[0] != 0)),
            O::Str => {
                if (ins.args[0] as usize) < plan.strings.len() {
                    stack.push(GuardVal::Str(plan.str(exact_plan::StrId(
                        ins.args[0] as u32,
                    ))));
                } else {
                    return GuardVal::Unknown;
                }
            }
            O::LoadSlot => {
                if ins.args[0] == u64::from(router.0) {
                    stack.push(GuardVal::Router);
                } else {
                    stack.push(GuardVal::Unknown);
                }
            }
            O::LoadDerive => {
                let val = if depth < 8 {
                    plan.derives
                        .get(ins.args[0] as usize)
                        .map_or(GuardVal::Unknown, |row| {
                            if row.owner.is_none() {
                                eval_route_guard(
                                    plan,
                                    router,
                                    plan.code(row.body),
                                    None,
                                    top_name,
                                    None,
                                    depth + 1,
                                )
                            } else if let Some(cut) = plan.frame_cut(reader_arm, row.owner) {
                                let adjusted = stack_entry.and_then(|(d, name)| {
                                    d.checked_sub(cut as usize).map(|d| (d, name))
                                });
                                eval_route_guard(
                                    plan,
                                    router,
                                    plan.code(row.body),
                                    row.owner,
                                    top_name,
                                    adjusted,
                                    depth + 1,
                                )
                            } else {
                                GuardVal::Unknown
                            }
                        })
                } else {
                    GuardVal::Unknown
                };
                stack.push(val);
            }
            O::LoadItem => match stack_entry {
                Some((d, name)) if ins.args[0] == d as u64 => stack.push(GuardVal::Entry(name)),
                _ => stack.push(GuardVal::Unknown),
            },
            O::Field => {
                let Some(obj) = stack.pop() else {
                    return GuardVal::Unknown;
                };
                match (obj, ins.args[0]) {
                    (GuardVal::Entry(name), 1) => stack.push(GuardVal::Str(name)),
                    _ => stack.push(GuardVal::Unknown),
                }
            }
            O::Call => {
                let Some(std_fn) = exact_plan::Stdlib::from_wire(ins.args[0] as u8) else {
                    return GuardVal::Unknown;
                };
                let arity = std_fn.arity();
                if stack.len() < arity {
                    return GuardVal::Unknown;
                }
                let at = stack.len() - arity;
                let res = if std_fn == exact_plan::Stdlib::Top
                    && arity == 1
                    && stack[at] == GuardVal::Router
                {
                    GuardVal::Entry(top_name)
                } else {
                    GuardVal::Unknown
                };
                stack.truncate(at);
                stack.push(res);
            }
            O::Eq | O::Ne => {
                let (Some(b), Some(a)) = (stack.pop(), stack.pop()) else {
                    return GuardVal::Unknown;
                };
                let val = match (a, b) {
                    (GuardVal::Str(x), GuardVal::Str(y)) => {
                        GuardVal::Bool(if ins.op == O::Eq { x == y } else { x != y })
                    }
                    (GuardVal::Bool(x), GuardVal::Bool(y)) => {
                        GuardVal::Bool(if ins.op == O::Eq { x == y } else { x != y })
                    }
                    _ => GuardVal::Unknown,
                };
                stack.push(val);
            }
            O::Not => {
                let Some(v) = stack.pop() else {
                    return GuardVal::Unknown;
                };
                let val = match v {
                    GuardVal::Bool(b) => GuardVal::Bool(!b),
                    GuardVal::LocalBool(idx, neg) => GuardVal::LocalBool(idx, !neg),
                    _ => GuardVal::Unknown,
                };
                stack.push(val);
            }
            O::Pop => {
                if stack.pop().is_none() {
                    return GuardVal::Unknown;
                }
            }
            O::BindLocal => {
                let Some(v) = stack.pop() else {
                    return GuardVal::Unknown;
                };
                locals.push(v);
            }
            O::LoadLocal => {
                let idx = ins.args[0] as usize;
                let Some(&v) = locals.get(idx) else {
                    return GuardVal::Unknown;
                };
                stack.push(match v {
                    GuardVal::Unknown => GuardVal::LocalBool(idx, false),
                    other => other,
                });
            }
            O::DropLocal => {
                if locals.pop().is_none() {
                    return GuardVal::Unknown;
                }
            }
            O::Jump => {
                let Ok(next) = insns.binary_search_by_key(&(ins.args[0] as usize), |i| i.pc) else {
                    return GuardVal::Unknown;
                };
                ip = next;
            }
            O::JumpIfFalse => {
                let Some(v) = stack.pop() else {
                    return GuardVal::Unknown;
                };
                let Ok(target) = insns.binary_search_by_key(&(ins.args[0] as usize), |i| i.pc)
                else {
                    return GuardVal::Unknown;
                };
                match v {
                    GuardVal::Bool(false) => ip = target,
                    GuardVal::Bool(true) => {}
                    other => {
                        let mut taken_locals = locals.clone();
                        let mut fall_locals = locals;
                        if let GuardVal::LocalBool(idx, neg) = other {
                            if let Some(slot) = taken_locals.get_mut(idx) {
                                *slot = GuardVal::Bool(neg);
                            }
                            if let Some(slot) = fall_locals.get_mut(idx) {
                                *slot = GuardVal::Bool(!neg);
                            }
                        }
                        let a = eval_route_guard_step(
                            plan,
                            router,
                            insns,
                            target,
                            reader_arm,
                            top_name,
                            stack_entry,
                            depth,
                            stack.clone(),
                            taken_locals,
                            steps,
                        );
                        let b = eval_route_guard_step(
                            plan,
                            router,
                            insns,
                            ip,
                            reader_arm,
                            top_name,
                            stack_entry,
                            depth,
                            stack,
                            fall_locals,
                            steps,
                        );
                        return if a == b { a } else { GuardVal::Unknown };
                    }
                }
            }
            O::Return => {
                return match stack.pop() {
                    Some(GuardVal::LocalBool(_, _)) | None => GuardVal::Unknown,
                    Some(v) => v,
                };
            }
            O::Number
            | O::None
            | O::Unit
            | O::LoadResource
            | O::LoadParam
            | O::LoadBound
            | O::LoadIndex
            | O::PendingResource
            | O::PendingMutation
            | O::FailedResource
            | O::FailureResource
            | O::FailedMutation
            | O::FailureMutation
            | O::CurrentResource => stack.push(GuardVal::Unknown),
            O::Some | O::Neg | O::Unwrap => {
                if stack.pop().is_none() {
                    return GuardVal::Unknown;
                }
                stack.push(GuardVal::Unknown);
            }
            O::Add
            | O::Sub
            | O::Mul
            | O::Div
            | O::Rem
            | O::Lt
            | O::Le
            | O::Gt
            | O::Ge
            | O::Concat => {
                if stack.len() < 2 {
                    return GuardVal::Unknown;
                }
                stack.truncate(stack.len() - 2);
                stack.push(GuardVal::Unknown);
            }
            _ => return GuardVal::Unknown,
        }
    }
    GuardVal::Unknown
}

#[cfg(test)]
#[path = "serve_tests.rs"]
mod tests;

#[path = "sitemap.rs"]
mod sitemap;

#[path = "multi.rs"]
mod multi;
pub use multi::{BakeSource, LoadedBake, MultiServe, MultiServer};

#[cfg(test)]
mod warm_tests {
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
        assert!(seeded.no_store, "a seeded page is neither kept nor answered from what is kept");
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
        assert!(tagged.no_store, "a draw-tagged page is neither kept nor answered from what is kept");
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
        let plan =
            contract::compile(include_str!("../../web-js/conformance/time.contract")).unwrap();
        let site = crate::Site {
            name: "Time",
            origin: None,
            ..Default::default()
        };
        let render = || {
            crate::render(&plan, || Nothing, Default::default(), "/", &site, crate::DEADLINE)
                .unwrap()
        };
        let drawn = seeded(Some(4_000_000_001), render);
        assert!(drawn.document.root.contains(" 4000000001<"), "{}", drawn.document.root);
        assert_eq!(drawn.seed, Some(4_000_000_001.0));
        // A drawn 0 is the server's draw too, which the runtime must take rather than draw its own.
        let zero = seeded(Some(0), render);
        assert_eq!(zero.seed, Some(0.0));
        let plain = seeded(None, render);
        assert!(plain.document.root.contains(" 0<"), "{}", plain.document.root);
        assert_eq!(plain.seed, None);
        for rendered in [&drawn, &zero, &plain] {
            assert!(
                rendered.checkpoint.starts_with("{\"location\":\"/\",\"time\":"),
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
            response.headers.iter().any(|(n, v)| *n == "Cache-Control" && v == "no-store")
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
                assert!(checkpoint.starts_with("{\"location\":\"/\","), "{checkpoint}");
                assert!(!checkpoint.contains("-tok"), "{checkpoint}");
            }

            // 4. A subsequent untagged request still gets the cached ordinary page (no new fetch).
            let cached = respond(&req(None, false), &shared, &OwnServerItem::default, None);
            assert_eq!(cached.status, 200);
            let cached_body = String::from_utf8_lossy(&cached.body);
            assert!(cached_body.contains("ready") && !cached_body.contains("drawn"), "{cached_body}");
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
            let flushed = respond(&navigation, &shared, &OwnServerItem::default, Some(&mut out));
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
        let dir =
            std::env::temp_dir().join(format!("exact-render-mounted-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".gen")).unwrap();
        std::fs::create_dir_all(dir.join(".well-known")).unwrap();
        std::fs::write(
            dir.join("shell.html"),
            "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<base href=\"/app/\">\n<title>Mounted</title>\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<link rel=\"modulepreload\" href=\"./app.js\">\n<style>p{margin:0}</style>\n<div id=\"exact-root\"></div>\n<script type=\"module\" data-entry src=\"./app.js\"></script>\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("routes.json"),
            r#"{"base":"/app/","routes":[]}"#,
        )
        .unwrap();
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
        assert_eq!(respond(&get("/other"), &shared, &|| Nothing, None).status, 404);
        assert_eq!(
            respond(&get("/application/"), &shared, &|| Nothing, None).status,
            404
        );

        // Origin-root exceptions stay accessible at /.
        let links = respond(&get("/.well-known/assetlinks.json"), &shared, &|| Nothing, None);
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
        let dir =
            std::env::temp_dir().join(format!("exact-render-status-csp-{}", std::process::id()));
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
        assert!(!detail.streamed, "status-bearing route must not early-flush");
        assert_eq!(detail.status, 404);
        let body = String::from_utf8_lossy(&detail.body);
        assert!(body.contains("<style data-exact-page>div{margin:0}</style>"), "{body}");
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
        assert!(home.streamed, "sibling route without head status should early-flush");
        drop(out);
        let mut streamed_wire = Vec::new();
        reader.read_to_end(&mut streamed_wire).unwrap();
        let streamed_wire = String::from_utf8_lossy(&streamed_wire);
        assert!(streamed_wire.contains("HTTP/1.1 200 OK\r\n"), "{streamed_wire}");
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
        let dir =
            std::env::temp_dir().join(format!("exact-render-timing-{}", std::process::id()));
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
}

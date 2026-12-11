//! One render's executor: the native core the Apple and Linux hosts share
//! (grant-checked transport, ordered and independent lanes, continuations on
//! its workers), with a wake the rendering thread waits on instead of a UI
//! loop. Dropping it aborts whatever is still in flight.
pub use exact_executor::pump;
use exact_executor::{Core, RenderHttpStarts, SharedHttpCache, StreamHost, WorkerBudget};
use exact_runner::{CompletionTiming, FailureKind, Outcome, Request, RequestOut, Work};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::Instant;
/// Each test thread shares a worker budget among its servers and renders. The
/// dev-dependency enables this for integration tests; production shares one process bound.
const BUDGET: WorkerBudget = if cfg!(any(test, feature = "test-budget")) {
    WorkerBudget::Thread
} else {
    WorkerBudget::Process
};

thread_local! {
    static HTTP_CACHE: std::cell::RefCell<Option<SharedHttpCache>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn set_http_cache(cache: SharedHttpCache) {
    HTTP_CACHE.with(|current| *current.borrow_mut() = Some(cache));
}

fn http_cache() -> SharedHttpCache {
    static BUILD: std::sync::OnceLock<SharedHttpCache> = std::sync::OnceLock::new();
    HTTP_CACHE
        .with(|current| current.borrow().clone())
        .unwrap_or_else(|| BUILD.get_or_init(SharedHttpCache::new).clone())
}

/// The app's own files, where a render answers its data module's fetches of
/// rooted `/assets/` paths ([`serve_assets`]).
static ASSETS: OnceLock<PathBuf> = OnceLock::new();

thread_local! {
    /// The assets of the bake this thread renders ([`crate::with_bake`]), which
    /// stand before the process's ([`ASSETS`]): a server of many bakes
    /// answers each render from its own bake's files.
    static CURRENT_ASSETS: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Make `dir` the assets of the bake this thread renders; what they were.
pub(crate) fn swap_assets(dir: Option<PathBuf>) -> Option<PathBuf> {
    CURRENT_ASSETS.with(|current| current.replace(dir))
}

/// Where this thread's render reads the app's own files: its bake's assets,
/// else the process's.
pub(crate) fn assets() -> Option<PathBuf> {
    CURRENT_ASSETS
        .with(|current| current.borrow().clone())
        .or_else(|| ASSETS.get().cloned())
}

/// Answer a render's fetch of a rooted `/assets/<path>` from `dir`, the
/// app's assets as its web build writes them, as the browser's page answers
/// it from its own server: a page made at build has the data its client
/// would fetch, with no server and no grant. Set once, before the first
/// render; false when already set. Without it such a fetch is refused, and
/// its resource keeps its placeholder for the client.
pub fn serve_assets(dir: PathBuf) -> bool {
    ASSETS.set(dir).is_ok()
}

/// A GET with no body, stream, socket, continuation, storage or surface:
/// what a render answers outside the core, from the app's own files or its
/// own server.
pub(crate) fn plain_get(request: &Request) -> bool {
    request.method == "GET"
        && request.body.is_empty()
        && request.body_from.is_none()
        && request.body_to.is_none()
        && !request.stream
        && !request.socket
        && request.long_poll.is_none()
        && request.continuation.is_none()
        && request.storage.is_none()
        && request.surface.is_none()
}

/// A plain GET of one of the app's own files, with no headers, at `origin`,
/// the page's: its path under `/assets/`. A render resolves a relative fetch
/// against the document base before it reaches the executor (the prelude by
/// door 12 `render-base`, the source by `source.rs` `narrow_request`), so a
/// bundled asset comes at the page's origin, as the browser sends it.
fn own_asset(request: &Request, origin: &str) -> Option<String> {
    let path =
        crate::own_server::own_path(request, origin).filter(|_| request.headers.is_empty())?;
    crate::files::own_asset(&path).map(str::to_owned)
}

/// What a render answers for one of its own reads past the request's ceiling
/// ([`exact_executor::response_limit`]): refused, as the core's transport
/// refuses an HTTP response over it.
pub(crate) fn over_limit() -> Outcome {
    Outcome::Failed {
        kind: FailureKind::Refused,
        message: "HTTP response exceeds limit".into(),
    }
}

/// The response in `outcome`, for a test of an answer that is one.
#[cfg(test)]
pub(crate) fn answered(outcome: Outcome) -> exact_runner::Response {
    match outcome {
        Outcome::Response(response) => response,
        other => panic!("not a response: {other:?}"),
    }
}

/// The native core with a condition variable for its wake.
pub struct Executor {
    core: Core,
    wake: Arc<(Mutex<bool>, Condvar)>,
    /// The grants hold `net.fetch self` (`own_server::own_origin`), so a plain GET at the page's origin goes
    /// to the own server.
    own_origin: bool,
    /// The origin of the page this executor's render draws (`crate::page_url`), set before its requests run.
    page_origin: String,
    /// Optional embedder-supplied draw token forwarded only on `--own-server` fetches for this render.
    own_server_draw: Option<String>,
}

impl Executor {
    /// Start the core's owners under `grants` (the render's, never more
    /// than the app's).
    pub fn start(grants: &str) -> Self {
        Self::start_with_cache(grants, http_cache())
    }

    pub(crate) fn start_with_cache(grants: &str, cache: SharedHttpCache) -> Self {
        // @ref LLP 1048.000 D10 — a server, not an app on a device: its
        // fetches go over rustls on macOS too (Charlie, 2026-09-29), not
        // NSURLSession, whose per-call cost was ~30% of a RealWorld page's CPU.
        // `EXACT_RENDER_TRANSPORT=platform` keeps the platform's (a check
        // against the platform, or a way back).
        let platform = std::env::var("EXACT_RENDER_TRANSPORT").as_deref() == Ok("platform");
        let transport: StreamHost = if platform {
            Arc::new(ibex2::host::Host::new)
        } else {
            Arc::new(|| {
                let host = ibex2::host::Host::with_transport(Box::new(
                    ibex2::transport::RustlsHttpTransport::new(),
                ));
                // Under conformance's network (`EXACT_NET_PROXY`) a Mac's sockets are the
                // portable ones too, which take the run's proxy; the platform's do not
                if cfg!(target_vendor = "apple") && std::env::var_os("EXACT_NET_PROXY").is_some() {
                    host.with_socket_transport(Box::new(
                        ibex2::transport::websocket::TcpSocketTransport::new(),
                    ))
                } else {
                    host
                }
            })
        };
        let host = transport();
        let bindings = ibex2::grant::GrantSet::parse(&exact_runner::io_grants(grants))
            .ok()
            .map(|g| host.endow(g));
        let wake = Arc::new((Mutex::new(false), Condvar::new()));
        let signal = wake.clone();
        let core = Core::start_on(
            bindings,
            grants,
            Box::new(move || {
                // Called under the core's lock: only record and signal.
                let (woken, ready) = &*signal;
                *woken.lock().unwrap() = true;
                ready.notify_all();
            }),
            transport,
            BUDGET,
        );
        core.set_shared_http_cache(cache);
        let own_origin = crate::own_server::own_origin(grants);
        let page_origin = crate::page_url::NO_ORIGIN.to_owned();
        Self {
            core,
            wake,
            own_origin,
            page_origin,
            own_server_draw: None,
        }
    }

    /// The page the next render draws: its origin (`RenderWeb::page_origin`), whose plain GETs go to the own server
    /// under `net.fetch self`, with none [`crate::page_url::NO_ORIGIN`]; and its embedder's draw token (`Exact-Draw`),
    /// which those requests carry. A pooled executor serves one render at a time, and both are set before each, so
    /// neither crosses renders.
    pub(crate) fn set_render_page(&mut self, origin: Option<&str>, draw: Option<String>) {
        origin
            .unwrap_or(crate::page_url::NO_ORIGIN)
            .clone_into(&mut self.page_origin);
        self.own_server_draw = draw;
    }

    /// Where an app's files are, for a request whose body is one of them
    /// (LLP 1108 D6 R2). A render serves no app files and never sets them,
    /// so such a request is refused; an embedder that has them may.
    pub fn set_app_roots(&self, roots: [std::path::PathBuf; 3]) {
        self.core.set_app_roots(roots);
    }

    /// Admit work, or refuse it (a limit, the core retired).
    pub fn run(&self, request: RequestOut, work: Option<Work>) -> Result<(), String> {
        // A read here stops at the request's ceiling, as the core's transport does.
        let limit = exact_executor::response_limit(&request.request);
        // One of the app's own files is read in the request's place on its
        // lane, so it keeps its order among the source's other requests.
        let asset = match &work {
            None => own_asset(&request.request, &self.page_origin)
                .and_then(|path| assets().map(|root| (root, path))),
            Some(_) => None,
        };
        if let Some((root, path)) = asset {
            let read = Work::Now(Box::new(move || {
                crate::files::asset_response(&root, &path, limit)
            }));
            return self.core.run_owned(request, Some(read));
        }
        // A plain GET of the page's own origin, under `net.fetch self`, goes to the server that started this host
        // (`--own-server`), on the request's lane as an asset read does.
        let forwarded = match (&work, crate::own_server::address()) {
            (None, Some(address)) if self.own_origin => {
                crate::own_server::own_path(&request.request, &self.page_origin).map(|path| {
                    (
                        address,
                        path,
                        request.request.headers.clone(),
                        self.own_server_draw.clone(),
                    )
                })
            }
            _ => None,
        };
        if let Some((address, path, headers, draw)) = forwarded {
            let fetch = Work::Now(Box::new(move || {
                crate::own_server::forward(&address, &path, &headers, limit, draw.as_deref())
            }));
            return self.core.run_owned(request, Some(fetch));
        }
        self.core.run_owned(request, work)
    }

    /// Bind the active render's [`exact_runner::RenderWeb`] context for transport hop checks.
    pub fn set_render(&self, render: Option<Arc<exact_runner::RenderWeb>>) {
        self.core.set_render(render);
    }

    pub(crate) fn set_render_http_starts(&self, starts: Option<Arc<RenderHttpStarts>>) {
        self.core.set_render_http_starts(starts);
    }

    /// Acknowledge the wake before draining a bounded group of replies.
    pub fn begin_pump(&self) {
        self.core.begin_pump();
    }

    /// Take the next ready completion; more ready outcomes wake again.
    pub fn drain(&self) -> Vec<(u64, Outcome, Option<CompletionTiming>)> {
        self.core.drain()
    }

    /// Lift the ordered lane's fence after a refusal, admitting the ordered
    /// requests held behind it; returns those refused at a limit.
    pub fn resume_ordered(&self) -> Vec<(u64, String)> {
        self.core.resume_ordered()
    }

    /// No admitted ordered work is in flight or undrained.
    pub fn ordered_idle(&self) -> bool {
        self.core.ordered_idle()
    }

    /// Settle a re-ask (`Dispatch::Again`) in its ordered place, with no
    /// work (LLP 1041 §8.4, amended 2026-10-09); kept pending while the
    /// window is full. An error is terminal, for the host to record.
    pub fn again(&self, request: &RequestOut) -> Result<(), String> {
        self.core.again(request.ticket, request.class)
    }
    /// Let go of the work for tickets the runner no longer holds.
    pub fn forget(&self, held: impl Fn(u64) -> bool) {
        self.core.forget(held);
    }
    /// The uploads let go that had begun to go out, for
    /// `Runner::uploads_started` (LLP 1016.000 D10).
    pub fn let_go_started(&self, held: impl Fn(u64) -> bool) -> Vec<u64> {
        self.core.let_go_started(held)
    }
    /// Cancel the requests the app aborted, whatever their method.
    pub fn cancel(&self, tickets: &[u64]) {
        self.core.cancel(tickets);
    }

    /// Wait until the core has news, or until `until`.
    pub fn wait(&self, until: Instant) {
        // A direct drain may have consumed the wake: rearm before a later
        // stream message must wake this waiter (LLP 1162 D3).
        self.core.begin_pump();
        let (woken, ready) = &*self.wake;
        let mut guard = woken.lock().unwrap();
        while !*guard {
            let now = Instant::now();
            if now >= until {
                return;
            }
            guard = ready.wait_timeout(guard, until - now).unwrap().0;
        }
        *guard = false;
    }
}

#[cfg(test)]
mod plain_get_tests {
    use super::{own_asset, plain_get};
    use crate::own_server::own_path;
    use exact_runner::Request;

    #[test]
    fn a_header_keeps_a_get_plain_for_the_own_server_but_not_for_the_files() {
        let mut asset = Request::get("https://site.test/assets/a.json");
        assert_eq!(
            own_asset(&asset, "https://site.test").as_deref(),
            Some("a.json")
        );
        // An asset of another origin, or one no base resolved, is not the page's.
        assert_eq!(own_asset(&asset, "https://cdn.test"), None);
        assert_eq!(
            own_asset(&Request::get("/assets/a.json"), "https://site.test"),
            None
        );
        asset
            .headers
            .push(("accept".into(), "application/json".into()));
        assert!(plain_get(&asset));
        assert_eq!(own_asset(&asset, "https://site.test"), None);
        let mut api = Request::get("https://site.test/api/lists");
        api.headers
            .push(("accept".into(), "application/json".into()));
        assert_eq!(
            own_path(&api, "https://site.test").as_deref(),
            Some("/api/lists")
        );
        let mut streamed = Request::get("https://site.test/api/lists");
        streamed.stream = true;
        assert!(!plain_get(&streamed));
        assert_eq!(own_path(&streamed, "https://site.test"), None);
    }
}

#[cfg(test)]
mod assets_tests {
    use super::{serve_assets, Executor};
    use exact_runner::{Outcome, Request, RequestOut};
    use std::time::{Duration, Instant};

    fn outcome(executor: &Executor, request: Request, ticket: u64) -> Outcome {
        let out = RequestOut {
            ticket,
            target: "item".into(),
            request,
            class: Default::default(),
            forced: false,
            completion: None,
        };
        executor.run(out, None).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some((_, outcome, _)) =
                executor.drain().into_iter().find(|(t, _, _)| *t == ticket)
            {
                return outcome;
            }
            assert!(Instant::now() < until, "no outcome for ticket {ticket}");
            executor.wait(until);
        }
    }

    // The only test in this crate that sets the process's assets directory.
    #[test]
    fn a_render_answers_its_own_assets_and_nothing_else_from_them() {
        let dir =
            std::env::temp_dir().join(format!("exact-render-executor-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("items")).unwrap();
        std::fs::write(dir.join("items/a.json"), br#"{"name":"Alpha"}"#).unwrap();
        assert!(serve_assets(dir.clone()));
        assert!(!serve_assets(dir.clone()), "set once");
        let executor = Executor::start("");
        // The page's own origin, where a render resolves a bundled asset (`own_asset`).
        let own = |path: &str| Request::get(&format!("{}{path}", crate::page_url::NO_ORIGIN));
        match outcome(&executor, own("/assets/items/a.json"), 1) {
            Outcome::Response(r) => assert_eq!(
                (r.status, r.body.as_slice()),
                (200, br#"{"name":"Alpha"}"#.as_slice())
            ),
            other => panic!("{other:?}"),
        }
        match outcome(&executor, own("/assets/items/b.json"), 2) {
            Outcome::Response(r) => assert_eq!(r.status, 404),
            other => panic!("{other:?}"),
        }
        // Not a plain GET of the page's asset: the core's, which a render with no grant refuses.
        let mut headed = own("/assets/items/a.json");
        headed.headers.push(("x-token".into(), "1".into()));
        let requests = [
            (3, headed),
            (4, own("/assets/../items/a.json")),
            (5, Request::get("/assets/items/a.json")),
            (6, Request::get("https://cdn.test/assets/items/a.json")),
        ];
        for (ticket, request) in requests {
            assert!(
                matches!(outcome(&executor, request, ticket), Outcome::Failed { .. }),
                "ticket {ticket} reached the files"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}

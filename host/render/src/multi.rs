//! One server for many bakes: the built web apps a site's server asks pages
//! of, behind one loopback port, one set of workers and one queue, in one
//! process. A request names its bake (`Exact-Bake`, the key the server was
//! given it under) and is answered as that bake's own server ([`Server`])
//! answers it: the two share every line that reads, renders and writes.
//! `/.exact/health` answers `ok` for the process and names no bake.
//!
//! A bake is loaded as the server binds ([`BakeSource::Eager`]) or by the
//! first request for it ([`BakeSource::Lazy`]). No render reads another
//! bake's state: each request runs in its bake's scope ([`crate::with_bake`]),
//! which keys the worker's realms and names the files its fetches of
//! `/assets/` read, and each bake holds its own plan, shell, policy, kept
//! pages and checkpoints.
//!
//! [`Server`]: super::Server

use super::{accept, answer, Pool, Request, Response, Serve, Shared, Stopper, Work};
use exact_plan::Plan;
use exact_runner::DataSource;
use std::collections::HashMap;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// How a server of many bakes runs: what [`Serve`] says of one bake's
/// server, for all of them, without the bake's directory.
pub struct MultiServe {
    /// The loopback port; 0 picks one.
    pub port: u16,
    /// Each app's name: the title of a page whose head sets none.
    pub name: String,
    /// The origin canonical URLs are built from, never a request's `Host`.
    pub origin: Option<String>,
    /// Each render's deadline.
    pub deadline: Duration,
    /// Renders at once, of every bake together.
    pub renders: usize,
    /// Requests that may wait for a render before the server answers 503.
    pub queue: usize,
    /// The page viewport documents render at.
    pub viewport: exact_runner::Viewport,
    /// A rendered route's shared-cache lifetime (`s-maxage`).
    pub lifetime: Duration,
    /// Every page carries its checkpoint inline ([`Serve::inline_checkpoints`]).
    pub inline_checkpoints: bool,
    /// A server in front serves every file of every bake, and sends this one
    /// pages only ([`Serve::pages_only`]).
    pub pages_only: bool,
}

impl MultiServe {
    /// How one bake's part of the server runs, over its `dist`.
    fn over(&self, dist: PathBuf) -> Serve {
        Serve {
            dist,
            port: self.port,
            name: self.name.clone(),
            origin: self.origin.clone(),
            deadline: self.deadline,
            renders: self.renders,
            queue: self.queue,
            viewport: self.viewport,
            lifetime: self.lifetime,
            generations: None,
            inline_checkpoints: self.inline_checkpoints,
            pages_only: self.pages_only,
            server_timing: std::env::var("EXACT_TRACE").as_deref() == Ok("1"),
        }
    }
}

/// One bake, read: what [`Server::bind`] takes for the one it serves, with
/// what makes its renders' sources.
///
/// [`Server::bind`]: super::Server::bind
pub struct LoadedBake<D> {
    /// The built web app: its files, its shell and its plan.
    pub dist: PathBuf,
    /// The plan the dist carries (`app.plan`).
    pub plan: Plan,
    /// The app's grants, with the origins its declared sources carry: for
    /// its pages' CSP.
    pub grants: String,
    /// Makes each render's source.
    pub data: Arc<dyn Fn() -> D + Send + Sync>,
}

impl<D: DataSource> LoadedBake<D> {
    /// The bake in `dist`, whose renders take their sources from `data`: its
    /// plan read from `app.plan`, and its grants a source's own with the
    /// origins the plan's declared sources carry, as `--serve <dist>` reads
    /// them.
    pub fn from_dist(
        dist: PathBuf,
        data: Arc<dyn Fn() -> D + Send + Sync>,
    ) -> Result<LoadedBake<D>, String> {
        let path = dist.join("app.plan");
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let plan = Plan::decode(&bytes).map_err(|e| format!("{}: {e:?}", path.display()))?;
        let grants = exact_runner::grants::with_declared(data().grants(), &plan);
        Ok(LoadedBake {
            dist,
            plan,
            grants,
            data,
        })
    }
}

/// Reads a bake when its first request comes.
type Load<D> = Box<dyn Fn() -> Result<LoadedBake<D>, String> + Send + Sync>;

/// When a bake a server of many holds is loaded.
pub enum BakeSource<D> {
    /// As the server binds, which fails if the bake cannot be served.
    Eager(LoadedBake<D>),
    /// By the first request for it, once: the requests that come while it
    /// loads wait for it, and one that cannot be loaded answers 500 from
    /// then on.
    Lazy(Box<dyn Fn() -> Result<LoadedBake<D>, String> + Send + Sync>),
}

/// A bound server of many bakes, not yet serving.
pub struct MultiServer<D> {
    pool: Pool,
    bakes: Bakes<D>,
}

impl<D: DataSource + 'static> MultiServer<D> {
    /// Bind `127.0.0.1:<port>` over `bakes`, each under the key its requests
    /// name (`Exact-Bake`). Every eager bake is loaded first, and one that
    /// cannot be served is the error.
    pub fn bind(
        config: MultiServe,
        bakes: HashMap<String, BakeSource<D>>,
    ) -> std::io::Result<MultiServer<D>> {
        let mut slots = HashMap::with_capacity(bakes.len());
        for (key, source) in bakes {
            let slot = match source {
                BakeSource::Eager(bake) => Slot::Ready(
                    Prepared::of(&config, bake)
                        .map_err(|e| std::io::Error::other(format!("bake {key}: {e}")))?,
                ),
                BakeSource::Lazy(load) => Slot::Lazy {
                    load,
                    loaded: OnceLock::new(),
                },
            };
            slots.insert(key, slot);
        }
        let pool = Pool::bind(config.port, config.renders, config.queue, config.deadline)?;
        Ok(MultiServer {
            pool,
            bakes: Bakes { config, slots },
        })
    }

    /// Where it listens.
    pub fn addr(&self) -> SocketAddr {
        self.pool.addr()
    }

    /// What drains it.
    pub fn stopper(&self) -> Stopper {
        self.pool.stopper()
    }

    /// Serve until drained ([`Stopper`]).
    pub fn run(self) -> std::io::Result<()> {
        self.pool.run(Arc::new(self.bakes))
    }
}

/// The bakes a server holds, by the key a request names.
struct Bakes<D> {
    config: MultiServe,
    slots: HashMap<String, Slot<D>>,
}

/// One bake's place in the server.
enum Slot<D> {
    /// Loaded as the server bound.
    Ready(Prepared<D>),
    /// Loaded by its first request, or the reason it could not be.
    Lazy {
        load: Load<D>,
        loaded: OnceLock<Result<Prepared<D>, String>>,
    },
}

/// A loaded bake: what its own server would hold for every request.
struct Prepared<D> {
    shared: Shared,
    /// Its own files, which its renders' fetches of `/assets/` read.
    assets: PathBuf,
    data: Arc<dyn Fn() -> D + Send + Sync>,
}

impl<D> Prepared<D> {
    fn of(config: &MultiServe, bake: LoadedBake<D>) -> std::io::Result<Prepared<D>> {
        let assets = bake.dist.join("assets");
        // As `--serve <dist>` names the plan it read (cli.rs `rendered`).
        let rendered = bake.dist.join("app.plan").display().to_string();
        let shared = Shared::load(config.over(bake.dist), bake.plan, &bake.grants, &rendered)?;
        Ok(Prepared {
            shared,
            assets,
            data: bake.data,
        })
    }
}

/// Where a request to a server of many bakes goes.
enum Route<'a, D> {
    /// To the bake it names, under that key.
    Bake(&'a str, &'a Prepared<D>),
    /// Nowhere: answered here in plain text, which no cache keeps.
    Plain(Response),
}

impl<D> Bakes<D> {
    fn route<'a>(&'a self, request: &'a Request) -> Route<'a, D> {
        let plain = |status, body| {
            Route::Plain(Response::text(status, body).header("Cache-Control", "no-store"))
        };
        let path = request
            .target
            .split_once('?')
            .map_or(request.target.as_str(), |(path, _)| path);
        // The process's health, whatever bake a probe names or leaves out.
        if path == "/.exact/health" && matches!(request.method.as_str(), "GET" | "HEAD") {
            return plain(200, "ok\n");
        }
        let Some(key) = request.bake.as_deref() else {
            return plain(400, "missing Exact-Bake\n");
        };
        let Some(slot) = self.slots.get(key) else {
            return plain(404, "unknown bake\n");
        };
        let loaded = match slot {
            Slot::Ready(bake) => Ok(bake),
            Slot::Lazy { load, loaded } => loaded
                .get_or_init(|| {
                    let bake = load().and_then(|bake| {
                        Prepared::of(&self.config, bake).map_err(|e| e.to_string())
                    });
                    if let Err(why) = &bake {
                        eprintln!("render: bake {key}: {why}");
                    }
                    bake
                })
                .as_ref(),
        };
        match loaded {
            Ok(bake) => Route::Bake(key, bake),
            Err(_) => plain(500, "bake load failed\n"),
        }
    }
}

impl<D: DataSource + 'static> Work for Bakes<D> {
    fn handle(&self, mut stream: TcpStream) -> (TcpStream, bool) {
        let Some(request) = accept(&mut stream) else {
            return (stream, false);
        };
        match self.route(&request) {
            Route::Bake(key, bake) => {
                let data = || (bake.data)();
                crate::with_bake(key, Some(bake.assets.clone()), || {
                    answer(&request, &mut stream, &bake.shared, &data);
                });
            }
            Route::Plain(response) => {
                response.write(&mut stream, request.method == "HEAD", "", "", request.keep);
            }
        }
        (stream, request.keep)
    }

    /// Nothing: its next request may name any bake, so a realm made ahead
    /// would be one bake's guess.
    fn idle(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_plan::Value;
    use exact_runner::{Answer, DataError, Outcome, Store};
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SHELL: &str = r#"<!doctype html>
<html lang="en">
<meta charset="utf-8">
<title>Bake</title>
<meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="modulepreload" href="./app.js">
<style>p{margin:0}</style>
<div id="exact-root"></div>
<script type="module" data-entry src="./app.js"></script>
"#;
    const SOURCE: &str = r#"
routes nav
  home "/" render=request
  notfound render=build
component App
  resource row = row() as shape string
  view
    text row
"#;

    /// A bake's source: it says whose it is and what its bake's own
    /// `/assets/name.txt` holds, so a page shows both where its data came
    /// from and whose files its render read.
    struct Named(&'static str);

    impl DataSource for Named {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::UnknownSource(source.into()))
        }

        fn answer(&mut self, _: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            Ok(Answer::Later(exact_runner::Request::get(
                "/assets/name.txt",
            )))
        }

        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            outcome: Outcome,
        ) -> Result<Answer, DataError> {
            let file = match outcome {
                Outcome::Response(file) if file.status == 200 => {
                    String::from_utf8_lossy(&file.body).into_owned()
                }
                _ => "no file".to_owned(),
            };
            Ok(Answer::Now(Value::str(&format!("{} reads {file}", self.0))))
        }
    }

    /// A bake's directory of the test's own, whose `assets/name.txt` holds
    /// `file`.
    fn dist(test: &str, name: &str, file: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "exact-render-multi-{test}-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("shell.html"), SHELL).unwrap();
        let plan = contract::compile(SOURCE).unwrap();
        std::fs::write(dir.join("app.plan"), plan.encode()).unwrap();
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
        std::fs::write(dir.join("assets/name.txt"), file).unwrap();
        dir
    }

    fn loaded(dist: PathBuf, name: &'static str) -> LoadedBake<Named> {
        LoadedBake::from_dist(dist, Arc::new(move || Named(name))).unwrap()
    }

    /// A server over `bakes` with one worker, so every request is answered
    /// on the same thread; what stops it and joins it.
    fn serving(bakes: HashMap<String, BakeSource<Named>>) -> (SocketAddr, impl FnOnce()) {
        let config = MultiServe {
            port: 0,
            name: String::new(),
            origin: None,
            deadline: Duration::from_secs(30),
            renders: 1,
            queue: 8,
            viewport: exact_runner::Viewport::default(),
            lifetime: Duration::ZERO,
            inline_checkpoints: true,
            pages_only: true,
        };
        let server = MultiServer::bind(config, bakes).unwrap();
        let (addr, stopper) = (server.addr(), server.stopper());
        let running = std::thread::spawn(move || server.run());
        (addr, move || {
            stopper.stop();
            running.join().unwrap().unwrap();
        })
    }

    /// The whole answer to a GET of `target`, naming `bake` when there is one.
    fn get(addr: SocketAddr, target: &str, bake: Option<&str>) -> String {
        let mut stream = TcpStream::connect(addr).unwrap();
        let bake = bake.map_or(String::new(), |key| format!("Exact-Bake: {key}\r\n"));
        write!(
            stream,
            "GET {target} HTTP/1.1\r\n{bake}Connection: close\r\n\r\n"
        )
        .unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    #[test]
    fn each_bake_answers_with_its_own_data_and_its_own_files() {
        let (a, b) = (dist("own", "a", "alpha"), dist("own", "b", "beta"));
        let bakes = HashMap::from([
            ("a".to_owned(), BakeSource::Eager(loaded(a.clone(), "a"))),
            ("b".to_owned(), BakeSource::Eager(loaded(b.clone(), "b"))),
        ]);
        let (addr, stop) = serving(bakes);
        // Turn about, on one worker: what a bake's render leaves on the
        // thread is never the next bake's.
        for _ in 0..2 {
            let page = get(addr, "/", Some("a"));
            assert!(page.starts_with("HTTP/1.1 200 "), "{page}");
            assert!(page.contains("a reads alpha"), "{page}");
            assert!(
                !page.contains("b reads") && !page.contains("beta"),
                "{page}"
            );
            let page = get(addr, "/", Some("b"));
            assert!(page.starts_with("HTTP/1.1 200 "), "{page}");
            assert!(page.contains("b reads beta"), "{page}");
            assert!(
                !page.contains("a reads") && !page.contains("alpha"),
                "{page}"
            );
        }
        stop();
        for dir in [a, b] {
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn a_request_names_a_bake_the_server_holds_or_asks_its_health() {
        let a = dist("named", "a", "alpha");
        let bakes = HashMap::from([("a".to_owned(), BakeSource::Eager(loaded(a.clone(), "a")))]);
        let (addr, stop) = serving(bakes);
        let cases = [
            ("/", None, "HTTP/1.1 400 ", "missing Exact-Bake\n"),
            ("/", Some("  "), "HTTP/1.1 400 ", "missing Exact-Bake\n"),
            ("/", Some("z"), "HTTP/1.1 404 ", "unknown bake\n"),
            ("/.exact/health", None, "HTTP/1.1 200 ", "ok\n"),
            ("/.exact/health?probe=1", Some("z"), "HTTP/1.1 200 ", "ok\n"),
        ];
        for (target, bake, status, body) in cases {
            let answer = get(addr, target, bake);
            assert!(answer.starts_with(status), "{target} {bake:?}: {answer}");
            assert!(
                answer.ends_with(&format!("\r\n\r\n{body}")),
                "{target} {bake:?}: {answer}"
            );
            assert!(
                answer.contains("Cache-Control: no-store\r\n"),
                "{target} {bake:?}: {answer}"
            );
        }
        stop();
        std::fs::remove_dir_all(a).unwrap();
    }

    #[test]
    fn a_lazy_bake_is_loaded_once_by_its_first_request() {
        static LOADS: AtomicUsize = AtomicUsize::new(0);
        static FAILED_LOADS: AtomicUsize = AtomicUsize::new(0);
        let late = dist("lazy", "late", "gamma");
        let from = late.clone();
        let bakes = HashMap::from([
            (
                "late".to_owned(),
                BakeSource::Lazy(Box::new(move || {
                    LOADS.fetch_add(1, Ordering::SeqCst);
                    LoadedBake::from_dist(from.clone(), Arc::new(|| Named("late")))
                })),
            ),
            (
                "broken".to_owned(),
                BakeSource::Lazy(Box::new(|| {
                    FAILED_LOADS.fetch_add(1, Ordering::SeqCst);
                    Err("no such bake".to_owned())
                })),
            ),
        ]);
        let (addr, stop) = serving(bakes);
        assert_eq!(
            LOADS.load(Ordering::SeqCst),
            0,
            "nothing loads before its request"
        );
        for _ in 0..2 {
            let page = get(addr, "/", Some("late"));
            assert!(page.starts_with("HTTP/1.1 200 "), "{page}");
            assert!(page.contains("late reads gamma"), "{page}");
            let failed = get(addr, "/", Some("broken"));
            assert!(failed.starts_with("HTTP/1.1 500 "), "{failed}");
            assert!(failed.ends_with("\r\n\r\nbake load failed\n"), "{failed}");
        }
        assert_eq!(LOADS.load(Ordering::SeqCst), 1);
        assert_eq!(FAILED_LOADS.load(Ordering::SeqCst), 1);
        stop();
        std::fs::remove_dir_all(late).unwrap();
    }
}

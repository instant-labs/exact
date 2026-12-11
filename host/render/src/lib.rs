//! The async render host (LLP 1048.000 D9).
//!
//! A render boots a fresh runner at a location with the app's own data
//! source, in an environment that holds nothing private — no store, no
//! cookies, no device capabilities ([`Anonymous`]) — and runs its requests
//! through the native executor core the Apple and Linux hosts share
//! ([`Executor`]) until the document settles or its deadline passes
//! ([`settle`]). Its checkpoint is the page's state; the document is that
//! checkpoint's projection (`exact_web::document`), from a runner booted
//! from it as the runtime boots. The build runs it through [`main`]; the
//! server (LLP 1048.000 D10) runs the same render per request.
//!
//! The clock stays at boot time. The request pump lands answer timers
//! already due, while Contract actions and timers wait for the client.
//! A source asking for what the
//! environment doesn't hold — SQLite, kept secrets, a grant the host
//! doesn't hold, surface work — is refused there and keeps its placeholder;
//! the checkpoint lists it and the client asks it after adoption.

#![deny(missing_docs)]

mod activation;
mod best;
mod cli;
mod compare;
pub mod csp;
#[cfg(test)]
mod csp_contract_tests;
mod delivery;
mod direct;
mod encode;
mod executor;
mod files;
mod generations;
mod linger;
mod own_server;
mod page;
mod page_url;
mod page_style;
mod pages;
mod requests;
mod serve;
mod source;
mod stream;
mod viewport;

pub use cli::{main, main_with};
pub use csp::{extract_inline_style_hashes, page_csp, CspPolicy};
pub use direct::boot_swap_js;
pub use executor::{pump, serve_assets, Executor};
pub use own_server::serve_own_server;
pub use page::{capture, capture_js, page, page_with_rules, scroll_document_js};
pub use pages::{pages, Listed};
pub use requests::{render_with_at, settle};
pub use serve::{
    expire_renders, page_policy, BakeSource, LoadedBake, MultiServe, MultiServer, Serve, Server,
    Stopper,
};
use page_url::render_ctx;
pub use source::Anonymous;
pub use viewport::check_cache_vary;

// The render never lays out (the projection is style rows, not boxes): its
// kernels keep no layout engine tree unless something asks for a layout.
pub(crate) use activation::{activation, inference};
use exact_kernel::Kernel;
use exact_plan::{Plan, RenderPolicy};
use exact_runner::{DataSource, Interrupt, Runner};
use exact_web::document::{
    build_locations, checkpoint, digest, project_at_origin, read_checkpoint, route_at, Document,
    Site,
};
use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A render's deadline unless the caller names one (LLP 1048.000 D9).
pub const DEADLINE: Duration = Duration::from_secs(2);

/// How a render ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Settled {
    /// Every request the document depends on answered, failed, or was
    /// refused by the environment (its resource keeps its placeholder).
    Complete,
    /// The deadline passed with requests in flight: their resources show
    /// their placeholders with `pending(x)` true, and the checkpoint lists
    /// them for the runtime to ask again.
    Deadline,
    /// The executor turned requests away at its limits: the page is
    /// answered as one at its deadline is, and no cache keeps it.
    Busy,
}

impl Rendered {
    /// The HTTP status (LLP 1048.000 D11), in this order:
    /// 1. a location the router sends to its not-found route is 404 — or
    ///    410 if its head says so. Neither its data failing nor the
    ///    deadline makes an unknown URL one to try again;
    /// 2. a render at its deadline, or turned away (`Busy`), is 503;
    /// 3. the head's own status: 404, 410, or 503 for failed data;
    /// 4. otherwise 200.
    pub fn status(&self, notfound: bool) -> u16 {
        match (notfound, self.settled, self.document.head.status) {
            (true, _, Some(410)) => 410,
            (true, _, _) => 404,
            (false, Settled::Deadline | Settled::Busy, _) => 503,
            (false, Settled::Complete, Some(status)) => status,
            (false, Settled::Complete, None) => 200,
        }
    }
}

/// One location, rendered.
pub struct Rendered {
    /// The projected document.
    pub document: Document,
    /// What `<head>` holds after the shell's charset and base.
    pub head: String,
    /// The encoded checkpoint, carried inline or named by the page.
    pub checkpoint: String,
    /// The page launch's seed, where a host said one ([`Runner::said_seed`], a render under `Exact-Seed`): the page
    /// names it on its checkpoint for the runtime that adopts it to take as its own.
    pub seed: Option<f64>,
    /// The document's digest (LLP 1048.000 D6), which the page carries
    /// beside the checkpoint for the runtime to match.
    pub digest: String,
    /// What the document read: its answers and what was still pending.
    pub state: exact_runner::Checkpoint,
    /// How the render ended.
    pub settled: Settled,
    /// When the document asks for its client runtime.
    pub activate: exact_plan::ActivatePolicy,
    /// For a page that waits for the reader, the viewport comparisons it
    /// was laid out by and their answers, which the capture script checks
    /// (`[[query, holds], …]`, LLP 1048.007 D2); empty otherwise.
    pub wake: String,
    /// The document's root is already as the JavaScript runtime adopts it
    /// (written so without a kernel, LLP 1048.004): the page doesn't
    /// rewrite it (`page::for_runtime`), and the digest is over this form.
    pub runtime_form: bool,
    /// Whether the document restores the reader's saved appearance before paint.
    pub chooses_scheme: bool,
    /// Persisted root slots `(app, window)` the plan declares (LLP 1116 D5),
    /// for waiting pages to wake when any is stored.
    pub persisted_state: (Vec<String>, Vec<String>),
    /// The render drew secure randomness, which is the device's (LLP
    /// 1069.005 D2): its page is its reader's alone.
    pub drew: bool,
    /// The resources a request failed for ([`requests::failed_outcome`]), or that the
    /// runner held failed when the render settled, by name: the page shows
    /// what its source made of the failure, which no cache may keep.
    pub failed: Vec<String>,
    pub(crate) settle_ms: f64,
    pub(crate) project_ms: f64,
}

/// Render `plan` at `location` with a source from `data`, waiting at most
/// `deadline` for its requests. A source whose reply it cannot shape, or a
/// projection the HTML parser would undo, is the error.
pub fn render<D: DataSource + 'static>(
    plan: &Plan,
    data: impl Fn() -> D,
    viewport: exact_runner::Viewport,
    location: &str,
    site: &Site,
    deadline: Duration,
) -> Result<Rendered, String> {
    render_as(plan, data, viewport, location, site, deadline, Ids::Runtime)
}

/// Whose view ids a document must carry.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ids {
    /// The runtime's own first tree's (the wasm runtime adopts a page whose
    /// digest, ids included, is its own): the document is projected from a
    /// runner booted from the checkpoint, as the runtime boots.
    Runtime,
    /// None the reader keeps (the JavaScript runtime adopts by tag and drops
    /// them, `page::for_runtime`): the settled runner's tree is projected
    /// when it is the checkpoint boot's, but for the differences
    /// [`projects_as_booted`] names, saving the second tree (~1.4 ms of
    /// RealWorld's ~4.5 ms CPU a page).
    Any,
}

/// Whether the tree a runner settles to projects as the tree one booted from
/// its checkpoint builds, view ids apart. Regions, rows and bindings follow
/// state; what could differ is state fixed where a slot is first made:
/// an initializer that read a resource (or a derive, or a pending or failed
/// flag) would see the placeholder in the runner that settled and the answer
/// in a boot from the checkpoint. An initializer reads props, injects and
/// earlier slots, and a prop may carry a parent's resource (a row's state
/// seeded from it, `host/web-js/conformance/budget.contract`); such a plan
/// renders with a kernel. A plan says neither which source streams nor which
/// elements of a list share their arguments, so what follows from either is
/// not looked for (LLP 1048.000 D6). A view that reads `pending(x)` of an open
/// stream reads false here and true in a boot that asks the stream again,
/// as the runtime's does. An element that the render left
/// pending, beside one with equal arguments that answered, shows as pending
/// here and as answered in a boot, since the two make the same request. The
/// JavaScript runtime adopts such a page by tag: its boot commit writes over a
/// value that differs, and builds the page afresh where a node's tag differs.
pub fn projects_as_booted(plan: &Plan) -> bool {
    use exact_plan::Opcode::*;
    plan.slots.iter().all(|slot| {
        exact_runner::vm::transitive_instructions(plan, plan.code(slot.init)).all(|i| {
            i.is_ok_and(|i| {
                !(i.op == LoadDerive && plan.unsettled_body(i.args[0] as u32).is_none())
                    && !matches!(
                        i.op,
                        LoadResource
                            | PendingResource
                            | FailedResource
                            | FailureResource
                            | PendingMutation
                    )
            })
        })
    })
}

/// Whether a page at `location` leaves its covered routes unbuilt (LLP 1038):
/// a `render=build` page the JavaScript runtime adopts, which builds a route
/// when a navigation reveals it. The wasm runtime defers no route as it
/// boots, so its page holds each one, numbered where that boot numbers it,
/// and its checkpoint carries their answers.
fn defers_routes(plan: &Plan, location: &str, ids: Ids) -> bool {
    ids == Ids::Any && route_at(plan, location).is_some_and(|r| r.render == RenderPolicy::Build)
}

/// [`render`], with the view ids the document must carry.
pub fn render_as<D: DataSource + 'static>(
    plan: &Plan,
    data: impl Fn() -> D,
    viewport: exact_runner::Viewport,
    location: &str,
    site: &Site,
    deadline: Duration,
    ids: Ids,
) -> Result<Rendered, String> {
    render_with(
        plan,
        &data,
        viewport,
        location,
        site,
        deadline,
        ids,
        Projection::Auto,
    )
}

/// How a render writes its document (LLP 1048.004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Projection {
    /// From the runner's instance tree, with no kernel, where the page's
    /// ids are nobody's ([`Ids::Any`]); else, or when the tree holds what
    /// the fold doesn't cover, from a kernel's nodes.
    /// `EXACT_RENDER_DIRECT=off` keeps every render on a kernel.
    Auto,
    /// From a kernel's nodes.
    Kernel,
    /// From the runner's instance tree, or the error saying why not: what
    /// the differential check compares with [`Projection::Kernel`].
    Direct,
}

/// Whether direct renders are on (`EXACT_RENDER_DIRECT=off` turns them off).
fn direct_renders() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("EXACT_RENDER_DIRECT").as_deref() != Ok("off"))
}

/// Whether a render of `plan` under `ids` writes its document without a
/// kernel, by `projection`; `Err` for [`Projection::Direct`] when it can't.
pub(crate) fn direct_for(plan: &Plan, ids: Ids, projection: Projection) -> Result<bool, String> {
    let allowed = || {
        if ids != Ids::Any {
            return Err("the page's view ids are the wasm runtime's".to_string());
        }
        if !projects_as_booted(plan) {
            return Err("a slot's initializer reads a resource".into());
        }
        if exact_runner::uses::portals(plan) {
            // The fold declines it (runner/src/instance/document.rs); said
            // here, the page goes to the kernel without settling twice.
            return Err("a portal".into());
        }
        Ok(())
    };
    match projection {
        Projection::Kernel => Ok(false),
        Projection::Auto => Ok(direct_renders() && allowed().is_ok()),
        Projection::Direct => allowed().map(|()| true),
    }
}

/// [`render_as`], written as `projection` says.
#[allow(clippy::too_many_arguments)]
pub fn render_with<D: DataSource + 'static, F: Fn() -> D>(
    plan: &Plan,
    data: &F,
    viewport: exact_runner::Viewport,
    location: &str,
    site: &Site,
    deadline: Duration,
    ids: Ids,
    projection: Projection,
) -> Result<Rendered, String> {
    render_with_at(
        plan,
        data,
        viewport,
        location,
        site,
        deadline,
        ids,
        projection,
        render_time(),
        &Default::default(),
    )
}

pub(crate) fn mounted_location<'a>(location: &'a str, base: &str) -> std::borrow::Cow<'a, str> {
    if base.is_empty() || base == "/" {
        std::borrow::Cow::Borrowed(location)
    } else {
        std::borrow::Cow::Owned(format!("{}{location}", base.trim_end_matches('/')))
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_with_faults_at<D: DataSource + 'static, F: Fn() -> D>(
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
    shell: Option<&str>,
) -> Result<Rendered, String> {
    let program = plan.into();
    let plan = &program;
    let direct = direct_for(plan, ids, projection)?;
    let tables = tables.filter(|_| ids == Ids::Any);
    let defer_media = tables.is_some_and(|t| !t.media.is_empty());
    let settle_start = Instant::now();
    let mut page = settle_at_base(
        plan,
        data,
        viewport,
        location,
        site.base,
        render_ctx(site.origin, &mounted_location(location, site.base), shell),
        deadline,
        direct,
        now_ms,
        delivery,
        None,
        faults,
        defer_media,
        ids,
    )?;
    let settle_ms = settle_start.elapsed().as_secs_f64() * 1000.0;
    let project_start = Instant::now();
    let settled_tree = if direct {
        match page.runner.document_tree() {
            Ok(tree) => {
                let (document, _) = exact_web::document::project_tree(
                    &tree,
                    &page.runner,
                    exact_web::document::Writing {
                        origin: site.origin,
                        js_target: ids == Ids::Any,
                        prioritize_image: true,
                        tables,
                        ..exact_web::document::Writing::at(location)
                    },
                )
                .map_err(|e| e.to_string())?;
                Some((document, tree.handlers(plan)))
            }
            Err(why) if projection == Projection::Auto => {
                return with_kernel(
                    plan, data, page, &why, viewport, location, site, deadline, delivery, faults,
                    tables, shell,
                );
            }
            Err(why) => {
                retire(page, data);
                return Err(why.to_string());
            }
        }
    } else if ids == Ids::Any && projects_as_booted(plan) {
        Some((
            project_at_origin(&page.runner, location, site.origin, ids == Ids::Any, tables)
                .map_err(|e| e.to_string())?,
            page.runner.handlers(),
        ))
    } else {
        None
    };
    let mut done = written(
        plan,
        data,
        page,
        settled_tree,
        viewport,
        location,
        site,
        ids,
        delivery,
        tables,
    )?;
    done.settle_ms = settle_ms;
    done.project_ms = project_start.elapsed().as_secs_f64() * 1000.0;
    Ok(done)
}

/// A settled page whose tree has no kernel-free document (`why`), written
/// with a kernel. What the fold doesn't cover is projected from the page's
/// checkpoint, so no source is asked a second time. A tree a kernel would
/// refuse is rendered again with one, which reports the refusal.
#[allow(clippy::too_many_arguments)]
pub(crate) fn with_kernel<D: DataSource + 'static, F: Fn() -> D>(
    plan: &exact_runner::Program,
    data: &F,
    page: Settling<D>,
    why: &exact_runner::DocTreeError,
    viewport: exact_runner::Viewport,
    location: &str,
    site: &Site,
    deadline: Duration,
    delivery: &exact_runner::delivery::Delivery,
    faults: Option<&exact_runner::runner::faults::Faults>,
    tables: Option<&exact_web::document::NodeTables>,
    shell: Option<&str>,
) -> Result<Rendered, String> {
    crate::log(format_args!("render {location}: with a kernel ({why})"));
    if matches!(why, exact_runner::DocTreeError::Unsupported(_)) {
        return written(
            plan,
            data,
            page,
            None,
            viewport,
            location,
            site,
            Ids::Any,
            delivery,
            tables,
        );
    }
    let now_ms = page.runner.now_ms();
    retire(page, data);
    render_with_faults_at(
        plan,
        data,
        viewport,
        location,
        site,
        deadline,
        Ids::Any,
        Projection::Kernel,
        now_ms,
        delivery,
        faults,
        tables,
        shell,
    )
}

fn isolate_boot<T>(defer: bool, faults: String, boot: impl FnOnce() -> T) -> T {
    exact_runner::time::with_launch_faults(Some(faults), || {
        exact_runner::page::defer_covered_routes(defer, boot)
    })
}

/// A settled page's [`Rendered`]: its document is `settled_tree` (with its
/// handlers), the settled runner's own projection, or else the checkpoint's.
#[allow(clippy::too_many_arguments)]
fn written<D: DataSource + 'static, F: Fn() -> D>(
    plan: &exact_runner::Program,
    data: &F,
    mut page: Settling<D>,
    settled_tree: Option<(Document, Handlers)>,
    viewport: exact_runner::Viewport,
    location: &str,
    site: &Site,
    ids: Ids,
    delivery: &exact_runner::delivery::Delivery,
    tables: Option<&exact_web::document::NodeTables>,
) -> Result<Rendered, String> {
    let (checkpoint, settled, clocked) = (page.checkpoint.clone(), page.settled, page.clocked);
    let ctx = page.ctx.clone();
    debug_assert!(!page.runner.faults().has_source_hold());
    let seed = page.runner.said_seed();
    let mut drew = ambient_tainted(&mut page.runner);
    let failed = std::mem::take(&mut page.failed);
    retire(page, data);
    // @ref LLP 1048.000 D6 — the document is the checkpoint's projection,
    // from a runner booted from the page's checkpoint with a fresh source,
    // as the runtime boots: its first tree is built in one pass, so its view
    // ids are the runtime's, a pending answer's placeholder included. The
    // runner that settled built its tree as answers arrived. The boot asks
    // an open stream again (`ask_at_launch`), which a ready source answers,
    // so a view that reads `pending` of it shows its placeholder. A document
    // whose ids nobody keeps is the settled tree's projection where that is
    // the same ([`Ids::Any`]); where it is booted, its boot asks nothing
    // again, a fault row's ask included, while keeping its pending state.
    let state = read_checkpoint(&checkpoint).map_err(|e| format!("the checkpoint: {e}"))?;
    let (document, handlers) = match settled_tree {
        Some(settled) => settled,
        None => {
            let defer = defers_routes(plan, location, ids);
            let defer_media = ids == Ids::Any && tables.is_some_and(|t| !t.media.is_empty());
            let mut seed = state.clone();
            if ids == Ids::Any {
                seed.open.clear();
                seed.projecting = true;
            }
            let mut booted = exact_runner::page::Platform::Web
                .boot(|| {
                    exact_runner::page::defer_media(defer_media, || {
                        isolate_boot(defer, String::new(), || {
                            let mut source = Anonymous::new(data());
                            source.render_web(Some(ctx));
                            let mut booted = Runner::boot_checkpoint(
                                plan.clone(),
                                source,
                                Kernel::with_monospace_on_demand(),
                                &seed,
                                Vec::new(),
                                delivery.clone(),
                                viewport,
                                location,
                            )?;
                            booted.build_every_tab()?;
                            Ok::<_, exact_runner::RunnerError>(booted)
                        })
                    })
                })
                .map_err(|e| format!("boot from the checkpoint: {e:?}"))?;
            // An open stream asked again at boot may draw or read the ambient clock
            drew |= ambient_tainted(&mut booted);
            (
                project_at_origin(&booted, location, site.origin, ids == Ids::Any, tables)
                    .map_err(|e| e.to_string())?,
                booted.handlers(),
            )
        }
    };
    // Only the JavaScript runtime's pages, whose document carries no view
    // ids, infer an activation (LLP 1048.007 D1).
    let js = ids == Ids::Any;
    let clocked = clocked || !js;
    finish(
        plan, site, location, document, handlers, checkpoint, seed, state, settled, clocked,
        viewport, drew, js, failed,
    )
}

/// A runner settled at a location (LLP 1048.000 D9), its document not yet
/// written.
pub(crate) struct Settling<D: DataSource> {
    pub(crate) runner: Runner<Anonymous<D>>,
    pub(crate) ctx: Arc<exact_runner::RenderWeb>,
    pub(crate) settled: Settled,
    pub(crate) checkpoint: String,
    /// Something was still due on its clock when it settled: a timer, a
    /// frame task (LLP 1048.007 D1).
    pub(crate) clocked: bool,
    /// The resources whose requests failed ([`Rendered::failed`]).
    pub(crate) failed: Vec<String>,
}

/// Boot a fresh runner at `location` with a fresh source (LLP 1048.000 D10)
/// and run its requests until the document settles or `deadline` passes.
/// `detached`: its kernel keeps nothing, and its document is written from
/// its instance tree (LLP 1048.004).
fn render_time() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as f64
}

/// What sees a render's runner as it boots, before its first answer (a
/// route's boot document, LLP 1048.005).
pub(crate) type OnBoot<'a, D> = &'a mut dyn FnMut(&mut Runner<Anonymous<D>>);

#[allow(clippy::too_many_arguments)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn settle_at<D: DataSource + 'static, F: Fn() -> D>(
    plan: &exact_runner::Program,
    data: &F,
    viewport: exact_runner::Viewport,
    location: &str,
    ctx: Arc<exact_runner::RenderWeb>,
    deadline: Duration,
    detached: bool,
    now_ms: f64,
    delivery: &exact_runner::delivery::Delivery,
    on_boot: Option<OnBoot<'_, D>>,
    faults: Option<&exact_runner::runner::faults::Faults>,
    defer_media: bool,
    ids: Ids,
) -> Result<Settling<D>, String> {
    settle_at_base(
        plan,
        data,
        viewport,
        location,
        "/",
        ctx,
        deadline,
        detached,
        now_ms,
        delivery,
        on_boot,
        faults,
        defer_media,
        ids,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn settle_at_base<D: DataSource + 'static, F: Fn() -> D>(
    plan: &exact_runner::Program,
    data: &F,
    viewport: exact_runner::Viewport,
    location: &str,
    base: &str,
    ctx: Arc<exact_runner::RenderWeb>,
    deadline: Duration,
    detached: bool,
    now_ms: f64,
    delivery: &exact_runner::delivery::Delivery,
    on_boot: Option<OnBoot<'_, D>>,
    faults: Option<&exact_runner::runner::faults::Faults>,
    defer_media: bool,
    ids: Ids,
) -> Result<Settling<D>, String> {
    // Both complete documents and streamed JS pages settle through this entry.
    if faults.is_some_and(exact_runner::runner::faults::Faults::has_source_hold) {
        return Err("hold source is unavailable in a render".into());
    }
    exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
    // A renderer runs any plan it is handed: every capability is linked
    // (LLP 1047 D7), so a projection never meets one it can't write.
    exact_web::link(exact_web_capabilities::ALL);
    // `EXACT_RENDER_REALMS=warm`: a worker keeps the data source (its module
    // realm, activated) of a render that settled and renders the next page
    // with it, instead of building a realm per render (LLP 1048.000 D10's
    // fresh realm). For anonymous pages only: a realm's module state (its
    // caches, counters) carries from one render to the next.
    let warm = warm_realms() && faults.is_none();
    // The last render's runner, if its worker did not drop it after sending.
    retire_renders();
    // A realm is its bake's alone ([`with_bake`]): a render takes only one
    // its own bake's render left or made.
    let bake = current_bake();
    let pooled = warm
        .then(|| {
            REALMS.with(|p| {
                let mut realms = p.borrow_mut();
                let at = realms.iter().rposition(|(of, _)| *of == bake)?;
                Some(realms.remove(at).1)
            })
        })
        .flatten()
        .and_then(|b| b.downcast::<Anonymous<D>>().ok())
        .map(|b| *b);
    // Else the realm this worker made while it was idle ([`make_realm`]):
    // nothing has run in it but the module's own initialization.
    let made = || {
        MADE.with(|m| m.borrow_mut().take_if(|(of, _)| *of == bake))
            .and_then(|(_, b)| b.downcast::<Anonymous<D>>().ok())
            .map(|b| *b)
    };
    let settling = pooled
        .or_else(made)
        .unwrap_or_else(|| Anonymous::new(data()));
    // The deadline waits for sources, not for the transport to start. A
    // worker keeps its executor between renders that settled, so the
    // transport's connections to an origin are reused (a fresh TLS
    // connection per render cost RealWorld most of its latency, measured
    // 2026-09-28); one that hit its deadline, with work in flight, is dropped.
    // The origins its declared sources carry too (LLP 1162.001 D3).
    // HTTP answers belong to the server, across workers and expired renders
    // (LLP 1153.001 D7); no runner or module state enters that cache.
    let grants =
        exact_runner::grants::with_declared(exact_runner::DataSource::grants(&settling), plan);
    let mut executor = if faults.is_some() {
        Executor::start_with_cache(&grants, exact_executor::SharedHttpCache::new())
    } else {
        EXECUTORS
            .with(|pool| {
                let mut pool = pool.borrow_mut();
                let at = pool.iter().position(|(g, _)| *g == grants)?;
                Some(pool.remove(at).1)
            })
            .unwrap_or_else(|| Executor::start(&grants))
    };
    // The page this render draws (`page_url`): its origin's requests are the render's own.
    executor.set_render_page(ctx.page_origin.as_deref(), page_url::draw());
    let until = Instant::now() + deadline;
    let watchdog = Watchdog::arm(settling.interrupt(), until);
    let kernel = || {
        if detached {
            Kernel::detached()
        } else {
            Kernel::with_monospace_on_demand()
        }
    };
    let defer = defers_routes(plan, location, ids);
    let boot = |mut source: Anonymous<D>| {
        source.render_web(Some(ctx.clone()));
        let spec = faults.map_or_else(String::new, exact_runner::runner::faults::Faults::spec);
        exact_runner::page::Platform::Web.boot(|| {
            exact_runner::page::defer_media(defer_media, || {
                isolate_boot(defer, spec, || {
                    Runner::boot_at(
                        plan.clone(),
                        source,
                        kernel(),
                        viewport,
                        location,
                        now_ms,
                        delivery.clone(),
                    )
                })
            })
        })
    };
    // A realm made ahead (or kept warm) is active, so boot asks its sources
    // itself: a call the deadline stops there is the deadline, as it is in
    // `activate` for a fresh realm. The page boots again on a realm not yet
    // active, which asks nothing, and ends at the deadline with what boot
    // asked shown as placeholders (a boot error was a 500 before).
    let (mut runner, booted_late) = match boot(settling) {
        Ok(runner) => (runner, false),
        Err(_) if watchdog.fired() => (
            boot(Anonymous::new(data())).map_err(|e| format!("boot: {e:?}"))?,
            true,
        ),
        Err(e) => return Err(format!("boot: {e:?}")),
    };
    // The page is the web's: its packages answer as there, not as on this machine.
    runner.set_module_target("web");
    // A rendered page holds every tab panel, which the JS target adopts at
    // boot, building every one (LLP 1075.003 §9.14).
    runner
        .build_every_tab()
        .map_err(|e| format!("boot: {e:?}"))?;
    // The boot document, before any answer: a route's `paint=boot`
    // (LLP 1048.005).
    if let Some(on_boot) = on_boot {
        on_boot(&mut runner);
    }
    let mut failed = Vec::new();
    let settled = match if booted_late {
        Ok(Settled::Deadline)
    } else {
        executor.set_render(Some(ctx.clone()));
        activate(&mut runner, until).and_then(|()| {
            settle(&mut runner, &executor, until, &mut failed).map_err(|e| format!("{e:?}"))
        })
    } {
        Ok(settled) => settled,
        // The call running at the deadline was stopped and refused, so what
        // it answers shows its placeholder: the render ends at the deadline.
        Err(_) if watchdog.fired() => Settled::Deadline,
        Err(e) => return Err(e),
    };
    drop(watchdog);
    // Whatever is still in flight is abandoned with the render; an executor
    // with nothing in flight goes back to this worker's pool, its open
    // streams let go.
    if matches!(settled, Settled::Deadline) || faults.is_some() {
        drop(executor);
    } else {
        executor.set_render(None);
        executor.forget(|_| false);
        let _ = executor.drain();
        EXECUTORS.with(|pool| keep(&mut pool.borrow_mut(), (grants, executor)));
    }
    let checkpoint = checkpoint(&runner, &mounted_location(location, base));
    let clocked = runner.timer_due_ms().is_some() || runner.wants_frames();
    for (name, _) in runner.failed_resources() {
        if !failed.iter().any(|seen| seen == name) {
            failed.push(name.to_string());
        }
    }
    Ok(Settling {
        runner,
        ctx,
        settled,
        checkpoint,
        clocked,
        failed,
    })
}

/// Whether a render drew randomness or read the ambient clock (including module-level taint,
/// LLP 1195.000 D2.4): such a page is neither shared across readers nor emitted by `render=build`.
pub(crate) fn ambient_tainted<D: DataSource>(runner: &mut Runner<D>) -> bool {
    let (clock, entropy) = runner.data().ambient_taint("");
    runner.store().entropy_draws() > 0 || runner.store().clock_reads() > 0 || clock || entropy
}

/// A settled render's runner, done with: its realm kept warm
/// (`EXACT_RENDER_REALMS=warm`, a render that settled and drew nothing,
/// since its module may hold a draw, which is the device's: LLP 1069.005
/// D2), and the runner dropped once the page is sent ([`retire_renders`]),
/// off the response's path.
pub(crate) fn retire<D: DataSource + 'static, F: Fn() -> D>(page: Settling<D>, data: &F) {
    let Settling {
        mut runner,
        settled,
        ..
    } = page;
    if warm_realms()
        && runner.data().placement() != exact_runner::Placement::Worker
        && runner.faults().is_empty()
        && !matches!(settled, Settled::Deadline)
        && !runner.data().abandoned_work_in_flight()
        && !ambient_tainted(&mut runner)
    {
        let used = std::mem::replace(runner.data(), Anonymous::new(data()));
        REALMS.with(|p| keep(&mut p.borrow_mut(), (current_bake(), Box::new(used))));
    }
    RETIRED.with(|r| r.borrow_mut().push(Box::new(runner)));
}

/// The events each view of a document hears.
type Handlers = exact_kernel::SortedMap<exact_kernel::ViewId, Vec<exact_plan::EventKind>>;

/// The rendered page's head, digest and activation around its document.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finish(
    plan: &Plan,
    site: &Site,
    location: &str,
    document: Document,
    handlers: Handlers,
    checkpoint: String,
    seed: Option<f64>,
    state: exact_runner::Checkpoint,
    settled: Settled,
    clocked: bool,
    viewport: exact_runner::Viewport,
    drew: bool,
    js: bool,
    failed: Vec<String>,
) -> Result<Rendered, String> {
    let head = document
        .page_head(plan, site, location)
        .map_err(|e| e.to_string())?;
    let digest = digest(&encoded(plan), location, &checkpoint, &document.root);
    let (activation, wake) = activation(plan, location, &state, &handlers, clocked, &viewport, js);
    Ok(Rendered {
        document,
        head,
        checkpoint,
        seed,
        digest,
        state,
        settled,
        wake,
        activate: activation,
        runtime_form: false,
        chooses_scheme: exact_runner::uses::chooses_scheme(plan),
        persisted_state: persisted_state(plan),
        drew,
        failed,
        settle_ms: 0.0,
        project_ms: 0.0,
    })
}

/// Persisted root slots `(app, window)` the plan declares (LLP 1116 D5).
pub(crate) fn persisted_state(plan: &Plan) -> (Vec<String>, Vec<String>) {
    let mut app = Vec::new();
    let mut window = Vec::new();
    for slot in &plan.slots {
        match slot.persist {
            exact_plan::PersistScope::App => app.push(plan.str(slot.name).to_owned()),
            exact_plan::PersistScope::Window => window.push(plan.str(slot.name).to_owned()),
            exact_plan::PersistScope::None => {}
        }
    }
    (app, window)
}

/// The plans a process keeps the bytes of: past the bakes one server of many
/// holds (for example, 35 bakes), so no render of any of them encodes its plan.
const KNOWN_PLANS: usize = 64;

/// `plan`'s bytes, for the digest: encoded once per plan a process renders,
/// not per page (57 KB for RealWorld's).
fn encoded(plan: &Plan) -> std::sync::Arc<Vec<u8>> {
    static KNOWN: Mutex<Vec<(Plan, std::sync::Arc<Vec<u8>>)>> = Mutex::new(Vec::new());
    let mut known = KNOWN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some((_, bytes)) = known.iter().find(|(p, _)| p == plan) {
        return std::sync::Arc::clone(bytes);
    }
    let bytes = std::sync::Arc::new(plan.encode());
    if known.len() == KNOWN_PLANS {
        known.remove(0);
    }
    known.push((plan.clone(), std::sync::Arc::clone(&bytes)));
    bytes
}

thread_local! {
    /// Each render worker's settled executors, by grants, oldest first.
    static EXECUTORS: std::cell::RefCell<Vec<(String, Executor)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Each render worker's warm data sources (`EXACT_RENDER_REALMS=warm`),
    /// each with the bake it is of, oldest first.
    static REALMS: std::cell::RefCell<Vec<(String, Box<dyn std::any::Any>)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Each render worker's realm made ahead, never used ([`make_realm`]),
    /// with the bake it is of.
    static MADE: std::cell::RefCell<Option<(String, Box<dyn std::any::Any>)>> = const { std::cell::RefCell::new(None) };
    /// Each render worker's finished runners, dropped after the page is sent.
    static RETIRED: std::cell::RefCell<Vec<Box<dyn std::any::Any>>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The bake this thread renders ([`with_bake`]): empty in a process that
    /// serves one.
    static CURRENT_BAKE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// The executors, and the warm realms, one worker keeps between renders: a
/// server of many bakes meets more grants and bakes than this, and a worker's
/// memory stays bounded by dropping the oldest.
const KEPT_PER_WORKER: usize = 16;

/// Keep `entry` in a worker's `pool`, dropping its oldest at the bound.
fn keep<T>(pool: &mut Vec<T>, entry: T) {
    if pool.len() >= KEPT_PER_WORKER {
        pool.remove(0);
    }
    pool.push(entry);
}

/// The bake this thread renders ([`with_bake`]).
fn current_bake() -> String {
    CURRENT_BAKE.with(|bake| bake.borrow().clone())
}

/// The bake this thread renders and where its renders read the app's own
/// files, for a thread that renders on this one's behalf to enter
/// ([`with_bake`]).
pub(crate) fn bake_scope() -> (String, Option<std::path::PathBuf>) {
    (current_bake(), executor::assets())
}

/// Run `render` as the bake `key`, whose own files are in `assets`: a realm
/// kept or made on this thread is taken only by a render of the same bake,
/// and a render's fetch of a rooted `/assets/` path is answered from
/// `assets`. A server of many bakes wraps each request in it; what the thread
/// rendered before is restored when `render` returns or panics.
pub(crate) fn with_bake<R>(
    key: &str,
    assets: Option<std::path::PathBuf>,
    render: impl FnOnce() -> R,
) -> R {
    struct Restore {
        bake: String,
        assets: Option<std::path::PathBuf>,
    }
    impl Drop for Restore {
        fn drop(&mut self) {
            CURRENT_BAKE.with(|bake| bake.replace(std::mem::take(&mut self.bake)));
            executor::swap_assets(self.assets.take());
        }
    }
    let _restore = Restore {
        bake: CURRENT_BAKE.with(|bake| bake.replace(key.to_owned())),
        assets: executor::swap_assets(assets),
    };
    render()
}

fn warm_realms() -> bool {
    static WARM: OnceLock<bool> = OnceLock::new();
    *WARM.get_or_init(|| std::env::var("EXACT_RENDER_REALMS").as_deref() == Ok("warm"))
}

/// Drop this worker's finished renders: their runners and module realms.
pub(crate) fn retire_renders() {
    let retired = RETIRED.with(|r| std::mem::take(&mut *r.borrow_mut()));
    drop(retired);
}

/// Drop this render thread's JavaScript runtimes while its supporting
/// thread-locals are still available.
pub(crate) fn shutdown_render_thread() {
    let retired = RETIRED.with(|r| std::mem::take(&mut *r.borrow_mut()));
    let made = MADE.with(|m| m.borrow_mut().take());
    let realms = REALMS.with(|r| std::mem::take(&mut *r.borrow_mut()));
    let executors = EXECUTORS.with(|e| std::mem::take(&mut *e.borrow_mut()));
    drop(retired);
    drop(made);
    drop(realms);
    drop(executors);
}

/// Make this worker's next render's module realm now (LLP 1048.000 D10's
/// fresh realm, made ahead): a new source from `data`, loaded, which only
/// the next render on this thread takes, once. A worker calls it when it is
/// idle and nothing waits for it, and keeps at most one: the realm is made
/// on the thread that will use it (an engine never crosses a thread), and
/// every realm made is one a render would have made, so the CPU is moved
/// off the request's path, not added. A source that cannot load now is
/// left for the render to make, and to report. It is bound to `plan`, the
/// server's, before it loads, as a render's own source is: what a module
/// reads of the plan while it initializes (the page's language, for a
/// formatter it builds then) is what its render will read. The identity
/// gate comes first, as at boot: another app's source is neither bound nor
/// loaded here, and its render's boot refuses it.
pub(crate) fn make_realm<D: DataSource + 'static>(data: fn() -> D, plan: &Plan) {
    if warm_realms() || MADE.with(|m| m.borrow().is_some()) {
        return;
    }
    let mut source = Anonymous::new(data());
    if source.placement() == exact_runner::Placement::Worker || !plan.is_app(source.app_id()) {
        return;
    }
    source.bind(plan);
    if matches!(source.preload(), Ok(true)) && source.activate().is_ok() {
        MADE.with(|m| *m.borrow_mut() = Some((current_bake(), Box::new(source))));
    }
}

/// The deadline, for a source call still running then (LLP 1048.000 D10):
/// the source's interrupt triggers at `until`, unless the render finished
/// first. A source without one runs its calls to the end. One thread keeps
/// every render's deadline ([`Deadlines`]); a render arms and disarms an
/// entry, never a thread of its own (a thread per render was ~3% of
/// RealWorld's CPU a page, measured 2026-09-29).
struct Watchdog {
    armed: Option<u64>,
    fired: Arc<AtomicBool>,
}

impl Watchdog {
    fn arm(interrupt: Option<Interrupt>, until: Instant) -> Watchdog {
        let fired = Arc::new(AtomicBool::new(false));
        let armed =
            interrupt.map(|interrupt| Deadlines::get().arm(until, interrupt, fired.clone()));
        Watchdog { armed, fired }
    }

    fn fired(&self) -> bool {
        self.fired.load(Ordering::SeqCst)
    }
}

impl Drop for Watchdog {
    /// Disarmed, its interrupt never triggers: an entry fires under the
    /// same lock that removes it.
    fn drop(&mut self) {
        if let Some(id) = self.armed.take() {
            Deadlines::get().disarm(id);
        }
    }
}

/// The renders' armed deadlines and the one thread that fires them.
struct Deadlines {
    armed: Mutex<(u64, Vec<Deadline>)>,
    changed: Condvar,
}

struct Deadline {
    id: u64,
    until: Instant,
    interrupt: Interrupt,
    fired: Arc<AtomicBool>,
}

impl Deadlines {
    fn get() -> &'static Deadlines {
        static DEADLINES: OnceLock<&'static Deadlines> = OnceLock::new();
        DEADLINES.get_or_init(|| {
            let deadlines: &'static Deadlines = Box::leak(Box::new(Deadlines {
                armed: Mutex::new((0, Vec::new())),
                changed: Condvar::new(),
            }));
            std::thread::Builder::new()
                .name("exact-render-deadline".into())
                .spawn(move || deadlines.run())
                .expect("the deadline thread starts");
            deadlines
        })
    }

    fn arm(&self, until: Instant, interrupt: Interrupt, fired: Arc<AtomicBool>) -> u64 {
        let mut armed = self.armed.lock().unwrap();
        armed.0 += 1;
        let id = armed.0;
        armed.1.push(Deadline {
            id,
            until,
            interrupt,
            fired,
        });
        self.changed.notify_one();
        id
    }

    fn disarm(&self, id: u64) {
        self.armed.lock().unwrap().1.retain(|d| d.id != id);
    }

    fn run(&self) {
        let mut armed = self.armed.lock().unwrap();
        loop {
            let now = Instant::now();
            armed.1.retain(|d| {
                if d.until > now {
                    return true;
                }
                d.fired.store(true, Ordering::SeqCst);
                d.interrupt.trigger();
                false
            });
            armed = match armed.1.iter().map(|d| d.until).min() {
                Some(next) => self.changed.wait_timeout(armed, next - now).unwrap().0,
                None => self.changed.wait(armed).unwrap(),
            };
        }
    }
}

/// A module that loads after first pixel on a device (LLP 1027 D4) loads
/// now: a render has no first pixel to protect. What it would have been
/// asked at `data_ready` it is asked here.
fn activate<D: DataSource>(runner: &mut Runner<D>, until: Instant) -> Result<(), String> {
    loop {
        match runner.data_ref().preload() {
            Ok(true) => break,
            Ok(false) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(1));
            }
            Ok(false) => return Err("the data module did not prepare before the deadline".into()),
            Err(e) => return Err(format!("prepare data: {e:?}")),
        }
    }
    runner
        .data()
        .activate()
        .map_err(|e| format!("activate data: {e:?}"))?;
    runner
        .data_ready()
        .map_err(|e| format!("data ready: {e:?}"))?;
    Ok(())
}

// Losing the log reader must not interrupt a response or SIGTERM's drain.
fn log(line: std::fmt::Arguments<'_>) {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn run_server<D: DataSource + 'static>(server: Server, data: fn() -> D) -> std::process::ExitCode {
    run_until_drained(server.addr(), server.stopper(), || server.run(data))
}

/// Serve `server`'s bakes until SIGTERM or SIGINT drains it: what a binary
/// that holds many bakes runs, as [`main`] runs one bake's server under
/// `--serve`. Its first line says where it listens.
pub fn run_multi_server<D: DataSource + 'static>(server: MultiServer<D>) -> std::process::ExitCode {
    run_until_drained(server.addr(), server.stopper(), || server.run())
}

/// Say where a server listens, drain it on SIGTERM or SIGINT, and `run` it
/// to its end.
fn run_until_drained(
    addr: std::net::SocketAddr,
    stopper: Stopper,
    run: impl FnOnce() -> std::io::Result<()>,
) -> std::process::ExitCode {
    use std::process::ExitCode;
    log(format_args!("serving http://{addr}/"));
    drain_on_signal(stopper);
    match run() {
        Ok(()) => {
            log(format_args!("drained"));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("render: serve: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(test, unix))]
mod stdout_tests;

/// SIGTERM or SIGINT drains the server (D10): a restart loses no render
/// in flight.
fn drain_on_signal(stopper: Stopper) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static SIGNALLED: AtomicBool = AtomicBool::new(false);
    extern "C" fn signalled(_: libc::c_int) {
        SIGNALLED.store(true, Ordering::SeqCst);
    }
    // SAFETY: the handler only stores to an atomic, which is signal-safe.
    unsafe {
        libc::signal(libc::SIGTERM, signalled as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, signalled as *const () as libc::sighandler_t);
    }
    let _ = std::thread::Builder::new()
        .name("exact-render-drain".into())
        .spawn(move || {
            while !SIGNALLED.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(20));
            }
            log(format_args!("draining"));
            stopper.stop();
        });
}

fn json(text: &str) -> String {
    serde_json::Value::String(text.into()).to_string()
}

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
        assert!(MADE.with(|m| m.borrow().is_some()), "b's render left a's realm");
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
        assert_eq!((pool[0], pool[KEPT_PER_WORKER - 1]), (2, KEPT_PER_WORKER + 1));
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
            contract::compile(&format!("component App\n{resources}  view\n    text \"x\"\n"))
                .unwrap()
        };
        let site = Site {
            name: "Ending",
            origin: None,
            base: "/",
        };
        let rendered = render(&plan_of(&ENDINGS), || Ending, Default::default(), "/", &site, DEADLINE).unwrap();
        assert_eq!(rendered.settled, Settled::Complete);
        let mut failed = rendered.failed.clone();
        failed.sort();
        assert_eq!(failed, ["busy", "down", "gone"]);
        let rendered = render(&plan_of(&["up", "missing"]), || Ending, Default::default(), "/", &site, DEADLINE).unwrap();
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
            contract::compile(&format!("component App\n{resources}  view\n    text \"x\"\n"))
                .unwrap()
        };
        let compare = |names: &[&str], notfound| {
            let plan = plan_of(names);
            compare::location(&plan, &|| Ending, Default::default(), "/", notfound, &Site::default(), DEADLINE, None, &Default::default(), None)
        };
        assert_eq!(compare(&ENDINGS, false), r#","same":true,"status":200,"settled":true,"failed":["busy","down","gone"]"#);
        assert_eq!(compare(&["up", "missing"], false), r#","same":true,"status":200,"settled":true,"failed":[]"#);
        assert_eq!(compare(&["up"], true), r#","same":true,"status":404,"settled":true,"failed":[]"#);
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

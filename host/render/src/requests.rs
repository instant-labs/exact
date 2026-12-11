//! A settle's requests: handed to the executor, and an app's aborts answered.
use super::{Executor, Settled};
use super::{Ids, Projection, Rendered};
use exact_executor::RenderHttpStarts;
use exact_runner::{
    DataSource, Dispatch, FailureKind, Outcome, RenderHttpPolicy as Policy, RequestOut, Runner,
    RunnerError,
};
use exact_web::document::Site;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// [`crate::render_with`], with a fixed render timestamp in milliseconds since the
/// Unix epoch, including every initializer, resource argument and checkpoint,
/// and the web build's delivery facts available before any initializer runs.
#[allow(clippy::too_many_arguments)]
pub fn render_with_at<D: DataSource + 'static, F: Fn() -> D>(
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
) -> Result<Rendered, String> {
    super::render_with_faults_at(
        plan, data, viewport, location, site, deadline, ids, projection, now_ms, delivery, None,
        None, None,
    )
}

fn defer<D: DataSource>(r: &Runner<D>, x: &Executor, h: &mut Held, ticket: u64) {
    let cancel: Vec<_> = r
        .sibling_tickets(ticket)
        .into_iter()
        .filter(|&t| {
            h.gated_fetches.remove(&t);
            h.waiting.remove(&t);
            h.ruled.remove(&t);
            h.parked.retain(|_, r| r.ticket != t);
            h.refused.insert(t) && t != ticket
        })
        .collect();
    x.cancel(&cancel);
}

fn skip_deferred<D: DataSource>(r: &Runner<D>, x: &Executor, h: &mut Held, t: u64) -> bool {
    if !h.refused.contains(&t) && r.ticket_deferred_by_queued(t) {
        defer(r, x, h, t);
    }
    h.refused.contains(&t)
}

fn hand_out<D: DataSource>(runner: &mut Runner<D>, executor: &Executor, held: &mut Held) {
    executor.forget(|ticket| runner.holds(ticket) && !held.refused.contains(&ticket));
    // Of the uploads it let go, which had begun to go out (LLP 1016.000 D10).
    let started = executor.let_go_started(|ticket| runner.holds(ticket));
    runner.uploads_started(&started);
    lift(runner, executor, held);
    let mut pending = Vec::new();
    let queued: Vec<_> = std::mem::take(&mut held.waiting)
        .into_values()
        .chain(runner.take_requests())
        .collect();
    for r in queued {
        if !runner.holds(r.ticket) {
            continue;
        }
        // A deadline out of range, or a keepalive Fetch would not send, is refused alike on every host, device work
        // too: the executor refuses it at admission, before a fixture, and its refusal is the source's to shape.
        if r.request
            .timeout_refusal()
            .or(r.request.keepalive_refusal())
            .is_some()
        {
            runner.record_render_request(&r);
            held.ruled.insert(r.ticket, r.request.is_ordered());
            run(runner, executor, held, r, Dispatch::Missing);
            continue;
        }
        pending.push((runner.render_http_policy(&r), r));
    }
    for (policy, r) in &pending {
        if *policy == Policy::Defer {
            defer(runner, executor, held, r.ticket);
        }
    }
    for (policy, r) in pending {
        if held.refused.contains(&r.ticket) {
            continue;
        } else if r.request.is_share_ack() {
            let _ = exact_runner::share_ack::arm(runner, &r, false);
        } else if policy == Policy::Wait {
            held.waiting.insert(r.ticket, r);
        } else {
            runner.record_render_request(&r);
            if r.request.fetch.is_some() && !r.request.stream {
                held.gated_fetches.insert(r.ticket);
            }
            let dispatch =
                runner
                    .fault_dispatch(&r)
                    .unwrap_or_else(|| match r.request.continuation {
                        Some(t) => runner.dispatch_work(t),
                        None if r.request.is_native() => runner.native_work(&r.request),
                        None => Dispatch::Missing,
                    });
            run(runner, executor, held, r, dispatch);
        }
    }
    for (token, dispatch) in runner.release_work() {
        if let Some(r) = held.parked.remove(&token) {
            run(runner, executor, held, r, dispatch);
        }
    }
    // Again for what this batch put behind a refusal with nothing earlier
    // in flight: no completion would come to lift it.
    lift(runner, executor, held);
}

/// A render's requests that aren't simply in flight. What the last commit
/// asked for goes to the executor (LLP 1016 D2); a continuation is
/// dispatched on this thread, after that commit (LLP 1027.002 D3), and one
/// its source holds waits for a later release.
#[derive(Default)]
pub(super) struct Held {
    /// Held by their source until a later commit releases them.
    parked: BTreeMap<u64, RequestOut>,
    waiting: BTreeMap<u64, RequestOut>,
    /// Refused by the environment: the resource keeps its placeholder.
    refused: BTreeSet<u64>,
    /// Turned away at the executor's limits: the render is busy.
    busy: BTreeSet<u64>,
    gated_fetches: BTreeSet<u64>,
    /// Refused by a rule every host applies, until the executor's admission
    /// refuses them: whether each is ordered.
    ruled: BTreeMap<u64, bool>,
}

impl Held {
    /// An admission refusal: a rule's goes to the runner, which gives it to
    /// `parse` in its ordered place, as a host does; any other is the
    /// executor's limit, and the render is busy.
    fn refused_at_admission<D: DataSource>(
        &mut self,
        runner: &mut Runner<D>,
        ticket: u64,
        reason: String,
    ) {
        match self.ruled.remove(&ticket) {
            Some(ordered) => runner.refuse_request(ticket, reason, ordered),
            None => {
                self.busy.insert(ticket);
            }
        }
    }
}

/// The ordered fence lifts once the work admitted before it has drained and
/// the runner holds no ordered refusal, as on a host: what it held is
/// admitted, refused, or the render is busy. A limit's refusal with nothing
/// in flight lifts again, until something runs or none is held.
fn lift<D: DataSource>(runner: &mut Runner<D>, executor: &Executor, held: &mut Held) {
    while executor.ordered_idle() && !runner.has_ordered_request_refusals() {
        let refused = executor.resume_ordered();
        if refused.is_empty() {
            return;
        }
        for (ticket, reason) in refused {
            held.refused_at_admission(runner, ticket, reason);
        }
    }
}

fn run<D: DataSource>(
    runner: &mut Runner<D>,
    executor: &Executor,
    held: &mut Held,
    r: RequestOut,
    dispatch: Dispatch,
) {
    let ticket = r.ticket;
    let admitted = match dispatch {
        Dispatch::Run(work) => executor.run(r, Some(work)),
        Dispatch::Held => {
            if let Some(token) = r.request.continuation {
                held.parked.insert(token, r);
            }
            Ok(())
        }
        // A re-ask: settled in its ordered place, no work (LLP 1041 §8.4).
        Dispatch::Again => executor.again(&r),
        Dispatch::Host(_) | Dispatch::Missing => executor.run(r, None),
    };
    if let Err(reason) = admitted {
        held.refused_at_admission(runner, ticket, reason);
    }
}

/// A fetch the app aborted: its answer goes on now, and its request is
/// cancelled whatever its method, as on a host. Whether any answer went on.
pub(super) fn settle_aborts<D: DataSource>(
    runner: &mut Runner<D>,
    executor: &Executor,
    held: &mut Held,
) -> Result<bool, RunnerError> {
    runner.collect_aborts();
    let mut aborted = false;
    while let Some((ticket, outcome)) = runner.take_aborted_answer() {
        if !skip_deferred(runner, executor, held, ticket) {
            runner.fulfill_measured(ticket, outcome, None)?;
            aborted = true;
            break;
        }
    }
    executor.cancel(&runner.take_explicit_aborts());
    Ok(aborted)
}

/// Run `runner`'s requests through `executor` until none is in flight but
/// the ones the environment refused, or until `deadline`. Each reply is a
/// commit, as on a host; a failed request is the source's data to shape
/// (LLP 1016 D4), and its resource's name goes in `failed`
/// ([`failed_outcome`]). An error returned by fulfillment ends the render.
pub fn settle<D: DataSource>(
    runner: &mut Runner<D>,
    executor: &Executor,
    deadline: Instant,
    failed: &mut Vec<String>,
) -> Result<Settled, RunnerError> {
    settle_with_clock(
        runner,
        executor,
        deadline,
        Instant::now,
        || executor.drain().pop(),
        failed,
    )
}

fn settle_with_clock<D: DataSource>(
    runner: &mut Runner<D>,
    executor: &Executor,
    deadline: Instant,
    clock: impl Fn() -> Instant,
    next: impl FnMut() -> Option<super::pump::Completion>,
    failed: &mut Vec<String>,
) -> Result<Settled, RunnerError> {
    let starts = Arc::new(RenderHttpStarts::open());
    executor.set_render_http_starts(Some(starts.clone()));
    let result = pump_render(runner, executor, &starts, deadline, clock, next, failed);
    for ticket in starts.close() {
        runner.record_render_dispatch(ticket);
    }
    if matches!(result, Ok(Settled::Deadline)) {
        let tickets: Vec<_> = runner
            .pending()
            .into_iter()
            .map(|(_, ticket)| ticket)
            .collect();
        executor.cancel(&tickets);
    }
    executor.set_render_http_starts(None);
    result
}

fn pump_render<D: DataSource>(
    runner: &mut Runner<D>,
    executor: &Executor,
    starts: &RenderHttpStarts,
    deadline: Instant,
    clock: impl Fn() -> Instant,
    mut next: impl FnMut() -> Option<super::pump::Completion>,
    failed: &mut Vec<String>,
) -> Result<Settled, RunnerError> {
    let mut held = Held::default();
    loop {
        for ticket in starts.take() {
            runner.record_render_dispatch(ticket);
        }
        hand_out(runner, executor, &mut held);
        // A share acknowledgement's answer, and a refusal by rule, as a host
        // settles them: an ordered refusal once the ordered work admitted
        // before it has settled.
        let mut settled_now = false;
        while clock() < deadline {
            let Some((ticket, outcome)) = runner.take_request_refusal(executor.ordered_idle())
            else {
                break;
            };
            if !skip_deferred(runner, executor, &mut held, ticket) {
                runner.fulfill_measured(ticket, outcome, None)?;
                settled_now = true;
            }
            if clock() >= deadline {
                return Ok(Settled::Deadline);
            }
        }
        if clock() >= deadline {
            if let Some(item) = exact_runner::share_ack::take_any_settled(runner) {
                exact_runner::share_ack::requeue_settled(runner, vec![item]);
                return Ok(Settled::Deadline);
            }
        }
        if settled_now || settle_aborts(runner, executor, &mut held)? {
            if clock() >= deadline {
                return Ok(Settled::Deadline);
            }
            continue;
        }
        if let Some(settled) = completion(runner, &held, true) {
            for ticket in std::mem::take(&mut held.waiting).into_keys() {
                defer(runner, executor, &mut held, ticket);
            }
            return Ok(settled);
        }
        executor.begin_pump();
        let mut pump = super::pump::Pump::new(&clock);
        let mut taken = false;
        loop {
            // An open stream's first value can complete the render (LLP 1162 D3).
            if let Some(settled) = completion(runner, &held, false) {
                return Ok(settled);
            }
            let Some((ticket, outcome, timing)) = pump.take(&mut next) else {
                break;
            };
            for ticket in starts.take() {
                runner.record_render_dispatch(ticket);
            }
            taken = true;
            if skip_deferred(runner, executor, &mut held, ticket) {
                continue;
            }
            let creds = held.gated_fetches.remove(&ticket);
            match &outcome {
                Outcome::Failed {
                    kind: FailureKind::Refused,
                    message,
                } if !(creds && message.contains(exact_runner::RENDER_CREDENTIALS_REFUSAL)) => {
                    defer(runner, executor, &mut held, ticket);
                }
                _ => {
                    if failed_outcome(&outcome) {
                        let pending = runner.pending();
                        if let Some((name, _)) = pending.into_iter().find(|(_, t)| *t == ticket) {
                            if !failed.contains(&name) {
                                failed.push(name);
                            }
                        }
                    }
                    runner.fulfill_measured(ticket, outcome, timing)?;
                }
            }
            if clock() >= deadline {
                return Ok(Settled::Deadline);
            }
        }
        if taken {
            continue;
        }
        if clock() >= deadline {
            return Ok(Settled::Deadline);
        }
        executor.wait(deadline);
    }
}

/// A request that did not complete, or that its server answered as failing
/// for now (5xx, 408, 429). A refusal is the environment's, which the client
/// asks again, and an abort the page's own.
pub(crate) fn failed_outcome(outcome: &Outcome) -> bool {
    match outcome {
        Outcome::Response(response) => matches!(response.status, 408 | 429 | 500..),
        Outcome::Failed { kind, .. } => {
            !matches!(kind, FailureKind::Refused | FailureKind::Aborted)
        }
        _ => false,
    }
}

fn completion<D: DataSource>(runner: &Runner<D>, held: &Held, wait: bool) -> Option<Settled> {
    runner
        .pending()
        .iter()
        // A re-ask's wait is the runner's, never the executor's: no timer
        // fires here, and the checkpoint lists it for the client to ask.
        // A stream that has answered is open, not in flight: the page
        // shows its message, and the checkpoint lists it for the client
        // to subscribe again. A mutation's stream ends with the render.
        .all(|(_, t)| {
            held.refused.contains(t)
                || held.busy.contains(t)
                || (wait && held.waiting.contains_key(t))
                || runner.is_reask_wait(*t)
                || runner.is_open_stream(*t)
        })
        .then_some(if held.busy.is_empty() {
            Settled::Complete
        } else {
            Settled::Busy
        })
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod tests;

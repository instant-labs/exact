//! An upload's place in its executor (LLP 1016.000 D10). Its body, read
//! from its file or given inline, and the platform's copy of it are held in
//! the executor's upload budget from before its file is read until its
//! exchange ends. An upload waits in a queue, holding no stream's place,
//! thread, count or bytes of its lane, until the budget has room, fewer
//! than [`RUNNING`] uploads go out and its lane can take its buffers and
//! its reply's ceiling; then it takes them all. So a burst of attachments
//! leaves the app's other streams their places and its other requests
//! their room; one upload alone always fits. The executor records each
//! upload that has begun to go out, for the runner to read when it lets
//! one go.
use super::super::{complete, failed, Core, Shared, StreamHost, StreamKind, BYTES, STREAMS};
use exact_runner::{FailureKind, Message, Request};
use ibex2::stdlib::{
    abort::{AbortController, AbortSignal},
    fetch::Sent,
};
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

/// What an executor's uploads may hold at once: [`RUNNING`] uploads, each an
/// inline body at a request's bound with the platform's copies, or a file
/// body's reader, which streams it (`body.rs` `READ_BOUND`; LLP
/// 1133.008.000 D4).
const UPLOAD_BYTES: usize = RUNNING
    * if super::super::MAX_REQUEST * COPIES > super::super::body::READ_BOUND {
        super::super::MAX_REQUEST * COPIES
    } else {
        super::super::body::READ_BOUND
    };

/// The most uploads an executor sends at once, as upstream T3 Code sends
/// three per environment: the 16 streams' other places stay the app's.
const RUNNING: usize = 3;

/// What the inline bodies of uploads waiting may hold together, each at most
/// 4 MiB (a request's bound): an upload past it is refused at admission and
/// never reaches the network. A file's body is read only once it starts.
const WAITING_BODIES: usize = 64 << 20;

/// The copies of an upload's body in memory while it goes out: the
/// stream's, and on Apple URLSession's `NSData`. The portable transport
/// sends from the stream's.
pub(in super::super) const COPIES: usize = if cfg!(target_vendor = "apple") { 2 } else { 1 };

/// The uploads of one executor: the bytes those going out hold, how many go
/// out, those waiting, in the order they were admitted, with the inline
/// bodies they hold, and those that have begun to go out, until their end is
/// drained or the runner reads them.
pub(in super::super) struct Uploads(Mutex<Budget>);
struct Budget {
    bytes: usize,
    limit: usize,
    running: usize,
    queue: VecDeque<Queued>,
    waiting_bodies: usize,
    waiting_limit: usize,
    started: HashSet<u64>,
}
impl Default for Uploads {
    fn default() -> Self {
        Uploads(Mutex::new(Budget {
            bytes: 0,
            limit: UPLOAD_BYTES,
            running: 0,
            queue: VecDeque::new(),
            waiting_bodies: 0,
            waiting_limit: WAITING_BODIES,
            started: HashSet::new(),
        }))
    }
}
impl Budget {
    /// The head of the queue taken out of it.
    fn pop(&mut self) -> Option<Queued> {
        let next = self.queue.pop_front()?;
        self.waiting_bodies -= next.request.body.len();
        Some(next)
    }
}

/// An upload admitted and waiting for room: everything its thread needs.
struct Queued {
    ticket: u64,
    request: Request,
    forced: bool,
    grants: String,
    host: StreamHost,
    abort: AbortController,
    /// Its room: an inline body's copies, or a file body's reader.
    need: usize,
    /// A file body's reader place, taken as it starts.
    place: Option<super::super::body::Place>,
}

/// An upload's place in the budget and among those going out, given back
/// when dropped, which may start the next one waiting.
pub(in super::super) struct Held {
    shared: Arc<Shared>,
    bytes: usize,
    /// A file body's reader place, taken as it started, which its body keeps.
    place: Option<super::super::body::Place>,
}
impl Held {
    /// The reader place taken for its file body, once.
    pub(super) fn place(&mut self) -> Option<super::super::body::Place> {
        self.place.take()
    }
    /// Keep only `bytes` of the place, once the body's size is known.
    pub(super) fn keep(&mut self, bytes: usize) {
        if bytes < self.bytes {
            self.shared.uploads.0.lock().unwrap().bytes -= self.bytes - bytes;
            self.bytes = bytes;
            start(&self.shared);
        }
    }
}
impl Drop for Held {
    fn drop(&mut self) {
        {
            let mut budget = self.shared.uploads.0.lock().unwrap();
            budget.bytes -= self.bytes;
            budget.running -= 1;
        }
        start(&self.shared);
    }
}

impl Uploads {
    pub(in super::super) fn retire(&self) -> impl Send {
        let mut budget = self.0.lock().unwrap();
        budget.waiting_bodies = 0;
        budget.started.clear();
        std::mem::take(&mut budget.queue)
    }
    /// Uploads waiting now, and the bytes those going out hold.
    #[cfg(test)]
    pub(in super::super) fn waiting(&self) -> (usize, usize) {
        let budget = self.0.lock().unwrap();
        (budget.queue.len(), budget.bytes)
    }

    /// A smaller budget, for a test's small bodies.
    #[cfg(test)]
    pub(in super::super) fn limit(&self, bytes: usize) {
        self.0.lock().unwrap().limit = bytes;
    }

    /// A smaller bound on the bodies uploads waiting hold, likewise.
    #[cfg(test)]
    pub(in super::super) fn waiting_limit(&self, bytes: usize) {
        self.0.lock().unwrap().waiting_limit = bytes;
    }
}

/// Whether an upload with an inline body of `bytes` would take the bodies
/// of those waiting past their bound ([`WAITING_BODIES`]).
pub(in super::super) fn check_waiting_room(shared: &Shared, bytes: usize) -> Result<(), String> {
    let budget = shared.uploads.0.lock().unwrap();
    if budget.waiting_bodies.saturating_add(bytes) > budget.waiting_limit {
        return Err(super::super::admission::budget_message(
            "queued upload body bytes",
            budget.waiting_bodies,
            bytes,
            budget.waiting_limit,
        ));
    }
    Ok(())
}

/// Give the uploads waiting their chance at room the caller freed, from a
/// path that holds only the shared state (`complete`): the core's handle to
/// itself starts them.
pub(in super::super) fn start_waiting(shared: &Shared) {
    if !shared.uploads.0.lock().unwrap().queue.is_empty() {
        if let Some(shared) = shared.me.upgrade() {
            start(&shared);
        }
    }
}

impl Core {
    /// The uploads let go (no longer `held`) that had begun to go out,
    /// each told once, for the host to hand the runner after it let their
    /// tickets go (`Runner::uploads_started`, LLP 1016.000 D10).
    pub fn let_go_started(&self, held: impl Fn(u64) -> bool) -> Vec<u64> {
        let mut budget = self.shared.uploads.0.lock().unwrap();
        let gone: Vec<u64> = budget
            .started
            .iter()
            .copied()
            .filter(|t| !held(*t))
            .collect();
        for ticket in &gone {
            budget.started.remove(ticket);
        }
        gone
    }
}

/// Admit upload `ticket` to wait for room. Its running entry, which the
/// core made, holds no stream's place, count or bytes until it starts.
pub(in super::super) fn queue(
    shared: &Arc<Shared>,
    ticket: u64,
    request: Request,
    forced: bool,
    grants: String,
    host: StreamHost,
    abort: AbortController,
) {
    let need = match request.body_from {
        Some(_) => super::super::body::READ_BOUND,
        None => request.body.len().saturating_mul(COPIES),
    };
    let queued = Queued {
        ticket,
        request,
        forced,
        grants,
        host,
        abort,
        need,
        place: None,
    };
    {
        let mut budget = shared.uploads.0.lock().unwrap();
        budget.waiting_bodies += queued.request.body.len();
        budget.queue.push_back(queued);
    }
    start(shared);
}

/// Start each upload waiting at the head that has room in the budget, a
/// stream's place, one of the [`RUNNING`], room in its lane for its
/// buffers and its reply's ceiling (`Running::limit`, as the core charges
/// a stream at admission), and for a file body one of the process's reader
/// places: those, a thread, a count and those bytes are its from now on.
/// One the runner has let go meanwhile ends unsent.
pub(in super::super) fn start(shared: &Arc<Shared>) {
    let (mut starting, mut gone) = (Vec::new(), Vec::new());
    {
        let mut guard = shared.state.lock().unwrap();
        let state = &mut *guard;
        let mut budget = shared.uploads.0.lock().unwrap();
        while let Some(next) = budget.queue.front() {
            let room = budget.bytes == 0 || budget.bytes.saturating_add(next.need) <= budget.limit;
            if state.retired
                || !room
                || budget.running >= RUNNING
                || state.streams.network >= STREAMS
            {
                break;
            }
            let Some(run) = state.running.iter_mut().find(|r| r.ticket == next.ticket) else {
                budget.pop();
                continue;
            };
            if run.forgotten {
                gone.push(next.ticket);
                budget.pop();
                continue;
            }
            let (lane, limit) = (run.lane, run.limit);
            let parked = state.book.parked(lane, &state.jobs[lane]);
            if limit > BYTES[lane].saturating_sub(state.bytes[lane] + parked) {
                break;
            }
            // Given back, a place starts this executor's uploads again.
            let place = match next.request.body_from {
                Some(_) => match super::super::body::take_place(shared) {
                    Some(place) => Some(place),
                    None => break,
                },
                None => None,
            };
            let mut next = budget.pop().expect("a head");
            next.place = place;
            (run.stream, run.waiting, run.charge) = (Some(StreamKind::Network), false, limit);
            state.counts[lane] += 1;
            state.bytes[lane] += limit;
            state.streams.take(run.stream);
            budget.bytes += next.need;
            budget.running += 1;
            starting.push(next);
        }
        if state.retired {
            if state.book.retiring {
                state
                    .book
                    .trash
                    .push(Box::new(std::mem::take(&mut budget.queue)));
                budget.started.clear();
                shared.ready.notify_all();
            } else {
                budget.queue.clear();
            }
            budget.waiting_bodies = 0;
        }
        if !starting.is_empty() {
            super::super::rouse(shared, state);
        }
    }
    for ticket in gone {
        complete(
            shared,
            ticket,
            failed(FailureKind::Aborted, "native request aborted"),
        );
    }
    for q in starting {
        let mut q = q;
        let held = Held {
            shared: shared.clone(),
            bytes: q.need,
            place: q.place.take(),
        };
        let ticket = q.ticket;
        let spawned = std::thread::Builder::new()
            .name(format!("exact-stream-{ticket}"))
            .spawn({
                let shared = shared.clone();
                move || {
                    let Queued {
                        ticket,
                        request,
                        forced,
                        grants,
                        host,
                        abort,
                        ..
                    } = q;
                    let held = Some(held);
                    super::opened(
                        &shared, ticket, request, forced, &grants, &*host, abort, held,
                    );
                    start(&shared);
                }
            });
        if let Err(e) = spawned {
            complete(shared, ticket, failed(FailureKind::Network, e.to_string()));
        }
    }
}

/// A completion was drained (`room`: the end of a request of the
/// independent lane, whose bytes, and a stream's place if it was one, are
/// free now): an upload's record of its start goes with it, and with the
/// core unlocked an upload waiting may take the room.
pub(in super::super) fn freed(
    shared: &Arc<Shared>,
    state: std::sync::MutexGuard<'_, super::super::State>,
    ticket: u64,
    room: bool,
) {
    drop(state);
    if room {
        shared.uploads.0.lock().unwrap().started.remove(&ticket);
        start(shared);
    }
}

/// Let go of the uploads waiting whose tickets the runner no longer
/// `held`: each ends unsent, as aborted, which gives back its admission;
/// the places that frees may start others.
pub(in super::super) fn forget(shared: &Arc<Shared>, held: &dyn Fn(u64) -> bool) {
    let gone: Vec<u64> = {
        let mut budget = shared.uploads.0.lock().unwrap();
        let (kept, gone): (VecDeque<Queued>, VecDeque<Queued>) = std::mem::take(&mut budget.queue)
            .into_iter()
            .partition(|q| held(q.ticket));
        budget.queue = kept;
        budget.waiting_bodies -= gone.iter().map(|q| q.request.body.len()).sum::<usize>();
        gone.into_iter().map(|q| q.ticket).collect()
    };
    for ticket in gone {
        complete(
            shared,
            ticket,
            failed(FailureKind::Aborted, "native request aborted"),
        );
    }
    start(shared);
}

/// An upload's hooks: each count of the body's bytes sent that the
/// transport reports is a message, which a newer one replaces while the
/// runner has not taken it (D10). Its start, when the hop loop has admitted
/// it, goes out only while `signal` has not aborted, and is then recorded
/// here and a message no other replaces (`exact:sending`). The check and
/// the record share the lock the host reads them under, after it aborts
/// the uploads it lets go, so an upload is either told started or never
/// goes out (local patch 23).
pub(super) fn progress(shared: &Arc<Shared>, ticket: u64, signal: AbortSignal) -> Sent {
    let (sending, shared) = (shared.clone(), shared.clone());
    Sent(
        Arc::new(move |loaded, total| {
            super::message(&shared, ticket, Message::upload_progress(loaded, total), 0);
        }),
        Some(Arc::new(move || {
            {
                let mut budget = sending.uploads.0.lock().unwrap();
                if signal.aborted() {
                    return false;
                }
                budget.started.insert(ticket);
            }
            super::message(&sending, ticket, Message::upload_start(), 0);
            true
        })),
    )
}

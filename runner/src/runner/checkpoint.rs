//! A rendered document's checkpoint (LLP 1048.000 D6): the answers the
//! document was projected from, handed to the runtime as an input of their
//! own — not the store, not kept answers, not a reload's carried state.
use super::each::PageAnswers;
use super::{DataSource, ResourceState, Runner, RunnerError, Target};
use crate::delivery::Delivery;
use crate::held::Held;
use exact_kernel::Kernel;
use exact_plan::Value;
use std::collections::{HashMap, HashSet};

/// The state a document was projected from. Never a store.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Checkpoint {
    /// The router location the document was rendered at.
    pub location: String,
    /// The render time: the clock the document was projected at (LLP
    /// 1048.000 D5), and every answer's freshness.
    pub now_ms: f64,
    /// The identity of the logic that answered (`DataSource::revision`).
    pub logic: Option<String>,
    /// (resource name, source name, arguments, answer) for every answer the
    /// document was projected from: the answer of each resource that had
    /// answered and, for a resource over a list, of each element that had
    /// answered, under the list's name (LLP 1017.000).
    pub answers: Vec<(String, String, Vec<Value>, Value)>,
    /// What was still pending then, and rendered its placeholder.
    pub pending: Vec<String>,
    /// Development-only HTTP URLs fetched for each answer, in `answers` order.
    pub urls: Vec<Vec<String>>,
    /// The indices in `answers` of answers to show and ask again at hydration,
    /// including open streams (LLP 1016.000 D5) and device-fact readers
    /// (LLP 1069.005 D2). An answer whose request may have had effects stays closed.
    pub open: Vec<usize>,
    /// The indices in `answers` of those whose own ask read what the store
    /// holds, not only randomness or device facts: the runtime takes each as a
    /// store reader's, since the render never had the device's store. One that
    /// read the store only through its arguments is not: it is asked when
    /// they change (`Runner::asks_on_store_change`).
    pub readers: Vec<usize>,
    /// The answers a child's resource gave, by their index in `answers`, each
    /// with its instance's path: the boot's instance there takes it (LLP
    /// 1035.005.004 D8).
    pub instances: Vec<(usize, String)>,
    /// Development-only remaining fault table from a faulted render.
    pub faults: Option<String>,
    /// Development-only family member keys by index in `answers`, from a faulted render.
    pub member_keys: Vec<(usize, String)>,
    /// Development-only rows a `Source` rule settled in a faulted render, which `answers` omits.
    pub fault_rows: Vec<FaultRow>,
    /// `Ids::Any` projection boot: suppress fault-row re-asks while keeping pending state.
    pub projecting: bool,
    /// Page-side non-source fault table bytes (including hit-count growth), for
    /// bounding a driven Wasm boot's combined reload table.
    pub page_fault_bytes: usize,
}

/// Development-only row whose standing value or failure came from a `Source` rule.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FaultRow {
    /// `(name, source, args, value)` of the shown answer or stand-in: `args`
    /// are those `value` answers. A build-time answer standing in has this
    /// session's where only its `with` context differs, else none.
    pub answer: (String, String, Vec<Value>, Value),
    /// Instance path or family member key, when owned or a family member.
    pub path: Option<String>,
    /// Whether `answer.3` is a placeholder.
    pub placeholder: bool,
    /// Whether `answer.3` came from a `Source` rule (distinct from `failure`'s origin).
    pub value_fault: bool,
    /// Whether an ask was outstanding for this row and must be reissued on boot/activation.
    pub again: bool,
    /// The outstanding ask's arguments when `again` is true and they differ from `answer.2`.
    pub asked: Option<Vec<Value>>,
    /// Whether the row's `when` gate was closed, keeping its visible value while sleeping.
    pub asleep: bool,
    /// Whether the standing value slept across idleness and is not yet current.
    pub slept: bool,
    /// The arguments its latest ask failed at and the failure, when it failed.
    pub failure: Option<(Vec<Value>, crate::failure::Failure)>,
    /// Whether a store change asks it again, as `readers` marks an answer.
    pub reads: bool,
}

impl FaultRow {
    /// Whether this row's flags satisfy its wire and runtime invariants.
    pub fn valid(&self) -> bool {
        self.is_fault()
            && !(self.placeholder && self.value_fault)
            && (self.again || self.asked.is_none())
            && (!self.asleep || (self.slept && !self.again && self.failure.is_none()))
            && (self.failure.is_none() || !self.again)
    }

    pub(super) fn is_fault(&self) -> bool {
        self.value_fault || self.failure.is_some()
    }

    pub(super) fn match_args(&self) -> &[Value] {
        self.failure
            .as_ref()
            .map(|(a, _)| a.as_slice())
            .or(self.asked.as_deref())
            .unwrap_or(&self.answer.2)
    }

    pub(super) fn into_state(self, store_revision: u64) -> ResourceState {
        debug_assert!(!self.asleep || self.slept);
        ResourceState {
            inspection_generation: 0,
            args: self.answer.2,
            value: Held::new(self.answer.3),
            store_revision,
            placeholder: self.placeholder,
            kept_seed: false,
            from_page: true,
            answered_for: None,
            asleep: self.asleep,
            slept: self.slept,
            origin: 0,
        }
    }
}

/// SSR dispatch policy for an outgoing request: `Allow`, `Defer`, or `Wait`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum RenderHttpPolicy {
    Allow,
    Defer,
    Wait,
}

/// The runner's own sources whose answer a document keeps: the web runtime
/// adopts the document with the render's answer, then asks the reader's
/// device (host/web-js `READER`).
const READ_AGAIN: [&str; 2] = ["exactViewport", "exactPage"];

impl<D: DataSource> Runner<D> {
    fn pending_req(&self, ticket: u64) -> Option<&super::PendingReq> {
        self.pending.iter().find(|p| p.ticket == ticket)
    }

    /// Pending tickets sharing `ticket`'s target (or `[ticket]` if none).
    pub fn sibling_tickets(&self, ticket: u64) -> Vec<u64> {
        let Some(p) = self.pending_req(ticket) else {
            return vec![ticket];
        };
        self.pending
            .iter()
            .filter(|q| q.target == p.target)
            .map(|q| q.ticket)
            .collect()
    }

    /// SSR dispatch policy for `r` (capabilities, refused long polls, and unsafe HTTP).
    pub fn render_http_policy(&self, r: &crate::RequestOut) -> RenderHttpPolicy {
        use RenderHttpPolicy::*;
        let q = &r.request;
        if q.surface.is_some() || q.storage.is_some() || q.long_poll_refusal().is_some() {
            return Defer;
        }
        if !q.is_unsafe_http() {
            return Allow;
        }
        match self.pending_req(r.ticket).map(|p| p.target) {
            Some(Target::Resource(i)) => self.render_resource_policy(i),
            _ => Allow,
        }
    }

    /// Whether any unsent request queued for `ticket`'s target must defer in SSR.
    pub fn ticket_deferred_by_queued(&self, ticket: u64) -> bool {
        let s = self.sibling_tickets(ticket);
        self.requests
            .iter()
            .any(|r| s.contains(&r.ticket) && self.render_http_policy(r) == RenderHttpPolicy::Defer)
    }

    /// Record a render's HTTP dependency against the resource owning this request.
    pub fn record_render_request(&mut self, request: &crate::RequestOut) {
        let Some(p) = self.pending.get_mut(request.ticket) else {
            return;
        };
        // The render learns about effects from the transport's admission,
        // including requests that the ordinary cancellation rule would let go.
        p.effects = false;
        p.held_http_write = false;
        let Target::Resource(i) = p.target else {
            return;
        };
        if !self.delivery.production {
            let recorded = super::faults::canonical_http_url(&request.request.url).or_else(|| {
                let raw = request.request.url.trim_matches(|c: char| c <= ' ');
                (raw.get(..7)
                    .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
                    || raw
                        .get(..8)
                        .is_some_and(|s| s.eq_ignore_ascii_case("https://")))
                .then(|| request.request.url.clone())
            });
            if let Some(url) = recorded {
                let urls = &mut self.resources[i].render_urls;
                if !urls.contains(&url) {
                    urls.push(url);
                }
            }
        }
    }

    /// A request with effects passed the transport's first-hop admission.
    pub fn record_render_dispatch(&mut self, ticket: u64) {
        if let Some(target) = self.pending_req(ticket).map(|p| p.target) {
            self.pending.for_target_mut(target, |p| {
                p.replay_unsafe = true;
            });
        }
    }

    /// Boot from a rendered document's checkpoint (LLP 1048.000 D6). Each
    /// answer seeds its resource — the same name and source, answered by
    /// the same logic, a value that still fits — as an answer this runner
    /// already has: it isn't asked again at boot or at `data_ready`, only
    /// when its arguments or inputs change, as any answer is. The clock
    /// starts at the render time; the host's clock and store then apply as
    /// ordinary updates. An answer whose own ask read the store is a store
    /// reader's, since the render never had the device's store: it is asked
    /// again when the device's store holds the app's own entries, showing the
    /// rendered answer meanwhile, and whenever the store changes. An open
    /// stream's answer is asked again too: the render's stream ended with
    /// the render. An element of a resource over a list that the boot makes
    /// takes the answer under its list's name at its arguments; one that
    /// joins later asks, as any element that joins does.
    #[allow(clippy::too_many_arguments)] // the host boot facts
    pub fn boot_checkpoint(
        plan: impl Into<crate::Program>,
        data: D,
        kernel: Kernel,
        checkpoint: &Checkpoint,
        snapshot: Vec<(String, Vec<u8>)>,
        delivery: Delivery,
        viewport: crate::Viewport,
        launch: &str,
    ) -> Result<Runner<D>, RunnerError> {
        Runner::boot_checkpoint_linked(
            super::RunnerLinks::ALL,
            super::ModuleLinks::ALL,
            plan,
            data,
            kernel,
            checkpoint,
            None,
            snapshot,
            delivery,
            viewport,
            launch,
        )
        .map(Runner::linking_every_device)
    }

    /// [`Runner::boot_checkpoint`], with what the host links (LLP 1047 D3).
    #[allow(clippy::too_many_arguments)] // the host boot facts
    pub fn boot_checkpoint_linked(
        links: super::RunnerLinks,
        seams: super::ModuleLinks<D>,
        plan: impl Into<crate::Program>,
        data: D,
        kernel: Kernel,
        checkpoint: &Checkpoint,
        sequence: Option<&super::Carried>,
        snapshot: Vec<(String, Vec<u8>)>,
        delivery: Delivery,
        viewport: crate::Viewport,
        launch: &str,
    ) -> Result<Runner<D>, RunnerError> {
        Runner::boot_inner(
            links,
            seams,
            plan,
            data,
            kernel,
            super::Seed::Checkpoint(checkpoint, sequence),
            snapshot,
            delivery,
            viewport,
            launch,
        )
    }

    /// What a document projected from this runner now was projected from
    /// (LLP 1048.000 D6): every answer of the app's sources, the location,
    /// the clock, what is still pending, the open streams, and the answers
    /// whose own ask read the store. The runner's own facts (delivery,
    /// surface records) are the runtime's to answer, never a checkpoint's,
    /// and so are a module's names: a render answers them from the web's
    /// declaration, never the reader's device (a battery, a permission's
    /// status), and a seeded answer is not asked again, so the device would
    /// never be read. The viewport and the page facts the render drew with
    /// ([`READ_AGAIN`]) are kept: the web runtime adopts the document with
    /// them and then asks the reader's device, so a page drawn for one size
    /// adopts on another. A runner booted from a checkpoint answers them
    /// itself (`seed_checkpoint`).
    pub fn document_checkpoint(&self, location: &str) -> Checkpoint {
        let mut pending: Vec<String> = (self.pending().into_iter())
            .filter(|(_, ticket)| {
                !self.is_open_stream(*ticket)
                    && !self.pending_req(*ticket).is_some_and(|p| p.replay_unsafe)
            })
            .map(|(name, _)| name)
            .collect();
        let sent: HashMap<_, _> = self
            .pending
            .iter()
            .filter_map(|p| match p.target {
                Target::Resource(i) if p.replay_unsafe => Some((i, p.source_args())),
                _ => None,
            })
            .collect();
        let mut open_rows = vec![false; self.resources.len()];
        for p in self.pending.iter().filter(|p| !p.in_flight()) {
            if let Target::Resource(i) = p.target {
                open_rows[i] = true;
            }
        }
        let mut urls = Vec::new();
        let (mut answers, mut open, mut readers) = (Vec::new(), Vec::new(), Vec::new());
        let mut instances = Vec::new();
        let dev = !self.delivery.production;
        let faults = dev.then(|| self.faults.source_spec()).flatten();
        let (mut member_keys, mut fault_rows) = (Vec::new(), Vec::new());
        // Write each row's answer but a list's own, which no request gave: a
        // list's answers are its elements', whose rows follow the declared
        // ones under the list's name.
        for (i, resource) in self.resources.iter().enumerate() {
            if self.is_family(i) {
                continue;
            }
            let row = self.resource_row(i);
            let name = self.plan.str(row.name);
            let source = self.plan.str(row.source);
            let reask = resource.stale
                || open_rows[i]
                || resource.pending
                || resource.failed_args.is_some();
            // A row a `Source` rule settled is written only as a fault row, so
            // no boot takes a fixture's value for its source's own answer.
            if dev && (resource.source_fault_value || resource.source_fault_failure) {
                let gone = self.member(i).is_some_and(|m| m.gone)
                    || self.owned_row(i).is_some_and(|o| o.gone);
                if let Some(s) = resource.state.as_ref().filter(|_| !gone) {
                    let failure = (resource.failed_args.clone()).zip(resource.failed_why.clone());
                    let again = failure.is_none() && !s.asleep && reask;
                    let pending_args = || {
                        self.pending
                            .for_target(Target::Resource(i))
                            .last()
                            .map(|p| p.args.as_slice())
                            .or_else(|| self.settled.as_ref()?.resource_args(i))
                    };
                    // A build-time answer standing in at other arguments answers
                    // none of this session's asks, so a boot asks even at the
                    // bake's. Where only its `with` context differs it is current
                    // (LLP 1027.005 D1) and the row keeps this session's
                    // arguments; otherwise it keeps none, which no ask's equal.
                    let n = self.identity_len(i);
                    let answered = match &s.answered_for {
                        Some(baked) if baked.get(..n) != s.args.get(..n) => &[],
                        _ => &s.args[..],
                    };
                    let fr = FaultRow {
                        answer: (
                            name.into(),
                            source.into(),
                            answered.to_vec(),
                            s.value.get(&self.plan).clone(),
                        ),
                        path: (self.owned_row(i).map(|o| o.path.clone()))
                            .or_else(|| self.member(i).map(|m| m.key.clone())),
                        placeholder: s.placeholder,
                        value_fault: resource.source_fault_value,
                        again,
                        asked: again
                            .then(pending_args)
                            .flatten()
                            .filter(|&a| a != answered)
                            .map(<[Value]>::to_vec),
                        asleep: s.asleep,
                        slept: s.slept,
                        failure,
                        reads: self.asks_on_store_change(i),
                    };
                    debug_assert!(fr.valid());
                    fault_rows.push(fr);
                }
                continue;
            }
            if self.device_answers(source) && !READ_AGAIN.contains(&source) {
                continue;
            }
            let provisional = |s: &ResourceState| {
                s.placeholder
                    || self.holds_kept(i, s)
                    || (resource.store_reader && s.value.is_compiled())
            };
            let effects_args = sent.get(&i).copied().or_else(|| {
                resource
                    .replay_unsafe
                    .then_some(resource.failed_args.as_deref())
                    .flatten()
            });
            let unsafe_answer = resource.replay_unsafe || effects_args.is_some();
            let state = resource.state.as_ref();
            let ordinary = state
                .filter(|s| !provisional(s))
                .and_then(|s| self.saved_answer(i, s));
            let answer = match effects_args {
                Some(args) => {
                    // A request may have had effects even if its answer failed or ran
                    // past the deadline. Keep the shown value at those arguments.
                    state
                        .map(|s| s.value.get(&self.plan).clone())
                        .or_else(|| super::zero(&self.plan, row.ty))
                        .map(|value| (args.to_vec(), value))
                }
                None => ordinary,
            };
            if resource.stale && answer.is_none() {
                if !pending.iter().any(|p| p == name) {
                    pending.push(name.to_string());
                }
                continue;
            }
            if let Some((args, value)) = answer {
                if dev {
                    urls.push(resource.render_urls.clone());
                }
                let idx = answers.len();
                answers.push((name.to_string(), source.to_string(), args, value));
                if !unsafe_answer && (reask || resource.fact_reader) {
                    open.push(idx);
                }
                if !unsafe_answer && self.asks_on_store_change(i) {
                    readers.push(idx);
                }
                if let Some(o) = self.owned_row(i) {
                    instances.push((idx, o.path.clone()));
                } else if dev && self.faults.has_source_rule(source) {
                    if let Some(m) = self.member(i) {
                        member_keys.push((idx, m.key.clone()));
                    }
                }
            }
        }
        Checkpoint {
            location: location.to_string(),
            now_ms: self.now_ms,
            logic: self.data.revision().map(str::to_owned),
            answers,
            urls,
            pending,
            open,
            readers,
            instances,
            faults,
            member_keys,
            fault_rows,
            projecting: false,
            page_fault_bytes: 0,
        }
    }

    /// Seed each resource `checkpoint` answered (see [`Runner::boot_checkpoint`]),
    /// and hold each list's answers for the elements the boot makes. Returns
    /// which rows it seeded, and those of them it asks again.
    pub(super) fn seed_checkpoint(&mut self, checkpoint: &Checkpoint) -> (Vec<bool>, Vec<usize>) {
        let mut seeded = vec![false; self.resources.len()];
        let mut again = Vec::new();
        if checkpoint.logic.as_deref() != self.data.revision() {
            return (seeded, again);
        }
        // Ask an answer again when its stream was open, or when it read the
        // store and the device's store opened with an entry a source can
        // read, which the render never had (LLP 1027 D4)
        let device_state = self.store.opened_with_secrets();
        let set = |indices: &[usize]| indices.iter().copied().collect::<HashSet<usize>>();
        let (open, readers) = (set(&checkpoint.open), set(&checkpoint.readers));
        let reads = |k: usize| readers.contains(&k);
        let asks = |k: usize| open.contains(&k) || device_state && reads(k);
        fn index_map(xs: &[(usize, String)]) -> HashMap<usize, &String> {
            xs.iter().map(|(k, p)| (*k, p)).collect()
        }
        let (paths, member_keys) = (
            index_map(&checkpoint.instances),
            index_map(&checkpoint.member_keys),
        );
        let rev = self.store.revision();
        for (i, seed) in seeded.iter_mut().enumerate() {
            let row = self.resource_row(i);
            let (name, source) = (self.plan.str(row.name), self.plan.str(row.source));
            if self.resources[i].state.is_some() {
                continue;
            }
            let (device, want_args) = (self.device_answers(source), row.args.len as usize);
            let owned = row.owner.is_some() && i < self.plan.resources.len();
            let family = !owned && self.is_family(i);
            let multi = owned || family;
            let ty = if family {
                self.plan.types[row.ty.0 as usize]
                    .elem
                    .expect("a list type")
            } else {
                row.ty
            };
            let mut faults = (checkpoint.fault_rows.iter())
                .filter(|f| {
                    let (n, s, a, v) = &f.answer;
                    !self.delivery.production
                        && f.valid()
                        && n == name
                        && s == source
                        && f.match_args().len() == want_args
                        && (a.is_empty() || a.len() == want_args)
                        && self.conforms(v, ty)
                        && (!owned || f.path.is_some())
                        && (multi || f.path.is_none())
                })
                .peekable();
            if device && faults.peek().is_none() {
                continue;
            }
            let limit = if multi { usize::MAX } else { 1 };
            let mut rows: Vec<FaultRow> = checkpoint
                .answers
                .iter()
                .enumerate()
                .filter(|(_, (n, s, a, _))| {
                    !device && n == name && s == source && a.len() == want_args
                })
                .take(limit)
                .filter(|(_, (.., v))| {
                    if multi {
                        self.conforms(v, ty)
                    } else {
                        self.check_shape(i, v).is_ok()
                    }
                })
                .filter_map(|(k, (_, _, args, value))| {
                    let path = if owned {
                        Some((*paths.get(&k)?).clone())
                    } else if family {
                        member_keys.get(&k).copied().cloned()
                    } else {
                        None
                    };
                    Some(FaultRow {
                        answer: (String::new(), String::new(), args.clone(), value.clone()),
                        path,
                        again: asks(k),
                        reads: reads(k),
                        ..Default::default()
                    })
                })
                .collect();
            rows.extend(faults.take(limit).cloned());
            // A child's resource (LLP 1035.005.004 D8) or a resource over a list.
            if multi {
                self.resources[i].page_answers = Some(Box::new(PageAnswers::new(rows, rev)));
                continue;
            }
            let Some(a) = rows.into_iter().next() else {
                continue;
            };
            let (state, ask) = self.seed_page_row(i, a, rev, None, false);
            if ask {
                again.push(i);
            }
            self.resources[i].state = Some(state);
            *seed = true;
        }
        (seeded, again)
    }

    /// Applies one checkpoint row to resource `i`, returning its state and whether
    /// a top-level row needs `ask_at_launch`.
    pub(super) fn seed_page_row(
        &mut self,
        i: usize,
        mut row: FaultRow,
        rev: u64,
        force: Option<&mut Vec<usize>>,
        closed: bool,
    ) -> (ResourceState, bool) {
        let fault = row.is_fault();
        if fault {
            self.seed_fault(i, row.failure.take(), row.value_fault);
        }
        self.seed_reads(i, row.reads);
        let mut launch_again = false;
        if !closed {
            let ready = self.source_ready(self.plan.str(self.resource_row(i).source));
            if row.asleep {
                if let Some(f) = force {
                    f.push(i);
                }
            } else if row.again {
                if ready && !(fault && self.projecting) {
                    if let Some(f) = force {
                        self.launch.push(i);
                        f.push(i);
                    } else {
                        launch_again = true;
                    }
                } else {
                    // A fault row's ask was outstanding in the render: it stays
                    // pending, as the render showed it, until its source asks.
                    let r = &mut self.resources[i];
                    (r.stale, r.awaiting, r.pending) = (true, fault, fault);
                    self.note_boot_ask(i);
                }
            }
        }
        (row.into_state(rev), launch_again)
    }

    /// End the checkpoint's seeding once the boot has settled: the held
    /// answers are dropped, so an element that joins later asks.
    /// Returns the journal's line for it, which boot writes after its own.
    pub(super) fn end_checkpoint_seeding(
        &mut self,
        checkpoint: &Checkpoint,
        seeded: &[bool],
    ) -> String {
        if checkpoint.logic.as_deref() != self.data.revision() {
            return "checkpoint: other logic answered it; its answers are asked again".into();
        }
        // A child's held answers wait for the first frame's instances
        // (`boot_owned`).
        let owned = |i: usize| {
            self.plan
                .resources
                .get(i)
                .is_some_and(|r| r.owner.is_some())
        };
        let lists: Vec<usize> = (0..self.resources.len()).filter(|i| !owned(*i)).collect();
        let elements: usize = (lists.into_iter())
            .filter_map(|i| self.resources[i].page_answers.take())
            .map(|page| page.taken())
            .sum();
        let taken = seeded.iter().filter(|s| **s).count() + elements;
        super::lines::seeded(taken, checkpoint.answers.len())
    }

    /// Whether the runtime answers `source`, never a checkpoint: the
    /// runner's own facts and a module's names.
    fn device_answers(&self, source: &str) -> bool {
        exact_plan::runner_owned_source(source) || self.plan.module_named(source).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::super::faults::{canonical_http_url, Faults};
    use crate::{Outcome, Response, Runner};
    use exact_kernel::Kernel;

    #[test]
    fn canonical_http_url_matches_whatwg_url_serialization() {
        for (raw, want) in [
            ("http://LOCALHOST:80", Some("http://localhost/")),
            (
                "http://LOCALHOST:80/a/../greeting/hello%20world",
                Some("http://localhost/greeting/hello%20world"),
            ),
            (
                "HTTP://LOCALHOST:8080/greeting/hello%20world",
                Some("http://localhost:8080/greeting/hello%20world"),
            ),
            (
                "http://LOCALHOST:8080/greeting/hello world",
                Some("http://localhost:8080/greeting/hello%20world"),
            ),
            (
                "https://Example.COM:443/café/a|b?q='",
                Some("https://example.com/caf%C3%A9/a|b?q=%27"),
            ),
            (
                "http://LOCALHOST:8080#frag",
                Some("http://localhost:8080/#frag"),
            ),
            ("ws://LOCALHOST:8080/feed", None),
        ] {
            assert_eq!(
                canonical_http_url(raw).as_deref(),
                want,
                "canonical_http_url({raw:?})"
            );
        }
    }

    #[test]
    fn record_render_request_and_fault_prefixes_normalize_declared_http_urls() {
        let plan = contract::compile(
            r#"routes nav
  home "/" render=build
shape Greeting
  text: string
source greeting(name: string) as shape Greeting
  url "HTTP://LOCALHOST:8080/v1/../greeting/{name}"
component App
  resource greeting = greeting("hello world") as shape Greeting
  view
    text greeting.text
"#,
        )
        .unwrap();
        let mut runner =
            Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
        let requests = runner.take_requests();
        assert_eq!(requests.len(), 1);
        runner.record_render_request(&requests[0]);
        runner
            .fulfill(
                requests[0].ticket,
                Outcome::Response(Response {
                    status: 200,
                    headers: Vec::new(),
                    body: br#"{"text":"Live"}"#.to_vec(),
                }),
            )
            .unwrap();
        let cp = runner.document_checkpoint("/");
        assert_eq!(
            cp.urls,
            vec![vec![
                "http://localhost:8080/greeting/hello%20world".to_string()
            ]]
        );

        let faults = Faults::default();
        faults
            .arm("http://localhost:8080/greeting/hello%20world", None)
            .unwrap();
        // Both raw declared request URLs (uppercase host, dot segments, empty path) and canonical URLs match.
        assert!(faults.take(&requests[0].request.url));
        assert!(faults.take(&cp.urls[0][0]));

        let slash_faults = Faults::default();
        slash_faults.arm("http://localhost:8080/", None).unwrap();
        assert!(slash_faults.take("http://LOCALHOST:8080"));
        assert!(slash_faults.take("http://LOCALHOST:8080/v1/../"));
    }
}

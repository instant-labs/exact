//! An action, timer or request reply commits one transaction: settle, update
//! the tree and apply one batch, or refuse and leave the kernel as it was.

use super::resources::Enqueue;
use super::*;

/// A string argument or write past [`crate::vm::MAX_STRING`] bytes.
fn too_long(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|s| s.len() > crate::vm::MAX_STRING)
}

/// A refused commit restores state, store and request bookkeeping (§6 atomicity),
/// including settlement flags: deferred resource staleness, store provenance,
/// and refreshes requested by an action.
pub(super) struct Checkpoint {
    store: crate::store::StoreCheckpoint,
    persist_rest: std::collections::BTreeMap<usize, Value>,
    /// How many let-go requests with effects were collected before it.
    letting: usize,
    slots: Vec<Value>,
    render_initializer_facts: std::collections::BTreeMap<usize, u8>,
    resources: super::resources::ResourceCheckpoint,
    module_readers: super::module_seam::Readers,
    uploads: super::uploads::Uploads,
    failed_mut: Vec<Option<crate::failure::Failure>>,
    pending_mut: Vec<bool>,
    refresh_next: Vec<usize>,
    launch: Vec<usize>,
    overrun_launch: bool,
    dirty_members: Vec<usize>,
    /// A settlement owed at once ([`Runner::keep_refused_writes`]).
    readers_owed: bool,
    writes: super::writes::Writes,
    unsent: Vec<Unsent>,
    reconciling: Vec<usize>,
    pending: super::in_flight::PendingCheckpoint,
    retired_fetches: Vec<(u64, u64)>,
    queues: super::queue::Saved,
    timers: Vec<super::Timer>,
    owned_sends: Vec<Option<super::owned_sends::OwnedSend>>,
    then_due: Vec<Option<super::owned_sends::ArmedThen>>,
    landed: Vec<super::owned_sends::LandedSend>,
    render: Option<super::owned_tasks::RenderCheckpoint>,
    pub(super) published: Option<Box<Published>>,
    commands: usize,
    /// Socket batches of earlier commits, not yet taken (LLP 1016.000 D7):
    /// a refusal takes back the batches staged after them.
    sockets: usize,
    /// The root font size, and the window's app tuple (`setMode`).
    root_font: (super::root_font::RootFont, f32, u32),
    /// Kept-answer lines made before this commit (`Keeping::refused`).
    refused: usize,
    /// Who each request and `then` is from (LLP 1133.023 D7).
    origins: super::provenance::OriginsSaved,
    /// The arguments refused a child's resource and live child tickets (LLP 1133.007 D13).
    refused_args: super::processes::Saved,
    /// What sends had written into instances before it (LLP 1035.005.004 D6).
    send_undo: usize,
}

/// What a settlement publishes that a refusal after it — the gate step
/// (LLP 1092 D8) — or owned reconciliation must put back. These steps can
/// refuse after settlement has published its values and queued requests.
pub(super) struct Published {
    settled: super::settlement::SettledCheckpoint,
    derives: Vec<Option<Value>>,
    derive_store_dependent: Vec<bool>,
    requests: usize,
}

impl<D: DataSource> Runner<D> {
    /// Before a commit, including every resource field a refusal restores.
    pub(super) fn checkpoint(&mut self) -> Checkpoint {
        self.start_commit();
        self.started_checkpoint()
    }

    /// [`Self::checkpoint`] of a commit already started.
    fn started_checkpoint(&mut self) -> Checkpoint {
        debug_assert!(self.kept_settled.is_empty() && self.source_fault_ask.is_none());
        // Nothing applied or asked before this commit is its own.
        self.begin_geometry();
        self.begin_asks();
        self.derives_evaluated = 0;
        self.copied_at_checkpoint = self.store.copied_bytes();
        // What an answer wrote past its first `await` before this commit is
        // not this commit's to make again.
        self.module_work.continued.clear();
        let store = self.store.checkpoint();
        // What the presence backend moved since the last commit shows in
        // this one (LLP 1133.010 D5); a refused commit puts it back.
        self.adopt_presence();
        debug_assert!(self.pending_forgets.is_empty());
        let resources = self.resources.open_checkpoint();
        let pending = self.pending.open_checkpoint();
        let origins = self.origins_saved();
        let published = (self.transactional_render()
            || self.plan.timers.iter().any(|t| t.gated || t.keyed)
            || !self.plan.sequences.is_empty())
        .then(|| {
            Box::new(Published {
                settled: self.settled_checkpoint(),
                derives: self.derives.clone(),
                derive_store_dependent: self.derive_store_dependent.clone(),
                requests: self.requests.len(),
            })
        });
        let checkpoint = Checkpoint {
            store,
            persist_rest: self.persist_rest.clone(),
            slots: self.slots.clone(),
            render_initializer_facts: self.render_initializer_facts.clone(),
            resources,
            module_readers: self.readers_saved(),
            uploads: self.uploads.clone(),
            failed_mut: self.failed_mut.clone(),
            pending_mut: self.pending_mut.clone(),
            refresh_next: self.refresh_next.clone(),
            launch: self.launch.clone(),
            overrun_launch: self.overrun.launch,
            dirty_members: self.dirty_members.clone(),
            readers_owed: self.module_work.readers_owed,
            writes: self.writes.clone(),
            unsent: self.unsent.clone(),
            reconciling: self.reconciling.clone(),
            pending,
            retired_fetches: self.retired_fetches.clone(),
            queues: self.queues.save(),
            timers: self.timers.clone(),
            owned_sends: self.owned_sends.clone(),
            then_due: self.then_due.clone(),
            landed: self.landed.clone(),
            render: self.checkpoint_render(),
            published,
            commands: self.commands.len(),
            sockets: self.sockets.len(),
            root_font: (
                self.root_font,
                self.kernel.root_font_size(),
                self.ids.theme.window,
            ),
            refused: self.keeping.refused.len(),
            origins,
            refused_args: self.refused_saved(),
            letting: self.letting_len(),
            send_undo: self.send_undo.len(),
        };
        self.install_held();
        checkpoint
    }

    /// After a commit: journal the store's writes if it stood; otherwise
    /// put everything back — only the store, when this very commit poisoned
    /// the runner (its tree matches nothing to go back to).
    pub(super) fn conclude<T>(
        &mut self,
        c: Checkpoint,
        result: &Result<T, RunnerError>,
        was_poisoned: bool,
    ) {
        let refused = result.is_err();
        let path_refusal = result.as_ref().is_err_and(RunnerError::is_path_parameter);
        self.source_fault_ask = None;
        self.conclude_router(refused, path_refusal);
        self.conclude_geometry(!refused);
        self.conclude_asks(!refused);
        let forgotten = std::mem::take(&mut self.pending_forgets);
        match result {
            Ok(_) => {
                self.resources.commit_checkpoint(c.resources);
                self.pending.commit_checkpoint(c.pending);
                self.origins_commit(c.origins);
                if let Some(p) = c.published {
                    self.settled_commit(p.settled);
                }
                self.send_undo.truncate(c.send_undo);
                self.module_work.standing = None;
                self.module_work.reply_reader = None;
                self.persist_slots(&forgotten);
                self.journal_refused();
                self.log_store_writes(c.store.writes);
                let audio = self.seams.audio;
                audio.transport_stood(self);
                self.samples_stood();
                self.invocations_let_go();
                self.dispose_let_go_handles();
                self.kept_settled_stood();
                self.prune_superseded();
            }
            Err(e) if self.poisoned && !was_poisoned => {
                self.resources.commit_checkpoint(c.resources);
                self.pending.commit_checkpoint(c.pending);
                self.origins_commit(c.origins);
                if let Some(p) = c.published {
                    self.settled_commit(p.settled);
                }
                self.send_undo.truncate(c.send_undo);
                self.samples_refused();
                self.kept_settled.clear();
                self.restore_store_refused(c.store);
                self.rewrite_continued();
                self.persist_rest = c.persist_rest;
                self.refuse_batches(c.sockets, &crate::failure::Failure::of(e).message);
                self.apply_failed_sockets();
                self.prune_superseded();
            }
            Err(e) => {
                self.samples_refused();
                self.kept_settled.clear();
                self.refuse_batches(c.sockets, &crate::failure::Failure::of(e).message);
                // What the refused commit asked is let go with it.
                self.forgot = true;
                let refused_from = c.store.revision;
                let kept = self.restore_store_refused(c.store);
                self.persist_rest = c.persist_rest;
                self.slots = c.slots;
                self.render_initializer_facts = c.render_initializer_facts;
                self.resources.rollback_checkpoint(c.resources);
                self.readers_restore(c.module_readers);
                self.release_sampled();
                // A spent reply's turn read the store: its failure stands, and so does the read,
                // which a draw of randomness or a device fact alone doesn't make a secret read
                // (LLP 1069.005 D2).
                self.dirty_members = c.dirty_members;
                let reply_reader = self.module_work.reply_reader.take().map(|(i, secrets)| {
                    self.resources[i].store_reader = true;
                    self.resources[i].secret_reads.merge(&secrets);
                    i
                });
                self.uploads = c.uploads;
                self.failed_mut = c.failed_mut;
                self.undo_sends(c.send_undo);
                self.owned_sends = c.owned_sends;
                self.then_due = c.then_due;
                self.landed = c.landed;
                if let Some(render) = c.render {
                    self.restore_render(render);
                }
                self.refresh_next = c.refresh_next;
                self.launch = c.launch;
                self.overrun.launch = c.overrun_launch;
                self.deferred_reply = None;
                self.module_work.readers_owed = c.readers_owed;
                self.keep_refused_writes(kept, refused_from);
                // Ids stay unique: a rolled-back send's id is never reused.
                let seq = self.writes.seq;
                self.writes = c.writes;
                self.writes.seq = seq;
                self.resources.clear_overlays_after_rollback();
                self.unsent = c.unsent;
                self.reconciling = c.reconciling;
                // A send its source refused when it was sent stays ended.
                let refused_unsent = std::mem::take(&mut self.refused_unsent);
                let had_refused_unsent = !refused_unsent.is_empty();
                for (target, id) in refused_unsent {
                    self.unsent.retain(|u| u.0 != target);
                    self.writes.records.retain(|r| Some(r.id) != id);
                    // And what it showed in is still read again.
                    if let Some(m) = target.mutation() {
                        self.reconcile_after(m);
                    }
                }
                self.pending.rollback_checkpoint(c.pending);
                self.pending_mut = c.pending_mut;
                self.apply_failed_sockets();
                self.retired_fetches = c.retired_fetches;
                self.letting_restored(c.letting);
                self.origins_restore(c.origins);
                self.refused_restore(c.refused_args);
                self.queues.restore(c.queues);
                self.pad_mutation_rows();
                self.timers = c.timers;
                if let Some(p) = c.published {
                    self.settled_rollback(p.settled);
                    self.derives = p.derives;
                    self.derive_store_dependent = p.derive_store_dependent;
                    // A resource request the settlement handed out goes
                    // with it: never taken, its continuation is let go. A
                    // report (module work) is sent whatever the commit does.
                    let after: Vec<RequestOut> = self.requests.drain(p.requests..).collect();
                    let (sent, dropped): (Vec<_>, Vec<_>) = after
                        .into_iter()
                        .partition(|r| self.is_module_work(r.ticket));
                    self.requests.extend(sent);
                    for r in &dropped {
                        self.discard_request(&r.request);
                    }
                }
                if let Some(i) = reply_reader {
                    self.note_reply_reader_dirty(i);
                }
                if had_refused_unsent {
                    self.sync_pending_flags();
                } else {
                    #[cfg(debug_assertions)]
                    debug_assert!(self.pending_mut_in_sync() && self.pending_resources_in_sync());
                }
                self.commands.truncate(c.commands);
                // A refusal the restore undid is not said.
                self.keeping.refused.truncate(c.refused);
                self.root_font = c.root_font.0;
                let _ = self.kernel.set_root_font_size(c.root_font.1);
                self.ids.theme.window = c.root_font.2;
            }
        }
        self.refused_unsent.clear();
        // What a refused commit's gate step read is let go (LLP 1125 D2).
        let audio = self.seams.audio;
        audio.let_go(self);
        self.hear_forgotten();
        // Every commit ends so: what the source set aside is kept or let go.
        self.keep_sent(refused);
        self.hear_aborted();
        self.pin_canvas_captures();
        self.sample();
    }

    /// After any restore, or a request let go outside a commit: the source
    /// hears which sent requests are still in flight.
    pub(super) fn hear_forgotten(&mut self) {
        if std::mem::take(&mut self.forgot) {
            let mut in_flight: Vec<InFlight<'_>> = self
                .pending
                .iter()
                .filter(|p| !p.unsent())
                .map(PendingReq::source_flight)
                .collect();
            in_flight.extend(self.mapper_turns.flights(&self.pending, &self.announced));
            self.data.forgotten(&self.store, &in_flight);
        }
    }

    /// Run an action by name with `args` as the person's act — what a test
    /// or an agent does.
    pub fn act(&mut self, name: &str, args: Vec<Value>) -> Result<CommitReceipt, RunnerError> {
        // A named action is an identified input (LLP 1123 D6).
        let person = super::provenance::Cause::person_act();
        let receipt = self.as_cause(person, |r| r.act_named(name, args));
        // An action that ran is an identified input; a name that names none is not.
        if receipt.is_ok() {
            self.renew_geometry();
        }
        receipt
    }

    /// [`Self::act`] under the cause installed.
    pub(super) fn act_named(
        &mut self,
        name: &str,
        args: Vec<Value>,
    ) -> Result<CommitReceipt, RunnerError> {
        let what = format!("act {name}");
        let was_poisoned = self.poisoned;
        let result = match self
            .plan
            .actions
            .iter()
            .position(|a| self.plan.str(a.name) == name)
            .map(|i| ActionsId(i as u32))
        {
            Some(id) => self.run_action(id, args, &[]),
            None => Err(RunnerError::NoHandler {
                view: 0,
                event: "action",
            }),
        };
        self.log_outcome(&what, &result, was_poisoned);
        result
    }

    /// Run an action: its body, its sends, its writes, settlement, the
    /// update — one commit. What it kept in the store is journaled once the
    /// commit stands and rolled back with everything else when it does not
    /// (LLP 1018 D1), but for what an answer it asked wrote past its first
    /// `await`, which stands (LLP 1146 §2.3).
    pub(super) fn run_action(
        &mut self,
        action: ActionsId,
        args: Vec<Value>,
        frames: &[Frame],
    ) -> Result<CommitReceipt, RunnerError> {
        self.run_action_from(action, args, frames, None)
    }

    pub(super) fn run_action_from(
        &mut self,
        action: ActionsId,
        args: Vec<Value>,
        frames: &[Frame],
        edit: Option<field::InputEdit>,
    ) -> Result<CommitReceipt, RunnerError> {
        let was_poisoned = self.poisoned;
        // Full evaluation skips too: incremental receipts must equal its own.
        let can_skip = edit.is_none()
            && !self.presence_active()
            && !self.geometry.is_delivering()
            && self.refresh_next.is_empty()
            && self
                .settled
                .as_ref()
                .is_some_and(|s| s.store_revision == self.store.revision())
            && self.router.as_ref().is_none_or(|r| !r.fragment_due());
        if can_skip {
            self.start_commit();
            let outcome = self.eval_action_outcome(action, &args, frames);
            let idle = matches!(&outcome, Ok(o) if self.changes_nothing(o)
                && self.router.as_ref().is_none_or(|r| !o.writes.iter().any(|(s, _)| *s == r.slot().0)));
            if idle {
                self.log_router_refusals();
                self.conclude_router(true, false);
                self.sample();
                return Ok(CommitReceipt {
                    epoch: self.kernel.epoch(),
                    ..CommitReceipt::default()
                });
            }
            let cp = self.started_checkpoint();
            return self.finish_outcome(cp, outcome, frames, None, was_poisoned);
        }
        let cp = self.checkpoint();
        let outcome = self.eval_action_outcome(action, &args, frames);
        self.finish_outcome(cp, outcome, frames, edit, was_poisoned)
    }

    /// A task's firing: [`Self::run_action`], or `None` and no commit when
    /// the firing is idle ([`Self::changes_nothing`]). The body runs once
    /// either way, at the firing's sample of the clock.
    pub(super) fn run_task(
        &mut self,
        action: ActionsId,
        args: &[Value],
        frames: &[Frame],
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let was_poisoned = self.poisoned;
        self.start_commit();
        let outcome = self.action_outcome(action, args, frames);
        if matches!(&outcome, Ok(o) if self.changes_nothing(o)) {
            self.log_router_refusals();
            self.conclude_router(true, false);
            self.sample();
            return Ok(None);
        }
        let cp = self.started_checkpoint();
        self.finish_outcome(cp, outcome, frames, None, was_poisoned)
            .map(Some)
    }

    fn finish_outcome(
        &mut self,
        checkpoint: Checkpoint,
        outcome: Result<vm::Outcome, RunnerError>,
        frames: &[Frame],
        edit: Option<field::InputEdit>,
        was_poisoned: bool,
    ) -> Result<CommitReceipt, RunnerError> {
        let result = outcome.and_then(|o| self.commit_outcome(o, frames, edit));
        self.conclude(checkpoint, &result, was_poisoned);
        self.arm_then(result.is_ok());
        self.arm_next(result.is_ok());
        result
    }

    /// Whether committing `outcome` would change nothing a settlement, the
    /// view or a host reads. It sends, commands, refreshes and forgets
    /// nothing (a `forget` removes what another window stored), writes no
    /// row's slot, and writes a root slot only a value equivalent to the one
    /// it holds, which settlement already reads as unchanged; a write to a
    /// mutation's slot also ends its request, so it is never idle. Nothing
    /// evaluated at a commit may read the clock: the commit would show it
    /// (a task's gate and key cannot, `analyze-task-gate-clock`).
    fn changes_nothing(&self, outcome: &vm::Outcome) -> bool {
        // Every field: one added later is read here before it is idle.
        let vm::Outcome {
            value: _,
            writes,
            forgets,
            row_writes,
            commands,
            sends,
            refreshes,
            store_dependent: _,
        } = outcome;
        sends.is_empty()
            && commands.is_empty()
            && refreshes.is_empty()
            && row_writes.is_empty()
            && forgets.is_empty()
            && writes.iter().all(|(slot, value)| {
                crate::compare::equivalent(&self.slots[*slot as usize], value)
                    && !self.plan.mutations.iter().any(|m| m.slot.0 == *slot)
            })
            && !self.sites.deps().reads_clock
    }

    /// Journal the store's writes from index `since`: the names, never the
    /// values.
    pub(super) fn log_store_writes(&mut self, since: usize) {
        let writes = self.store.writes();
        let lines: Vec<String> = writes[since.min(writes.len())..]
            .iter()
            .map(|w| super::lines::store_write(&w.name, w.value.is_some()))
            .collect();
        for line in lines {
            self.log(line);
        }
    }

    fn eval_action_outcome(
        &mut self,
        action: ActionsId,
        args: &[Value],
        frames: &[Frame],
    ) -> Result<vm::Outcome, RunnerError> {
        let mut outcome = match self.action_outcome(action, args, frames) {
            Ok(outcome) => outcome,
            Err(error) => {
                if let Some(router) = self.router.as_deref_mut() {
                    router.take_back_override(None);
                }
                return Err(error);
            }
        };
        if let Some(router) = self.router.as_deref_mut() {
            let slot = router.slot().0;
            if let Some((_, value)) = outcome.writes.iter_mut().rev().find(|(s, _)| *s == slot) {
                if let Some(selection) = router.take_back_override(Some(value)) {
                    *value = selection;
                }
            } else {
                router.take_back_override(None);
            }
        }
        Ok(outcome)
    }

    /// What the action's body asks for at `args`; nothing is applied.
    fn action_outcome(
        &mut self,
        action: ActionsId,
        args: &[Value],
        frames: &[Frame],
    ) -> Result<vm::Outcome, RunnerError> {
        if self.poisoned {
            return Err(RunnerError::Poisoned);
        }
        let row = self.plan.action(action).clone();
        let expected = row.params.len as usize;
        if args.len() != expected {
            return Err(RunnerError::Arity {
                action: self.plan.str(row.name).to_string(),
                expected,
                actual: args.len(),
            });
        }
        for (i, p) in row.params.iter().enumerate() {
            let param = self.plan.param(p);
            let name = param.declared_name(&self.plan);
            // A hidden parameter (`@capture:…`, a child's captured prop; `@`
            // begins no authored name) is the compiler's argument, not the
            // host's: it has its type, but its numbers need not be finite
            // nor its strings short, as a prop read in place needs neither.
            if name.starts_with('@') {
                if !args[i].typed(&self.plan, param.ty) {
                    return Err(RunnerError::ArgumentType {
                        action: self.plan.str(row.name).to_string(),
                        param: name.to_string(),
                    });
                }
                continue;
            }
            if !args[i].conforms(&self.plan, param.ty) {
                if args[i].typed(&self.plan, param.ty) {
                    return Err(RunnerError::NonFiniteValue {
                        name: name.to_string(),
                    });
                }
                return Err(RunnerError::ArgumentType {
                    action: self.plan.str(row.name).to_string(),
                    param: name.to_string(),
                });
            }
            if too_long(&args[i]) {
                return Err(RunnerError::StringTooLong {
                    name: name.to_string(),
                });
            }
        }
        let allowed: Vec<u32> = row
            .writes
            .iter()
            .map(|w| self.plan.write(w).slot.0)
            .collect();
        // Geometry (LLP 1051.000 D2): every `measure` in the body is
        // answered now, with the kernel's engine tree to lay out; `frame`
        // reads through the borrowed kernel while the body runs.
        let measured;
        let geometry = match self.links.geometry {
            Some(links) => {
                measured = links.ahead(
                    &self.plan,
                    self.plan.code(row.body),
                    &mut self.kernel,
                    &self.scrolled,
                );
                Some(crate::geometry::GeometryEnv::new(
                    &self.kernel,
                    &self.scrolled,
                    links,
                    &measured,
                ))
            }
            None => None,
        };
        // The Back or Forward the input answers, for this action alone
        let traversal = self.clock.traversal.take();
        // The frames in force at the view the event hit (LLP 1017 P4c):
        // a row action reads and writes its row through them.
        let mut env = self.env(args, frames);
        env.geometry = geometry.as_ref();
        env.traversal = traversal.as_ref();
        vm::eval(self.plan.code(row.body), &env, &allowed)
            .map(|outcome| self.resolve_forgets(outcome))
            .map_err(|t| {
                RunnerError::from(t).evaluated(|| format!("action {:?}", self.plan.str(row.name)))
            })
    }

    /// Commit what an action's body asked for: its sends, its writes,
    /// settlement and the update.
    fn commit_outcome(
        &mut self,
        outcome: vm::Outcome,
        frames: &[Frame],
        edit: Option<field::InputEdit>,
    ) -> Result<CommitReceipt, RunnerError> {
        let rewrite = edit.and_then(|edit| self.reconciled_input(edit, frames, &outcome));
        // Sends (LLP 1016 §4): each asks the source now. An answer lands in
        // the mutation's slot inside this commit; a request goes to the host
        // once the commit stands. A queue mutation's send is asked only when
        // the mutation is free and it is the commit's first; else it waits
        // its turn (LLP 1092 D2). A parallel one's is always asked, as its
        // own target (LLP 1161.000 D2, D5).
        let mut later: Vec<Later> = Vec::new();
        let mut answered: Vec<(usize, usize, Value)> = Vec::new();
        let mut asked: Vec<usize> = Vec::new();
        let mut landed_now: Vec<usize> = Vec::new();
        let mut failed_now = Vec::new();
        // Newest-wins mutations whose send replaces one in flight without a
        // request of its own: an answer at once, or one waiting for the source.
        let mut replaced: Vec<usize> = Vec::new();
        // A send before the source can answer — a TypeScript module a native
        // host loads after first pixel (LLP 1027 D4) — waits for it, pending,
        // as a resource's ask does and as the web's send to a module still
        // loading does: `data_ready` sends it (notes diary: a document
        // opened at launch was refused, and lost). A queue's waits in its
        // queue instead, every send in order, its head asked once the source
        // is ready (LLP 1092 D2).
        let mut unsent: Vec<Unsent> = Vec::new();
        let mut queued_for_module = Vec::new();
        for (m, source, sargs) in &outcome.sends {
            // A child's send goes to its instance's row (LLP 1035.005.004 D6).
            let m = match self.send_row(*m as usize, frames) {
                Ok(m) => m,
                Err(e) => {
                    self.discard_later(&later);
                    return Err(e);
                }
            };
            let mode = self.mutation_row(m).mode;
            let queue = mode == MutationMode::Queue;
            if mode == MutationMode::Parallel {
                let more = (later.iter().map(|l| l.0)).chain(unsent.iter().map(|u| u.0));
                if let Err(e) =
                    self.parallel_bound(m, more.filter(|t| t.mutation() == Some(m)).count())
                {
                    self.discard_later(&later);
                    return Err(e);
                }
            }
            let target = self.send_target(m);
            let early = !self.send_source_ready(source);
            if queue && (early || asked.contains(&m) || !self.asks_now(m)) {
                if let Err(e) = self.wait_turn(m, source, sargs) {
                    self.discard_later(&later);
                    return Err(e);
                }
                if early && self.waits_for_module(source) {
                    queued_for_module.push(m);
                }
                continue;
            }
            let write = self.accept_write(target, source, sargs, self.cause());
            if early {
                if let Err(e) = self.check_send_arguments(m, sargs) {
                    self.discard_later(&later);
                    return Err(e);
                }
                // It replaces a send still in flight (newest wins).
                if mode == MutationMode::Newest {
                    unsent.retain(|u| u.0.mutation() != Some(m));
                    replaced.push(m);
                }
                unsent.push((target, source.clone(), sargs.clone(), self.sent_by()));
                continue;
            }
            asked.push(m);
            match self.ask_send(target, source, sargs, write) {
                Ok(super::queue::Asked::Now(slot, v)) => {
                    self.record_landing(m, &v);
                    answered.push((m, slot, Value::some(v)));
                    landed_now.push(m);
                    // It replaces an earlier send of this action still to go
                    // out (newest wins): that request never goes.
                    if mode == MutationMode::Newest {
                        let (older, rest) = later.into_iter().partition(|l| l.0 == target);
                        later = rest;
                        self.discard_later(&older);
                    }
                }
                Ok(super::queue::Asked::Later(request)) => {
                    later.push((target, source.clone(), sargs.clone(), request))
                }
                Ok(super::queue::Asked::Failed) => {
                    if mode != MutationMode::Parallel {
                        let (older, rest) = later.into_iter().partition(|l| l.0 == target);
                        later = rest;
                        self.discard_later(&older);
                        self.pending_mut[m] = false;
                    }
                    failed_now.push(m);
                }
                Err(e) => {
                    self.discard_later(&later);
                    return Err(e);
                }
            }
        }
        // Commit the writes, then everything downstream. If settlement refuses
        // (a data source or shape refusal), the writes and commands roll back
        // and the kernel is exactly as it was.
        for (slot, value) in outcome
            .writes
            .iter()
            .map(|(s, v)| (s, v))
            .chain(outcome.row_writes.iter().map(|(s, v, _)| (s, v)))
        {
            let row = &self.plan.slots[*slot as usize];
            let refusal = if !self.conforms(value, row.ty) {
                Some(RunnerError::slot_type(
                    &self.plan,
                    value,
                    row.ty,
                    self.plan.str(row.name),
                ))
            } else if too_long(value) {
                Some(RunnerError::StringTooLong {
                    name: row.declared_name(&self.plan).to_owned(),
                })
            } else {
                None
            };
            if let Some(refusal) = refusal {
                self.discard_later(&later);
                return Err(refusal);
            }
        }
        // An answer given at once lands before the action's own writes, so
        // an assignment in the same action wins; a child's lands in its
        // instance.
        for (m, slot, value) in answered {
            self.land_send(m, slot, value);
        }
        // Row writes land in their rows now, remembered for a rollback.
        let mut row_undo = Vec::new();
        for (slot, value, rows) in outcome.row_writes {
            let (old, fact) = {
                let mut row = rows.borrow_mut();
                (
                    row.slots.insert(slot, value),
                    row.initializer_facts.remove(&slot),
                )
            };
            row_undo.push((rows, slot, old, fact));
        }
        let first_command = self.commands.len();
        let written: Vec<u32> = outcome.writes.iter().map(|(s, _)| *s).collect();
        // The mutation rows whose slot the action assigned: a root slot, or
        // a child's in the instance whose action ran.
        let written_rows: Vec<usize> = (0..self.mutation_rows())
            .filter(|&m| {
                if m < self.plan.mutations.len() && self.plan.mutations[m].owner.is_none() {
                    written.contains(&self.plan.mutations[m].slot.0)
                } else {
                    self.assigned_in(m, &row_undo)
                }
            })
            .collect();
        for (slot, value) in outcome.writes {
            let slot = slot as usize;
            self.slots[slot] = value;
            if let Some(facts) = self.render_initializer_facts.get_mut(&slot) {
                *facts = 0;
            }
        }
        self.pending_forgets = outcome.forgets;
        for (name, args) in outcome.commands {
            self.commands.push(Command {
                window_reach: (name == "focus" && args.is_empty())
                    .then(|| self.reach_of(self.cause())),
                name,
                args,
                source: self.input_source,
                lineage: self.issued_with_lineage(),
                batch: 0,
            });
        }
        // The app's chosen language, before the settlement reads its tables.
        self.take_set_locale(first_command);
        // An assignment to a mutation's slot tentatively makes it not
        // pending. The pending map is changed only after settlement stands:
        // a refused assignment did not change what reply the view wants.
        // A queue's or a parallel mutation's assignment forgets nothing:
        // every reply still lands (LLP 1092 D4, LLP 1161.000 D4).
        let assigned: Vec<usize> = (written_rows.iter().copied())
            .filter(|m| self.newest_wins(*m))
            .collect();
        for &m in &written_rows {
            self.failed_mut[m] = None;
        }
        for m in asked.iter().chain(assigned.iter()) {
            if !failed_now.contains(m) {
                self.failed_mut[*m] = None;
            }
        }
        for m in &assigned {
            self.pending_mut[*m] = false;
            self.end_pending(*m, None);
        }
        // A send answered at once replaces one in flight: not pending.
        for m in &landed_now {
            if self.newest_wins(*m) {
                self.pending_mut[*m] = false;
            }
        }
        let of = |t: Target| t.mutation().expect("a send's target names its mutation");
        for m in later.iter().map(|l| of(l.0)) {
            if !assigned.contains(&m) {
                self.pending_mut[m] = true;
            }
        }
        // A send that goes now replaces one still waiting for the source
        // (newest wins)
        for m in asked
            .iter()
            .copied()
            .filter(|m| self.newest_wins(*m))
            .collect::<Vec<_>>()
        {
            self.unsent.retain(|u| u.0 != Target::Mutation(m));
        }
        // Waiting from here, so the settlement sees them pending; a refusal
        // puts the waiting sends back as they were (the checkpoint).
        for u in &unsent {
            let m = of(u.0);
            if self.newest_wins(m) {
                self.unsent.retain(|w| w.0 != u.0);
            }
            if !assigned.contains(&m) {
                self.unsent.push(u.clone());
                self.pending_mut[m] = true;
            }
        }
        // What the action refreshes, added to what is already waiting
        // (LLP 1054.000.000 D2). A mutation answered at once has landed:
        // what it changes is asked, as a reply's landing asks it
        // (`fulfill`). A send still in flight asks nothing: its write shows
        // through the overlay.
        for r in outcome.refreshes.iter() {
            self.refresh_in(*r as usize, frames);
        }
        for m in &landed_now {
            for r in self.declared_refreshes(*m) {
                self.force_refresh(r);
            }
        }
        // What this commit replaces in flight leaves `pending` before the
        // settlement, whose flags follow the tickets: a derive or gate reads
        // it as no longer pending, as above. The checkpoint puts it back.
        let replacing: Vec<usize> = (assigned.iter().chain(&landed_now).chain(&replaced))
            .chain(&failed_now)
            .copied()
            .filter(|m| self.newest_wins(*m))
            .collect();
        let mut let_go = Vec::new();
        for m in replacing {
            if let Some(p) = self.pending.remove_first_for_target(Target::Mutation(m)) {
                let_go.push((p.ticket, m));
                self.note_retired(&p);
                self.let_go_request(p);
            }
        }
        // A refusal from here is put back by the checkpoint (run_action);
        // row slots live in the tree, so they are undone here. The gate
        // step joins this path (LLP 1092 D8): before `enqueue` and
        // `into_view`, which a refusal there must not leave applied.
        let mutations_unsynced = !asked.is_empty()
            || !assigned.is_empty()
            || !landed_now.is_empty()
            || !failed_now.is_empty()
            || !later.is_empty()
            || !unsent.is_empty()
            || !let_go.is_empty();
        if let Err(e) = self
            .router_change()
            .and_then(|_| self.settle_with_mutations_unsynced(false, mutations_unsynced))
            .and_then(|_| {
                // Settlement's flags follow the tickets, and this commit's
                // requests are handed out after the step: a gate reads them
                // pending, as the settled derives did.
                for m in later.iter().map(|l| of(l.0)) {
                    self.pending_mut[m] |= !assigned.contains(&m);
                }
                self.gate_step()
            })
        {
            self.discard_later(&later);
            super::owned_sends::restore_slots(row_undo);
            return Err(e);
        }
        for (ticket, m) in let_go {
            self.forgot = true;
            self.log(super::lines::forgot(
                ticket,
                &self.target_name(Target::Mutation(m)),
            ));
        }
        for (rows, slot, _, _) in &row_undo {
            self.row_writes.record(frames, rows, *slot);
        }
        for &m in &written_rows {
            self.failed_mut[m] = None;
        }
        for m in asked.iter().chain(assigned.iter()) {
            if !failed_now.contains(m) {
                self.failed_mut[*m] = None;
            }
        }
        let mut sync_flags = !later.is_empty();
        for m in &assigned {
            let target = Target::Mutation(*m);
            sync_flags |= self.forget_ticket_removed(target).1;
            let before = self.unsent.len();
            self.unsent.retain(|u| u.0 != target);
            sync_flags |= self.unsent.len() != before;
        }
        // A send answered at once, or waiting for the source, replaces one
        // still in flight (newest wins): the older reply is not wanted.
        for m in landed_now.into_iter().chain(replaced).chain(failed_now) {
            if self.newest_wins(m) {
                sync_flags |= self.forget_ticket_removed(Target::Mutation(m)).1;
            }
        }
        if sync_flags {
            self.sync_pending_flags();
        }
        for (target, source, args, request) in later {
            self.enqueue(target, source, args, request, false);
            if assigned.contains(&of(target)) {
                self.forget(target);
            }
        }
        for u in unsent.iter().filter(|u| !assigned.contains(&of(u.0))) {
            self.log(super::lines::unsent(
                self.mutation_name(of(u.0)),
                self.waits_for_module(&u.1),
            ));
        }
        for m in queued_for_module {
            self.log(super::lines::unsent(self.mutation_name(m), true));
        }
        self.take_set_modes(first_command);
        // A module's sends that answer nothing (LLP 1133.004 D5): the
        // runner's, run once the commit stands.
        let effects = self.take_module_effects(first_command);
        // A hidden window's refusal precedes D4a's ordinary focus skip.
        self.filter_call_commands(first_command);
        self.refuse_in_wake(first_command);
        // The scheme and root size a development host holds: kept as asked, not applied (LLP 1122 T7).
        self.take_held(first_command);
        // `setRootFontSize` is the runner's too: the size lands in this
        // commit's layout, and the command stays for a host that mirrors it;
        // a refused one is journaled as refused, never as a command.
        let mut i = first_command;
        while i < self.commands.len() {
            if self.commands[i].name == "setRootFontSize" {
                let args = self.commands[i].args.clone();
                if !self.app_root_font_size(&args) {
                    self.commands.remove(i);
                    continue;
                }
            }
            i += 1;
        }
        // A world hears whose commit posted to it (`world_origin.rs`).
        let cause = self.cause();
        super::world_origin::mark_world_posts(cause, &mut self.commands[first_command..]);
        let commands: Vec<String> = self.commands[first_command..]
            .iter()
            .map(|c| {
                let mut s = format!("command {}(", c.name);
                for (i, a) in c.args.iter().enumerate() {
                    if i > 0 {
                        s.push_str(", ");
                    }
                    crate::json::untyped_json(a, &mut s);
                }
                s.push(')');
                s
            })
            .collect();
        let deferred_reveals = self.collect_into_views(first_command);
        let mut result = self.update();
        if let (Ok(receipt), Some((key, old))) = (&mut result, rewrite) {
            if !receipt.renewed.contains(&key)
                && self.kernel.node_by_key(key).is_some_and(|n| {
                    exact_kernel::control::bound_value(n.node_type, n.props) == old
                })
            {
                receipt.reconcile_field = Some(key);
            }
        }
        if result.is_err() && !self.poisoned {
            super::owned_sends::restore_slots(row_undo);
        }
        // Commands are journaled only once the update committed: a failure
        // there poisons the runner and clears them.
        if let Ok(receipt) = &result {
            for c in &mut self.commands[first_command..] {
                c.batch = receipt.batch;
            }
            self.bind_deferred_into_views(deferred_reveals);
            for line in commands {
                self.log(line);
            }
            let audio = self.seams.audio;
            audio.apply_sounds(self, first_command);
            self.run_module_effects(effects);
        }
        result
    }

    /// Whether `value` conforms to `ty`, checking only the list items not
    /// already found conforming ([`crate::conform::Conformed`]).
    pub(super) fn conforms(&self, value: &Value, ty: exact_plan::TypesId) -> bool {
        self.conformed.borrow_mut().conforms(&self.plan, value, ty)
    }

    /// The refusal of `value`, which did not conform to `ty`.
    pub(super) fn shape(
        &self,
        resource: String,
        value: &Value,
        ty: exact_plan::TypesId,
    ) -> RunnerError {
        let why = crate::conform::mismatch(&self.plan, value, ty);
        RunnerError::Shape { resource, why }
    }

    pub(super) fn poison(&mut self) {
        self.poisoned = true;
        self.notes.clear();
        self.commands.clear();
        // Module work never handed out (a report, a delivery's continuation) is dropped with it.
        // A continuation the source minted is discarded there too, so a lone worker's
        // delivery stops holding its Store (LLP 1027.002 Change 2).
        let unsent: Vec<(u64, Option<u64>)> = (self.requests.iter())
            .filter(|r| self.is_module_work(r.ticket))
            .map(|r| (r.ticket, r.request.continuation))
            .collect();
        for (ticket, continuation) in unsent {
            self.drop_module_work(ticket);
            if let Some(token) = continuation {
                self.data.discard(token);
            }
        }
        self.requests.clear();
        self.drop_background();
        self.forgot |= !self.pending.is_empty();
        self.pending.clear();
        self.dispose_let_go_handles();
        self.unsent.clear();
        self.forget_waiting();
        self.drop_waiting_statements();
        self.sync_pending_flags();
    }

    /// Recheck the plan relation at the write boundary instead of trusting
    /// that a decoded plan is the only possible caller.
    pub(super) fn mutation_slot(&self, mutation: usize) -> Result<usize, RunnerError> {
        let mutation = MutationsId(self.mutation_site(mutation) as u32);
        self.plan
            .validate_mutation_slot(mutation)
            .map_err(RunnerError::Plan)?;
        Ok(self.plan.mutation(mutation).slot.0 as usize)
    }

    /// The resources mutation row `m` declares it refreshes: a child's
    /// send, its instance's requests for them.
    pub(super) fn declared_refreshes(&self, m: usize) -> Vec<usize> {
        let range = self.mutation_row(m).refreshes;
        let declared = self.plan.mutation_refreshes
            [range.start as usize..(range.start + range.len) as usize]
            .iter()
            .map(|row| row.resource.0 as usize)
            .collect();
        self.refreshed_rows(m, declared)
    }

    /// Ask resource `r` again, forced, at the next settlement that can.
    pub(super) fn force_refresh(&mut self, r: usize) {
        // A refresh ends the launch's exemption for every resource and every
        // wait, not only `r`: a list's members and whatever the refresh's cause
        // also changed are then asked fresh. The cost is a fetch a preload
        // could have answered, never an old answer (LLP 1162.000 D1).
        self.launch.clear();
        self.overrun.launch = false;
        self.pending.for_each_mut(|p| p.launch = false);
        if !self.refresh_next.contains(&r) {
            self.refresh_next.push(r);
        }
    }

    /// Ask resource `r` in place of the stand-in the launch shows: at the
    /// next settlement when its source can answer now, else at `data_ready`.
    /// The ask replaces whatever is in flight, as a refresh does, and is
    /// sent as an ordinary one (LLP 1162.000 D1).
    pub(super) fn ask_at_launch(&mut self, r: usize) {
        if !self.source_ready(self.plan.str(self.resource_row(r).source)) {
            self.resources[r].stale = true;
            self.note_boot_ask(r);
        } else if !self.refresh_next.contains(&r) {
            self.launch.push(r);
            self.refresh_next.push(r);
        }
    }

    /// One request uses the same replacement rules as a resource's set.
    pub(super) fn enqueue(
        &mut self,
        target: Target,
        source: String,
        args: Vec<Value>,
        request: Request,
        forced: bool,
    ) {
        let mode = if forced {
            Enqueue::Forced
        } else {
            Enqueue::Ordinary
        };
        self.enqueue_requests(target, source, args, vec![request], mode);
    }

    /// Replace the target's answer. Only one equal request on each side can
    /// keep its ticket when arguments move (LLP 1162 D2), or for a waiting
    /// member with no independent invalidation.
    pub(super) fn enqueue_requests(
        &mut self,
        target: Target,
        source: String,
        args: Vec<Value>,
        requests: Vec<Request>,
        mode: Enqueue,
    ) {
        let single = requests.len() == 1 && self.pending.target_count(target) == 1;
        let request = &requests[0];
        if let (Target::Resource(i), true) = (
            target,
            single && Self::keepable(target, request) && mode != Enqueue::Forced,
        ) {
            let identity_len = self.identity_len(i);
            let can_keep = self.pending.first_for_target(target).is_some_and(|p| {
                !p.refused
                    && p.refusal.is_none()
                    && !self.announced.is_superseded(p.ticket)
                    && (p.args != args || mode == Enqueue::Waiting)
                    // Prefetch is a plain fetch (LLP 1162.000 D5); who asked
                    // is stamped as it goes out (LLP 1133.036 D6).
                    && p.keepable.as_ref().is_some_and(|k| {
                        *request
                            == Request {
                                reach: request.reach,
                                prefetch: request.prefetch,
                                ..k.clone()
                            }
                    })
            });
            if can_keep {
                let p = self.pending.first_for_target_mut(target).expect("checked");
                let same_args = p.args == args;
                debug_assert!(mode != Enqueue::Waiting || p.ask_again.refresh);
                // An upload's status read still belongs to the upload.
                if !p.upload
                    && request.is_plain_http()
                    && p.args.get(identity_len..) != args.get(identity_len..)
                {
                    p.ask_again.context = true;
                }
                if !same_args {
                    p.args = args;
                    p.asked_args = None;
                    // (new arguments: a new streak after a turn over its budget)
                    p.reasks = 0;
                }
                // The request now answers the newer call, whose replay is
                // unsafe only for its own first turn's writes or admitted
                // effects (`is_replay_unsafe`): the older call's are not its own.
                p.replay_unsafe = self.resources[i].first_turn_wrote;
                p.call = request.call.0;
                p.inspection_generation = self.resources[i].inspection.request;
                let (ticket, upload) = (p.ticket, p.upload);
                // An upload kept for newer arguments is asked at them too (D10).
                if upload && !same_args {
                    let args = p.args.clone();
                    self.upload_sent(target, &args, ticket);
                }
                // The newer arguments' causes join the request's (LLP 1133.035 D16 item 6).
                self.note_kept(target, ticket);
                self.finish_activation_wait(i);
                // A source that parks calls hears the kept ticket's newer
                // arguments and drops the call parked under the old ones.
                self.forgot = true;
                self.mark_member_dirty(i);
                self.log(super::lines::kept(ticket, &self.target_name(target)));
                self.discard_listed_forward(&request.body);
                return;
            }
        }
        if self.holds_child(target) {
            for request in &requests {
                self.discard_request(request);
            }
            return;
        }
        let forced = mode != Enqueue::Ordinary;
        let reasks = self.overrun_reasks(target, &args, forced);
        self.forget_ticket(target);
        let launch = matches!(target, Target::Resource(i) if self.launch.contains(&i));
        let refresh = forced && !launch;
        let mut origin = None;
        for request in requests {
            let ticket = self.append_request(
                target,
                source.clone(),
                args.clone(),
                request,
                refresh,
                launch,
            );
            let p = self.pending.get_mut(ticket).expect("just appended");
            let shared_origin = *origin.get_or_insert(p.origin);
            p.origin = shared_origin;
            p.reasks = reasks;
        }
        if let Target::Resource(i) = target {
            self.finish_activation_wait(i);
        }
    }

    /// `refresh`: the executor bypasses what it holds for the request;
    /// `launch`: the launch's own ask, which a re-ask after a turn over its
    /// budget keeps (`hold_overrun_reply`).
    pub(super) fn append_request(
        &mut self,
        target: Target,
        source: String,
        args: Vec<Value>,
        request: Request,
        refresh: bool,
        launch: bool,
    ) -> u64 {
        let keepable = Self::keepable(target, &request);
        let ticket = self.next_ticket;
        self.next_ticket += 1;
        let name = self.target_name(target);
        let mut request = request;
        crate::canvas_capture::from_fetch(&mut request);
        // A mutation's native call, and a read the runner issued for its own
        // forward (`listed.rs`), carry the ticket to its dispatch.
        let issued =
            request.is_native() && self.bind_listed_forward(ticket, &source, &request.body);
        request.mutation_ticket = (request.is_native()
            && (issued || !matches!(target, Target::Resource(_))))
        .then_some(ticket);
        self.number_data_call(&mut request);
        request.reach = self.reach_of(self.cause_for(target));
        self.log(super::lines::enqueued(ticket, &name, &request));
        let refusal = self.ask_refusal(target, &args, &request);
        self.note_asked(target, ticket);
        self.note_handles(ticket, &source, &request.body);
        self.note_send(ticket, &request.body);
        self.presence_noted(ticket, &request);
        let module = request
            .module
            .clone()
            .or_else(|| self.data.module_identity(&source).map(|m| m.instance()));
        self.pending.push(PendingReq {
            module,
            inspection_generation: match target {
                Target::Resource(i) => self.inspected_request(i),
                Target::Mutation(_) | Target::Sent(..) => 0,
            },
            refusal: refusal.map(|why| (why.into(), false)),
            continuation: request.continuation,
            source_turn: request.source_turn,
            worker_revision: None,
            fetch: request.fetch,
            call: request.call.0,
            keepable: keepable.then(|| request.clone()),
            stream: sockets::stream_count(&request),
            stream_url: super::faults::stream_url(&request),
            upload: request.stream && request.upload_progress,
            grant: request
                .stream
                .then(|| {
                    crate::grants::admitting_request(
                        self.links.grants,
                        self.data.grants(),
                        &request,
                    )
                })
                .flatten()
                .map(str::to_string),
            effects: request.has_effects(),
            held_http_write: request.is_held() && request.is_unsafe_http(),
            replay_unsafe: matches!(target, Target::Resource(i) if self.resources[i].first_turn_wrote),
            write: match target {
                Target::Mutation(_) | Target::Sent(..) => self.asked_write(target),
                Target::Resource(_) => None,
            },
            held: request.is_held(),
            long_poll: request.stream && request.long_poll.is_some(),
            stream_meta: (request.stream
                && !request.upload_progress
                && request.long_poll.is_none()
                && request.listen.is_none())
            .then(|| {
                Box::new(super::advance::stream_fixtures::StreamReqMeta {
                    url: request.url.clone(),
                    is_head: request.method.eq_ignore_ascii_case("HEAD"),
                    stream_open: request.stream_open,
                    bytes: request.bytes,
                    idle_timeout_ms: request.idle_timeout_ms,
                    timeout_ms: request.timeout_ms,
                    max_response_bytes: match request.http {
                        crate::HttpScheduling::Independent { max_response_bytes } => {
                            max_response_bytes as usize
                        }
                        _ => 64 * 1024 * 1024,
                    },
                    fixture: false,
                })
            }),
            ..PendingReq::new(ticket, target, source, args, self.writes.tick(), launch)
        });
        self.note_child(ticket, target, &request);
        if request.stream && request.upload_progress {
            let args = self
                .pending
                .get(ticket)
                .map(|p| p.args.clone())
                .unwrap_or_default();
            self.upload_sent(target, &args, ticket);
        }
        self.requests
            .extend(refusal.is_none().then_some(RequestOut {
                completion: None,
                ticket,
                target: name,
                class: match target {
                    Target::Resource(_) if request.is_plain_http() => RequestClass::Read,
                    Target::Resource(_) if request.is_local_work() => RequestClass::Local,
                    Target::Sent(m, _) if request.is_plain_http() => {
                        RequestClass::Parallel(m as u32)
                    }
                    _ => RequestClass::Ordered,
                },
                request,
                forced: refresh,
            }));
        // An abort heard before this request was enqueued (in the same
        // commit, or a worker's turn that landed late) names it now.
        self.match_aborts();
        self.sync_pending_after_append(target);
        ticket
    }

    pub(super) fn requests_for(
        &mut self,
        target: Target,
        first: Request,
    ) -> Result<Vec<Request>, DataError> {
        let module = first.module.clone();
        let call = first.call;
        let mut requests = vec![first];
        requests.extend(self.data.more_for(target).into_iter().map(|mut request| {
            request.module = module.clone();
            request.call = call;
            request
        }));
        if target.mutation().is_some() && requests.len() > 1 {
            for request in &requests {
                self.discard_request(request);
            }
            return Err(DataError::Unavailable(
                "a mutation's answer hands over one request at a time".into(),
            ));
        }
        // Watch a data-code module read before it leaves: binding can announce
        // while it is in flight, and a failed reply rolls back its parse's topics.
        if let Target::Resource(i) = target {
            self.resources[i].native_caller |= requests.iter().any(|r| r.is_native());
            for request in requests.iter().filter(|r| r.is_native()) {
                if let Some(topic) = self.module_topic(&request.body) {
                    if !self.resources[i].watching.contains(&topic) {
                        self.resources[i].watching.push(topic);
                    }
                }
            }
        }
        Ok(requests)
    }

    pub(super) fn single_answer(
        &mut self,
        target: Target,
        answer: Result<Answer, DataError>,
    ) -> Result<Answer, DataError> {
        match answer? {
            Answer::Later(request) => self
                .requests_for(target, request)
                .map(|mut requests| Answer::Later(requests.remove(0))),
            answer => Ok(answer),
        }
    }
}

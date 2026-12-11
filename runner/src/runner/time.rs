//! Host-owned date answers; never baked or carried.
//! @ref LLP 1027.000.000
use super::advance::FocusMark;
use super::{DataError, DataSource, ResourceChange, Runner, RunnerError, Target};
use crate::time::{Place, WallTime, SOURCE};
use exact_kernel::CommitReceipt;
use exact_plan::{TypeKind, Value};
use std::collections::VecDeque;

/// The store's name for the language the app chose (`setLocale`), beside
/// its persisted state: no state is named `#locale`, which is the locale
/// slot's name. JSON text, as a persisted string is.
pub(crate) const CHOSEN: &str = "exact.state.#locale";

/// One entry waiting in a runner's announcement queue.
pub(crate) enum Announced {
    /// A topic to refresh as it is named, never read as a module's control
    /// word: one a Rust data source announced ([`Changed::topic`]), or one a
    /// [`Self::Native`] entry named.
    Topic(String),
    /// A device topic or module control signal announced through
    /// [`super::Native::changed`], with when it arrived on the runner's
    /// clock, for a module's emitted event ([`AnnouncedQueue::receive`]).
    /// The turn that reaches it replaces it with what it names then:
    /// topics, or the control word it is.
    Native(String, Option<f64>),
    /// A module's control word, which a [`Self::Native`] entry named, with
    /// that entry's time.
    Word(String, Option<f64>),
    /// A driver-queued mid-test `answer source` refresh (#2322).
    Source(String),
    /// What a refused turn did not deliver at its end (module events, wakes
    /// and calls), owed to the next call. It names no topic.
    Owed,
}

// A declaration's hold applies only after the runner takes the announcements.
const EMITTED_MAX: usize = 256;

/// Control prefixes a native module sends through [`super::Native::changed`].
const CONTROL_WORDS: [&str; 8] = [
    super::modules::EMITTED,
    super::wakes::EXPIRED,
    super::wakes::TOLD,
    super::modules::CHOSEN,
    super::modules::HYDRATED,
    super::modules::STATED,
    super::modules::CLAIMED,
    super::modules::SEQUENCE,
];

/// Whether `topic` is one of a module's control words rather than a resource topic.
fn is_control_word(topic: &str) -> bool {
    CONTROL_WORDS.iter().any(|prefix| topic.starts_with(prefix))
}

#[derive(Default)]
struct AnnouncementBatch {
    items: Vec<Announced>,
    emitted: usize,
    dropped: usize,
}

/// Whether `item` is a module's emitted event.
fn emitted(item: &Announced) -> bool {
    matches!(item, Announced::Native(t, _) | Announced::Word(t, _) if t.starts_with(super::modules::EMITTED))
}

impl AnnouncementBatch {
    fn push_native(&mut self, topic: &str, received_ms: Option<f64>) {
        // Control words such as `exact-state:` carry no sequence number and apply
        // in order, so coalesce a word only with the entry immediately before it
        // (skipping a trailing `Owed` marker); plain topics deduplicate across the batch.
        let duplicate = if is_control_word(topic) {
            self.items
                .iter()
                .rev()
                .find(|item| !matches!(item, Announced::Owed))
                .is_some_and(|item| {
                    matches!(item, Announced::Native(t, _) | Announced::Word(t, _) if t == topic)
                })
        } else {
            self.items.iter().any(|item| {
                matches!(item, Announced::Native(t, _) | Announced::Word(t, _) if t == topic)
            })
        };
        if duplicate {
            return;
        }
        if topic.starts_with(super::modules::EMITTED) {
            if self.emitted == EMITTED_MAX {
                let oldest = (self.items.iter())
                    .position(emitted)
                    .expect("the batch counts each emitted event");
                self.items.remove(oldest);
                self.dropped = self.dropped.saturating_add(1);
            } else {
                self.emitted += 1;
            }
            debug_assert!(self.emitted <= EMITTED_MAX);
        }
        self.items
            .push(Announced::Native(topic.to_owned(), received_ms));
    }
}

struct ListenerState {
    queue: std::sync::Arc<std::sync::Mutex<AnnouncementBatch>>,
    reading: Reading,
    wake: std::sync::Arc<dyn Fn() + Send + Sync>,
}

/// The live clock's last reading, in ms, with the process's monotonic
/// instant then. Any thread can date an arrival from it, where only the
/// runner's thread may call the host's live clock. `None` on a seek clock,
/// and on wasm, which has no monotonic clock of its own
/// (`stream_timing::start`).
type Reading = std::sync::Arc<std::sync::Mutex<Option<(f64, std::time::Instant)>>>;

/// Queue and active listener state for off-thread announcements.
#[derive(Default)]
pub(crate) struct AnnouncedQueue {
    queue: std::sync::Arc<std::sync::Mutex<AnnouncementBatch>>,
    sources: std::sync::atomic::AtomicBool,
    superseded: std::sync::Mutex<Vec<u64>>,
    superseded_any: std::sync::atomic::AtomicBool,
    reading: Reading,
    listener: Option<std::sync::Arc<ListenerState>>,
}

impl AnnouncedQueue {
    pub(crate) fn push_native(&self, topic: &str) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.push_native(topic, None);
    }

    /// The runner's clock read `now_ms`: the seek clock's reading before it
    /// moves, or the live clock's sample. Each emitted event waiting arrived
    /// by then, so it dates from the earlier of `now_ms` and its arrival on
    /// the live clock, where it came with one ([`Self::read_live`]). Its
    /// input evidence dates from then (LLP 1133.023 D7a).
    pub(crate) fn receive(&self, now_ms: f64) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        for item in &mut queue.items {
            if let Announced::Native(topic, at) = item {
                if topic.starts_with(super::modules::EMITTED) {
                    *at = Some(at.map_or(now_ms, |at| at.min(now_ms)));
                }
            }
        }
    }

    /// The live clock read `now_ms` now, or `None`: the clock is a seek
    /// clock from here.
    pub(crate) fn read_live(&self, now_ms: Option<f64>) {
        let now = now_ms.filter(|_| !cfg!(target_arch = "wasm32"));
        let mut reading = self.reading.lock().unwrap_or_else(|e| e.into_inner());
        *reading = now.map(|ms| (ms, std::time::Instant::now()));
    }

    pub(crate) fn push_source(&self, source: &str) {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        queue.items.push(Announced::Source(source.to_owned()));
        self.sources
            .store(true, std::sync::atomic::Ordering::Release);
    }

    pub(crate) fn has_source(&self) -> bool {
        self.sources.load(std::sync::atomic::Ordering::Acquire)
    }

    pub(crate) fn has_source_named(&self, source: &str) -> bool {
        self.has_source()
            && self
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .items
                .iter()
                .any(|item| matches!(item, Announced::Source(s) if s == source))
    }

    pub(crate) fn supersede(&self, tickets: impl IntoIterator<Item = u64>) {
        let mut iter = tickets.into_iter().peekable();
        if iter.peek().is_none() {
            return;
        }
        let mut superseded = self.superseded.lock().unwrap_or_else(|e| e.into_inner());
        for ticket in iter {
            if !superseded.contains(&ticket) {
                superseded.push(ticket);
            }
        }
        self.superseded_any
            .store(!superseded.is_empty(), std::sync::atomic::Ordering::Release);
    }

    pub(crate) fn is_superseded(&self, ticket: u64) -> bool {
        if !self
            .superseded_any
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return false;
        }
        self.superseded
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&ticket)
    }

    pub(crate) fn retain_superseded(&self, mut keep: impl FnMut(u64) -> bool) {
        if !self
            .superseded_any
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        let mut superseded = self.superseded.lock().unwrap_or_else(|e| e.into_inner());
        superseded.retain(|&ticket| keep(ticket));
        self.superseded_any
            .store(!superseded.is_empty(), std::sync::atomic::Ordering::Release);
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .items
            .is_empty()
    }

    fn take(&self) -> AnnouncementBatch {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        self.sources
            .store(false, std::sync::atomic::Ordering::Release);
        std::mem::take(&mut *queue)
    }

    /// Leave what a refused turn did not do for the next one, and wake the
    /// host to make it. `unreached` goes back first; what was announced
    /// meanwhile is announced again behind it, under the queue's rules. What
    /// the turn delivers at its end is owed.
    fn put_back(&self, unreached: Vec<Announced>) {
        {
            let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
            let newer = std::mem::take(&mut *queue);
            *queue = AnnouncementBatch {
                emitted: unreached.iter().filter(|item| emitted(item)).count(),
                dropped: newer.dropped,
                items: unreached,
            };
            for item in newer.items {
                match item {
                    Announced::Native(topic, at) => queue.push_native(&topic, at),
                    other => queue.items.push(other),
                }
            }
            if !(queue.items.iter()).any(|item| matches!(item, Announced::Owed)) {
                queue.items.push(Announced::Owed);
            }
            self.sources.store(
                (queue.items.iter()).any(|item| matches!(item, Announced::Source(_))),
                std::sync::atomic::Ordering::Release,
            );
        }
        if let Some(listener) = &self.listener {
            (listener.wake)();
        }
    }

    /// Take the first driver-queued source refresh, leaving every other entry
    /// where it waits.
    pub(crate) fn take_source(&self) -> Option<String> {
        let mut queue = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        let at = (queue.items.iter()).position(|item| matches!(item, Announced::Source(_)))?;
        let taken = match queue.items.remove(at) {
            Announced::Source(source) => Some(source),
            _ => None,
        };
        self.sources.store(
            (queue.items.iter()).any(|item| matches!(item, Announced::Source(_))),
            std::sync::atomic::Ordering::Release,
        );
        taken
    }
}

/// Handle a Rust [`DataSource`] uses to announce that a topic changed from any
/// thread (LLP 1016.002). Received once a host installs a wake via
/// [`DataSource::changes`]. Announcements after the runner closes or replaces
/// its listener are silent no-ops and retain neither the runner's queue nor
/// the host's wake.
#[derive(Clone, Default)]
pub struct Changed(Option<std::sync::Weak<ListenerState>>);

impl std::fmt::Debug for Changed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Changed")
            .field(
                "live",
                &self.0.as_ref().is_some_and(|w| w.strong_count() > 0),
            )
            .finish()
    }
}

impl Changed {
    /// A handle whose announcements do nothing.
    pub fn noop() -> Self {
        Self(None)
    }

    fn live(state: &std::sync::Arc<ListenerState>) -> Self {
        Self(Some(std::sync::Arc::downgrade(state)))
    }

    /// Announce that `topic` changed, from any thread (LLP 1016.002).
    /// Resources whose last answer called [`crate::Store::observe_topic`] with
    /// `topic` are asked again on the host's next [`Runner::apply_announced`].
    /// Empty strings and announcements after the runner closes or replaces its
    /// listener are ignored.
    pub fn topic(&self, topic: &str) {
        if topic.is_empty() {
            return;
        }
        let Some(state) = self.0.as_ref().and_then(std::sync::Weak::upgrade) else {
            return;
        };
        let mut queue = state.queue.lock().unwrap_or_else(|e| e.into_inner());
        let duplicate = queue
            .items
            .iter()
            .rev()
            .take_while(|item| matches!(item, Announced::Topic(_)))
            .any(|item| matches!(item, Announced::Topic(t) if t == topic));
        if !duplicate {
            queue.items.push(Announced::Topic(topic.to_owned()));
        }
        drop(queue);
        (state.wake)();
    }
}

/// A tag `setLocale` takes: what [`crate::time::Place::validate`] takes for
/// the viewer's locale.
fn valid_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.len() <= 64 && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl<D: DataSource> Runner<D> {
    /// What the host last said about the date.
    pub fn wall_time(&self) -> WallTime {
        self.time
    }

    /// The selected strings table's tag, or `""` when the plan has no tables
    /// (`exactTime().resolvedLocale`). For the document's language (which falls
    /// back to `app.json`'s `lang`, default `"en"`), use [`Self::page_lang`].
    pub fn resolved_locale(&self) -> &str {
        self.plan
            .locale
            .and_then(|slot| self.slots.get(slot.0 as usize))
            .and_then(Value::as_str)
            .filter(|name| {
                self.plan
                    .locales
                    .iter()
                    .any(|row| self.plan.str(row.name) == *name)
            })
            .or_else(|| self.plan.locales.first().map(|row| self.plan.str(row.name)))
            .unwrap_or("")
    }

    /// The page's language (LLP 1069.000 D2; LLP 1115.000 D4.6): the resolved
    /// strings table when the app has tables, else the manifest's `lang` (`"en"`
    /// when absent). Never empty.
    pub fn page_lang(&self) -> &str {
        let resolved = self.resolved_locale();
        let lang = if resolved.is_empty() {
            self.plan.manifest_lang()
        } else {
            resolved
        };
        debug_assert!(!lang.is_empty());
        lang
    }

    /// `exactPage` resources whose declared shape names a document language
    /// field that changed (`lang` or `dir`).
    fn language_page_readers(&self, lang_changed: bool, dir_changed: bool) -> Vec<usize> {
        if !lang_changed && !dir_changed {
            return Vec::new();
        }
        self.resource_rows()
            .enumerate()
            .filter_map(|(i, row)| {
                (self.plan.str(row.source) == crate::page::SOURCE
                    && ((lang_changed && self.page_shape_names(i, "lang"))
                        || (dir_changed && self.page_shape_names(i, "dir"))))
                .then_some(i)
            })
            .collect()
    }

    /// The document's CSS direction: the platform's where the host told one
    /// at launch (the Mac's process direction), else the resolved table's,
    /// compiled from CLDR likely subtags. What the author leaves unsaid lays
    /// out in it, and the host is told it beside `lang`.
    pub fn direction(&self) -> &'static str {
        if let Some(direction) = self.host_direction {
            return direction.name();
        }
        if self
            .plan
            .locales
            .iter()
            .any(|row| row.rtl && self.plan.str(row.name) == self.resolved_locale())
        {
            "rtl"
        } else {
            "ltr"
        }
    }

    /// Re-answer every `exactTime` resource in one commit. An invalid fact
    /// is journaled without changing anything.
    pub fn set_time(
        &mut self,
        epoch_at_zero: f64,
        utc_offset: f64,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let time = WallTime {
            epoch_at_zero,
            utc_offset,
        };
        if let Err(error) = time.validate() {
            self.log(format!("time refused: {error:?}"));
            return Err(error);
        }
        // A clock that drifts by less than a second is the same fact.
        if (time.epoch_at_zero - self.time.epoch_at_zero).abs() < 1000.0
            && time.utc_offset == self.time.utc_offset
        {
            return Ok(None);
        }
        self.replace_fact(
            |r| &mut r.time,
            time,
            SOURCE,
            |r, _, mut readers| {
                r.store.set_epoch_at_zero(r.time.epoch_at_zero);
                // Re-ask ambient clock readers alongside exactTime readers (LLP 1195.000 D2.2).
                for i in 0..r.resources.len() {
                    if r.resource_ambient_taint(i).0 && !readers.contains(&i) {
                        readers.push(i);
                    }
                }
                if readers.is_empty() && !r.live_times.is_empty() {
                    r.tick_live_times()
                } else {
                    r.recommit(readers, "time")
                }
            },
        )
    }

    /// What the host last said about the viewer and this launch.
    pub fn place(&self) -> &Place {
        &self.place
    }

    /// The launch's seed, where a host said it (a launch place, or [`Runner::set_place`] with a seed); `None` while
    /// it is the default, 0.
    pub fn said_seed(&self) -> Option<f64> {
        self.seed_said.then_some(self.place.seed)
    }

    /// Re-answer every `exactTime` resource with the viewer's locale and
    /// zone, and write the table that locale resolves to into the plan's
    /// locale slot, in one commit; the same fact again commits nothing.
    /// The launch seed arrives with them; `None` keeps the current seed.
    pub fn set_place(
        &mut self,
        locale: &str,
        time_zone: &str,
        seed: Option<f64>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        self.set_place_formatted(locale, time_zone, seed, None)
    }

    /// [`Runner::set_place`] with the regional format ([`Place`]'s
    /// `format_locale`, `""` for none apart from the locale); `None` keeps
    /// the one last told, as a `None` seed does.
    pub fn set_place_formatted(
        &mut self,
        locale: &str,
        time_zone: &str,
        seed: Option<f64>,
        format_locale: Option<&str>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let place = Place {
            locale: locale.into(),
            time_zone: time_zone.into(),
            seed: seed.unwrap_or(self.place.seed),
            format_locale: format_locale
                .map_or_else(|| self.place.format_locale.clone(), str::to_owned),
        };
        if let Err(error) = place.validate() {
            self.log(format!("place refused: {error:?}"));
            return Err(error);
        }
        let told = self.replace_fact(
            |r| &mut r.place,
            place,
            SOURCE,
            |r, _, mut readers| {
                // The locale slot is part of this fact's commit (LLP 1060 D4):
                // the table the app's choice resolves to, else the viewer's.
                let before = r
                    .plan
                    .locale
                    .map(|_| (r.page_lang().to_owned(), r.direction()));
                let written = r.write_locale();
                if !written.is_empty() {
                    if readers.is_empty() {
                        readers = r
                            .resource_rows()
                            .enumerate()
                            .filter_map(|(i, row)| (r.plan.str(row.source) == SOURCE).then_some(i))
                            .collect();
                    }
                    if let Some((before_lang, before_dir)) = before {
                        let lang_changed = r.page_lang() != before_lang;
                        let dir_changed = r.direction() != before_dir;
                        readers.extend(r.language_page_readers(lang_changed, dir_changed));
                    }
                }
                let result = if readers.is_empty() && written.is_empty() {
                    if r.live_times.is_empty() {
                        Ok(None)
                    } else {
                        r.tick_live_times()
                    }
                } else {
                    r.commit_again(readers, "place").map(Some)
                };
                if result.is_err() {
                    for (i, old) in written {
                        r.slots[i] = old;
                    }
                }
                result
            },
        );
        if told.is_ok() && seed.is_some() {
            self.seed_said = true;
        }
        told
    }

    /// The language the app chose with `setLocale`, kept across launches;
    /// `None` while it follows the host's, and for a plan that never runs
    /// `setLocale` (a choice an earlier version kept chooses nothing).
    pub fn chosen_locale(&self) -> Option<String> {
        let text = self.store.kept(CHOSEN)?;
        let tag = super::persist::decode_string(text).filter(|t| valid_tag(t))?;
        crate::uses::chooses_locale(&self.plan).then_some(tag)
    }

    /// The tag the strings table is resolved from: the app's choice, else
    /// the viewer's locale.
    pub(super) fn requested_locale(&self) -> String {
        self.chosen_locale()
            .unwrap_or_else(|| self.place.locale.clone())
    }

    /// Write the table [`Runner::requested_locale`] resolves to into the
    /// locale slot, and the format locale into the format slot: the index
    /// and old value of each slot that changed.
    fn write_locale(&mut self) -> Vec<(usize, Value)> {
        let mut changed = Vec::new();
        let Some(i) = self.plan.locale.map(|s| s.0 as usize) else {
            return changed;
        };
        let requested = self.requested_locale();
        let Some(table) = self.plan.resolve_locale(&requested) else {
            return changed;
        };
        let value = Value::str(table);
        if self.slots[i] != value {
            changed.push((i, std::mem::replace(&mut self.slots[i], value)));
        }
        if let Some(f) = self.plan.format.map(|s| s.0 as usize) {
            let value = Value::str(&self.format_locale_of(i));
            if self.slots[f] != value {
                changed.push((f, std::mem::replace(&mut self.slots[f], value)));
            }
        }
        changed
    }

    /// The format locale (LLP 1054.000.003 D6): the table in the locale slot
    /// `i`, with the hour cycle the viewer's regional format forces.
    pub(super) fn format_locale_of(&self, i: usize) -> String {
        let table = self.slots[i].as_str().unwrap_or_default();
        let place = &self.place;
        let format = if place.format_locale.is_empty() {
            &place.locale
        } else {
            &place.format_locale
        };
        exact_plan::strings::format_tag(table, format)
    }

    /// The commit's `setLocale`s from `from` on, each applied and taken
    /// out, before its settlement: the app's choice is kept in the store
    /// (so the next launch's first frame reads it), the locale slot takes
    /// the table it resolves to, every `exactTime` is asked again for
    /// `resolvedLocale`, and any `exactPage` reader whose shape names a
    /// changed `lang` or `dir` is asked again. `setLocale("")` forgets the
    /// choice. No host is told: each reads the resolved table after the
    /// commit, as after `set_place`.
    pub(super) fn take_set_locale(&mut self, from: usize) {
        // A call's work leaves it to D4a's filter, which refuses it (`calls.rs`).
        if self.cause().is_call() || !self.commands[from..].iter().any(|c| c.name == "setLocale") {
            return;
        }
        let before_lang = self.page_lang().to_owned();
        let before_dir = self.direction();
        let mut locale_written = false;
        let mut i = from;
        while i < self.commands.len() {
            if self.commands[i].name != "setLocale" {
                i += 1;
                continue;
            }
            let args = self.commands.remove(i).args;
            let Some(tag) = (match &args[..] {
                [tag] => tag.as_str().filter(|t| t.is_empty() || valid_tag(t)),
                _ => None,
            }) else {
                let mut said = String::new();
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        said.push_str(", ");
                    }
                    crate::json::untyped_json(a, &mut said);
                }
                self.log(format!(
                    "setLocale({said}) refused: a BCP 47 tag (\"de\", \"pt-BR\"), or \"\" for the host's locale"
                ));
                continue;
            };
            if tag.is_empty() {
                self.store.forget_kept(CHOSEN);
            } else {
                let mut text = String::new();
                crate::json::quote(tag, &mut text);
                self.store.keep(CHOSEN, text.into_bytes());
            }
            if !self.write_locale().is_empty() {
                locale_written = true;
            }
        }
        if locale_written {
            let lang_changed = self.page_lang() != before_lang;
            let dir_changed = self.direction() != before_dir;
            if lang_changed || dir_changed {
                let mut readers: Vec<usize> = self
                    .resource_rows()
                    .enumerate()
                    .filter_map(|(i, row)| (self.plan.str(row.source) == SOURCE).then_some(i))
                    .collect();
                readers.extend(self.language_page_readers(lang_changed, dir_changed));
                for r in readers {
                    self.force_refresh(r);
                }
            }
        }
    }

    /// Take the topics the source or its native module announces (LLP 1016.002),
    /// calling `wake` from the announcing thread; the host then calls
    /// [`Runner::apply_announced`] on its own.
    pub fn listen(&mut self, wake: std::sync::Arc<dyn Fn() + Send + Sync>) {
        // An abort heard off this thread wakes the host to collect it.
        self.data.abort_wake(wake.clone());
        let state = std::sync::Arc::new(ListenerState {
            queue: self.announced.queue.clone(),
            reading: self.announced.reading.clone(),
            wake,
        });
        let changed = Changed::live(&state);
        let weak = std::sync::Arc::downgrade(&state);
        self.announced.listener = Some(state);
        self.data.changes(changed);
        let native = self.native_slot();
        native.on_changed(Some(std::sync::Arc::new(move |topic: &str| {
            let Some(state) = weak.upgrade() else {
                return;
            };
            // An emitted event arrived now on the live clock: its last
            // reading and the time since (LLP 1133.023 D7a).
            let arrived_ms = (topic.starts_with(super::modules::EMITTED))
                .then(|| *state.reading.lock().unwrap_or_else(|e| e.into_inner()))
                .flatten()
                .map(|(ms, at)| ms + at.elapsed().as_secs_f64() * 1000.0);
            let mut queue = state.queue.lock().unwrap_or_else(|e| e.into_inner());
            queue.push_native(topic, arrived_ms);
            drop(queue);
            (state.wake)();
        })));
    }

    /// Every topic a current answer watches, once each, sorted: what a host
    /// that announces on its own behalf (a document watch, LLP 1069.010.000
    /// D1) must listen for after a commit.
    pub fn watched_topics(&self) -> Vec<String> {
        let mut topics: Vec<String> = crate::vm::Column::rows(&self.resources, |row| &row.watching)
            .iter()
            .flatten()
            .cloned()
            .collect();
        topics.sort();
        topics.dedup();
        topics
    }

    /// Whether an announcement waits for [`Runner::apply_announced`].
    pub fn has_announced(&self) -> bool {
        !self.announced.is_empty()
    }

    /// Queue a source-level refresh after a mid-test `answer source` (#2322).
    pub(crate) fn announce_source(&self, source: &str) {
        self.announced.push_source(source);
    }

    /// Mark every pending ask of a resource reading `source` (that
    /// [`Self::changed`] will replace) as superseded so an intervening reply
    /// cannot publish before the queued `answer source` refresh settles.
    pub(crate) fn supersede_source(&self, source: &str) {
        let settled = self.settled.as_ref();
        self.announced.supersede(
            self.pending
                .iter()
                .filter(|p| {
                    matches!(
                        p.target,
                        Target::Resource(i)
                            if self.plan.str(self.resource_row(i).source) == source
                                && !self.upload_stands(i)
                                && !self.will_keep_resource(
                                    i,
                                    settled
                                        .and_then(|s| s.resource_args(i))
                                        .unwrap_or(p.args.as_slice()),
                                )
                    )
                })
                .map(|p| p.ticket),
        );
    }

    /// Release supersession on any real pending ticket for `source` that
    /// settlement retained (for example via `keeps_resource`), and drop any
    /// synthetic `stand_in` left behind, once no further refresh for `source`
    /// is queued.
    fn finish_source_refresh(&mut self, source: &str, more_queued: bool) {
        if more_queued || self.announced.has_source_named(source) {
            return;
        }
        let mut stand_ins = Vec::new();
        let mut retained = Vec::new();
        for p in self.pending.iter() {
            let reads = matches!(
                p.target,
                Target::Resource(r) if self.plan.str(self.resource_row(r).source) == source
            );
            if !reads || !self.announced.is_superseded(p.ticket) {
                continue;
            }
            if p.stand_in {
                stand_ins.push(p.ticket);
            } else {
                retained.push(p.ticket);
            }
        }
        let dropped_stand_in = !stand_ins.is_empty();
        for ticket in stand_ins {
            let removed = self.pending.remove_ticket(ticket);
            debug_assert!(removed.is_some());
        }
        if !retained.is_empty() {
            self.announced.retain_superseded(|t| !retained.contains(&t));
        }
        if dropped_stand_in {
            self.prune_superseded();
            self.sync_pending_flags();
        }
        debug_assert!(!self.pending.iter().any(|p| {
            matches!(
                p.target,
                Target::Resource(r) if self.plan.str(self.resource_row(r).source) == source
            ) && self.announced.is_superseded(p.ticket)
        }));
    }

    /// Whether `ticket` is marked superseded by a queued source refresh while
    /// settlement decides its disposition: transport ownership via [`Self::holds`]
    /// stays true for requests with effects, while clock waits exclude it.
    pub fn is_superseded(&self, ticket: u64) -> bool {
        self.announced.is_superseded(ticket)
    }

    pub(in crate::runner) fn prune_superseded(&self) {
        let pending = &self.pending;
        self.announced
            .retain_superseded(|ticket| pending.contains_ticket(ticket));
    }

    /// Drain only driver-queued source refreshes so `land_then` applies
    /// mid-test `answer source` updates without disturbing unrelated module topics.
    /// Each is taken as its turn comes, so a refusal leaves the later ones
    /// where they wait.
    #[cfg(test)]
    pub(crate) fn apply_announced_sources(&mut self) -> (Vec<CommitReceipt>, Option<RunnerError>) {
        let (receipts, error, _) = self.apply_announced_sources_within(false);
        (receipts, error)
    }

    /// Drain driver-queued source refreshes, stopping after a refresh that
    /// issues a new request when `until_request` is set so the host can land
    /// its reply before later queued answers supersede it.
    pub(crate) fn apply_announced_sources_within(
        &mut self,
        until_request: bool,
    ) -> (Vec<CommitReceipt>, Option<RunnerError>, bool) {
        let mut receipts = Vec::new();
        let mark = self.focus_yield_mark();
        while let Some(source) = self.announced.take_source() {
            let ticket = self.next_ticket;
            let res = self.changed(ResourceChange::Source(&source));
            if !self.poisoned {
                self.finish_source_refresh(&source, false);
            }
            match res {
                Ok(receipt) => {
                    receipts.extend(receipt);
                    if until_request && self.next_ticket != ticket {
                        return (receipts, None, true);
                    }
                }
                Err(error) => return (receipts, Some(error), false),
            }
            if self.focus_yield(mark) {
                break;
            }
        }
        (receipts, None, false)
    }

    /// Ask again every resource watching a topic announced since the last
    /// call, in one commit for the topics between two of a module's events,
    /// wakes or choices. Announcements between two calls coalesce, so a fast
    /// producer costs one re-ask, and so does one change a module announces
    /// under several names its reader watches.
    ///
    /// A refused refresh ends the call. Its commit is not tried again: the
    /// topics it refreshed together wait for their next announcement. Unless
    /// the runner is poisoned, what the call had not reached and what it
    /// delivers at its end wait, in order, for the next call, and the host is
    /// woken to make it.
    pub fn apply_announced(&mut self) -> (Vec<CommitReceipt>, Option<RunnerError>) {
        self.apply_announced_yielding(false)
    }

    /// Apply announcements, optionally stopping when a commit needs host focus service.
    pub fn apply_announced_yielding(
        &mut self,
        yield_focus: bool,
    ) -> (Vec<CommitReceipt>, Option<RunnerError>) {
        self.dispose_dropped();
        let AnnouncementBatch { items, dropped, .. } = self.announced.take();
        if dropped != 0 {
            self.log(format!(
                "module announcements: dropped {dropped} emitted events"
            ));
        }
        let (mut items, mut receipts) = (VecDeque::from(items), Vec::new());
        let mark = yield_focus.then(|| self.focus_yield_mark());
        let error = self.walk_announced(&mut items, &mut receipts, mark).err();
        if error.is_some() || mark.is_some_and(|mark| self.focus_yield(mark)) {
            if !self.poisoned {
                self.announced.put_back(items.into());
            }
            return (receipts, error);
        }
        let (events, error) = self.deliver_module_events();
        receipts.extend(events);
        if error.is_some() && !self.poisoned {
            self.announced.put_back(Vec::new());
        }
        (receipts, error)
    }

    fn walk_announced(
        &mut self,
        items: &mut VecDeque<Announced>,
        receipts: &mut Vec<CommitReceipt>,
        mark: Option<FocusMark>,
    ) -> Result<(), RunnerError> {
        let mut changed = Vec::new();
        while let Some(item) = items.pop_front() {
            if matches!(item, Announced::Source(_) | Announced::Word(..)) {
                if let Err(error) = self.changed_together(&mut changed, receipts) {
                    items.push_front(item);
                    return Err(error);
                }
                if mark.is_some_and(|mark| self.focus_yield(mark)) {
                    items.push_front(item);
                    return Ok(());
                }
            }
            match item {
                Announced::Topic(topic) if !changed.iter().any(|t| t == &topic) => {
                    changed.push(topic)
                }
                Announced::Topic(_) | Announced::Owed => {}
                Announced::Native(raw, at) => {
                    for topic in self.declaration_topics(vec![raw]).into_iter().rev() {
                        items.push_front(if is_control_word(&topic) {
                            Announced::Word(topic, at)
                        } else {
                            Announced::Topic(topic)
                        });
                    }
                }
                Announced::Source(source) => {
                    let more = items
                        .iter()
                        .any(|it| matches!(it, Announced::Source(s) if s == &source));
                    let res = self.changed(ResourceChange::Source(&source));
                    if !self.poisoned {
                        self.finish_source_refresh(&source, more);
                    }
                    receipts.extend(res?);
                }
                Announced::Word(word, at) => self.apply_announced_word(&word, at, receipts)?,
            }
            if mark.is_some_and(|mark| self.focus_yield(mark)) {
                return Ok(());
            }
        }
        self.changed_together(&mut changed, receipts)
    }

    /// Handle `topic`, which a module said under one of its control prefixes.
    fn apply_announced_word(
        &mut self,
        topic: &str,
        received_ms: Option<f64>,
        receipts: &mut Vec<CommitReceipt>,
    ) -> Result<(), RunnerError> {
        if let Some(event) = topic.strip_prefix(super::modules::EMITTED) {
            // An event a bound implementation emitted, said through its
            // module's `changed` (LLP 1133.004 D6): raised, not a topic.
            self.raise_emitted(event, received_ms);
        } else if let Some(expired) = topic.strip_prefix(super::wakes::EXPIRED) {
            // The platform expired a wake an implementation raised.
            let (more, error) = self.expire_told_wake(expired);
            receipts.extend(more);
            if let Some(error) = error {
                return Err(error);
            }
        } else if let Some(wake) = topic.strip_prefix(super::wakes::TOLD) {
            // A wake a bound implementation raised (LLP 1133.017 D8).
            self.raise_told_wake(wake);
        } else if let Some(entry) = topic.strip_prefix(super::modules::HYDRATED) {
            // A host-reported entry hydrated into a runner-kept list before
            // follow-up wakes or choices arrive (LLP 1133.033 D12).
            self.listed_hydrate(entry);
        } else if let Some(choice) = topic.strip_prefix(super::modules::CHOSEN) {
            // A person's act on a bound implementation's own screen, on a
            // list the runner keeps (LLP 1133.033 §13).
            self.listed_choice(choice);
        } else if let Some(state) = topic.strip_prefix(super::modules::STATED) {
            // An implementation's own objects, for `state.extensions` (LLP 1133.008 D8 item 9).
            self.disclosed_told(state);
        } else if let Some(claim) = topic.strip_prefix(super::modules::CLAIMED) {
            // A foreground-service claim under the agent (LLP 1133.033 D21).
            self.foreground_service_told(claim);
        } else if let Some(seq) = topic.strip_prefix(super::modules::SEQUENCE) {
            // A host-ordered sequence advanced outside data code (LLP 1133.006 D2):
            // wake any awaiting promised call so it rejects AbortError without hanging.
            if let Some((key, order)) = seq.rsplit_once(':') {
                self.data.sequence_advanced(key, order);
            }
        }
        Ok(())
    }

    /// Notify the data source that host-ordered sequence `key` advanced to `order`
    /// (LLP 1133.006 D2), returning whether an awaiting call was superseded.
    pub fn sequence_advanced(&mut self, key: &str, order: &str) -> bool {
        self.data.sequence_advanced(key, order)
    }

    /// Refresh the watchers of `topics`, announced together, in one commit,
    /// and empty them.
    fn changed_together(
        &mut self,
        topics: &mut Vec<String>,
        receipts: &mut Vec<CommitReceipt>,
    ) -> Result<(), RunnerError> {
        if topics.is_empty() {
            return Ok(());
        }
        let changed = self.changed(ResourceChange::Topics(topics));
        topics.clear();
        receipts.extend(changed?);
        Ok(())
    }

    /// Refresh a topic's watchers or a source's readers in one commit.
    /// A string announces a topic (LLP 1016.002 D4).
    ///
    /// @ref LLP 1016.002 D4 — a resource with a request in flight is not
    /// asked now: forgetting that request would drop its reply, and a topic
    /// that changes faster than the source answers would starve the
    /// resource. The request is marked instead; its reply lands as any
    /// reply does, and that commit asks the resource again, forced, once
    /// however many announcements came meanwhile.
    pub fn changed<'a>(
        &mut self,
        change: impl Into<ResourceChange<'a>>,
    ) -> Result<Option<CommitReceipt>, RunnerError> {
        let change = change.into();
        let answered = matches!(
            change,
            ResourceChange::Source(source) if self.faults.has_source_answer(source)
        );
        let mut which = Vec::new();
        let mut waiting = Vec::new();
        for i in 0..self.resources.len() {
            if self.member(i).is_some_and(|m| m.gone) {
                continue;
            }
            let watching = &self.resources[i].watching;
            let (name, reads) = match change {
                ResourceChange::Topic(topic) => (topic, watching.iter().any(|t| t == topic)),
                ResourceChange::Topics(topics) => {
                    match watching.iter().find(|t| topics.contains(t)) {
                        Some(topic) => (topic.as_str(), true),
                        None => ("", false),
                    }
                }
                ResourceChange::Source(source) => {
                    (source, self.plan.str(self.resource_row(i).source) == source)
                }
            };
            // An upload is asked once for its arguments (LLP 1016.000 D10).
            if !reads || self.upload_stands(i) {
                continue;
            }
            // A stream keeps no reply to wait for, a refused request never ran,
            // a superseded ask will be dropped, and a scripted source answer
            // supersedes any pending ask now. A kept result waits for release
            // so a watched topic re-asks it after publication rather than
            // discarding the kept reply.
            let mut in_flight = false;
            let mut log = None;
            if !answered {
                let announced = &self.announced;
                self.pending.for_target_mut(Target::Resource(i), |p| {
                    if p.stream.is_none()
                        && !p.refused
                        && p.refusal.is_none()
                        && !announced.is_superseded(p.ticket)
                    {
                        debug_assert!(!p.upload);
                        in_flight = true;
                        p.ask_again.untraced = true;
                        if !p.ask_again.refresh {
                            p.ask_again.refresh = true;
                            log.get_or_insert(p.ticket);
                        }
                    }
                });
            }
            if let Some(ticket) = log {
                let name = name.to_owned();
                let resource = self.target_name(Target::Resource(i));
                self.log(super::lines::waits_for(&name, ticket, &resource));
            }
            if in_flight {
                self.mark_member_dirty(i);
            }
            if !in_flight {
                which.push(i);
            } else if self.member(i).is_some_and(|m| !m.gone)
                && !self.refresh_next.contains(&i)
                && !self.resources[i].state.as_ref().is_some_and(|s| s.asleep)
            {
                debug_assert!(!self.is_family(i));
                waiting.push(i);
            }
        }
        if which.is_empty() {
            return Ok(None);
        }
        // A refusal of a scripted answer's commit fails its readers and lets
        // go the asks it superseded (`Runner::commit_asks`): no reply can end
        // them, so they would otherwise stay pending.
        let owed: Vec<usize> = if answered {
            let settled = self.settled.as_ref();
            which
                .iter()
                .copied()
                .filter(|&i| {
                    !self.is_family(i)
                        && !self.settles_to_nothing(i)
                        && !self.member(i).is_some_and(|m| m.gone)
                        && !self.resources[i].state.as_ref().is_some_and(|s| s.asleep)
                        && !self.will_keep_resource(
                            i,
                            settled.and_then(|s| s.resource_args(i)).unwrap_or(&[]),
                        )
                })
                .collect()
        } else {
            Vec::new()
        };
        // Each reader asks again under its own last ask's origin (LLP 1133.002 D12).
        self.reasking(|r| {
            r.commit_asks(which, "changed", None, &waiting, &owed)
                .map(Some)
        })
    }

    pub(super) fn time_answer(&self, i: usize) -> Result<Value, DataError> {
        let row = self.resource_row(i);
        if row.args.len > 0 {
            return Err(DataError::BadArguments(format!(
                "{SOURCE} takes no arguments"
            )));
        }
        let ty = self.plan.type_(row.ty);
        if ty.kind != TypeKind::Record {
            return Err(DataError::Unavailable(format!(
                "{SOURCE} answers a record; this one is declared `{}`",
                self.plan.str(ty.name)
            )));
        }
        let mut fields = Vec::with_capacity(ty.fields.len as usize);
        for f in ty.fields.iter() {
            let name = self.plan.str(self.plan.field(f).name);
            match self
                .time
                .field(name)
                .or_else(|| self.place.field(name))
                .or_else(|| (name == "resolvedLocale").then(|| Value::str(self.resolved_locale())))
            {
                Some(v) => fields.push(v),
                None => {
                    return Err(DataError::Unavailable(format!(
                        "{SOURCE} has no field `{name}`"
                    )))
                }
            }
        }
        Ok(Value::record(fields))
    }
}

#[cfg(test)]
mod refusal_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use exact_kernel::Kernel;
    use std::sync::Arc;

    #[test]
    fn the_announcement_bound_drops_only_the_oldest_emitted_events() {
        let plan = contract::compile("component App\n  view\n    text \"fixture\"\n").unwrap();
        let mut runner =
            Runner::boot(plan, (), Kernel::with_monospace(), Default::default(), "/").unwrap();
        runner.listen(Arc::new(|| {}));
        let native = runner.native_slot();
        let emitted = super::super::modules::EMITTED;
        runner.announced.push_native("fixture.state");
        native.changed("fixture.state");
        let changed = Changed::live(runner.announced.listener.as_ref().unwrap());
        let event_like_topic = format!("{emitted}topic");
        changed.topic(&event_like_topic);
        runner.announce_source("fixture");
        for seq in 0..258 {
            native.changed(&format!(
                r#"{emitted}{{"extension":"fixture","event":"button{seq}","args":[],"seq":{seq}}}"#
            ));
        }

        {
            let queue = &runner.announced.queue.lock().unwrap().items;
            assert_eq!(queue.len(), 259, "256 events plus the other announcements");
            assert!(
                matches!(&queue[0], Announced::Native(topic, None) if topic == "fixture.state")
            );
            assert!(matches!(&queue[1], Announced::Topic(topic) if topic == &event_like_topic));
        }
        assert_eq!(runner.announced.take_source().as_deref(), Some("fixture"));
        assert!(runner.apply_announced().1.is_none());
        let heard: Vec<_> = runner
            .journal()
            .filter_map(|line| line.split_once("fixture.button"))
            .map(|(_, event)| event.strip_suffix(": no handler hears it").unwrap())
            .collect();
        let expected: Vec<_> = (2..258).map(|seq| seq.to_string()).collect();
        assert_eq!(heard, expected);
        assert!(!runner.has_announced());
        assert!(runner.apply_announced().1.is_none());
        let drops: Vec<_> = runner
            .journal()
            .filter_map(|line| line.split_once("module announcements: dropped "))
            .map(|(_, dropped)| dropped)
            .collect();
        assert_eq!(drops, ["2 emitted events"]);
    }

    #[test]
    fn control_words_coalesce_only_with_immediately_preceding_entry() {
        let state_on = format!(
            r#"{}{{"extension":"cam","state":{{"active":true}}}}"#,
            super::super::modules::STATED
        );
        let state_off = format!(
            r#"{}{{"extension":"cam","state":{{"active":false}}}}"#,
            super::super::modules::STATED
        );

        // Back-to-back duplicates coalesce, while `on -> off -> on` preserves all three.
        let mut batch = AnnouncementBatch::default();
        batch.push_native(&state_on, None);
        batch.push_native(&state_on, None);
        batch.push_native(&state_off, None);
        batch.push_native(&state_off, None);
        batch.push_native(&state_on, None);
        assert_eq!(batch.items.len(), 3);

        // A trailing `Owed` marker does not prevent coalescing an adjacent repeat,
        // nor hide an intervening change before a repeated word.
        let queue = AnnouncedQueue::default();
        queue.put_back(vec![Announced::Word(state_on.clone(), None)]);
        queue.push_native(&state_on);
        assert_eq!(queue.queue.lock().unwrap().items.len(), 2); // [Word(on), Owed]
        queue.push_native(&state_off);
        queue.push_native(&state_on);
        assert_eq!(queue.queue.lock().unwrap().items.len(), 4); // [Word(on), Owed, Native(off), Native(on)]

        // End-to-end through Runner::apply_announced with linked modules:
        // `on -> on -> off -> on` leaves `active: true`.
        let mut b = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let mut noop = exact_plan::asm::Asm::new();
        noop.simple(exact_plan::Opcode::Unit)
            .simple(exact_plan::Opcode::Return);
        let noop_code = b.code(noop);
        let tick = b.action("tick", &[], &[], noop_code);
        b.module_event(("cam", "@fixture/cam"), "tick", tick, "emitted", 8, 0);
        b.node(
            exact_kernel::NodeType::View as u8,
            None,
            None,
            0,
            &[],
            &[],
            None,
        );
        let mut runner = Runner::boot(
            b.finish().unwrap(),
            (),
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        runner.listen(Arc::new(|| {}));
        let native = runner.native_slot();
        native.changed(&state_on);
        native.changed(&state_on);
        native.changed(&state_off);
        native.changed(&state_on);
        assert!(runner.apply_announced().1.is_none());
        let disclosed = runner.disclosed_json("cam").expect("disclosed state");
        assert_eq!(disclosed["active"], serde_json::json!(true));
    }
}

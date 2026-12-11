//! The data seam both sides share: a source that answers any call with a
//! value of the declared shape, a pure function of (seed, source, arguments),
//! and keeps a transcript. The Lean side is handed the transcript as its
//! `Contract.Oracle`, so a call the semantics makes that the runner did not
//! is a divergence, not a guess.

use crate::observe::value as canonical;
use crate::rng::Rng;
use exact_plan::{Plan, TypeKind, TypesId, Value};
use exact_runner::{DataError, DataSource};
use std::cell::RefCell;
use std::rc::Rc;

/// One call the runner made, and its answer.
#[derive(Debug, Clone)]
pub struct Call {
    /// The source.
    pub source: String,
    /// How many scripted changes this source had received when it answered.
    pub revision: usize,
    /// The arguments, with their declared types.
    pub args: Vec<(TypesId, Value)>,
    /// The answer, with its declared type.
    pub answer: (TypesId, Value),
}

/// One step's commands: each one's name and its arguments' types as JSON.
type StepCommandTypes = Vec<(String, Vec<String>)>;

/// The data source.
pub struct Oracle {
    seed: u64,
    /// source → (parameter types, result type), from the plan's `sources`.
    signatures: Vec<(String, Vec<TypesId>, TypesId)>,
    plan: Plan,
    /// Every distinct call, in the order first made; shared by every
    /// handle, so it survives a boot that consumes the source and fails.
    pub transcript: Rc<RefCell<Vec<Call>>>,
    /// By resource, what each whose source the runner answers itself held
    /// at boot.
    pub facts: Rc<RefCell<Vec<(String, TypesId, Value)>>>,
    /// The device's store at launch (LLP 1116 D5): a persisted state's kept
    /// value, by the state's name. Empty, a fresh install's, unless
    /// [`Oracle::with_store`].
    pub stored: Rc<Vec<(String, TypesId, Value)>>,
    /// The host builds every tab panel from boot on ([`Case::prerendered`]).
    ///
    /// [`Case::prerendered`]: crate::script::Case::prerendered
    pub prerendered: bool,
    /// Boot the runner as [`exact_runner::page::Platform::Web`] so `go` uses
    /// web link semantics (`exact_route::follow`, LLP 1115.000 D4.3).
    pub web_host: bool,
    /// The fixed date and zone supplied before boot.
    pub launch: exact_runner::time::Launch,
    /// The location the host launches the app at.
    pub location: String,
    /// The app's grant lines, which admit a native module's calls; none
    /// unless a test sets them.
    pub grants: String,
    /// Commands taken from the runner while a key was routed, kept for the
    /// observation to print (`crate::observe::apply`).
    pub(crate) commands: Vec<exact_runner::Command>,
    /// Per-step `(command_name, arg_type_json)` skeletons observed by the runner,
    /// so `js/drive.mjs` formats erased JS records/options/units as `observe.rs` does.
    pub(crate) command_types: Rc<RefCell<Vec<StepCommandTypes>>>,
    /// Per-step `(effect_name, arg_type_json)` skeletons observed by the runner for
    /// declared module effects, for the same reason as [`Self::command_types`].
    pub(crate) effect_types: Rc<RefCell<Vec<StepCommandTypes>>>,
    /// What a test's `answer source` lines set, by source: the answer to
    /// every call of it, a record's unnamed fields the seed's.
    answers: Rc<RefCell<Vec<SourceAnswer>>>,
    /// Lazy web-builder context for effective grants and package bindings.
    pub(crate) web: Option<std::sync::Arc<crate::launch::WebApp>>,
    /// Unanswered sources in first-call order, plus any web binding or grant error.
    unanswered: Rc<RefCell<(Vec<String>, Option<String>)>>,
}

struct SourceAnswer {
    source: String,
    revision: usize,
    value: serde_json::Value,
}

impl Oracle {
    /// A source for `plan`'s signatures, answering from `seed`.
    pub fn new(plan: &Plan, seed: u64) -> Self {
        let signatures = plan
            .sources
            .iter()
            .map(|s| {
                (
                    plan.str(s.name).to_string(),
                    s.params.iter().map(|p| plan.source_param(p).ty).collect(),
                    s.ty,
                )
            })
            .collect();
        Self {
            seed,
            signatures,
            plan: plan.clone(),
            transcript: Rc::default(),
            facts: Rc::default(),
            stored: Rc::default(),
            prerendered: false,
            web_host: false,
            launch: Default::default(),
            location: "/".to_string(),
            grants: String::new(),
            answers: Rc::default(),
            web: None,
            unanswered: Rc::default(),
            commands: Vec::new(),
            command_types: Rc::default(),
            effect_types: Rc::default(),
        }
    }

    /// The source a case runs against: the empty store an authored test
    /// starts from, or the device store [`Oracle::with_store`] fills.
    pub fn for_case(plan: &Plan, case: &crate::script::Case) -> Self {
        let mut oracle = Oracle::new(
            plan,
            case.seed.unwrap_or_else(|| crate::seed_of(&case.name)),
        );
        oracle.prerendered = case.prerendered;
        oracle.web_host = case.web_host;
        oracle.launch = case.launch.clone();
        for (source, json) in &case.answers {
            // `crate::script::test_case` refused an answer that does not fit.
            let _ = oracle.set_answer(source, json, false);
        }
        oracle.location = case.location.clone();
        if case.stored {
            oracle.with_store()
        } else {
            oracle
        }
    }

    /// This source with a device store at launch: for each persisted state,
    /// a pure function of the seed and its name, nothing kept, a value of
    /// its type, or one of another (LLP 1116 D5).
    pub fn with_store(mut self) -> Self {
        let mut stored = Vec::new();
        for row in self.plan.slots.iter().filter(|s| s.is_persisted()) {
            let name = self.plan.str(row.name).to_string();
            let mut rng = Rng::new(hash(self.seed, &format!("stored {name}")));
            let v = match rng.below(3) {
                0 => continue,
                1 => generate(&self.plan, row.ty, &mut rng, 0),
                _ => mismatch(&self.plan, row.ty),
            };
            stored.push((name, row.ty, v));
        }
        self.stored = Rc::new(stored);
        self
    }

    /// The device store as the host hands it to the runner: each value as
    /// the runner's persisted text, under its runner-owned name.
    pub fn snapshot(&self) -> Vec<(String, Vec<u8>)> {
        self.stored
            .iter()
            .map(|(name, _, v)| {
                let mut text = String::new();
                exact_runner::runner::persist::encode(v, &mut text);
                let row = self
                    .plan
                    .slots
                    .iter()
                    .find(|row| self.plan.str(row.name) == name)
                    .expect("persisted slot");
                let prefix = if row.persist == exact_plan::PersistScope::Window {
                    exact_runner::Store::WINDOW_STATE
                } else {
                    exact_runner::Store::STATE
                };
                (format!("{prefix}{name}"), text.into_bytes())
            })
            .collect()
    }

    /// Another handle on the same transcript and facts.
    pub fn handle(&self) -> Self {
        Self {
            seed: self.seed,
            signatures: self.signatures.clone(),
            plan: self.plan.clone(),
            transcript: self.transcript.clone(),
            facts: self.facts.clone(),
            stored: self.stored.clone(),
            prerendered: self.prerendered,
            web_host: self.web_host,
            launch: self.launch.clone(),
            location: self.location.clone(),
            grants: self.grants.clone(),
            answers: self.answers.clone(),
            web: self.web.clone(),
            unanswered: self.unanswered.clone(),
            commands: Vec::new(),
            command_types: self.command_types.clone(),
            effect_types: self.effect_types.clone(),
        }
    }

    /// Deliver a change after launch. Earlier calls stay in the transcript for
    /// the other implementations to replay against the same answers.
    pub fn answer(&self, source: &str, json: &str) -> Result<(), String> {
        self.set_answer(source, json, true)
    }

    fn set_answer(&self, source: &str, json: &str, changed: bool) -> Result<(), String> {
        let json = parse_answer(&self.plan, source, json)?;
        let mut answers = self.answers.borrow_mut();
        if let Some(answer) = answers.iter_mut().find(|a| a.source == source) {
            merge_answer(&mut answer.value, json);
            answer.revision += usize::from(changed);
        } else {
            answers.push(SourceAnswer {
                source: source.to_string(),
                revision: usize::from(changed),
                value: json,
            });
        }
        Ok(())
    }

    /// Whether the test currently supplies this source, including a source normally
    /// answered by the runner or an imported module.
    pub fn scripted(&self, source: &str) -> bool {
        self.answers.borrow().iter().any(|a| a.source == source)
    }

    /// Whether a test installed an answer, or ran without asking the seeded
    /// oracle or a source verify leaves unanswered.
    pub(crate) fn test_owns_data(&self) -> bool {
        !self.answers.borrow().is_empty()
            || (self.transcript.borrow().is_empty() && self.unanswered.borrow().0.is_empty())
    }

    /// Why a test does not own its data, for `verify`'s `NOTE` line; `None`
    /// when [`Self::test_owns_data`] is true.
    pub(crate) fn note_reason(&self) -> Option<String> {
        if self.test_owns_data() {
            return None;
        }
        let oracle = !self.transcript.borrow().is_empty();
        let list = &self.unanswered.borrow().0;
        debug_assert!(oracle || !list.is_empty());
        let missing = match list.as_slice() {
            [] => return Some("with the oracle's data".into()),
            [one] => {
                format!("unanswered source {one} (answer source {one} with {{…}} supplies it)")
            }
            many => format!(
                "unanswered sources {} (answer source <name> with {{…}} supplies each)",
                many.join(", ")
            ),
        };
        Some(if oracle {
            format!("with the oracle's data and {missing}")
        } else {
            missing
        })
    }

    /// A binding or grant error that decided ownership: only when nothing else
    /// already settled ownership (no `answer source`, oracle or unanswered call).
    pub(crate) fn ownership_error(&self) -> Option<String> {
        (self.answers.borrow().is_empty() && self.test_owns_data())
            .then(|| self.unanswered.borrow().1.clone())
            .flatten()
    }

    /// Query web implementation binding (`Some((ext, pkg))`) or effective grants (`None`).
    pub fn web_query(&mut self, ext_pkg: Option<(&str, &str)>) -> Result<Option<String>, String> {
        if !self.answers.borrow().is_empty() {
            return Ok(None);
        }
        let Some(web) = self.web.as_deref() else {
            return Ok(Some(String::new()));
        };
        web.query(ext_pkg)
            .map(|v| (ext_pkg.is_none() || !v.is_empty()).then_some(v))
    }

    /// Keep ordinary data calls on the app's data seam. A scripted platform source
    /// uses the same typed oracle before the runner asks its normal owner,
    /// decoded for the calling reader's type (`ty`, LLP 1126.005 D4).
    pub fn platform_answer(
        &mut self,
        source: &str,
        args: &[Value],
        ty: TypesId,
    ) -> Option<Result<Value, DataError>> {
        (self.scripted(source) && platform_source(&self.plan, source))
            .then(|| self.query_as(source, args, ty))
    }

    /// Record an unanswered source (in first-call order) or a deciding web error.
    pub fn note_unanswered(&mut self, outcome: Result<&str, String>) {
        let mut state = self.unanswered.borrow_mut();
        let Ok(source) = outcome else {
            state.1.get_or_insert(outcome.unwrap_err());
            return;
        };
        debug_assert!(
            self.plan.module_named(source).is_some() || self.plan.fetch_named(source).is_some()
        );
        debug_assert!(!self.scripted(source));
        if !state.0.iter().any(|s| s == source) {
            state.0.push(source.to_string());
            debug_assert!(state.0.len() <= self.plan.modules.len() + self.plan.fetches.len());
        }
    }

    /// Sources whose boot answers bypassed the oracle and became host facts.
    pub fn host_sources(&self) -> Vec<&str> {
        let facts = self.facts.borrow();
        self.plan
            .resources
            .iter()
            .filter(|r| {
                facts
                    .iter()
                    .any(|(name, _, _)| name == self.plan.str(r.name))
            })
            .map(|r| self.plan.str(r.source))
            .collect()
    }

    /// The calls one version of a source answered. At boot every source uses version zero.
    pub fn calls_text(&self, source: Option<&str>, revision: usize) -> String {
        let mut out = String::new();
        for c in self
            .transcript
            .borrow()
            .iter()
            .filter(|c| c.revision == revision && source.is_none_or(|name| c.source == name))
        {
            out.push_str("answer ");
            out.push_str(&crate::observe::quote(&c.source));
            out.push_str(&format!(" {}", c.args.len()));
            for (t, v) in &c.args {
                out.push(' ');
                out.push_str(&text_value(&self.plan, *t, v));
            }
            out.push(' ');
            out.push_str(&text_value(&self.plan, c.answer.0, &c.answer.1));
            out.push('\n');
        }
        out
    }

    /// The transcript in `Contract.OracleText`'s format.
    pub fn text(&self) -> String {
        let mut out = String::new();
        if self.prerendered {
            out.push_str("every-tab\n");
        }
        // The launch location, only where it is not the root, so a case
        // launched at `/` reads as it did before.
        if self.location != "/" {
            out.push_str("location ");
            out.push_str(&crate::observe::quote(&self.location));
            out.push('\n');
        }
        out.push_str(&self.calls_text(None, 0));
        // The native modules' names, which the runner answers from the
        // module's substitute and never asks of this source.
        for m in &self.plan.modules {
            out.push_str("module ");
            out.push_str(&crate::observe::quote(
                self.plan.str(self.plan.sources[m.source.0 as usize].name),
            ));
            out.push('\n');
        }
        // The sources the program declares, whose request the runner makes
        // itself (LLP 1162.001).
        for f in &self.plan.fetches {
            out.push_str("fetch ");
            out.push_str(&crate::observe::quote(
                self.plan.str(self.plan.sources[f.source.0 as usize].name),
            ));
            out.push('\n');
        }
        for (name, t, v) in self.facts.borrow().iter() {
            out.push_str("fact ");
            out.push_str(&crate::observe::quote(name));
            out.push(' ');
            out.push_str(&text_value(&self.plan, *t, v));
            out.push('\n');
        }
        for (name, t, v) in self.stored.iter() {
            out.push_str("stored ");
            out.push_str(&crate::observe::quote(name));
            out.push(' ');
            out.push_str(&text_value(&self.plan, *t, v));
            out.push('\n');
        }
        out
    }
}

/// A later record line replaces the fields it names, including nested fields.
fn merge_answer(answer: &mut serde_json::Value, update: serde_json::Value) {
    match (answer, update) {
        (serde_json::Value::Object(fields), serde_json::Value::Object(named)) => {
            for (key, value) in named {
                merge_answer(fields.entry(key).or_insert(serde_json::Value::Null), value);
            }
        }
        (answer, value) => *answer = value,
    }
}

/// A source whose normal answer bypasses the app's data seam.
pub fn platform_source(plan: &Plan, source: &str) -> bool {
    exact_plan::runner_owned_source(source)
        || plan.module_named(source).is_some()
        || plan.fetch_named(source).is_some()
}

/// A value of another kind than persisted type `ty`'s scalar, whose text
/// the runner's decoder refuses for `ty` as the semantics' `conforms` does:
/// never a string a number decodes from (`"NaN"`, `"Infinity"`).
fn mismatch(plan: &Plan, ty: TypesId) -> Value {
    let row = plan.type_(ty);
    let scalar = match row.kind {
        TypeKind::Option | TypeKind::List => row.elem.map_or(row.kind, |e| plan.type_(e).kind),
        k => k,
    };
    match scalar {
        TypeKind::String => Value::Number(7.0),
        _ => Value::str("x"),
    }
}

fn hash(seed: u64, text: &str) -> u64 {
    // FNV-1a over the text, then mixed with the seed.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325 ^ seed.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Numbers a source answers with: the edges of the double format and of
/// JavaScript's printing, mixed with ordinary ones.
const NUMBERS: &[f64] = &[
    0.0,
    -0.0,
    1.0,
    -1.0,
    2.0,
    3.0,
    7.0,
    10.0,
    42.0,
    100.0,
    0.1,
    0.5,
    1.5,
    -2.5,
    1e21,
    1e-7,
    123.456,
    9007199254740993.0,
    1e300,
    5e-324,
];

const STRINGS: &[&str] = &[
    "", "a", "b", "ab", "Hello", " padded ", "x y", "ü", "日本", "😀", "a,b", "\"q\"", "0", "-",
];

/// The list items and `some` payloads one drawn value may hold. A record is
/// no depth, so a type with several lists at each of four levels would
/// otherwise draw millions of values before any exploration starts.
const ITEMS: usize = 4096;

/// A value of `ty`, of at most [`ITEMS`] list items and `some` payloads.
/// `depth` counts the lists and options around it; inside four of them a
/// list is empty and an option none. A record's fields are at its own depth:
/// counted, a list three records deep would always be empty. Every value is
/// finite because the checker refuses a shape that contains itself, through
/// a list or an option too (`type-shape-recursive`).
fn generate(plan: &Plan, ty: TypesId, rng: &mut Rng, depth: u32) -> Value {
    draw(plan, ty, rng, depth, &mut { ITEMS })
}

/// [`generate`], with `left` the items the value may still hold: once they
/// are spent every list is empty and every option none.
fn draw(plan: &Plan, ty: TypesId, rng: &mut Rng, depth: u32, left: &mut usize) -> Value {
    let row = plan.type_(ty);
    match row.kind {
        TypeKind::Number => {
            if rng.chance(1, 2) {
                Value::Number(rng.below(20) as f64)
            } else {
                Value::Number(*rng.pick(NUMBERS))
            }
        }
        TypeKind::Bool => Value::Bool(rng.chance(1, 2)),
        TypeKind::String if !row.fields.is_empty() => {
            let members: Vec<_> = row
                .fields
                .iter()
                .map(|f| plan.str(plan.field(f).name))
                .collect();
            Value::str(rng.pick(&members))
        }
        TypeKind::String => Value::str(rng.pick(STRINGS)),
        TypeKind::Unit => Value::Unit,
        TypeKind::Option => match row.elem {
            Some(e) if depth < 4 && *left > 0 && rng.chance(2, 3) => {
                *left -= 1;
                Value::some(draw(plan, e, rng, depth + 1, left))
            }
            _ => Value::Option(None),
        },
        TypeKind::List => {
            let n = if depth < 4 && *left > 0 {
                (rng.below(5) as usize).min(*left)
            } else {
                0
            };
            let items = match row.elem {
                Some(e) => {
                    *left -= n;
                    (0..n)
                        .map(|_| draw(plan, e, rng, depth + 1, left))
                        .collect()
                }
                None => Vec::new(),
            };
            Value::list(items)
        }
        TypeKind::Record => Value::record(
            row.fields
                .iter()
                .map(|f| draw(plan, plan.field(f).ty, rng, depth, left))
                .collect(),
        ),
    }
}

impl DataSource for Oracle {
    fn grants(&self) -> &str {
        &self.grants
    }

    fn query(&mut self, source: &str, args: &[Value]) -> Result<Value, DataError> {
        let Some((_, _, result)) = self.signatures.iter().find(|(n, _, _)| n == source) else {
            return Err(DataError::UnknownSource(source.into()));
        };
        let result = *result;
        self.query_as(source, args, result)
    }
}

impl Oracle {
    fn query_as(
        &mut self,
        source: &str,
        args: &[Value],
        result: TypesId,
    ) -> Result<Value, DataError> {
        let Some((_, params, _)) = self.signatures.iter().find(|(n, _, _)| n == source) else {
            return Err(DataError::UnknownSource(source.into()));
        };
        let params = params.clone();
        let answers = self.answers.borrow();
        let scripted = answers.iter().find(|a| a.source == source);
        let revision = scripted.map_or(0, |a| a.revision);
        if let Some(c) = self.transcript.borrow().iter().find(|c| {
            c.revision == revision
                && c.source == source
                && c.answer.0 == result
                && c.args.len() == args.len()
                && c.args
                    .iter()
                    .zip(args)
                    .all(|((_, a), b)| canonical(a) == canonical(b))
        }) {
            return Ok(c.answer.1.clone());
        }
        let key: Vec<String> = args.iter().map(canonical).collect();
        let mut rng = Rng::new(hash(self.seed, &format!("{source}({})", key.join(","))));
        let mut answer = generate(&self.plan, result, &mut rng, 0);
        if let Some(scripted) = scripted {
            answer = over(&self.plan, result, &scripted.value, Some(&answer), &mut rng)
                .map_err(|e| DataError::Interface(format!("answer source {source}: {e}")))?;
        }
        self.transcript.borrow_mut().push(Call {
            revision,
            source: source.to_string(),
            args: params.iter().copied().zip(args.iter().cloned()).collect(),
            answer: (result, answer.clone()),
        });
        Ok(answer)
    }
}

/// Whether `json` is an answer `source` can give: a test's `answer source`
/// line, checked against the app before any script runs.
pub fn check_answer(plan: &Plan, source: &str, json: &str) -> Result<(), String> {
    parse_answer(plan, source, json).map(drop)
}

fn parse_answer(plan: &Plan, source: &str, json: &str) -> Result<serde_json::Value, String> {
    let Some(row) = plan.sources.iter().find(|s| plan.str(s.name) == source) else {
        return Err(format!("the app has no source `{source}`"));
    };
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    if let Some(module) = plan.module_named(source) {
        if let Ok(sub) = serde_json::from_str::<serde_json::Value>(plan.str(module.substitute)) {
            if let Some(readers) = exact_runner::runner::source_answer_readers(plan, module, &sub) {
                let mut saw_reader = false;
                for (name, answer_ty) in readers {
                    saw_reader = true;
                    over(plan, answer_ty, &value, None, &mut Rng::new(0)).map_err(|why| {
                        let name = name.split('#').next().unwrap();
                        format!("{why}, as `{name}` reads it")
                    })?;
                }
                if saw_reader {
                    return Ok(value);
                }
            }
        }
    }
    over(plan, row.ty, &value, None, &mut Rng::new(0))?;
    Ok(value)
}

/// `json` as a value of type `ty`. What it leaves out of a record is
/// `base`'s, else generated: a test names only the fields it is about.
fn over(
    plan: &Plan,
    ty: TypesId,
    json: &serde_json::Value,
    base: Option<&Value>,
    rng: &mut Rng,
) -> Result<Value, String> {
    use serde_json::Value as J;
    let row = plan.type_(ty);
    let value = match (row.kind, json) {
        (TypeKind::Number, J::Number(n)) => Value::Number(n.as_f64().unwrap_or(f64::NAN)),
        (TypeKind::Bool, J::Bool(b)) => Value::Bool(*b),
        (TypeKind::String, J::String(s)) => Value::str(s),
        (TypeKind::Unit, J::Null) => Value::Unit,
        (TypeKind::Option, J::Null) => Value::Option(None),
        (TypeKind::Option, json) => {
            let elem = row.elem.ok_or("an option of nothing")?;
            let inner = match base {
                Some(Value::Option(Some(v))) => Some(v.as_ref()),
                _ => None,
            };
            Value::some(over(plan, elem, json, inner, rng)?)
        }
        (TypeKind::List, J::Array(items)) => {
            let elem = row.elem.ok_or("a list of nothing")?;
            let kept = |i: usize| match base {
                Some(Value::List(xs)) => xs.get(i),
                _ => None,
            };
            Value::list(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| over(plan, elem, item, kept(i), rng))
                    .collect::<Result<Vec<_>, _>>()?,
            )
        }
        (TypeKind::Record, J::Object(fields)) => {
            let names: Vec<&str> = row
                .fields
                .iter()
                .map(|f| plan.str(plan.field(f).name))
                .collect();
            if let Some(unknown) = fields.keys().find(|k| !names.contains(&k.as_str())) {
                return Err(format!("`{}` has no field `{unknown}`", plan.str(row.name)));
            }
            let kept = |i: usize| match base {
                Some(Value::Record(xs)) => xs.get(i),
                _ => None,
            };
            Value::record(
                row.fields
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let field = plan.field(f);
                        match fields.get(plan.str(field.name)) {
                            Some(json) => over(plan, field.ty, json, kept(i), rng)
                                .map_err(|e| format!("{}: {e}", plan.str(field.name))),
                            None => Ok(kept(i)
                                .cloned()
                                .unwrap_or_else(|| generate(plan, field.ty, rng, 0))),
                        }
                    })
                    .collect::<Result<Vec<_>, _>>()?,
            )
        }
        (_, json) => return Err(format!("{json} is not a {}", describe(plan, ty))),
    };
    if !value.conforms(plan, ty) {
        return Err(format!("{json} is not a {}", describe(plan, ty)));
    }
    Ok(value)
}

/// A type as an answer's error names it.
fn describe(plan: &Plan, ty: TypesId) -> String {
    let row = plan.type_(ty);
    match row.kind {
        TypeKind::String if !row.fields.is_empty() => {
            let members: Vec<String> = row
                .fields
                .iter()
                .map(|f| format!("{:?}", plan.str(plan.field(f).name)))
                .collect();
            format!("member of {}", members.join(", "))
        }
        TypeKind::Record => format!("`{}` record", plan.str(row.name)),
        kind => format!("{kind:?}").to_lowercase(),
    }
}

/// A value in `Contract.OracleText`'s format, its records named by `ty`.
pub fn text_value(plan: &Plan, ty: TypesId, v: &Value) -> String {
    let row = plan.type_(ty);
    let elem = |t: Option<TypesId>| t.unwrap_or(ty);
    match v {
        Value::Number(n) => format!("n{:016x}", n.to_bits()),
        Value::Bool(b) => (if *b { "t" } else { "f" }).into(),
        v if v.is_str() => crate::observe::quote(v.as_str().unwrap_or_default()),
        Value::Unit => "u".into(),
        Value::Option(None) => "none".into(),
        Value::Option(Some(inner)) => format!("some({})", text_value(plan, elem(row.elem), inner)),
        Value::List(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|i| text_value(plan, elem(row.elem), i))
                .collect();
            format!("[{}]", parts.join(","))
        }
        Value::Record(fields) => {
            let parts: Vec<String> = fields
                .iter()
                .zip(row.fields.iter())
                .map(|(f, id)| text_value(plan, plan.field(id).ty, f))
                .collect();
            format!(
                "R{}{{{}}}",
                crate::observe::quote(plan.str(row.name)),
                parts.join(",")
            )
        }
        _ => "u".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_strings_respect_enum_members_in_resource_records() {
        let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
        let member = b.string_enum(&["photo".into(), "video".into()]);
        let list = b.list(member);
        let record = b.record("Assets", &[("assets", list)]);
        let plan = b.plan();
        for seed in 0..64 {
            let v = generate(plan, record, &mut Rng::new(seed), 0);
            assert!(v.conforms(plan, record), "{v:?}");
        }
    }

    #[test]
    fn some_seed_draws_an_item_of_a_list_three_records_deep() {
        let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
        let string = b.primitive(TypeKind::String);
        let entry = b.record("Entry", &[("text", string)]);
        let entries = b.list(entry);
        let part = b.record("Part", &[("entries", entries)]);
        let parts = b.list(part);
        let section = b.record("Section", &[("parts", parts)]);
        let sections = b.list(section);
        let page = b.record("Page", &[("sections", sections)]);
        let plan = b.plan();
        let mut drew_an_entry = false;
        for seed in 0..64 {
            let v = generate(plan, page, &mut Rng::new(seed), 0);
            assert!(v.conforms(plan, page), "{v:?}");
            drew_an_entry |= text_value(plan, page, &v).contains("Entry");
        }
        assert!(drew_an_entry);
    }

    /// The list items and `some` payloads in `v`.
    fn items(v: &Value) -> usize {
        match v {
            Value::List(xs) => xs.len() + xs.iter().map(items).sum::<usize>(),
            Value::Record(xs) => xs.iter().map(items).sum(),
            Value::Option(Some(v)) => 1 + items(v),
            _ => 0,
        }
    }

    /// Four records of sixteen lists each, the innermost of a record of
    /// thirty-two booleans: a type the compiler admits. Uncounted, three of
    /// the levels alone drew about a million values.
    #[test]
    fn a_wide_answer_holds_no_more_than_its_items() {
        let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
        let boolean = b.primitive(TypeKind::Bool);
        let names: Vec<String> = (0..32).map(|i| format!("f{i}")).collect();
        let flags: Vec<(&str, TypesId)> = names.iter().map(|n| (n.as_str(), boolean)).collect();
        let mut page = b.record("Flags", &flags);
        for level in 0..4 {
            let list = b.list(page);
            let lists: Vec<(&str, TypesId)> =
                names[..16].iter().map(|n| (n.as_str(), list)).collect();
            page = b.record(&format!("Wide{level}"), &lists);
        }
        let plan = b.plan();
        for seed in 0..4 {
            let v = generate(plan, page, &mut Rng::new(seed), 0);
            assert!(v.conforms(plan, page));
            // Every seed spends them all here, and draws the same value again.
            assert_eq!(items(&v), ITEMS, "seed {seed}");
            let again = generate(plan, page, &mut Rng::new(seed), 0);
            assert_eq!(text_value(plan, page, &again), text_value(plan, page, &v));
        }
    }

    #[test]
    fn ownership_and_note_reason_cover_unanswered_oracle_mixed_and_one_sided() {
        let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
        let string = b.primitive(TypeKind::String);
        let _app_src = b.source("appSrc", &[], string);
        let pkg_web = b.source("pkgWeb", &[], string);
        b.module(
            pkg_web,
            ("demo", "@demo/feed"),
            "pkgWeb",
            false,
            false,
            "never",
            "",
            r#"{"implementation":true,"implementationTargets":["web"]}"#,
        );
        let pkg_ios = b.source("pkgIos", &[], string);
        b.module(
            pkg_ios,
            ("ios", "@demo/ios"),
            "pkgIos",
            false,
            false,
            "never",
            "",
            r#"{"implementation":true,"implementationTargets":["ios"]}"#,
        );
        let pkg_overridden = b.source("pkgOverridden", &[], string);
        b.module(
            pkg_overridden,
            ("ovr", "@demo/ovr"),
            "pkgOverridden",
            false,
            false,
            "never",
            "",
            r#"{"implementation":true,"implementationTargets":["web","ios"],"implementationOverrides":["web"]}"#,
        );
        let pkg_default = b.source("pkgDefault", &[], string);
        b.module(
            pkg_default,
            ("def", "@demo/def"),
            "pkgDefault",
            false,
            false,
            "never",
            "",
            r#"{"default":"ok"}"#,
        );
        let fetch_src = b.source("fetchSrc", &[], string);
        b.fetch(
            fetch_src,
            "GET",
            "https://example.com/a",
            "https://example.com",
            &[],
            &[],
            "",
            "",
            "",
        );
        let plan = b.plan().clone();

        // Uncalled or runner-answered sources keep ownership; `platform_answer`
        // alone never records unanswered sources before the runner decides.
        let mut o = Oracle::new(&plan, 1);
        let handle = o.handle();
        assert!(o.test_owns_data());
        assert_eq!(o.note_reason(), None);
        assert_eq!(o.ownership_error(), None);
        assert!(o.platform_answer("pkgDefault", &[], string).is_none());
        assert!(o.platform_answer("pkgIos", &[], string).is_none());
        assert!(o.platform_answer("pkgOverridden", &[], string).is_none());
        assert!(o.platform_answer("pkgWeb", &[], string).is_none());
        assert!(o.platform_answer("fetchSrc", &[], string).is_none());
        assert!(o.platform_answer("exactViewport", &[], string).is_none());
        assert!(o.test_owns_data());

        // A recorded error decides ownership only while nothing else settled it.
        o.note_unanswered(Err("binding failed".into()));
        assert_eq!(handle.ownership_error().as_deref(), Some("binding failed"));

        // A web-implemented package source noted by the runner is recorded once and shared,
        // and supersedes any recorded binding/grant error.
        o.note_unanswered(Ok("pkgWeb"));
        o.note_unanswered(Ok("pkgWeb"));
        assert!(!handle.test_owns_data());
        assert_eq!(handle.ownership_error(), None);
        assert_eq!(
            handle.note_reason().as_deref(),
            Some("unanswered source pkgWeb (answer source pkgWeb with {…} supplies it)")
        );

        // A second unanswered source (declared fetch) joins the list in call order.
        o.note_unanswered(Ok("fetchSrc"));
        assert_eq!(
            handle.note_reason().as_deref(),
            Some(
                "unanswered sources pkgWeb, fetchSrc (answer source <name> with {…} supplies each)"
            )
        );

        // Asking the seeded oracle too mentions both.
        assert!(o.query("appSrc", &[]).is_ok());
        assert_eq!(
            handle.note_reason().as_deref(),
            Some("with the oracle's data and unanswered sources pkgWeb, fetchSrc (answer source <name> with {…} supplies each)")
        );

        // One-sidedness: installing any `answer source` gives the test ownership of its data
        // and supersedes any web binding/grant error.
        o.answer("appSrc", "\"fixed\"").unwrap();
        assert!(handle.test_owns_data());
        assert_eq!(handle.note_reason(), None);
        assert_eq!(handle.ownership_error(), None);

        // Seeded oracle alone keeps origin/main's exact wording and supersedes a web error.
        let mut oracle_only = Oracle::new(&plan, 1);
        oracle_only.unanswered.borrow_mut().1 = Some("binding failed".into());
        assert!(oracle_only.query("appSrc", &[]).is_ok());
        assert!(!oracle_only.test_owns_data());
        assert_eq!(oracle_only.ownership_error(), None);
        assert_eq!(
            oracle_only.note_reason().as_deref(),
            Some("with the oracle's data")
        );

        // A scripted package source is answered rather than recorded unanswered.
        let mut scripted = Oracle::new(&plan, 1);
        scripted.set_answer("pkgWeb", "\"hi\"", false).unwrap();
        assert_eq!(
            scripted
                .platform_answer("pkgWeb", &[], string)
                .unwrap()
                .unwrap(),
            Value::str("hi")
        );
        assert!(scripted.test_owns_data());
        assert!(scripted.unanswered.borrow().0.is_empty());
    }

    #[test]
    fn answers_widget_answer_source_checks_and_decodes_each_reader_shape() {
        let mut b = exact_plan::builder::PlanBuilder::new(0, 0);
        let num = b.primitive(TypeKind::Number);
        let string = b.primitive(TypeKind::String);
        let opt_str = b.option(string);
        let progress_item = b.record("ProgressItem", &[("book", opt_str), ("shelf", opt_str)]);
        let library_item = b.record("LibraryItem", &[("book", opt_str)]);
        let progress_list = b.list(progress_item);
        let library_list = b.list(library_item);
        // Distinct field order between the two readers (LLP 1126.005 D4).
        let placed_progress = b.record(
            "PlacedProgress",
            &[("readAt", num), ("placements", progress_list)],
        );
        let placed_library = b.record(
            "PlacedLibrary",
            &[("placements", library_list), ("readAt", num)],
        );
        let src = b.source("placedWidgets", &[string], placed_progress);
        b.module(
            src,
            ("widgets", "@exact/widgets"),
            "placedWidgets",
            false,
            false,
            "never",
            "",
            r#"{"answersWidget":"kind"}"#,
        );
        b.resource(
            "placedProgress",
            "placedWidgets",
            &[],
            placed_progress,
            None,
        );
        b.resource("placedLibrary", "placedWidgets", &[], placed_library, None);
        let plan = b.plan().clone();

        // A field only in PlacedProgress fails PlacedLibrary's check and names it.
        let bad = check_answer(
            &plan,
            "placedWidgets",
            r#"{"readAt":5,"placements":[{"book":"seed-2","shelf":"reading"}]}"#,
        )
        .unwrap_err();
        assert!(bad.contains("placedLibrary"), "got: {bad}");

        // A value fitting both shapes passes and decodes into each reader's own field order.
        let good = r#"{"readAt":5,"placements":[{"book":"seed-2"}]}"#;
        check_answer(&plan, "placedWidgets", good).unwrap();
        let mut oracle = Oracle::new(&plan, 1);
        oracle.set_answer("placedWidgets", good, false).unwrap();
        let prog = oracle
            .platform_answer("placedWidgets", &[Value::str("progress")], placed_progress)
            .unwrap()
            .unwrap();
        assert!(prog.conforms(&plan, placed_progress));
        let lib = oracle
            .platform_answer("placedWidgets", &[Value::str("library")], placed_library)
            .unwrap()
            .unwrap();
        assert!(lib.conforms(&plan, placed_library));
        assert_ne!(prog, lib);
    }
}

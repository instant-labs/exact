//! Differential testing of the Contract runner against the Lean semantics.
//!
//! A case is a program and a script of host events. Its program is compiled
//! twice: to a plan, which the runner boots and steps through the script,
//! printing a canonical observation after every step ([`observe`]); and by
//! the `contract lean` backend to a term of `semantics/`, whose
//! `Contract.Observe.run` prints the same observation from the operational
//! semantics ([`leanrun`]). The two texts must be equal. Data sources are a
//! seeded oracle; the runner's transcript of it is the Lean side's oracle
//! ([`oracle`]).
//!
//! Corpus cases are `test` blocks in `semantics/corpus/*.contract`; random
//! cases come from [`gen`].

#[cfg(test)]
mod a2_tests;
pub mod accounting;
pub mod arith;
mod census;
pub mod expansion;
mod finding;
pub mod gen;
pub mod js;
mod launch;
pub mod leanrun;
pub mod lowering;
pub mod observe;
#[cfg(test)]
mod observe_queue_tests;
#[cfg(test)]
mod observe_tests;
pub mod oracle;
mod property;
mod property_corpus;
pub mod quick;
mod receipt;
#[cfg(test)]
mod refusal_tests;
pub mod rng;
pub mod script;
mod settle;
mod shrink;
mod state_path;
mod suggest;
pub mod types;
pub mod verify;
mod walk;

use script::{Case, Expect, Item, Scripted};
use std::path::{Path, PathBuf};

/// How one case ended.
#[derive(Debug, Clone)]
pub enum Verdict {
    /// Both sides printed the same observation.
    Agree,
    /// The compiler refused the program.
    Refused(String),
    /// The Lean backend refused a program the compiler accepted.
    Emit(String),
    /// The observations differ: the first differing line (0-based), the
    /// runner's and the semantics' lines.
    Diverge {
        /// Index of the first difference.
        at: usize,
        /// The runner's observation (with its `#` commentary).
        rust: Vec<String>,
        /// The semantics' observation.
        lean: Vec<String>,
        /// The semantics' observation with its `#` commentary.
        lean_raw: Vec<String>,
    },
    /// A corpus `expect` line did not hold on the runner.
    Expectation(String),
    /// The semantics refused a construct it leaves out (see
    /// `semantics/README.md`) where the two first differ.
    Unsupported(String),
}

/// A case and its verdict.
pub struct Outcome {
    /// The case.
    pub case: Case,
    /// What happened.
    pub verdict: Verdict,
    /// Both raw observations when the semantics ran.
    pub observations: Option<(Vec<String>, Vec<String>)>,
}

/// A deterministic seed for a case name.
pub fn seed_of(name: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// A case run on the runner, ready for Lean.
pub struct Prepared {
    /// The runner's observation.
    pub rust: Vec<String>,
    /// The Lean half: the embedding, the oracle transcript, the events.
    pub lean: leanrun::LeanCase,
}

/// Compile a case's program: by its file when it has one (its `use`s
/// resolve), else as a text. A file's error is every independent refusal,
/// one per line, as `contract build` prints them: the first alone can be
/// a consequence of a later one.
pub fn compile(case: &Case) -> Result<exact_plan::Plan, String> {
    match &case.path {
        Some(p) => contract::compile_path_source_all(p, &case.source, false)
            .map(|(plan, _)| plan)
            .map_err(|refusals| {
                let lines: Vec<String> = refusals.iter().map(ToString::to_string).collect();
                lines.join("\n")
            }),
        None => contract::compile(&case.source).map_err(|e| e.to_string()),
    }
}

/// Compile a case, run it on the runner, and emit its Lean half as the
/// `def` named `p<index>`.
pub fn prepare(case: &Case, index: usize) -> Result<Prepared, Verdict> {
    prepare_with(case, index, None)
}

/// A case's plan: `plan`, which a caller compiled from the case's own
/// source and path, else that compile.
pub(crate) fn plan_of(
    case: &Case,
    plan: Option<&exact_plan::Plan>,
) -> Result<exact_plan::Plan, String> {
    plan.map_or_else(|| compile(case), |plan| Ok(plan.clone()))
}

/// [`prepare`] over `plan` ([`plan_of`]).
pub fn prepare_with(
    case: &Case,
    index: usize,
    plan: Option<&exact_plan::Plan>,
) -> Result<Prepared, Verdict> {
    let plan = plan_of(case, plan).map_err(Verdict::Refused)?;
    let name = format!("p{index}");
    let program = match &case.path {
        Some(p) => contract::lean::lean_path(p, &name),
        None => contract::lean::lean(&case.source, &name),
    }
    .map_err(|e| Verdict::Emit(e.to_string()))?;
    let oracle = oracle::Oracle::for_case(&plan, case);
    let events = &case.events;
    let (rust, data) = observe::run(plan, oracle, events);
    let oracle = data.as_ref().map_or_else(String::new, |o| o.text());
    Ok(Prepared {
        rust,
        lean: leanrun::LeanCase {
            name,
            program,
            oracle,
            events: script::lean_events(events, data.as_ref()),
            web_host: case.web_host,
        },
    })
}

/// Where generated modules and failing cases are kept.
pub fn work_dir() -> PathBuf {
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| leanrun::project().join("../target"));
    target.join("difftest")
}

/// How many threads or processes a phase runs side by side: `DIFFTEST_JOBS`,
/// default half the cores.
pub(crate) fn jobs() -> usize {
    std::env::var("DIFFTEST_JOBS")
        .ok()
        .and_then(|j| j.parse::<usize>().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1)))
}

/// `f` of each index below `count`, on at most `jobs` threads; the results
/// in index order, whichever thread made each.
pub(crate) fn side_by_side<R: Send>(
    count: usize,
    jobs: usize,
    f: impl Fn(usize) -> R + Sync,
) -> Vec<R> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: Vec<std::sync::Mutex<Option<R>>> =
        (0..count).map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|scope| {
        for _ in 0..jobs.clamp(1, count.max(1)) {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if i >= count {
                    break;
                }
                *results[i].lock().expect("result slot") = Some(f(i));
            });
        }
    });
    results
        .into_iter()
        .map(|r| {
            r.into_inner()
                .expect("result slot")
                .expect("every index ran")
        })
        .collect()
}

/// Run `cases` on both sides, `batch` cases per Lean process, the Lean
/// processes side by side (`DIFFTEST_JOBS`, default half the cores).
pub fn check(cases: Vec<Case>, batch: usize, tag: &str) -> Result<Vec<Outcome>, String> {
    check_with(cases, batch, tag, None)
}

/// [`check`] over `plan`, where every case is the one program it compiles
/// to ([`plan_of`]).
pub fn check_with(
    cases: Vec<Case>,
    batch: usize,
    tag: &str,
    plan: Option<&exact_plan::Plan>,
) -> Result<Vec<Outcome>, String> {
    struct Batch {
        done: Vec<Option<Verdict>>,
        ready: Vec<Prepared>,
    }
    let chunks: Vec<&[Case]> = cases.chunks(batch.max(1)).collect();
    let jobs = std::env::var("DIFFTEST_JOBS")
        .ok()
        .and_then(|j| j.parse::<usize>().ok())
        .unwrap_or_else(|| {
            std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).max(1))
        });
    // The runner's half, and the Lean modules' text, a batch per thread;
    // Lean's half in parallel below.
    let prepared: Vec<std::sync::Mutex<Option<Batch>>> =
        chunks.iter().map(|_| std::sync::Mutex::new(None)).collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(chunks.len()) {
            scope.spawn(|| loop {
                let k = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some(chunk) = chunks.get(k) else { break };
                let mut b = Batch {
                    done: Vec::new(),
                    ready: Vec::new(),
                };
                for (i, case) in chunk.iter().enumerate() {
                    match prepare_with(case, i, plan) {
                        Ok(p) => {
                            b.ready.push(p);
                            b.done.push(None);
                        }
                        Err(v) => b.done.push(Some(v)),
                    }
                }
                *prepared[k].lock().expect("batch slot") = Some(b);
            });
        }
    });
    let batches: Vec<Batch> = prepared
        .into_iter()
        .map(|b| {
            b.into_inner()
                .expect("batch slot")
                .expect("every batch prepared")
        })
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    type Observed = Result<Vec<Vec<String>>, String>;
    let results: Vec<std::sync::Mutex<Option<Observed>>> = batches
        .iter()
        .map(|_| std::sync::Mutex::new(None))
        .collect();
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(batches.len()) {
            scope.spawn(|| loop {
                let b = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some(batch) = batches.get(b) else { break };
                let leans: Vec<leanrun::LeanCase> =
                    batch.ready.iter().map(|p| clone_case(&p.lean)).collect();
                let r = leanrun::run(&leans, &work_dir(), &format!("{tag}-{b}"));
                *results[b].lock().expect("result slot") = Some(r);
            });
        }
    });
    let mut outcomes = Vec::new();
    for ((chunk, batch), result) in chunks.iter().zip(batches).zip(results) {
        let lean = result
            .into_inner()
            .expect("result slot")
            .expect("every batch ran")?;
        let mut lean = lean.into_iter().zip(batch.ready);
        for (case, verdict) in chunk.iter().zip(batch.done) {
            let mut observations = None;
            let verdict = match verdict {
                Some(v) => v,
                None => {
                    let (lean, p) = lean.next().expect("one result per prepared case");
                    observations = Some((p.rust.clone(), lean.clone()));
                    let property_result = property_corpus::check(case, &p.rust, false)
                        .and_then(|()| property_corpus::check(case, &lean, false));
                    let verdict = compare(p.rust, lean);
                    match (verdict, property_result) {
                        (Verdict::Agree, Err(e)) => Verdict::Expectation(e),
                        (verdict, _) => verdict,
                    }
                }
            };
            outcomes.push(Outcome {
                case: case.clone(),
                verdict,
                observations,
            });
        }
    }
    Ok(outcomes)
}

/// A copy of a Lean case.
pub fn clone_case(c: &leanrun::LeanCase) -> leanrun::LeanCase {
    leanrun::LeanCase {
        name: c.name.clone(),
        program: c.program.clone(),
        oracle: c.oracle.clone(),
        events: c.events.clone(),
        web_host: c.web_host,
    }
}

/// The runner's refusals for passing an evaluation bound: its list steps and derive calls,
/// a string's or a value's size, a value's depth (`runner/src/vm.rs`), and
/// an action argument's or a write's string length.
const BOUNDS: [&str; 6] = [
    "IterationLimit",
    "CallLimit",
    "CallDepth",
    "StringTooLong",
    "ValueTooLarge",
    "ValueTooDeep",
];

/// The plan node site and trailing label from a runner refusal's
/// `in view V (site S)` suffix (`runner/src/instance/errors.rs`).
pub(crate) fn view_site(reason: &str) -> Option<(usize, &str)> {
    let (before, after) = reason.rsplit_once(" in view ")?;
    let (view, tail) = after.split_once(" (site ")?;
    if !before.ends_with(')') || view.parse::<u32>().is_err() {
        return None;
    }
    let (site, trailing) = tail.split_once(')')?;
    Some((site.parse().ok()?, trailing))
}

fn is_list_option(reason: &str) -> bool {
    reason
        .trim_start_matches("# ")
        .starts_with("Instance(Trap(")
        && view_site(reason).is_some_and(|(_, tail)| tail.starts_with(" list option "))
}

/// Classify the runner's Debug reason, never the semantics' prose. The
/// names are RunnerError and Trap variants; an unknown variant stays visible.
/// Evaluation and bound suffixes after the trap token do not change its class,
/// except a non-type, non-bound trap in a `list option`, which is class `list`
/// beside `Collection` (LLP 1151 D5).
pub fn refusal_class(reason: &str) -> &'static str {
    let list_option = is_list_option(reason);
    let (tag, reason) = refusal_parts(reason);
    if BOUNDS.contains(&tag) {
        return "limit";
    }
    match tag {
        "Data"
        | "Shape"
        | "UnknownView"
        | "NoHandler"
        | "InvalidEvent"
        | "InvalidValue"
        | "InvalidViewport"
        | "InvalidTime"
        | "InvalidPlace"
        | "InvalidCollectionFeedback" => "world",
        // Runner arity is the host's payload; the VM's is a type error.
        "Arity" if reason.starts_with("Arity { action:") => "world",
        "Arity" | "SlotType" | "DeriveType" | "ArgumentType" | "TypeMismatch"
        | "StackUnderflow" | "BadField" | "BadScope" | "BadParam" | "WriteNotDeclared"
        | "BadJump" | "Malformed" | "NoResult" | "SubjectKind" | "UnknownNodeType" => "type",
        "TimerFireLimit" | "QueueFull" => "limit",
        "Collection" => "list",
        _ if list_option => "list",
        "Poisoned" => "poisoned",
        "Cycle" => "cycle",
        "NonFiniteValue" | "NonFiniteClock" | "ClockOutOfRange" | "ClockDidNotAdvance"
        | "TaskKey" | "TaskInterval" | "ResourceKey" | "PathParameter" | "KeyKind" | "Router" => {
            "value"
        }
        "RangeCount" if reason.contains("non_finite: true") => "value",
        "RangeCount" if reason.contains("non_finite: false") => "app",
        "UnwrapNone" | "List" => "app",
        "router" if reason.contains(" refused: ") => "app",
        "KernelSchemaMismatch"
        | "AppMismatch"
        | "Plan"
        | "NotOneRoot"
        | "Kernel"
        | "RootRegion"
        | "Bridge"
        | "Pending" => "unclassified",
        _ => "unclassified",
    }
}

/// The unwrapped variant and its Debug text, including any diagnostic suffix.
fn refusal_parts(reason: &str) -> (&str, &str) {
    fn variant(s: &str) -> &str {
        s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next()
            .unwrap_or("")
    }
    let reason = reason.strip_prefix("# ").unwrap_or(reason);
    let tag = variant(reason);
    match tag {
        "HandlerArguments" => refusal_parts(
            reason
                .split_once(", error: ")
                .map_or("", |(_, error)| error),
        ),
        "Trap" | "Instance" => refusal_parts(reason.split_once('(').map_or("", |(_, inner)| inner)),
        _ => (tag, reason),
    }
}

fn compare(mut rust_raw: Vec<String>, mut lean_raw: Vec<String>) -> Verdict {
    let list = truncate_at_list_refusal(&mut rust_raw, &mut lean_raw);
    // `#` lines are commentary (a refusal's reason), never compared.
    let keep = |v: &[String]| -> Vec<String> {
        v.iter()
            .flat_map(|l| l.lines())
            .filter(|l| !l.starts_with('#'))
            .map(str::to_string)
            .collect()
    };
    let (rust, lean) = (keep(&rust_raw), keep(&lean_raw));
    if let Some(at) = lean.iter().position(|l| l == "trace disagrees") {
        return Verdict::Diverge {
            at,
            rust: rust_raw,
            lean,
            lean_raw,
        };
    }
    // Where the two first differ, a refusal for a construct the semantics
    // leaves out is not a divergence.
    let unsupported = |at: usize| -> Option<String> {
        let mut seen = 0;
        for l in lean_raw.iter().flat_map(|l| l.lines()) {
            if l.starts_with('#') {
                if seen > at && l.starts_with("# unsupported") {
                    return Some(l.to_string());
                }
            } else {
                seen += 1;
                if seen > at + 1 {
                    return None;
                }
            }
        }
        None
    };
    let missing = lean_raw
        .iter()
        .position(|l| l.contains("# refused: the oracle has no answer"))
        .map(|at| {
            lean_raw[..at]
                .iter()
                .filter(|l| !l.starts_with('#'))
                .count()
        });
    // Where the two first differ, the runner refusing a step for passing
    // one of its evaluation bounds is outside the semantics, which is
    // unbounded (LLP 1090 D8): every executor refuses that step alike.
    let bound = |at: usize| -> Option<String> {
        let mut lines = rust_raw.iter().flat_map(|l| l.lines());
        lines.by_ref().filter(|l| !l.starts_with('#')).nth(at)?;
        lines
            .take_while(|l| l.starts_with('#'))
            .find(|l| BOUNDS.contains(&refusal_parts(l).0))
            .map(|l| format!("{l} (the runner's evaluation bound, LLP 1090 D8)"))
    };
    // A binding past a bound was unset and the runner went on (LLP
    // 1017.003 D3): from that step on, what it shows is outside the
    // unbounded semantics.
    let unset = |at: usize| -> Option<String> {
        let mut seen = 0;
        for l in rust_raw.iter().flat_map(|l| l.lines()) {
            if !l.starts_with('#') {
                seen += 1;
                if seen > at + 1 {
                    return None;
                }
            } else if l
                .split_once(" trapped ")
                .is_some_and(|(_, reason)| BOUNDS.contains(&refusal_parts(reason).0))
            {
                return Some(format!("{l} (the runner's evaluation bound, LLP 1090 D8)"));
            }
        }
        None
    };
    let first = first_difference(&rust, &lean);
    if let Some(why) = list.filter(|_| first.is_none() && missing.is_none()) {
        return Verdict::Unsupported(why);
    }
    if let Some(at) = first {
        // A module's answer that moved is the runner's state, however it
        // moved: a poll's or a re-ask's commit is one the trace leaves out
        // too, so this comes before the omitted-commit guard. A missing reply
        // before the step it moved in still diverges.
        if let Some((from, why)) = module_moved_by(&rust_raw, at) {
            if missing.is_none_or(|missing| from <= missing) {
                return Verdict::Unsupported(why);
            }
        }
        if missing.is_none_or(|missing| at < missing) && !omitted_at(&rust_raw, at) {
            if let Some(why) = unsupported(at).or_else(|| bound(at)).or_else(|| unset(at)) {
                return Verdict::Unsupported(why);
            }
        }
    }
    // An unsupported step can change later oracle calls. A missing reply
    // before that boundary remains a divergence, even when both outcomes
    // say "refused".
    if let Some(at) = missing {
        return Verdict::Diverge {
            at,
            rust: rust_raw,
            lean,
            lean_raw,
        };
    }
    match first {
        None => Verdict::Agree,
        Some(at) => Verdict::Diverge {
            at,
            rust: rust_raw,
            lean,
            lean_raw,
        },
    }
}

fn first_difference(a: &[String], b: &[String]) -> Option<usize> {
    a.iter()
        .zip(b)
        .position(|(a, b)| a != b)
        .or_else(|| (a.len() != b.len()).then(|| a.len().min(b.len())))
}

/// The prefix before the first list refusal and the runner's reason (LLP 1151 D5).
pub(crate) fn list_boundary(lines: &[String]) -> Option<(&[String], &str)> {
    let mut start = lines.iter().position(|line| line.starts_with("== "))?;
    for step in chunks(lines) {
        for pair in step.windows(2) {
            let line = &pair[0];
            if !(line.starts_with("outcome ") || line.starts_with("ran "))
                || !(line.ends_with(" refused") || line.ends_with(" poisoned"))
            {
                continue;
            }
            if let Some(reason) = pair[1]
                .strip_prefix("# ")
                .filter(|r| refusal_class(r) == "list")
            {
                return Some((&lines[..start], reason));
            }
        }
        start += step.len();
    }
    None
}

/// Keep as many complete steps as the reference prefix, including any lines
/// the other observation prints at the end of its last included step.
pub(crate) fn step_prefix<'a>(lines: &'a [String], reference: &[String]) -> &'a [String] {
    let steps = reference
        .iter()
        .filter(|line| line.starts_with("== "))
        .count();
    let end = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_with("== "))
        .nth(steps)
        .map_or(lines.len(), |(i, _)| i);
    &lines[..end]
}

/// Compare only complete steps preceding a runner list refusal.
fn truncate_at_list_refusal(rust: &mut Vec<String>, other: &mut Vec<String>) -> Option<String> {
    let (prefix, reason) = list_boundary(rust)?;
    let why = list_refusal_reason(reason);
    other.truncate(step_prefix(other, prefix).len());
    rust.truncate(prefix.len());
    Some(why)
}

fn list_refusal_reason(reason: &str) -> String {
    format!("# {reason} (the runner's list rule, LLP 1151 D5)")
}

/// Whether the step at a compared line committed work absent from the modeled trace.
pub fn omitted_at(lines: &[String], at: usize) -> bool {
    let mut end = 0;
    for step in chunks(lines) {
        end += step.iter().filter(|l| !l.starts_with('#')).count();
        if at < end {
            return step.iter().any(|l| l == observe::OMITTED_COMMIT);
        }
    }
    false
}

/// The first [`observe::MODULE_MOVED`] note in the steps up to and including
/// the one holding compared line `at`, with the compared line its step starts
/// at: from there on, a module's answer is the runner's state, which the
/// semantics, holding the boot answer, leaves out.
fn module_moved_by(lines: &[String], at: usize) -> Option<(usize, String)> {
    let mut end = 0;
    for step in chunks(lines) {
        if let Some(note) = step.iter().find(|l| l.starts_with(observe::MODULE_MOVED)) {
            return Some((end, note.clone()));
        }
        end += step.iter().filter(|l| !l.starts_with('#')).count();
        if at < end {
            return None;
        }
    }
    None
}

/// An observation split into steps: entry 0 is boot, and each event adds
/// one, or two for an input whose arrival ran due work (`due`, then the input).
fn chunks(lines: &[String]) -> Vec<&[String]> {
    let mut starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.starts_with("== "))
        .map(|(i, _)| i)
        .collect();
    starts.push(lines.len());
    starts.windows(2).map(|w| &lines[w[0]..w[1]]).collect()
}

/// Whether a step is the work due at an input's arrival, printed before it.
pub(crate) fn is_due(step: &[String]) -> bool {
    step.first().is_some_and(|l| l == "== due")
}

/// The steps one per event: entry 0 is boot and entry `k` the `k`-th event's
/// own step, leaving out the `due` step before an input.
fn event_steps(lines: &[String]) -> Vec<&[String]> {
    chunks(lines).into_iter().filter(|s| !is_due(s)).collect()
}

/// The event (counted from 1; 0 is boot) whose delivery printed step `step`:
/// a `due` step is its input's.
pub(crate) fn event_of(lines: &[String], step: usize) -> usize {
    let steps = chunks(lines);
    let own = steps
        .iter()
        .take(step + 1)
        .skip(1)
        .filter(|s| !is_due(s))
        .count();
    own + usize::from(steps.get(step).is_some_and(|s| is_due(s)))
}

/// The observation with each `due` step folded into its input's, as an
/// evaluator without a commit trace prints it (the web JS target, the
/// component semantics): its configuration and outcome are the input's, and
/// the due work's commands come before the handlers' (after the states,
/// where a step lists its commands). Commit lines are not carried.
pub(crate) fn fold_due(lines: &[String]) -> Vec<String> {
    let first = lines
        .iter()
        .position(|l| l.starts_with("== "))
        .unwrap_or(lines.len());
    let mut out = lines[..first].to_vec();
    let mut commands = Vec::new();
    let mut effects = Vec::new();
    for step in chunks(lines) {
        if is_due(step) {
            commands = step
                .iter()
                .filter(|l| l.starts_with("command "))
                .cloned()
                .collect();
            effects = step
                .iter()
                .filter(|l| l.starts_with("effect "))
                .cloned()
                .collect();
            continue;
        }
        let cmd_at = step
            .iter()
            .position(|l| {
                l.starts_with("command ") || l.starts_with("effect ") || l.starts_with("view ")
            })
            .unwrap_or(step.len());
        let eff_at = step
            .iter()
            .position(|l| l.starts_with("effect ") || l.starts_with("view "))
            .unwrap_or(step.len());
        out.extend_from_slice(&step[..cmd_at]);
        out.append(&mut commands);
        out.extend_from_slice(&step[cmd_at..eff_at]);
        out.append(&mut effects);
        out.extend_from_slice(&step[eff_at..]);
    }
    out
}

/// What ended a runner that is not live, as a failed expectation's detail:
/// the first refused boot or poisoned commit its observation printed (LLP
/// 1151 D2).
fn ended(observation: &[String]) -> String {
    let end = verify::authored_failure(observation)
        .expect("a runner that is not live printed what ended it");
    match end.event {
        0 => format!(" (the runner never booted: {})", end.reason),
        at => format!(" (the runner was poisoned at step {at}: {})", end.reason),
    }
}

/// An expectation that does not hold.
pub(crate) struct Unmet {
    /// The event it follows; 0 is boot.
    pub(crate) step: usize,
    /// Where it is, what it asks and what it met instead.
    pub(crate) summary: String,
    /// What the runner printed for that event.
    shows: Vec<String>,
}

impl std::fmt::Display for Unmet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.summary)?;
        if self.shows.is_empty() {
            return Ok(());
        }
        write!(f, "; the runner shows:\n  {}", self.shows.join("\n  "))
    }
}

/// Check a corpus case's `expect` lines against the runner's live tree and observation.
pub fn expectations(s: &Scripted) -> Result<(), String> {
    let plan = compile(&s.case)?;
    let oracle = oracle::Oracle::for_case(&plan, &s.case);
    let (rust, _, result) = run_with_expectations(s, &plan, oracle);
    result?;
    property_corpus::check(&s.case, &rust, true)
}

/// Run `s` on one [`observe::Driver`], returning its canonical observation lines,
/// its oracle transcript, and the result of checking `s.items`'s `expect` lines
/// against the live runner tree (for `expect text` / `expect tree`, matching
/// `scripts/agent-test.mjs` `textOf` / `targetNode`; #3019) and canonical
/// state lines (for `expect state`). None holds once a refused boot or a
/// poisoned commit has ended the run.
pub fn run_with_expectations(
    s: &Scripted,
    plan: &exact_plan::Plan,
    oracle: oracle::Oracle,
) -> (Vec<String>, oracle::Oracle, Result<(), String>) {
    let (out, data, res) = run_expectations(s, plan, oracle);
    (out, data, res.map_err(|unmet| unmet.to_string()))
}

/// [`run_with_expectations`], returning the first failed expectation in its
/// parts.
pub(crate) fn run_expectations(
    s: &Scripted,
    plan: &exact_plan::Plan,
    oracle: oracle::Oracle,
) -> (Vec<String>, oracle::Oracle, Result<(), Unmet>) {
    let (mut driver, mut out) = observe::Driver::new(plan.clone(), oracle);
    if s.items.is_empty() && !s.case.events.is_empty() {
        for e in &s.case.events {
            out.extend(driver.step(e));
        }
        return (out, driver.into_oracle(), Ok(()));
    }
    let mut step_range = 0..out.len();
    let mut k = 0usize;
    let mut first_err: Option<Unmet> = None;
    for item in &s.items {
        match item {
            Item::Event(e) => {
                let start = out.len();
                out.extend(driver.step(e));
                k += 1;
                step_range = if out.len() > start {
                    // When a step emits `== due` followed by the event's own block,
                    // expectations read the event's own block (as `event_steps` does).
                    let rel = out[start..]
                        .iter()
                        .rposition(|l| l.starts_with("== "))
                        .unwrap_or(0);
                    (start + rel)..out.len()
                } else {
                    out.len()..out.len()
                };
            }
            Item::Observe(_) => {}
            Item::Settle { .. } | Item::Until { .. } => {
                if first_err.is_none() {
                    first_err = Some(Unmet {
                        step: k,
                        summary: "clock step was not expanded".into(),
                        shows: Vec::new(),
                    });
                }
            }
            Item::Expect(e, span) => {
                if first_err.is_some() {
                    continue;
                }
                let step = &out[step_range.clone()];
                // What a failure adds to its message. Only a live runner
                // answers: one that is not has no tree and printed no state.
                let failed = match driver.tree() {
                    None => Some(ended(&out)),
                    Some(tree) => match e {
                        Expect::State(name, comparison, values) => (!script::state_holds(
                            crate::state_path::value(plan, step, name).as_deref(),
                            *comparison,
                            values,
                        ))
                        .then(String::new),
                        Expect::Text(id, v) => {
                            let got = tree.text_of(id);
                            (got.as_deref() != Some(v.as_str())).then(|| match got {
                                Some(got) => format!(" (got {})", observe::quote(&got)),
                                None => " (absent)".into(),
                            })
                        }
                        Expect::Tree(id, present) => {
                            (tree.has_target(id) != *present).then(String::new)
                        }
                    },
                };
                if let Some(detail) = failed {
                    first_err = Some(Unmet {
                        step: k,
                        summary: format!(
                            "line {}:{} after step {k}: {e:?} does not hold{detail}",
                            span.line, span.col
                        ),
                        shows: step.to_vec(),
                    });
                }
            }
        }
    }
    (out, driver.into_oracle(), first_err.map_or(Ok(()), Err))
}

/// Every scripted case in the corpus files under `dirs`, and the files
/// whose scripts could not be read (each is explored instead).
pub fn corpus(dirs: &[PathBuf]) -> Result<(Vec<Scripted>, Vec<String>), String> {
    let mut files = Vec::new();
    for d in dirs {
        collect(d, &mut files)?;
    }
    files.sort();
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for f in files {
        // Named from the project, however the path was spelled: the name
        // seeds the case's data.
        let f = f.canonicalize().unwrap_or(f);
        let src = std::fs::read_to_string(&f).map_err(|e| format!("{}: {e}", f.display()))?;
        let name = f
            .strip_prefix(
                leanrun::project()
                    .canonicalize()
                    .unwrap_or_else(|_| leanrun::project()),
            )
            .unwrap_or(&f)
            .display()
            .to_string();
        match property_corpus::cases(&f, &name, &src) {
            Ok(Some(cases)) => {
                out.extend(cases);
                continue;
            }
            Err(e) => {
                errors.push(e);
                continue;
            }
            Ok(None) => {}
        }
        let cases = script::scripted(&name, &src, Some(&f)).unwrap_or_else(|e| {
            errors.push(e);
            Vec::new()
        });
        let cases = if cases.is_empty() {
            // A program without tests is explored: every element with a
            // `testId` the boot shows is tapped, twice, then the clock runs.
            vec![explore(&name, &src, Some(&f))]
        } else {
            cases
        };
        out.extend(prerendered_variants(stored_variants(cases)));
    }
    Ok((out, errors))
}

/// `cases`, each followed, when its program persists a state, by the same
/// events on a device store the oracle fills (LLP 1116 D5): its `expect`s
/// are the empty store's, so the variant only compares the two sides.
pub fn stored_variants(cases: Vec<Scripted>) -> Vec<Scripted> {
    let mut out = Vec::new();
    for s in cases {
        let persists = compile(&s.case).is_ok_and(|p| p.slots.iter().any(|r| r.is_persisted()));
        let variant = persists.then(|| stored_variant(&s));
        out.push(s);
        out.extend(variant);
    }
    out
}

/// The same oracle and events from a seeded store; authored expectations belong to the empty store.
pub(crate) fn stored_variant(s: &Scripted) -> Scripted {
    Scripted {
        case: Case {
            name: format!("{} (stored)", s.case.name),
            stored: true,
            seed: Some(s.case.seed.unwrap_or_else(|| seed_of(&s.case.name))),
            ..s.case.clone()
        },
        items: s.case.events.iter().cloned().map(Item::Event).collect(),
        delivery: s.delivery.clone(),
    }
}

/// `cases`, each followed, when its program has a tab panel, by the same
/// events on a host that builds every panel from boot on (a prerendered
/// page, LLP 1075.003 §9.14): its `expect`s are for panels that wait, so
/// the variant only compares the two sides.
pub fn prerendered_variants(cases: Vec<Scripted>) -> Vec<Scripted> {
    let mut out = Vec::new();
    for s in cases {
        let panels = s.case.source.contains("\"tabpanel\"");
        let variant = (panels && !s.case.prerendered).then(|| Scripted {
            case: Case {
                name: format!("{} (prerendered)", s.case.name),
                prerendered: true,
                ..s.case.clone()
            },
            items: s.case.events.iter().cloned().map(Item::Event).collect(),
            delivery: s.delivery.clone(),
        });
        out.push(s);
        out.extend(variant);
    }
    out
}

/// A script for a program that has none: tap each `testId` the runner
/// shows at boot, twice, in preorder, then advance the clock.
pub fn explore(name: &str, source: &str, path: Option<&Path>) -> Scripted {
    explore_with(name, source, path, None, "/")
}

/// [`explore`] over `plan` ([`plan_of`]), with the host launching the app at
/// `location`.
pub fn explore_with(
    name: &str,
    source: &str,
    path: Option<&Path>,
    plan: Option<&exact_plan::Plan>,
    location: &str,
) -> Scripted {
    explore_for_host(name, source, path, plan, location, false)
}

pub(crate) fn explore_for_host(
    name: &str,
    source: &str,
    path: Option<&Path>,
    plan: Option<&exact_plan::Plan>,
    location: &str,
    web_host: bool,
) -> Scripted {
    let mut events = Vec::new();
    let probe = Case {
        seed: None,
        name: name.to_string(),
        source: source.to_string(),
        events: Vec::new(),
        path: path.map(Path::to_path_buf),
        stored: false,
        prerendered: false,
        web_host,
        launch: Default::default(),
        answers: Vec::new(),
        location: location.to_string(),
    };
    let plan = plan_of(&probe, plan).ok();
    if let Some(plan) = &plan {
        let oracle = oracle::Oracle::for_case(plan, &probe);
        let (lines, _) = observe::run(plan.clone(), oracle, &[]);
        let ids: Vec<String> = lines
            .iter()
            .filter_map(|l| l.strip_prefix("view \""))
            .filter_map(|l| l.split_once("\" ").map(|(id, _)| id.to_string()))
            .filter(|id| !id.contains('\\'))
            .collect();
        for _ in 0..2 {
            events.extend(
                ids.iter()
                    .flat_map(|id| [script::Event::Tap(id.clone()), script::Event::InputLand]),
            );
        }
        events.push(script::Event::Clock(1000.0));
        events.push(script::Event::Clock(60_000.0));
    }
    let case = Case {
        name: if location == "/" {
            format!("{name}: explored")
        } else {
            format!("{name}: explored at {location}")
        },
        events: events.clone(),
        ..probe
    };
    let mut script = Scripted {
        case,
        items: events.into_iter().map(Item::Event).collect(),
        delivery: Default::default(),
    };
    if let Err(error) = crate::settle::expand(&mut script, plan.as_ref()) {
        eprintln!("explore delivery: {error}");
    }
    script
}

/// Every `.contract` program at `path` (a file, or a directory searched
/// recursively), excluding `.test.contract` sidecars.
pub fn collect(path: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    if path.is_file() {
        if !path.to_string_lossy().ends_with(".test.contract") {
            out.push(path.to_path_buf());
        }
        return Ok(());
    }
    let entries = std::fs::read_dir(path).map_err(|e| format!("{}: {e}", path.display()))?;
    for entry in entries {
        let p = entry.map_err(|e| e.to_string())?.path();
        if p.is_dir() || p.extension().is_some_and(|x| x == "contract") {
            collect(&p, out)?;
        }
    }
    Ok(())
}

/// Drop chunks of delivery groups, then individual groups, while both engines still diverge.
pub fn shrink(case: &Case, tag: &str) -> Result<Case, String> {
    crate::shrink::divergence(case, tag, None, |_| {}).map(|(case, _)| case)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_programs_excludes_property_sidecars() {
        let corpus = leanrun::project().join("corpus");
        let program = corpus.join("properties/holds.contract");
        let sidecar = program.with_extension("test.contract");
        let mut files = Vec::new();
        collect(&corpus, &mut files).unwrap();
        assert!(files.contains(&program));
        for file in &files {
            assert!(
                !file.to_string_lossy().ends_with(".test.contract"),
                "property sidecar collected as a program: {}",
                file.display()
            );
        }

        files.clear();
        collect(&program, &mut files).unwrap();
        collect(&sidecar, &mut files).unwrap();
        assert_eq!(files, vec![program]);
    }

    fn lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|l| l.to_string()).collect()
    }

    /// A step the runner refuses for an evaluation bound is outside the
    /// unbounded semantics; any other refusal still diverges (LLP 1090 D8).
    #[test]
    fn a_bound_refusal_is_outside_and_another_refusal_diverges() {
        let lean = lines(&["== boot", "outcome ok", "== tap \"go\"", "outcome ok"]);
        for (reason, outside) in [
            ("# Trap(IterationLimit { pc: 17 }) in derive \"visible\": past the 65,536 list steps one evaluation may take", true),
            ("# Trap(CallLimit { pc: 19 }): past the 65,536 derive calls one evaluation may take", true),
            ("# Trap(CallDepth { pc: 0 }): past 64 derive call levels", true),
            ("# StringTooLong { name: \"text\" }", true),
            ("# Instance(Trap(ValueTooLarge { pc: 3 })) in view 3 (site 1) each subject: past the 16,777,216 nodes or 64 MiB a value may hold", true),
            ("# HandlerArguments { action: \"go\", error: Instance(Trap(ValueTooDeep { pc: 4 })) in view 3 (site 1) press argument 1: past the 32 levels a value may nest }", true),
            ("# Trap(UnwrapNone { pc: 4 })", false),
            ("# Trap(UnwrapNone { pc: 4 }) in derive \"IterationLimit\"", false),
            ("# HandlerArguments { action: \"ValueTooLarge\", error: Trap(PathParameter { pc: 4 }) in view 3 (site 1) press argument 1 }", false),
        ] {
            let rust = lines(&[
                "== boot",
                "outcome ok",
                "== tap \"go\"",
                "outcome refused",
                reason,
            ]);
            let verdict = compare(rust, lean.clone());
            assert_eq!(
                matches!(verdict, Verdict::Unsupported(_)),
                outside,
                "{reason}"
            );
            assert_eq!(
                matches!(verdict, Verdict::Diverge { .. }),
                !outside,
                "{reason}"
            );
        }
    }

    #[test]
    fn a_queue_full_refusal_diverges() {
        let rust = lines(&["outcome refused", "# QueueFull { mutation: \"save\" }"]);
        let lean = lines(&["outcome ok"]);
        assert!(matches!(compare(rust, lean), Verdict::Diverge { .. }));
    }

    #[test]
    fn a_timer_fire_limit_refusal_diverges() {
        let rust = lines(&["outcome refused", "# TimerFireLimit { limit: 10000 }"]);
        let lean = lines(&["outcome ok"]);
        assert!(matches!(compare(rust, lean), Verdict::Diverge { .. }));
    }

    #[test]
    fn a_trace_disagreement_or_an_omitted_commit_cannot_be_hidden_as_outside() {
        let rust = lines(&[
            "== boot",
            "outcome ok",
            "== land",
            "outcome refused",
            "# Trap(IterationLimit { pc: 0 })",
        ]);
        let lean = lines(&[
            "== boot",
            "outcome ok",
            "== land",
            "outcome ok",
            "trace disagrees",
        ]);
        assert!(matches!(
            compare(rust.clone(), lean),
            Verdict::Diverge { .. }
        ));
        let mut omitted = rust;
        omitted.push(observe::OMITTED_COMMIT.into());
        assert!(omitted_at(&omitted, 3));
        assert!(!omitted_at(&omitted, 1));
        let lean = lines(&["== boot", "outcome ok", "== land", "outcome ok"]);
        assert!(matches!(compare(omitted, lean), Verdict::Diverge { .. }));
        let lean = lines(&[
            "== boot",
            "outcome ok",
            "== land",
            "outcome ok",
            "slot n true",
        ]);
        let mut rust = lean.clone();
        rust.push(observe::OMITTED_COMMIT.into());
        rust.push("untraced configuration moved".into());
        assert!(matches!(compare(rust, lean), Verdict::Diverge { .. }));
    }

    /// A binding the runner unset for passing an evaluation bound shows
    /// what the unbounded semantics does not: outside, from that step on.
    /// One unset for another trap shows what the semantics shows (none), so
    /// a difference there still diverges (LLP 1017.003 D3).
    #[test]
    fn a_binding_unset_for_a_bound_is_outside() {
        let lean = lines(&[
            "== boot",
            "outcome ok",
            "== tap \"go\"",
            "outcome ok",
            "view \"t\" \"x,x\"",
        ]);
        for (note, outside) in [
            (
                "# view 3 (site 1): text trapped Trap(IterationLimit { pc: 5 }): past the 65,536 list steps one evaluation may take; unset",
                true,
            ),
            (
                "# view 3 (site 1): text trapped Trap(TypeMismatch { pc: 5, op: Call }); unset",
                false,
            ),
        ] {
            let rust = lines(&[
                "== boot",
                "outcome ok",
                "== tap \"go\"",
                "outcome ok",
                note,
                "view \"t\" -",
            ]);
            let verdict = compare(rust, lean.clone());
            assert_eq!(
                matches!(verdict, Verdict::Unsupported(_)),
                outside,
                "{note}"
            );
            assert_eq!(
                matches!(verdict, Verdict::Diverge { .. }),
                !outside,
                "{note}"
            );
        }
    }

    #[test]
    fn a_missing_reply_does_not_supersede_an_earlier_unsupported_step() {
        let rust = lines(&[
            "== boot",
            "outcome ok",
            "== type \"mode\" \"grid\"",
            "outcome ok",
            "== clock +10",
            "outcome ok",
        ]);
        let lean = lines(&[
            "== boot",
            "outcome ok",
            "== type \"mode\" \"grid\"",
            "outcome refused",
            "# unsupported: a payload for a `select` control",
            "== clock +10",
            "outcome refused",
            "# refused: the oracle has no answer for load",
        ]);
        assert!(matches!(
            compare(rust.clone(), lean.clone()),
            Verdict::Unsupported(_)
        ));

        // Missing replies before the unsupported input still fail, even
        // when the two outcomes at that earlier step agree.
        let mut rust = rust;
        let mut lean = lean;
        for observation in [&mut rust, &mut lean] {
            observation.splice(2..2, lines(&["== tap \"initial\"", "outcome refused"]));
        }
        lean.insert(4, "# refused: the oracle has no answer for initial".into());
        assert!(matches!(
            compare(rust, lean),
            Verdict::Diverge { at: 4, .. }
        ));
    }

    /// A module's answer that moved off its boot fact by the step where the
    /// two first differ is the runner's state, outside the semantics; one
    /// that moves only after a difference does not hide it.
    #[test]
    fn a_moved_module_answer_is_outside_only_from_its_step() {
        let moved = format!(
            "{}: resource status no longer holds its boot answer",
            observe::MODULE_MOVED
        );
        let rust = |note_at: usize| {
            let mut v = lines(&[
                "== boot",
                "outcome ok",
                "resource status \"prompt\"",
                "== tap \"allow\"",
                "outcome ok",
                "resource status \"granted\"",
                "== tap \"go\"",
                "outcome ok",
                "resource status \"granted\"",
            ]);
            v.insert(note_at, moved.clone());
            v
        };
        let lean = lines(&[
            "== boot",
            "outcome ok",
            "resource status \"prompt\"",
            "== tap \"allow\"",
            "outcome ok",
            "resource status \"prompt\"",
            "== tap \"go\"",
            "outcome ok",
            "resource status \"prompt\"",
        ]);
        assert!(
            matches!(compare(rust(5), lean.clone()), Verdict::Unsupported(why) if why == moved)
        );
        assert!(matches!(
            compare(rust(8), lean),
            Verdict::Diverge { at: 5, .. }
        ));
    }

    #[test]
    fn a_list_refusal_is_outside_and_a_list_option_type_trap_still_diverges() {
        let lean = lines(&["== boot", "outcome ok", "== tap \"go\"", "outcome ok"]);
        for (reason, outside) in [
            (
                "# Instance(Collection(\"estimated item height must be positive and finite\")) in view 2 (site 1)",
                true,
            ),
            (
                "# Instance(Trap(RangeCount { pc: 5, non_finite: false })) in view 4 (site 3) list option estimatedItemHeight",
                true,
            ),
            (
                "# Instance(Trap(IterationLimit { pc: 5 })) in view 4 (site 3) list option estimatedItemHeight: past the 65,536 list steps",
                true,
            ),
            (
                "# Instance(Trap(TypeMismatch { pc: 5, op: Add })) in view 4 (site 3) list option estimatedItemHeight",
                false,
            ),
            (
                "# Instance(Trap(UnwrapNone { pc: 5 })) in view 4 (site 3) each subject",
                false,
            ),
        ] {
            let rust = lines(&[
                "== boot",
                "outcome ok",
                "== tap \"go\"",
                "outcome poisoned",
                reason,
            ]);
            let verdict = compare(rust, lean.clone());
            assert_eq!(
                matches!(verdict, Verdict::Unsupported(_)),
                outside,
                "{reason}: {verdict:?}"
            );
            assert_eq!(
                matches!(verdict, Verdict::Diverge { .. }),
                !outside,
                "{reason}: {verdict:?}"
            );
        }

        // A `due` task poisoning on a list refusal is folded into `== tap` on the
        // runner while Lean emits `== due`; the header mismatch is still outside.
        let rust_due = lines(&[
            "== boot",
            "outcome ok",
            "== tap \"go\"",
            "outcome poisoned",
            "# Poisoned",
            "ran task openBad poisoned",
            "# Instance(Collection(\"estimated item height must be positive and finite\")) in view 5 (site 4)",
        ]);
        let lean_due = lines(&[
            "== boot",
            "outcome ok",
            "== due",
            "outcome ok",
            "ran task openBad ok",
            "== tap \"go\"",
            "outcome ok",
        ]);
        assert!(matches!(
            compare(rust_due.clone(), lean_due.clone()),
            Verdict::Unsupported(_)
        ));
        assert!(matches!(
            compare(rust_due.clone(), rust_due.clone()),
            Verdict::Unsupported(_)
        ));
        let mut earlier_difference = lean_due.clone();
        earlier_difference[1] = "outcome refused".into();
        assert!(matches!(
            compare(rust_due.clone(), earlier_difference),
            Verdict::Diverge { at: 1, .. }
        ));
        let mut extra_before_boundary = lean_due;
        extra_before_boundary.insert(2, "view \"extra\" -".into());
        assert!(matches!(
            compare(rust_due, extra_before_boundary),
            Verdict::Diverge { at: 2, .. }
        ));
    }

    #[test]
    fn module_effects_observe_separately_from_host_commands_and_fold_due() {
        let source = "\
use setContentIndex, ContentDescription from \"@exact/search-index\"
use setAppShortcuts, ShortcutItem from \"@exact/quick-actions\"

component App
  state done = false
  state n = 1
  state d = 1
  action sync
    copyText(\"due\")
    setContentIndex(kind=\"due\", entries=[])
  action press
    copyText(\"press\")
    setAppShortcuts(shortcuts=[])
    done = true
  action broken
    setContentIndex(kind=\"never\", entries=[])
    n = n / (d - 1)
  task watch when not done key=done
    change(sync)
  view
    column
      button \"Go\" press=press testId=\"go\"
      button \"Break\" press=broken testId=\"break\"

test \"due and press\"
  tap \"go\"

test \"refused after due\"
  tap \"break\"
";
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../corpus/actions/shelf-module-effects.contract");
        let scripts = script::scripted("module effects", source, Some(&path)).unwrap();
        let observe = |s: &script::Scripted| {
            let plan = compile(&s.case).unwrap();
            let oracle = oracle::Oracle::for_case(&plan, &s.case);
            observe::run(plan, oracle, &s.case.events).0
        };
        let lines = observe(&scripts[0]);
        let steps = chunks(&lines);
        assert_eq!(steps[1][0], "== due");
        assert!(steps[1].contains(&"command copyText \"due\"".into()));
        assert!(steps[1].contains(&"effect setContentIndex {[],\"due\",none}".into()));
        assert!(!steps[1]
            .iter()
            .any(|l| l.starts_with("command setContentIndex")));
        assert!(steps[2].contains(&"command copyText \"press\"".into()));
        assert!(steps[2].contains(&"effect setAppShortcuts {[]}".into()));
        assert!(!steps[2]
            .iter()
            .any(|l| l.starts_with("effect setContentIndex")));
        let folded = fold_due(&lines);
        let step = chunks(&folded)[1];
        let cmds: Vec<&str> = step
            .iter()
            .filter(|l| l.starts_with("command ") || l.starts_with("effect "))
            .map(String::as_str)
            .collect();
        assert_eq!(
            cmds,
            [
                "command copyText \"due\"",
                "command copyText \"press\"",
                "effect setContentIndex {[],\"due\",none}",
                "effect setAppShortcuts {[]}",
            ]
        );
        // A refused handler after due effects moves nothing untraced and emits no effect.
        let broken = observe(&scripts[1]);
        let broken_steps = chunks(&broken);
        assert!(!broken_steps[2].iter().any(|l| l.starts_with("effect ")));
        assert!(!broken_steps[2].iter().any(|l| l == observe::OMITTED_COMMIT));
    }
}

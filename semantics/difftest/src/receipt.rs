//! Reproduction inputs and denominators for an app verification run.

use crate::{
    census::Census,
    property::{Count, Report},
    verify::Options,
};
use contract_syntax::{PropertyDecl, PropertyKind};
use exact_plan::Plan;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) struct Identity {
    app: String,
    tests: String,
    embedding: String,
    commit: String,
}
impl Identity {
    pub fn new(
        file: &Path,
        source: &str,
        files: &[PathBuf],
        program: &contract_syntax::File,
    ) -> Result<Self, String> {
        let hash = |bytes: &[u8]| format!("{:x}", Sha256::digest(bytes));
        let mut tests = Vec::new();
        let mut files: Vec<_> = files.iter().filter(|p| *p != file && p.is_file()).collect();
        files.sort();
        for path in files {
            tests.extend(std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?);
        }
        let embedding = contract::lean::lean_loaded_file(file, program, "app")
            .map(|s| hash(s.as_bytes()))
            .unwrap_or_else(|e| format!("unavailable ({e})"));
        let commit = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_else(|| "unknown".into());
        Ok(Self {
            app: hash(source.as_bytes()),
            tests: hash(&tests),
            embedding,
            commit,
        })
    }
}
#[derive(Default)]
pub(crate) struct Delivery {
    pub settle_bounds: usize,
    pub until_met: usize,
    pub until_not_met: usize,
    pub mutation_events: usize,
    pub mutation_bounds: usize,
    pub whole: usize,
    pub partial: Vec<String>,
    pub skipped: Vec<String>,
    pub walks: usize,
    /// Where the explore scripts and fresh walks launch the app, the root
    /// first: `/` and each test's leading `at`.
    pub locations: Vec<String>,
    pub stores: usize,
}
#[derive(Default)]
pub(crate) struct Semantics {
    pub reason: Option<String>,
    pub run: usize,
    pub agreed: usize,
    pub outside: Vec<String>,
    /// Scripts it diverged on or refused.
    pub diverged: usize,
    pub trace_disagreed: bool,
    pub seconds: f64,
    pub candidates: usize,
}
/// The web JS target's half (`--js`).
#[derive(Default)]
pub(crate) struct Js {
    /// Whether it ran every script: not without `--js`, nor when its run
    /// stopped.
    pub ran: bool,
    pub scripts: usize,
    pub agreed: usize,
    pub diverged: usize,
    pub outside: usize,
    /// Scripts it refused or failed to run.
    pub errors: usize,
    /// `always` line checks that were false.
    pub always_false: usize,
    /// The receipt's `js:` entry.
    pub summary: String,
}
/// Why a verification failed, by the name the JSON receipt gives it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Failure {
    /// A test failed on answers it supplied: an expectation was unmet, or the
    /// runner refused its boot or poisoned a commit.
    Test,
    /// A property was false on the runner, the semantics or the web JS target.
    Property,
    /// A refusal of class T.
    Refusal,
    /// The semantics diverged from the runner on a script, refused one, or
    /// did not reproduce a finding.
    Semantics,
    /// The web JS target diverged from the runner on a script, or refused or
    /// failed one.
    Js,
    /// The web JS target's run stopped before its end.
    JsIncomplete,
    /// The Lean type checker failed (`--types`).
    Types,
    /// A module's proofs did not build (`--prove`).
    Prove,
}
impl Failure {
    fn name(self) -> &'static str {
        match self {
            Self::Test => "test",
            Self::Property => "property",
            Self::Refusal => "refusal",
            Self::Semantics => "semantics",
            Self::Js => "js",
            Self::JsIncomplete => "js-incomplete",
            Self::Types => "types",
            Self::Prove => "prove",
        }
    }
}
/// A property's verdict over its lines' counts.
pub(crate) fn verdict(counts: &[Count]) -> &'static str {
    if counts.iter().any(|c| c.false_ > 0) {
        "false"
    } else if counts.iter().all(|c| c.checked > 0) {
        "held"
    } else if counts.iter().any(|c| c.counted > 0) {
        "counted only"
    } else {
        "not exercised"
    }
}
pub(crate) struct Receipt<'a> {
    pub file: &'a str,
    pub options: &'a Options,
    pub seed: u64,
    pub identity: &'a Identity,
    pub delivery: &'a Delivery,
    pub census: &'a Census,
    pub plan: &'a Plan,
    pub never: &'a BTreeSet<String>,
    pub properties: &'a [PropertyDecl],
    pub property_files: &'a [PathBuf],
    pub report: &'a Report,
    pub semantics: &'a Semantics,
    pub js: &'a Js,
    pub failures: &'a BTreeSet<Failure>,
    pub runner_seconds: f64,
    pub candidates: usize,
    pub precision: &'a crate::suggest::Precision,
}
/// The declared actions and clock actions, with those no script committed
/// and those no timer fired, by name, so a gate can hold coverage to a list.
struct Coverage {
    declared: usize,
    uncommitted: Vec<String>,
    clocks: usize,
    unfired: Vec<String>,
}
impl Receipt<'_> {
    pub fn print(&self) {
        let Self {
            identity: id,
            delivery: d,
            census: c,
            ..
        } = self;
        println!("verify receipt — reproduce: {}", self.command());
        println!(
            "  app sha256:{}  tests sha256:{}  embedding sha256:{}  exact2 {}",
            id.app, id.tests, id.embedding, id.commit
        );
        println!("  scripts: {} tests delivered ({} whole; {} in part: {}; {} skipped: {}), {} explored, {} walks", d.whole+d.partial.len(), d.whole, d.partial.len(), names(&d.partial), d.skipped.len(), names(&d.skipped), d.locations.len().max(1), d.walks);
        if d.locations.len() > 1 {
            println!("  launch locations: {}", d.locations.join(" "));
        }
        println!(
            "  delivery: {} settle bounds; {} test-clock advances, {} bounds",
            d.settle_bounds, d.mutation_events, d.mutation_bounds
        );
        println!(
            "  clock until: {} met, {} not met",
            d.until_met, d.until_not_met
        );
        println!("  steps: {} ({} with more than one commit; {} poisoned; {} with a commit the trace leaves out); stores: empty, {} seeded", c.steps, c.multiple, c.poisoned, c.omitted, d.stores);
        let coverage = self.coverage();
        println!(
            "  actions: committed {} of {} (never reached: {}); clock actions {} of {}",
            coverage.declared - coverage.uncommitted.len(),
            coverage.declared,
            names(&self.never.iter().cloned().collect::<Vec<_>>()),
            coverage.clocks - coverage.unfired.len(),
            coverage.clocks
        );
        println!(
            "  not committed: {}; clock actions not fired: {}",
            names(&coverage.uncommitted),
            names(&coverage.unfired)
        );
        let (mut held, mut false_, mut counted, mut idle) = (0, 0, 0, 0);
        let mut details = Vec::new();
        for ((p, file), counts) in self
            .properties
            .iter()
            .zip(self.property_files)
            .zip(&self.report.counts)
        {
            match verdict(counts) {
                "false" => false_ += 1,
                "held" => held += 1,
                "counted only" => counted += 1,
                _ => idle += 1,
            }
            for (i, c) in counts.iter().enumerate() {
                if matches!(p.kind, PropertyKind::After(_) | PropertyKind::Clock) || c.counted > 0 {
                    let scope = match &p.kind {
                        PropertyKind::After(a) => format!("after {a:?}"),
                        PropertyKind::Clock => "after clock".into(),
                        _ => format!("property {:?}", p.name),
                    };
                    let span = p.lines.get(i).map_or(p.span, |l| l.span);
                    details.push(format!(
                        "{scope} {}:{}:{}: {} counted only, {} checked",
                        crate::verify::show(file),
                        span.line,
                        span.col,
                        c.counted,
                        c.checked
                    ));
                }
            }
        }
        println!("  properties: {held} held, {false_} false, {counted} counted only, {idle} not exercised{}", if details.is_empty() { String::new() } else { format!(" ({})", details.join("; ")) });
        self.precision.print();
        let count = |class| c.classes.get(class).copied().unwrap_or(0);
        println!("  refusals: {} of the app's own (above); {} list (above); {} of class T; {} of the world's; {} limit; {} poisoned; {} cycle; {} value; {} unclassified", count("app"), count("list"), count("type"), count("world"), count("limit"), count("poisoned"), count("cycle"), count("value"), count("unclassified"));
        println!("  world: seeded oracle answering at once and never failing; tap, type, directed key presses, answer source, land and clock events; host key defaults and reload require a device; {}", crate::settle::HOST_WORLD);
        println!(
            "  semantics: {}; js: {}",
            self.semantics_entry(),
            self.js.summary
        );
    }
    /// The receipt for a tool (`--receipt-json`): what `print` says that a
    /// tool would check, by field, and why the run failed.
    pub fn json(&self) -> serde_json::Value {
        let Self {
            delivery: d,
            semantics: s,
            js,
            ..
        } = self;
        let coverage = self.coverage();
        let properties: Vec<_> = self
            .properties
            .iter()
            .zip(&self.report.counts)
            .map(|(p, counts)| serde_json::json!({ "name": p.name, "verdict": verdict(counts) }))
            .collect();
        serde_json::json!({
            "passed": self.failures.is_empty(),
            "failures": self.failures.iter().map(|f| f.name()).collect::<Vec<_>>(),
            "scripts": {
                "delivered": d.whole + d.partial.len(),
                "partial": d.partial,
                "skipped": d.skipped,
                "explored": d.locations.len().max(1),
                "walks": d.walks,
            },
            "locations": d.locations,
            "actions": {
                "declared": coverage.declared,
                "committed": coverage.declared - coverage.uncommitted.len(),
                "not_committed": coverage.uncommitted,
                "never_reached": self.never,
            },
            "clock_actions": {
                "declared": coverage.clocks,
                "fired": coverage.clocks - coverage.unfired.len(),
                "not_fired": coverage.unfired,
            },
            "properties": properties,
            "semantics": {
                "ran": s.reason.is_none(),
                "run": s.run,
                "agreed": s.agreed,
                "outside": s.outside.len(),
                "diverged": s.diverged,
                "summary": self.semantics_entry(),
            },
            "js": {
                "ran": js.ran,
                "scripts": js.scripts,
                "agreed": js.agreed,
                "diverged": js.diverged,
                "outside": js.outside,
                "errors": js.errors,
                "summary": js.summary,
            },
        })
    }
    fn command(&self) -> String {
        let o = self.options;
        let mut command = format!("contract verify {}", shell(self.file));
        for test in o.tests.iter().flatten() {
            command.push(' ');
            command.push_str(&shell(&crate::verify::show(test)));
        }
        command.push_str(&format!(
            " --walks {} --steps {} --walk-seed 0x{:016x} --confirm {}",
            o.walks, o.steps, self.seed, o.confirm
        ));
        if o.runner_only {
            command.push_str(" --runner-only");
        }
        if o.js {
            command.push_str(" --js");
        }
        if o.types {
            command.push_str(" --types");
        }
        if let Some(module) = &o.prove {
            command.push_str(&format!(" --prove {}", shell(module)));
        }
        command
    }
    fn coverage(&self) -> Coverage {
        let c = self.census;
        let declared: BTreeSet<_> = self
            .plan
            .actions
            .iter()
            .map(|a| self.plan.str(a.name))
            .collect();
        let clocks: BTreeSet<_> = self
            .plan
            .timers
            .iter()
            .map(|t| self.plan.str(self.plan.action(t.action).name))
            .collect();
        Coverage {
            declared: declared.len(),
            uncommitted: declared
                .iter()
                .filter(|a| !c.committed.contains(**a))
                .map(|a| a.to_string())
                .collect(),
            clocks: clocks.len(),
            unfired: clocks
                .iter()
                .filter(|a| !c.tasks.contains(**a))
                .map(|a| a.to_string())
                .collect(),
        }
    }
    /// The receipt's `semantics:` entry: whether the semantics ran, what it
    /// agreed on, and what each half cost.
    fn semantics_entry(&self) -> String {
        let s = self.semantics;
        let cost = format!(
            "runner {:.3}s; semantics {:.3}s; shrink candidates: {} runner, {} two-engine",
            self.runner_seconds, s.seconds, self.candidates, s.candidates
        );
        if let Some(reason) = &s.reason {
            format!("did not run: {reason}; {cost}")
        } else {
            let outside: BTreeSet<_> = s.outside.iter().cloned().collect();
            format!("agreed on {} of {} scripts, {} outside ({}); configurations {} advance on every step; {cost}", s.agreed, s.run, s.outside.len(), names(&outside.into_iter().collect::<Vec<_>>()), if s.trace_disagreed { "did not match" } else { "matched" })
        }
    }
}
fn names(values: &[String]) -> String {
    if values.is_empty() {
        "none".into()
    } else {
        values.join("; ")
    }
}
fn shell(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
    {
        s.into()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

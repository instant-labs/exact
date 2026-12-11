//! App properties and refusal findings under the seeded oracle. Search and
//! shrinking run on the runner before Lean confirms authored scripts, findings
//! and a walk sample. The last output is the reproducing receipt.

use crate::receipt::{Failure, Js};
use crate::script::{Case, Event, Scripted};
use crate::{leanrun, oracle, work_dir, Verdict};
use contract_syntax::Span;
use std::path::{Path, PathBuf};
use std::process::Command;

/// What to run besides the differential run.
pub struct Options {
    /// The Lean type checker on the program.
    pub types: bool,
    /// Run delivery, expectations, the refusal census and coverage without Lean.
    pub runner_only: bool,
    /// Compare all search scripts on the web JS target and check `always`.
    pub js: bool,
    /// Regenerate this module's embedding and build its proofs.
    pub prove: Option<String>,
    /// Number of adaptive walks.
    pub walks: usize,
    /// Maximum chosen events per walk, including landings but excluding automatic clocks.
    pub steps: usize,
    /// Seed for walk selection; defaults to the app path.
    pub walk_seed: Option<u64>,
    /// Whether the explore script and the fresh walks boot at `/` besides
    /// each test's launch location. A caller that splits an app's test files
    /// between runs leaves it to one of them; a run whose tests name no
    /// location still boots at `/`.
    pub root_location: bool,
    /// Walks to confirm with Lean.
    pub confirm: usize,
    /// Where to write the receipt as JSON too, for a tool to read.
    pub receipt_json: Option<PathBuf>,
    /// The files whose `test` blocks and properties run, in place of the
    /// program and the test files beside it (`test_files`); the program's
    /// own run only when it is named. A caller that splits an app's test
    /// files between runs names each run's share.
    pub tests: Option<Vec<PathBuf>>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            types: false,
            runner_only: false,
            js: false,
            prove: None,
            walks: 20,
            steps: 40,
            walk_seed: None,
            root_location: true,
            confirm: 2,
            receipt_json: None,
            tests: None,
        }
    }
}

#[derive(Clone)]
struct Located {
    scripted: Scripted,
    steps: Vec<(PathBuf, Span)>,
}
struct Found {
    located: Located,
    observation: Vec<String>,
    recorded: Option<crate::js::Recorded>,
    predicate: crate::finding::Predicate,
    store_only: bool,
}

/// The program at `file` with its map, or a `REFUSED` line for each
/// independent refusal, as `contract build` prints them: the first alone
/// can be a consequence of a later one.
fn compiled(
    file: &Path,
    source: &str,
) -> Result<(exact_plan::Plan, contract::SourceMap), Vec<String>> {
    contract::compile_path_source_all(file, source, true)
        .map(|(plan, map)| (plan, map.expect("map requested")))
        .map_err(|refusals| {
            refusals
                .iter()
                .map(|e| format!("REFUSED {}: {e}", show(file)))
                .collect()
        })
}

/// Search on the runner, shrink its findings, then confirm with the semantics.
pub fn run(file: &Path, options: &Options) -> Result<bool, String> {
    use std::{collections::BTreeSet, time::Instant};
    let started = Instant::now();
    let file = file
        .canonicalize()
        .map_err(|e| format!("{}: {e}", file.display()))?;
    let source = std::fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let (plan, map) = match compiled(&file, &source) {
        Ok(compiled) => compiled,
        Err(refusals) => {
            for line in refusals {
                println!("{line}");
            }
            return Ok(false);
        }
    };
    let (program_file, expanded) = contract::property_program(&file).map_err(|es| {
        es.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    leanrun::CACHE.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut ok = true;
    let mut property_files = Vec::new();
    let mut properties = Vec::new();
    let mut authored = Vec::new();
    let files = match &options.tests {
        Some(named) => named
            .iter()
            .map(|p| {
                p.canonicalize()
                    .map_err(|e| format!("{}: {e}", p.display()))
            })
            .collect::<Result<Vec<_>, _>>()?,
        None => test_files(&file),
    };
    for path in &files {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            // The files beside the program include its own test file whether it exists or not; a
            // file the caller names must be read.
            Err(e) if options.tests.is_none() && e.kind() == std::io::ErrorKind::NotFound => {
                continue
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        match contract_syntax::parse(&text) {
            Ok(parsed) => {
                if let Err(errors) = contract::check_test_substitutes(&file, &parsed, Some(&plan)) {
                    for e in errors {
                        println!("SCRIPT {}:{e}", show(path));
                    }
                    ok = false;
                }
                let tests = contract::tests_with_defaults(parsed.tests, &parsed.launch);
                let mut declarations = parsed.properties;
                for test in &tests {
                    if let Err(e) = crate::script::check_answers(&plan, test) {
                        println!("SCRIPT {}:{e}", show(path));
                        ok = false;
                    }
                }
                if !declarations.is_empty() {
                    if let Err(errors) =
                        contract::check_properties(&program_file, &expanded, &mut declarations)
                    {
                        for e in errors {
                            println!("PROPERTY REFUSED {}:{e}", show(path));
                        }
                        ok = false;
                    }
                }
                property_files.extend(declarations.iter().map(|_| path.clone()));
                properties.extend(declarations);
                authored.push((path.clone(), tests));
            }
            Err(e) => {
                println!("SCRIPT {}:{e}", show(path));
                ok = false;
            }
        }
    }
    if !ok {
        return Ok(false);
    }
    let identity = crate::receipt::Identity::new(&file, &source, &files, &program_file)?;
    let mut failures = BTreeSet::new();
    // Typed values come from the tests, then from the literals of the
    // Contract files the program compiles, then from the generator.
    let sources = program_sources(&file, &source);
    let inputs = crate::walk::Inputs::new(
        &sources,
        authored.iter().flat_map(|(_, t)| t.iter().cloned()),
    );
    let seed = options
        .walk_seed
        .unwrap_or_else(|| crate::seed_of(&show(&file)));
    println!(
        "undeliverable parser step kinds: {}",
        crate::script::undeliverable_kinds()
    );
    println!("delivered forms: tap press without modifiers; type replacement; type key press at a box or text without press (its handlers; no default); answer source; clock +N, data, settle, until state (fields, indices and a list's length included); leading size (no layout), prefer platform and at (the launch location); expect (host-only reads omitted)");
    let mut delivery = crate::receipt::Delivery::default();
    let mut located = Vec::new();
    // Each phase below runs its scripts side by side and takes their results
    // in script order: nothing printed or counted depends on `jobs`.
    let jobs = crate::jobs();
    let authored: Vec<_> = authored
        .iter()
        .flat_map(|(test_file, tests)| tests.iter().map(move |t| (test_file, t)))
        .collect();
    let scripts = crate::side_by_side(authored.len(), jobs, |i| {
        let (test_file, t) = authored[i];
        crate::script::test_case_for_host(
            &show(test_file),
            &source,
            Some(&file),
            t,
            Some(&plan),
            options.js,
        )
    });
    // Where the tests launch the app: fresh walks and the explore script boot
    // at each, the root first, so an app whose screens are routes is walked
    // on them and not only at `/`.
    let mut locations = if options.root_location {
        vec!["/".to_string()]
    } else {
        Vec::new()
    };
    let mut delivered = Vec::new();
    for (&(test_file, t), scripted) in authored.iter().zip(scripts) {
        let scripted = scripted?;
        if !locations.contains(&scripted.case.location) {
            locations.push(scripted.case.location.clone());
        }
        let d = &scripted.delivery;
        delivery.settle_bounds += d.settle_bounds;
        delivery.until_met += d.until_met;
        if let Some((_, kind, _)) = &d.stopped {
            delivery.until_not_met += usize::from(kind == "clock until (not met)");
        }
        delivery.mutation_events += d.mutation_events;
        delivery.mutation_bounds += d.mutation_bounds;
        let expansion = if let Some(path) = &d.expansion {
            format!("; settle expanded to {} events ({} bounded); test clock {} advances ({} bounded); kept: {}",
                d.settle_events.unwrap_or(0), d.settle_bounds, d.mutation_events, d.mutation_bounds,
                path.display())
        } else {
            String::new()
        };
        if let Some((span, kind, why)) = &d.stopped {
            let skip = d.taken == 0 && scripted.case.events.is_empty();
            let summary = format!("{:?} stopped at {kind}", t.name);
            if skip {
                delivery.skipped.push(summary);
            } else {
                delivery.partial.push(summary);
                delivered.push(located.len());
            }
            println!(
                "{} {}: stopped at {}: {kind}: {why}{expansion}",
                if skip { "SKIP" } else { "PART" },
                scripted.case.name,
                at_span(test_file, *span)
            );
        } else {
            delivery.whole += 1;
            println!("WHOLE {}{expansion}", scripted.case.name);
            delivered.push(located.len());
        }
        let steps = d.events.iter().map(|s| (test_file.clone(), *s)).collect();
        located.push(Located { scripted, steps });
    }
    if locations.is_empty() {
        locations.push("/".to_string());
    }
    let tests = located.len();
    let explores = crate::side_by_side(locations.len(), jobs, |i| {
        crate::explore_for_host(
            &show(&file),
            &source,
            Some(&file),
            Some(&plan),
            &locations[i],
            options.js,
        )
    });
    for explored in explores {
        delivery.mutation_events += explored.delivery.mutation_events;
        delivery.mutation_bounds += explored.delivery.mutation_bounds;
        located.push(Located {
            scripted: explored,
            steps: Vec::new(),
        });
    }
    let explored = locations.len();
    delivery.locations = locations;
    // Each fresh walk boots at the next launch location in turn.
    let bases: Vec<_> = (0..explored)
        .map(|i| located[tests + i].scripted.case.clone())
        .collect();
    // Each script's run as the JS check replays it (`--js`), beside its observation.
    let record = |case: &Case, data: &oracle::Oracle, observation: &[String]| {
        options
            .js
            .then(|| crate::js::record(&plan, case, data, observation))
    };
    let web = std::sync::Arc::new(crate::launch::WebApp::for_file(&file));
    let (mut recorded, mut observations, mut expect_results, mut ownership) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (r, o, e, own) in crate::side_by_side(located.len(), jobs, |i| {
        let scripted = &located[i].scripted;
        let mut oracle = oracle::Oracle::for_case(&plan, &scripted.case);
        oracle.web = (i < tests).then(|| std::sync::Arc::clone(&web));
        let (lines, data, expect) = crate::run_expectations(scripted, &plan, oracle);
        let own = (
            data.test_owns_data(),
            data.note_reason(),
            data.ownership_error(),
        );
        debug_assert_eq!(own.0, own.1.is_none());
        (record(&scripted.case, &data, &lines), lines, expect, own)
    }) {
        recorded.push(r);
        observations.push(o);
        expect_results.push(e);
        ownership.push(own);
    }
    let mut rendered = BTreeSet::new();
    let mut walk_census = crate::census::Census::default();
    // Every walk's seed, drawn in walk order before any walk runs.
    let mut rng = crate::rng::Rng::new(seed);
    let seeds: Vec<u64> = (0..options.walks).map(|_| rng.next_u64()).collect();
    let walks = crate::side_by_side(options.walks, jobs, |i| {
        let prefix = if i % 2 == 1 && !delivered.is_empty() {
            Some(&located[delivered[(i / 2) % delivered.len()]].scripted.case)
        } else {
            None
        };
        let base = &bases[(i / 2) % bases.len()];
        let (walk, driver) =
            crate::walk::generate(&plan, base, prefix, seeds[i], i, options.steps, &inputs);
        (
            record(&walk.scripted.case, driver.oracle(), &walk.observation),
            walk,
        )
    });
    for (run, walk) in walks {
        delivery.mutation_events += walk.scripted.delivery.mutation_events;
        delivery.mutation_bounds += walk.scripted.delivery.mutation_bounds;
        rendered.extend(walk.rendered);
        walk_census.observe(&walk.observation);
        recorded.push(run);
        observations.push(walk.observation);
        located.push(Located {
            scripted: walk.scripted,
            steps: Vec::new(),
        });
    }
    delivery.walks = options.walks;
    let originals = located.len();
    if plan.slots.iter().any(|s| s.is_persisted()) {
        let stored = crate::side_by_side(originals, jobs, |i| {
            let scripted = crate::stored_variant(&located[i].scripted);
            let (lines, actions, driver) = stored_run(&plan, &scripted.case, i >= tests + explored);
            let run = record(&scripted.case, driver.oracle(), &lines);
            (run, scripted, lines, actions)
        });
        for (i, (run, scripted, lines, actions)) in stored.into_iter().enumerate() {
            rendered.extend(actions);
            if i >= tests + explored {
                walk_census.observe(&lines);
            }
            recorded.push(run);
            observations.push(lines);
            let steps = located[i].steps.clone();
            located.push(Located { scripted, steps });
            delivery.stores += 1;
        }
    }
    let mut census = crate::census::Census::default();
    let mut totals = crate::property::Report::new(&properties);
    let mut suggestions = crate::suggest::Suggestions::new(&plan, &program_file, &expanded);
    let mut found = Vec::new();
    let mut candidates = 0;
    for (i, (l, rust)) in located.iter().zip(&observations).enumerate() {
        let case = &l.scripted.case;
        let (own_data, reason, web_err) = if i < tests {
            let (own, r, e) = &ownership[i];
            (*own, r.as_deref(), e.as_deref())
        } else {
            (false, None, None)
        };
        let poison = own_data.then(|| authored_failure(rust)).flatten();
        let failed = poison.is_some() || matches!(expect_results.get(i), Some(Err(_)));
        if let (true, Some(e)) = (failed, web_err) {
            println!("REFUSED {}: {e}", show(&file));
            failures.insert(Failure::Test);
        } else {
            if let Some(failure) = &poison {
                println!("{}", format_authored_failure(case, &l.steps, failure, &map));
                failures.insert(Failure::Test);
            }
            // A walk and a stored variant carry no expectation, so only the
            // scripts run with theirs above have a result.
            if let Some(Err(unmet)) = expect_results.get(i) {
                if poison.as_ref().is_none_or(|f| unmet.step < f.event) {
                    if own_data {
                        println!("FAIL {}: {unmet}", case.name);
                        failures.insert(Failure::Test);
                    } else {
                        println!(
                            "NOTE {}: {}, {}",
                            case.name,
                            reason.unwrap_or("with the oracle's data"),
                            unmet.summary
                        );
                    }
                }
            }
        }
        census.observe(rust);
        totals.merge(&crate::property::evaluate(&properties, rust));
        suggestions.observe(rust);
        for predicate in crate::finding::predicates(&properties, rust) {
            let store_only = i >= originals
                && !observations[..originals]
                    .iter()
                    .any(|o| predicate.holds(&properties, o));
            let shrunk = crate::shrink::runner(
                &plan,
                &l.scripted.case,
                rust,
                |lines| predicate.holds(&properties, lines),
                |lines| suggestions.observe(lines),
            );
            candidates += shrunk.candidates;
            let steps = shrunk
                .kept
                .iter()
                .filter_map(|i| l.steps.get(*i).cloned())
                .collect();
            // An unshrunk finding is its script, run already.
            let rerecorded = match &shrunk.driver {
                Some(driver) => record(&shrunk.case, driver.oracle(), &shrunk.observation),
                None => recorded[i].clone(),
            };
            let scripted = Scripted {
                case: shrunk.case,
                items: Vec::new(),
                delivery: Default::default(),
            };
            found.push(Found {
                located: Located { scripted, steps },
                observation: shrunk.observation,
                recorded: rerecorded,
                predicate,
                store_only,
            });
        }
    }
    if !census.passed() {
        failures.insert(Failure::Refusal);
    }
    if !totals.passed() {
        failures.insert(Failure::Property);
    }
    let runner_seconds = started.elapsed().as_secs_f64();
    println!(
        "runner: {:.3}s; {} search scripts; {} findings; {candidates} shrink candidates",
        runner_seconds,
        located.len(),
        found.len()
    );
    let mut semantics = crate::receipt::Semantics::default();
    if options.runner_only || !lean_available() {
        semantics.reason = Some(if options.runner_only {
            "--runner-only".into()
        } else {
            "lake is unavailable; install Lean as semantics/README.md, Lean describes".into()
        });
        for f in &found {
            print_finding(f, &properties, &property_files, &plan, &map, None);
        }
    } else {
        let then = Instant::now();
        leanrun::build()?;
        let mut selected: Vec<Located> = located[..tests + explored].to_vec();
        selected.extend(
            located[tests + explored..originals]
                .iter()
                .take(options.confirm)
                .cloned(),
        );
        let finding_start = selected.len();
        let mut confirmed = Vec::new();
        for (idx, f) in found.iter().enumerate() {
            // A finding first observed in the refusing step has no Lean
            // configuration to confirm it (LLP 1151 D5).
            if crate::list_boundary(&f.observation)
                .is_some_and(|(prefix, _)| !f.predicate.holds(&properties, prefix))
            {
                print_finding(f, &properties, &property_files, &plan, &map, None);
            } else {
                confirmed.push(idx);
                selected.push(f.located.clone());
            }
        }
        let cases = selected.iter().map(|l| l.scripted.case.clone()).collect();
        let outcomes = crate::check_with(cases, 16, "verify", Some(&plan))?;
        semantics.run = outcomes.len();
        for (i, (o, l)) in outcomes.iter().zip(&selected).enumerate() {
            if let Some((rust, lean)) = &o.observations {
                suggestions.observe(rust);
                let lean = crate::list_boundary(rust).map_or(lean.as_slice(), |(prefix, _)| {
                    crate::step_prefix(lean, prefix)
                });
                semantics.trace_disagreed |= lean.iter().any(|l| l == "trace disagrees");
                if i >= finding_start {
                    let f = &found[confirmed[i - finding_start]];
                    if !f.predicate.holds(&properties, lean) {
                        failures.insert(Failure::Semantics);
                    }
                    print_finding(f, &properties, &property_files, &plan, &map, Some(lean));
                }
                let matched = crate::property::evaluate(&properties, lean);
                let runner = crate::property::evaluate(&properties, rust);
                for f in &matched.failures {
                    if !runner
                        .failures
                        .iter()
                        .any(|r| r.property == f.property && r.line == f.line && r.step == f.step)
                    {
                        failures.insert(Failure::Property);
                        totals.counts[f.property][f.line].false_ += 1;
                        print_property(
                            &plan,
                            &properties,
                            &property_files,
                            f,
                            l,
                            &map,
                            rust,
                            Some(lean),
                            true,
                        );
                    }
                }
            }
            match &o.verdict {
                Verdict::Agree => semantics.agreed += 1,
                Verdict::Unsupported(why) => {
                    semantics.outside.push(why.clone());
                    println!("OUTSIDE {}: {why}", o.case.name);
                }
                Verdict::Refused(e) | Verdict::Emit(e) => {
                    failures.insert(Failure::Semantics);
                    semantics.diverged += 1;
                    println!("REFUSED {}: {e}", o.case.name);
                }
                Verdict::Expectation(e) => {
                    println!("NOTE {}: {e}", o.case.name);
                }
                Verdict::Diverge { at, rust, lean, .. } => {
                    failures.insert(Failure::Semantics);
                    semantics.diverged += 1;
                    println!(
                        "DIVERGE {}\n{}",
                        o.case.name,
                        locate(&plan, &o.case, &l.steps, &map, *at, rust, lean)
                    );
                    let (case, cost) = crate::shrink::divergence(
                        &o.case,
                        "verify-shrink",
                        Some(&plan),
                        |lines| suggestions.observe(lines),
                    )?;
                    semantics.candidates += cost;
                    let shrunk =
                        crate::check_with(vec![case], 1, "verify-shrunk", Some(&plan))?.remove(0);
                    if let Some((rust, lean)) = &shrunk.observations {
                        suggestions.observe(rust);
                        save_case(&shrunk.case, rust, Some(lean), &format!("divergence-{i}"))?;
                    }
                    println!(
                        "  shrunk: {} -> {} events; {cost} two-engine candidates",
                        o.case.events.len(),
                        shrunk.case.events.len()
                    );
                }
            }
        }
        if options.types && !types(&file)? {
            failures.insert(Failure::Types);
        }
        if let Some(module) = &options.prove {
            if !prove(&file, module)? {
                failures.insert(Failure::Prove);
            }
        }
        semantics.seconds = then.elapsed().as_secs_f64();
    }
    let js = if options.js {
        let runs = (observations.iter().zip(&recorded))
            .chain(found.iter().map(|f| (&f.observation, &f.recorded)))
            .map(|(lines, run)| (&lines[..], run.as_ref().expect("recorded under --js")))
            .collect::<Vec<_>>();
        verify_js(&located, &found, &runs, &properties, &property_files, &map)
    } else {
        Js {
            summary: "not run".into(),
            ..Default::default()
        }
    };
    if options.js && !js.ran {
        failures.insert(Failure::JsIncomplete);
    }
    if js.diverged + js.errors > 0 {
        failures.insert(Failure::Js);
    }
    if js.always_false > 0 {
        failures.insert(Failure::Property);
    }
    print_properties(&properties, &property_files, &totals);
    println!(
        "commit kinds the trace leaves out: {}",
        crate::observe::OMITTED_KINDS.join(", ")
    );
    println!("world: {}", crate::settle::HOST_WORLD);
    let precision = suggestions.print(&properties, &program_file, &expanded)?;
    let never = rendered
        .difference(&walk_census.attempted)
        .cloned()
        .collect();
    let receipt = crate::receipt::Receipt {
        file: &show(&file),
        options,
        seed,
        identity: &identity,
        delivery: &delivery,
        census: &census,
        plan: &plan,
        never: &never,
        properties: &properties,
        property_files: &property_files,
        report: &totals,
        semantics: &semantics,
        js: &js,
        failures: &failures,
        runner_seconds,
        candidates,
        precision: &precision,
    };
    receipt.print();
    if let Some(path) = &options.receipt_json {
        std::fs::write(path, receipt.json().to_string())
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(failures.is_empty())
}

/// A stored variant's run: its observation, the actions its controls named
/// at any step when it is a walk's (`walk`), and the driver that ran it.
fn stored_run(
    plan: &exact_plan::Plan,
    case: &Case,
    walk: bool,
) -> (
    Vec<String>,
    std::collections::BTreeSet<String>,
    crate::observe::Driver,
) {
    let (mut driver, mut lines) =
        crate::observe::Driver::new(plan.clone(), oracle::Oracle::for_case(plan, case));
    let mut actions = std::collections::BTreeSet::new();
    let mut render = |driver: &crate::observe::Driver| {
        for control in driver.controls().into_iter().filter(|_| walk) {
            actions.extend(
                control
                    .press
                    .into_iter()
                    .chain(control.input)
                    .chain(control.key_actions),
            );
        }
    };
    render(&driver);
    for event in &case.events {
        lines.extend(driver.step(event));
        render(&driver);
    }
    (lines, actions, driver)
}

fn verify_js(
    located: &[Located],
    found: &[Found],
    runs: &[crate::js::Run],
    properties: &[contract_syntax::PropertyDecl],
    files: &[PathBuf],
    map: &contract::SourceMap,
) -> Js {
    use crate::js::{self, JsVerdict};
    use contract_syntax::PropertyKind;
    let unchecked: usize = properties
        .iter()
        .filter(|p| p.kind != PropertyKind::Always)
        .map(|p| p.lines.len().max(1))
        .sum();
    let scope = format!("{unchecked} lines not checked (after, its frames and commands, and never refuses); no JS commit trace");
    let started = std::time::Instant::now();
    let run = || -> Result<Js, String> {
        let compiler = js::build()?;
        let selected: Vec<_> = located
            .iter()
            .chain(found.iter().map(|f| &f.located))
            .collect();
        let cases: Vec<_> = selected.iter().map(|l| l.scripted.case.clone()).collect();
        let verdicts = js::check_recorded(&compiler, &cases, runs, 16, "verify")?;
        // Its verdict is the counts below.
        js::report(&compiler, &cases, &verdicts, None, false, true, true)?;
        let always: Vec<_> = properties
            .iter()
            .filter(|p| p.kind == PropertyKind::Always)
            .cloned()
            .collect();
        let always_files: Vec<_> = properties
            .iter()
            .zip(files)
            .filter(|(p, _)| p.kind == PropertyKind::Always)
            .map(|(_, f)| f.clone())
            .collect();
        let mut totals = crate::property::Report::new(&always);
        let (mut agree, mut diverge, mut outside, mut errors) = (0, 0, 0, 0);
        for (l, verdict) in selected.iter().zip(&verdicts) {
            let observation = match verdict {
                JsVerdict::Agree { js } => {
                    agree += 1;
                    Some(js)
                }
                JsVerdict::Diverge { js, .. } => {
                    diverge += 1;
                    Some(js)
                }
                JsVerdict::Outside { js, .. } => {
                    outside += 1;
                    Some(js)
                }
                JsVerdict::Refused(_) | JsVerdict::Error(_) => {
                    errors += 1;
                    None
                }
            };
            let Some(observation) = observation else {
                continue;
            };
            let report = crate::property::evaluate(&always, observation);
            totals.merge(&report);
            for failure in &report.failures {
                let p = &always[failure.property];
                let line = &p.lines[failure.line];
                println!(
                    "PROPERTY {:?} is false on web JS\n  property line: {}\n  script: {}",
                    p.name,
                    at_span(&always_files[failure.property], line.span),
                    l.scripted.case.name
                );
                if failure.step == 0 {
                    println!("  at boot");
                } else {
                    println!(
                        "  at step {}: {}{}",
                        failure.step,
                        l.scripted.case.events[failure.step - 1].label(),
                        l.steps
                            .get(failure.step - 1)
                            .map(|(f, s)| format!(" ({})", at_span(f, *s)))
                            .unwrap_or_default()
                    );
                }
                if let contract_syntax::PropertyForm::Hold { name, .. } = &line.form {
                    if let Some((f, span)) = map.declared(name) {
                        println!("  {name} is declared at {}", at_span(f, span));
                    }
                }
                println!("  js: {}", readable(&failure.observed));
                if let Some(previous) = &failure.previous {
                    println!("  before js: {}", readable(previous));
                }
                let dir = work_dir().join("failures");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let stem = dir.join(format!(
                    "{}-js-property-{:x}",
                    std::process::id(),
                    crate::seed_of(&l.scripted.case.name)
                ));
                std::fs::write(stem.with_extension("contract"), &l.scripted.case.source)
                    .map_err(|e| e.to_string())?;
                std::fs::write(
                    stem.with_extension("events"),
                    l.scripted
                        .case
                        .events
                        .iter()
                        .map(Event::label)
                        .collect::<Vec<_>>()
                        .join("\n"),
                )
                .map_err(|e| e.to_string())?;
                std::fs::write(stem.with_extension("js.txt"), observation.join("\n"))
                    .map_err(|e| e.to_string())?;
                println!("  kept: {}.{{contract,events,js.txt}}", stem.display());
            }
        }
        let checked: usize = totals.counts.iter().flatten().map(|c| c.checked).sum();
        let false_: usize = totals.counts.iter().flatten().map(|c| c.false_).sum();
        let counted: usize = totals.counts.iter().flatten().map(|c| c.counted).sum();
        Ok(Js {
            ran: true,
            scripts: cases.len(),
            agreed: agree,
            diverged: diverge,
            outside,
            errors,
            always_false: false_,
            summary: format!("{agree} of {} scripts agreed; {diverge} diverged; {outside} outside; {errors} errors; always: {checked} line checks, {false_} false, {counted} counted only", cases.len()),
        })
    };
    let mut js = run().unwrap_or_else(|e| {
        println!("ERROR-JS {e}");
        Js {
            summary: format!("did not complete: {}", e.lines().next().unwrap_or(&e)),
            ..Default::default()
        }
    });
    js.summary = format!(
        "{}; {scope}; {:.3}s",
        js.summary,
        started.elapsed().as_secs_f64()
    );
    js
}

fn print_finding(
    f: &Found,
    properties: &[contract_syntax::PropertyDecl],
    files: &[PathBuf],
    plan: &exact_plan::Plan,
    map: &contract::SourceMap,
    lean: Option<&[String]>,
) {
    let case = &f.located.scripted.case;
    println!(
        "FINDING {} ({} events, oracle seed 0x{:016x})",
        case.name,
        case.events.len(),
        case.seed.unwrap_or_else(|| crate::seed_of(&case.name))
    );
    if f.store_only {
        println!(
            "  false from a store holding {}",
            readable(&crate::finding::store(plan, case))
        );
    }
    let disagrees = lean.is_some_and(|lines| !f.predicate.holds(properties, lines));
    match &f.predicate {
        crate::finding::Predicate::Property(p, l) => {
            if let Some(failure) = crate::property::evaluate(properties, &f.observation)
                .failures
                .iter()
                .find(|v| v.property == *p && v.line == *l)
            {
                print_property(
                    plan,
                    properties,
                    files,
                    failure,
                    &f.located,
                    map,
                    &f.observation,
                    lean,
                    disagrees,
                );
            }
        }
        crate::finding::Predicate::Refusal { class, action } => {
            if let Some(refusal) = crate::census::Census::default()
                .observe(&f.observation)
                .iter()
                .find(|v| v.class == *class && crate::finding::action_of(&v.line) == *action)
            {
                let location = locate(
                    plan,
                    case,
                    &f.located.steps,
                    map,
                    refusal.at,
                    &f.observation,
                    &[],
                );
                let location = location.split("  runner:").next().unwrap_or(&location);
                let site_line = reason_site(&refusal.reason, map)
                    .map(|site| format!("  {site}\n"))
                    .unwrap_or_default();
                println!(
                    "REFUSED {} ({class}){}:\n{}{site_line}  {}\n  # {}",
                    case.name,
                    if disagrees {
                        "; DIVERGE (the finding differs between runner and Lean)"
                    } else {
                        ""
                    },
                    location,
                    refusal.line,
                    refusal.reason
                );
                if let Err(e) = save_case(case, &f.observation, lean, "refusal") {
                    println!("  could not keep observation: {e}");
                }
            }
        }
    }
}

fn save_case(
    case: &Case,
    rust: &[String],
    lean: Option<&[String]>,
    tag: &str,
) -> Result<(), String> {
    let dir = work_dir().join("failures");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stem = dir.join(format!(
        "{}-{tag}-{:x}",
        std::process::id(),
        crate::seed_of(&case.name)
    ));
    let mut facts = format!(
        "{}\noracle seed: 0x{:016x}\nstored: {}\nlaunch: {:?}",
        case.name,
        case.seed.unwrap_or_else(|| crate::seed_of(&case.name)),
        case.stored,
        case.launch
    );
    for (source, json) in &case.answers {
        facts.push_str(&format!("\nanswer source {source} with {json}"));
    }
    for (extension, text) in [
        ("contract", case.source.clone()),
        (
            "events",
            case.events
                .iter()
                .map(Event::label)
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        ("rust.txt", rust.join("\n")),
        ("case.txt", facts),
    ] {
        std::fs::write(stem.with_extension(extension), text).map_err(|e| e.to_string())?;
    }
    if let Some(lean) = lean {
        std::fs::write(stem.with_extension("lean.txt"), lean.join("\n"))
            .map_err(|e| e.to_string())?;
    }
    println!(
        "  kept: {}.{{contract,events,rust.txt,case.txt{}}}",
        stem.display(),
        if lean.is_some() { ",lean.txt" } else { "" }
    );
    Ok(())
}

fn lean_available() -> bool {
    Command::new(leanrun::lake())
        .arg("--version")
        .current_dir(leanrun::project())
        .output()
        .is_ok_and(|o| o.status.success())
}

/// The files whose `test` blocks run: the program, `<stem>.test.contract`
/// beside it, and for an app's `app.contract` every other root
/// `*.test.contract` then `tests/*.test.contract` in name order (an app's
/// tests split by area under the line cap; scripts/app.mjs `authoredTests`).
/// The Contract sources the program at `file` compiles: the root `source`
/// first, then the other `.contract` files in its source graph in graph order
/// (skipping `exact:` built-ins and non-Contract files such as designs,
/// strings tables and icons).
fn program_sources(file: &Path, source: &str) -> String {
    let root = file.canonicalize().unwrap_or_else(|_| file.to_path_buf());
    let mut sources = source.to_string();
    for s in contract::source_graph(file).sources {
        if s.origin != contract::Origin::Builtin
            && s.path.is_absolute()
            && s.path != root
            && s.path.extension().is_some_and(|e| e == "contract")
        {
            sources.push('\n');
            sources.push_str(&std::fs::read_to_string(&s.path).unwrap_or_default());
        }
    }
    sources
}

fn test_files(file: &Path) -> Vec<PathBuf> {
    let own = file.with_extension("test.contract");
    let mut others = Vec::new();
    let mut nested = Vec::new();
    if let (Some("app.contract"), Some(dir)) =
        (file.file_name().and_then(|n| n.to_str()), file.parent())
    {
        others = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.to_str().is_some_and(|p| p.ends_with(".test.contract")) && *p != own)
            .collect();
        others.sort();
        nested = std::fs::read_dir(dir.join("tests"))
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.to_str().is_some_and(|p| p.ends_with(".test.contract")))
            .collect();
        nested.sort();
    }
    [file.to_path_buf(), own]
        .into_iter()
        .chain(others)
        .chain(nested)
        .collect()
}

/// Where a divergence is: the step (and the test line that wrote it), the
/// element it reached, the line that differs and its declaration.
fn locate(
    plan: &exact_plan::Plan,
    case: &Case,
    steps: &[(PathBuf, Span)],
    map: &contract::SourceMap,
    at: usize,
    rust: &[String],
    lean: &[String],
) -> String {
    let rust_original = rust;
    let rust: Vec<&String> = rust.iter().filter(|l| !l.starts_with('#')).collect();
    let headers: Vec<&&String> = rust
        .iter()
        .take(at + 1)
        .filter(|l| l.starts_with("== "))
        .collect();
    // The printed step holding `at`, and the event it belongs to: a `due`
    // step is its input's.
    let chunk = headers.len().saturating_sub(1);
    let due = headers.last().is_some_and(|l| l.as_str() == "== due");
    let step = headers.iter().filter(|l| l.as_str() != "== due").count() + usize::from(due);
    let step = step.saturating_sub(1);
    let mut out = String::new();
    let site = |events: &[Event], id: &str| -> Option<String> {
        let oracle = oracle::Oracle::for_case(plan, case);
        let node = crate::observe::site(plan.clone(), oracle, events, id)?;
        map.node(node).map(|(f, s)| at_span(f, s))
    };
    if step == 0 {
        out.push_str("  at boot\n");
    } else {
        let event = &case.events[step - 1];
        out.push_str(&format!(
            "  at step {step}: {}{}",
            event.label(),
            if due {
                ", the work due at its arrival"
            } else {
                ""
            }
        ));
        if let Some((f, s)) = steps.get(step - 1) {
            out.push_str(&format!(" ({})", at_span(f, *s)));
        }
        out.push('\n');
        let input_step = if matches!(event, Event::InputLand) && step > 1 {
            step - 1
        } else {
            step
        };
        if let Event::Tap(id) | Event::Type(id, _) | Event::Key(id, _) =
            &case.events[input_step - 1]
        {
            if let Some(where_) = site(&case.events[..input_step - 1], id) {
                out.push_str(&format!("  the element {id:?} is {where_}\n"));
            }
        }
    }
    let line = rust.get(at).map_or("<end>", |l| l.as_str());
    let mut words = line.split(' ');
    match (words.next(), words.next()) {
        (Some("slot" | "derive"), Some(name)) => {
            if let Some((f, s)) = map.declared(name) {
                out.push_str(&format!("  {name} is declared at {}\n", at_span(f, s)));
            }
        }
        (Some("view"), Some(_)) => {
            let id = line
                .strip_prefix("view \"")
                .and_then(|l| l.split_once("\" "))
                .map(|(id, _)| id);
            if let Some((id, where_)) =
                id.and_then(|id| Some((id, site(&case.events[..step], id)?)))
            {
                out.push_str(&format!("  the element {id:?} that differs is {where_}\n"));
            }
        }
        _ => {}
    }
    if crate::chunks(rust_original)
        .get(chunk)
        .is_some_and(|s| s.iter().any(|l| l == crate::observe::OMITTED_COMMIT))
    {
        out.push_str("  a commit the semantics has no branch for\n");
    }
    out.push_str(&format!(
        "  runner: {}\n  lean:   {}\n",
        readable(line),
        readable(lean.get(at).map_or("<end>", String::as_str))
    ));
    out
}

/// `file:line:col`, the file relative to the working directory.
fn at_span(file: &Path, span: Span) -> String {
    format!("{}:{}:{}", show(file), span.line, span.col)
}

pub(crate) fn show(file: &Path) -> String {
    std::env::current_dir()
        .ok()
        .and_then(|d| file.strip_prefix(d).ok().map(Path::to_path_buf))
        .unwrap_or_else(|| file.to_path_buf())
        .display()
        .to_string()
}

/// An observation line with its numbers (`n<bits>`) as numbers.
fn readable(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(i) = rest.find('n') {
        let hex = rest.get(i + 1..i + 17);
        let boundary = i == 0 || !rest.as_bytes()[i - 1].is_ascii_alphanumeric();
        match hex.filter(|h| boundary && h.bytes().all(|b| b.is_ascii_hexdigit())) {
            Some(h) => {
                let v = f64::from_bits(u64::from_str_radix(h, 16).unwrap_or(0));
                out.push_str(&rest[..i]);
                out.push_str(&exact_runner::stdlib::format_number(v));
                rest = &rest[i + 17..];
            }
            None => {
                out.push_str(&rest[..=i]);
                rest = &rest[i + 1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// The Lean checker (`Contract.check`) on the program. The compiler
/// accepted it, so the checker must too.
fn types(file: &Path) -> Result<bool, String> {
    let program =
        contract::lean::lean_path(file, "app").map_err(|e| format!("{}: {e}", show(file)))?;
    let module = format!(
        "import Contract.TypeCheck\nopen Contract\n\nset_option maxRecDepth 100000\n\n{program}\n\
         def main : IO Unit := IO.println s!\"#check {{check app}} {{(checkFailure app).getD \"\"}}\"\n"
    );
    let lines = leanrun::memo(&work_dir(), &module, || {
        crate::types::build_checker()?;
        leanrun::run_module_uncached(&module, &work_dir(), "verify-types")
    })?;
    let verdict = lines
        .iter()
        .find_map(|l| l.strip_prefix("#check "))
        .ok_or("the Lean checker printed no verdict")?;
    let (verdict, failure) = verdict.split_once(' ').unwrap_or((verdict, ""));
    if verdict == "true" {
        println!("types: the Lean checker accepts {}", show(file));
        Ok(true)
    } else {
        println!(
            "types: the Lean checker refuses {} at {failure}; the Rust checker accepts it, so one of them is wrong (semantics/README.md, `types`)",
            show(file)
        );
        Ok(false)
    }
}

/// Regenerate `Apps/<module>.lean` and build what is proved of it.
fn prove(file: &Path, module: &str) -> Result<bool, String> {
    if !module.starts_with(|c: char| c.is_ascii_uppercase())
        || !module.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return Err(format!(
            "--prove {module}: a module name is an identifier starting with a capital"
        ));
    }
    let semantics = leanrun::project();
    let embedding = semantics.join("Apps").join(format!("{module}.lean"));
    // The checked-in name, else the module's with a small first letter.
    let name = std::fs::read_to_string(&embedding)
        .ok()
        .and_then(|t| {
            t.lines().find_map(|l| {
                l.strip_prefix("def ")
                    .and_then(|l| l.strip_suffix(" : Contract.Program :="))
                    .map(str::to_string)
            })
        })
        .unwrap_or_else(|| module[..1].to_ascii_lowercase() + &module[1..]);
    let text =
        contract::lean::lean_path(file, &name).map_err(|e| format!("{}: {e}", show(file)))?;
    let text = format!("import Contract\n\n{text}");
    if std::fs::read_to_string(&embedding).ok().as_deref() != Some(text.as_str()) {
        std::fs::write(&embedding, &text).map_err(|e| format!("{}: {e}", embedding.display()))?;
        println!("prove: wrote {} (`def {name}`)", show(&embedding));
    }
    let proofs = semantics.join("Apps/Proofs").join(format!("{module}.lean"));
    let target = if proofs.is_file() {
        format!("Apps.Proofs.{module}")
    } else {
        println!(
            "prove: no {} yet; building the embedding alone. Write the properties there \
             (semantics/README.md, \"Verifying an app\") and add the app to `APPS` in \
             semantics/difftest/src/main.rs so `difftest apps` keeps the embedding current",
            show(&proofs)
        );
        format!("Apps.{module}")
    };
    let out = Command::new(leanrun::lake())
        .args(["build", &target])
        .current_dir(&semantics)
        .output()
        .map_err(|e| format!("lake build: {e} (is Lean installed? see semantics/README.md)"))?;
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let sorry = log.contains("declaration uses 'sorry'");
    if !out.status.success() {
        println!("prove: lake build {target} failed:\n{log}");
        return Ok(false);
    }
    if sorry {
        println!("prove: {target} builds, but a proof uses `sorry`:\n{log}");
        return Ok(false);
    }
    println!("prove: {target} builds; every proof checked");
    Ok(true)
}

fn print_properties(
    properties: &[contract_syntax::PropertyDecl],
    files: &[PathBuf],
    report: &crate::property::Report,
) {
    let (mut held, mut false_, mut counted, mut unexercised) = (0, 0, 0, 0);
    for ((p, file), counts) in properties.iter().zip(files).zip(&report.counts) {
        let verdict = crate::receipt::verdict(counts);
        match verdict {
            "false" => false_ += 1,
            "held" => held += 1,
            "counted only" => counted += 1,
            _ => unexercised += 1,
        }
        println!("property {:?}: {verdict}", p.name);
        for (i, c) in counts.iter().enumerate() {
            let span = p.lines.get(i).map_or(p.span, |l| l.span);
            println!(
                "  {}: {} checked, {} counted only, {} violations",
                at_span(file, span),
                c.checked,
                c.counted,
                c.false_
            );
        }
    }
    println!("properties: {held} held, {false_} false, {counted} counted only, {unexercised} not exercised; {} violations, {} counted-only line steps", report.counts.iter().flatten().map(|c| c.false_).sum::<usize>(), report.counts.iter().flatten().map(|c| c.counted).sum::<usize>());
}

#[allow(clippy::too_many_arguments)]
fn print_property(
    plan: &exact_plan::Plan,
    properties: &[contract_syntax::PropertyDecl],
    files: &[PathBuf],
    failure: &crate::property::Failure,
    located: &Located,
    map: &contract::SourceMap,
    rust: &[String],
    lean: Option<&[String]>,
    divergence: bool,
) {
    use contract_syntax::PropertyForm;
    let p = &properties[failure.property];
    let line = p.lines.get(failure.line);
    let span = line.map_or(p.span, |l| l.span);
    let value = |observation: &[String], at_step: usize| {
        let steps = crate::chunks(observation);
        let step = steps.get(at_step).copied().unwrap_or(&[]);
        match line.map(|l| &l.form) {
            Some(PropertyForm::Hold { name, .. }) => step
                .iter()
                .find(|l| {
                    l.starts_with(&format!("slot {name} "))
                        || l.starts_with(&format!("derive {name} "))
                })
                .cloned()
                .unwrap_or_else(|| format!("slot {name} <not printed>")),
            Some(PropertyForm::OnlyWrites(_)) => step
                .iter()
                .filter(|l| l.starts_with("slot "))
                .cloned()
                .collect::<Vec<_>>()
                .join("; "),
            Some(PropertyForm::Command { .. }) => steps
                .iter()
                .take(at_step + 1)
                .skip(
                    if matches!(p.kind, contract_syntax::PropertyKind::After(_)) {
                        at_step.saturating_sub(1)
                    } else {
                        at_step
                    },
                )
                .flat_map(|s| s.iter())
                .filter(|l| l.starts_with("command "))
                .cloned()
                .collect::<Vec<_>>()
                .join("; "),
            None => step
                .iter()
                .filter(|l| {
                    l.starts_with("ran ")
                        && l.split_whitespace()
                            .nth(2)
                            .is_some_and(|a| p.actions.iter().any(|x| x == a))
                })
                .cloned()
                .collect::<Vec<_>>()
                .join("; "),
        }
    };
    let steps = crate::chunks(rust);
    let mut lines: Vec<String> = steps
        .iter()
        .take(failure.step + 1)
        .flat_map(|s| s.iter())
        .filter(|l| !l.starts_with('#'))
        .cloned()
        .collect();
    lines.push(value(rust, failure.step));
    let at = lines.len() - 1;
    let mut other = lines.clone();
    other[at] = lean
        .map(|o| value(o, failure.step))
        .unwrap_or_else(|| "not run".into());
    println!(
        "PROPERTY {:?} is false{}\n  property line: {}\n{}",
        p.name,
        if divergence {
            "; DIVERGE (the property differs between runner and Lean)"
        } else {
            ""
        },
        at_span(&files[failure.property], span),
        locate(
            plan,
            &located.scripted.case,
            &located.steps,
            map,
            at,
            &lines,
            &other
        )
    );
    if failure.previous.is_some() {
        let back = if matches!(p.kind, contract_syntax::PropertyKind::After(_)) {
            2
        } else {
            1
        };
        if let Some(previous) = failure.step.checked_sub(back) {
            println!("  before runner: {}", readable(&value(rust, previous)));
            if let Some(lean) = lean {
                println!("  before lean:   {}", readable(&value(lean, previous)));
            }
        }
    }
    let tag = format!(
        "property-{}-{}-{}",
        failure.property, failure.line, failure.step
    );
    if let Err(e) = save_case(&located.scripted.case, rust, lean, &tag) {
        println!("  could not keep observation: {e}");
    }
}

/// First refused boot or poisoned commit in a runner observation (LLP 1151 D2).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AuthoredFailure<'a> {
    /// 0 for boot, else 1-based index into `case.events`.
    pub(crate) event: usize,
    due: bool,
    ran: Option<&'a str>,
    pub(crate) reason: &'a str,
}

pub(crate) fn authored_failure(lines: &[String]) -> Option<AuthoredFailure<'_>> {
    for (chunk, step) in crate::chunks(lines).into_iter().enumerate() {
        let reason_after = |i: usize| step.get(i + 1).and_then(|l| l.strip_prefix("# "));
        let mut outcome = None;
        let mut first_ran = None;
        let mut originating_commit = None;
        for (i, line) in step.iter().enumerate() {
            if line == "outcome poisoned" || (chunk == 0 && line == "outcome refused") {
                outcome = Some(reason_after(i).unwrap_or("Poisoned"));
            } else if line.starts_with("ran ") && line.ends_with(" poisoned") {
                first_ran.get_or_insert(line.as_str());
                if let Some(reason) = reason_after(i).filter(|r| *r != "Poisoned") {
                    originating_commit = Some((line.as_str(), reason));
                    break;
                }
            }
        }
        // An input arriving after a task poisoned the runner echoes Poisoned in
        // its aggregate outcome. The task's commit carries the originating reason.
        let (ran, reason) = if let Some((ran, reason)) = originating_commit {
            (Some(ran), reason)
        } else if outcome.is_some() || first_ran.is_some() {
            (first_ran, outcome.unwrap_or("Poisoned"))
        } else {
            continue;
        };
        return Some(AuthoredFailure {
            event: crate::event_of(lines, chunk),
            due: crate::is_due(step),
            ran,
            reason,
        });
    }
    None
}

fn format_authored_failure(
    case: &Case,
    steps: &[(PathBuf, Span)],
    failure: &AuthoredFailure<'_>,
    map: &contract::SourceMap,
) -> String {
    let where_ = if failure.event == 0 {
        "at boot".to_string()
    } else {
        let mut s = format!(
            "at step {}: {}{}",
            failure.event,
            case.events[failure.event - 1].label(),
            if failure.due {
                ", the work due at its arrival"
            } else {
                ""
            }
        );
        if let Some((f, span)) = steps.get(failure.event - 1) {
            s.push_str(&format!(" ({})", at_span(f, *span)));
        }
        s
    };
    let mut out = format!("FAIL {}: {where_}: {}", case.name, failure.reason);
    if let Some(ran) = failure.ran {
        out.push_str(&format!("\n  {ran}"));
    }
    if let Some(site) = reason_site(failure.reason, map) {
        out.push_str(&format!("\n  {site}"));
    }
    out
}

fn reason_site(reason: &str, map: &contract::SourceMap) -> Option<String> {
    let (site, _) = crate::view_site(reason)?;
    let (file, span) = map.node(site)?;
    let label = if crate::refusal_class(reason) == "list" {
        "the list is"
    } else {
        "the element is"
    };
    Some(format!("{label} {}", at_span(file, span)))
}

#[cfg(test)]
#[path = "verify_tests.rs"]
mod tests;

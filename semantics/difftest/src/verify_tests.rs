use super::{authored_failure, compiled, stored_run, test_files, AuthoredFailure, Options};

/// Verify hands the JS check each script's run as the search made it:
/// from a walk's driver, a stored variant's and a shrink candidate's.
/// Each is the run the JS check makes of the same case by itself.
#[test]
fn a_run_recorded_as_its_script_ran_is_the_run_the_js_check_makes() {
    use crate::{js, observe, oracle::Oracle, shrink, walk};
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../corpus");
    let (mut stored, mut shrunk) = (0, 0);
    for program in [
        "persist/settings.contract",
        "resources/gate.contract",
        "resources/record-args.contract",
        "mutations/send.contract",
    ] {
        let file = corpus.join(program);
        let source = std::fs::read_to_string(&file).unwrap();
        let (plan, _) = compiled(&file, &source).unwrap();
        let alone = |case: &crate::script::Case| {
            let (lines, data) =
                observe::run(plan.clone(), Oracle::for_case(&plan, case), &case.events);
            let record = js::record(&plan, case, &data.unwrap(), &lines);
            (lines, record)
        };
        let base = crate::explore_with(program, &source, Some(&file), Some(&plan), "/");
        let inputs = walk::Inputs::new(&source, std::iter::empty());
        for i in 0..2 {
            let prefix = (i % 2 == 1).then_some(&base.case);
            let seed = 0x2641 + i as u64;
            let (walk, driver) = walk::generate(&plan, &base.case, prefix, seed, i, 12, &inputs);
            let case = &walk.scripted.case;
            let run = (
                walk.observation.clone(),
                js::record(&plan, case, driver.oracle(), &walk.observation),
            );
            assert_eq!(run, alone(case), "{program}: {}", case.name);
            if plan.slots.iter().any(|s| s.is_persisted()) {
                let variant = crate::stored_variant(&walk.scripted).case;
                let (lines, _, driver) = stored_run(&plan, &variant, true);
                let record = js::record(&plan, &variant, driver.oracle(), &lines);
                let run = (lines, record);
                assert_eq!(run, alone(&variant), "{program}: {}", variant.name);
                stored += 1;
            }
            // Keep the last state the walk reached that it did not boot with.
            let boot = crate::chunks(&walk.observation)[0].to_vec();
            let Some(reached) = (walk.observation.iter().rev())
                .find(|l| l.starts_with("slot ") && !boot.contains(l))
            else {
                continue;
            };
            let found = shrink::runner(
                &plan,
                case,
                &walk.observation,
                |lines| lines.contains(reached),
                |_| {},
            );
            let Some(driver) = &found.driver else {
                continue;
            };
            let run = (
                found.observation.clone(),
                js::record(&plan, &found.case, driver.oracle(), &found.observation),
            );
            assert_eq!(run, alone(&found.case), "{program}: shrunk {}", case.name);
            shrunk += 1;
        }
    }
    assert!(stored > 0 && shrunk > 0, "{stored} stored, {shrunk} shrunk");
}

/// Removes its directory when dropped, so a failing test leaves nothing behind.
struct TempDir(std::path::PathBuf);
impl std::ops::Deref for TempDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}
impl AsRef<std::path::Path> for TempDir {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_failed_expectation_fails_verification_when_the_test_supplies_source_answers() {
    let dir = TempDir(std::env::temp_dir().join(format!("verify-answers-{}", std::process::id())));
    std::fs::create_dir_all(&dir).unwrap();
    let app = dir.join("app.contract");
    std::fs::write(&app, "shape Status\n  phase: string\ncomponent App\n  resource status = readStatus() as shape Status\n  view\n    text status.phase testId=\"phase\"\n").unwrap();
    let test = dir.join("app.test.contract");
    let options = Options {
        runner_only: true,
        walks: 0,
        ..Default::default()
    };
    let check = |steps| {
        std::fs::write(
            &test,
            format!("test \"phase\"\n{steps}  expect text \"phase\" == \"ready\"\n"),
        )
        .unwrap();
        super::run(&app, &options).unwrap()
    };
    assert!(check(""));
    assert!(!check("  reload\n  answer source missing with {}\n"));
    assert!(!check(
        "  answer source readStatus with {\"phase\":\"waiting\"}\n"
    ));
    assert!(!check(
        "  expect tree has \"phase\"\n  answer source readStatus with {\"phase\":\"waiting\"}\n"
    ));
    assert!(check(
        "  answer source readStatus with {\"phase\":\"ready\"}\n"
    ));
}

#[test]
fn a_false_expectation_fails_when_the_run_asks_the_oracle_nothing() {
    let dir =
        TempDir(std::env::temp_dir().join(format!("verify-no-oracle-{}", std::process::id())));
    std::fs::create_dir_all(&dir).unwrap();
    let app = dir.join("app.contract");
    std::fs::write(
        &app,
        "component App\n  state n = 0\n  view\n    text `${n}` testId=\"n\"\n",
    )
    .unwrap();
    let test = dir.join("app.test.contract");
    let options = Options {
        runner_only: true,
        walks: 0,
        ..Default::default()
    };
    std::fs::write(&test, "test \"wrong\"\n  expect state n == 1\n").unwrap();
    assert!(!super::run(&app, &options).unwrap());
    std::fs::write(&test, "test \"right\"\n  expect state n == 0\n").unwrap();
    assert!(super::run(&app, &options).unwrap());
}

#[test]
fn authored_failure_reports_the_first_poison_reason_not_its_echo() {
    let due_poison = [
        "== boot",
        "outcome ok",
        "== tap \"go\"",
        "outcome poisoned",
        "# Poisoned",
        "ran task openBad poisoned",
        "# Instance(Collection(\"estimated item height must be positive and finite\")) in view 5 (site 4)",
        "ran handler go poisoned",
        "# Poisoned",
    ]
    .map(str::to_string);
    assert_eq!(
        authored_failure(&due_poison),
        Some(AuthoredFailure {
            event: 1,
            due: false,
            ran: Some("ran task openBad poisoned"),
            reason: "Instance(Collection(\"estimated item height must be positive and finite\")) in view 5 (site 4)",
        })
    );

    // An ordinary refused step after boot (not poisoned) is not an authored failure.
    let refused_action = [
        "== boot",
        "outcome ok",
        "== tap \"refuse\"",
        "outcome refused",
        "# NonFiniteValue { name: \"zero\" }",
        "ran handler refuse refused",
        "# NonFiniteValue { name: \"zero\" }",
    ]
    .map(str::to_string);
    assert_eq!(authored_failure(&refused_action), None);

    // A mid-test `answer source` that poisons carries its reason under `outcome poisoned`.
    let source_poison = [
        "== boot",
        "outcome ok",
        "== answer source readWindow with {\"rowEstimate\": 0}",
        "outcome poisoned",
        "# Instance(Collection(\"estimated item height must be positive and finite\")) in view 2 (site 1)",
        "ran source readWindow poisoned",
    ]
    .map(str::to_string);
    assert_eq!(
        authored_failure(&source_poison),
        Some(AuthoredFailure {
            event: 1,
            due: false,
            ran: Some("ran source readWindow poisoned"),
            reason: "Instance(Collection(\"estimated item height must be positive and finite\")) in view 2 (site 1)",
        })
    );
}

#[test]
fn every_independent_refusal_is_reported() {
    let file = std::path::Path::new("app.contract");
    let source = "component App\n  view\n    column\n      text missing\n      text absent\n";
    let at = ["4:12 [type-unknown-name]", "5:12 [type-unknown-name]"];
    let lines = compiled(file, source).err().unwrap();
    assert_eq!(lines.len(), at.len(), "{lines:?}");
    for (line, at) in lines.iter().zip(at) {
        assert!(
            line.starts_with(&format!("REFUSED app.contract: app.contract:{at}")),
            "{line}"
        );
    }
    let case = crate::script::Case {
        name: "refused".into(),
        seed: None,
        source: source.into(),
        events: Vec::new(),
        path: Some(file.into()),
        stored: false,
        prerendered: false,
        web_host: false,
        location: "/".into(),
        launch: Default::default(),
        answers: Vec::new(),
    };
    let error = crate::compile(&case).err().unwrap();
    let said: Vec<&str> = error.lines().collect();
    assert_eq!(said.len(), at.len(), "{error}");
    assert!(said.iter().zip(at).all(|(l, at)| l.contains(at)), "{error}");
}

/// `run` hands its own compile, which also makes the source map, to
/// phases that would each compile the case without one.
#[test]
fn the_plan_verify_shares_is_the_plan_a_case_compiles_to() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../corpus/persist/settings.contract");
    let source = std::fs::read_to_string(&file).unwrap();
    let (shared, _) = compiled(&file, &source).unwrap();
    let case = crate::script::Case {
        name: "settings".into(),
        seed: None,
        source,
        events: Vec::new(),
        path: Some(file),
        stored: false,
        prerendered: false,
        web_host: false,
        location: "/".into(),
        launch: Default::default(),
        answers: Vec::new(),
    };
    assert!(crate::compile(&case).unwrap() == shared);
}

#[test]
fn an_app_runs_every_test_file_beside_it_and_another_program_its_own() {
    let dir = TempDir(std::env::temp_dir().join(format!("difftest-verify-{}", std::process::id())));
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    for f in [
        "app.contract",
        "b.test.contract",
        "app.test.contract",
        "a.test.contract",
        "tests/z.test.contract",
        "tests/c.test.contract",
        "tests/readme.md",
    ] {
        std::fs::write(dir.join(f), "").unwrap();
    }
    let names = |program: &str| -> Vec<String> {
        test_files(&dir.join(program))
            .iter()
            .map(|p| {
                p.strip_prefix(&*dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect()
    };
    assert_eq!(
        names("app.contract"),
        [
            "app.contract",
            "app.test.contract",
            "a.test.contract",
            "b.test.contract",
            "tests/c.test.contract",
            "tests/z.test.contract"
        ]
    );
    assert_eq!(
        names("other.contract"),
        ["other.contract", "other.test.contract"]
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn lean_loaded_file_matches_lean_path_embedding() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../corpus/persist/settings.contract");
    let (program, _) = contract::property_program(&file).unwrap();
    assert_eq!(
        contract::lean::lean_loaded_file(&file, &program, "app").unwrap(),
        contract::lean::lean_path(&file, "app").unwrap()
    );
}

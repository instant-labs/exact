//! The Lean half: many cases in one generated module, one `lean --run`.
//!
//! Each case contributes the `contract lean` embedding of its program, its
//! oracle transcript and its events; `main` prints `Contract.Observe.run`
//! for each after a `#case <i>` line.

use std::path::{Path, PathBuf};
use std::process::Command;

/// One case, ready for Lean: the program's embedding (a `def` named
/// `name`), the oracle term and the event terms.
pub struct LeanCase {
    /// The `def`'s name.
    pub name: String,
    /// `def <name> : Contract.Program := …`.
    pub program: String,
    /// The oracle, in `Contract.OracleText`'s format.
    pub oracle: String,
    /// `Contract.Observe.ScriptEvent` terms.
    pub events: Vec<String>,
    /// Whether `go` follows web link semantics (`Program.web`, LLP 1115.000 D4.3).
    pub web_host: bool,
}

/// The semantics' Lake project: `semantics/` beside this crate.
pub fn project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("semantics/")
        .to_path_buf()
}

/// `lake`, from `PATH` or elan's default place.
pub fn lake() -> PathBuf {
    if let Some(home) = std::env::var_os("HOME") {
        let elan = Path::new(&home).join(".elan/bin/lake");
        if elan.is_file() {
            return elan;
        }
    }
    PathBuf::from("lake")
}

/// Build the semantics library once (its modules are compiled natively, so
/// the generated `main` calls the interpreter as machine code).
pub fn build() -> Result<(), String> {
    build_targets(&[
        "Contract.Observe",
        "Contract.OracleText",
        "Contract.LowerCheck",
    ])
}

/// Build these modules of the semantics library.
pub fn build_targets(targets: &[&str]) -> Result<(), String> {
    let out = Command::new(lake())
        .arg("build")
        .args(targets)
        .current_dir(project())
        .output()
        .map_err(|e| format!("lake build: {e} (is Lean installed? see semantics/README.md)"))?;
    if !out.status.success() {
        return Err(format!(
            "lake build failed:\n{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(())
}

/// The generated module for `cases`.
pub fn module(cases: &[LeanCase]) -> String {
    let mut s = String::from("import Contract.Observe\nimport Contract.OracleText\nopen Contract\n\nset_option maxRecDepth 100000\nset_option maxHeartbeats 0\n\n");
    for c in cases {
        s.push_str(&c.program);
        s.push_str(&format!(
            "\ndef {}_oracle : Oracle := OracleText.parse! {}\n\ndef {}_events : List Observe.ScriptEvent := [{}]\n\n",
            c.name,
            contract::lean::string(&c.oracle),
            c.name,
            c.events.join(", ")
        ));
    }
    s.push_str("def main : IO Unit := do\n");
    for (i, c) in cases.iter().enumerate() {
        let prog = if c.web_host {
            format!("{{ {} with web := true }}", c.name)
        } else {
            c.name.clone()
        };
        s.push_str(&format!(
            "  IO.println \"#case {i}\"\n  for l in Observe.runScript {prog} {n}_oracle {n}_events do IO.println l\n",
            n = c.name
        ));
    }
    if cases.is_empty() {
        s.push_str("  pure ()\n");
    }
    s
}

/// Whether [`run`] reuses observations kept from earlier runs (`quick` and
/// `verify` turn it on; `DIFFTEST_CACHE=1` or `0` decides for any command).
pub static CACHE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The library's digest when observations are kept and reused.
fn caching() -> Option<&'static str> {
    let on = match std::env::var("DIFFTEST_CACHE").as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => CACHE.load(std::sync::atomic::Ordering::Relaxed),
    };
    library_digest().filter(|_| on)
}

/// A digest of everything that decides what Lean prints for a case beside
/// the case itself: the semantics' sources, the toolchain, the Lake files,
/// and this file, which writes the harness around a case, runs Lean and
/// splits its output (so editing it starts the cache afresh). `None` when a
/// source cannot be read: then nothing is reused.
fn library_digest() -> Option<&'static str> {
    static DIGEST: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    DIGEST
        .get_or_init(|| {
            fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Option<()> {
                for e in std::fs::read_dir(dir).ok()? {
                    let p = e.ok()?.path();
                    if p.is_dir() {
                        walk(&p, out)?;
                    } else if p.extension().is_some_and(|x| x == "lean") {
                        out.push(p);
                    }
                }
                Some(())
            }
            let root = project();
            let mut files = vec![
                root.join("Contract.lean"),
                root.join("lean-toolchain"),
                root.join("lakefile.toml"),
                root.join("lake-manifest.json"),
            ];
            walk(&root.join("Contract"), &mut files)?;
            files.sort();
            let mut h = Digest::default();
            h.add(include_str!("leanrun.rs").as_bytes());
            for f in files {
                h.add(
                    f.strip_prefix(&root)
                        .unwrap_or(&f)
                        .to_string_lossy()
                        .as_bytes(),
                );
                h.add(&std::fs::read(&f).ok()?);
            }
            Some(h.hex())
        })
        .as_deref()
}

/// Two independent 64-bit FNV-1a lanes: a cache key, not a signature.
#[derive(Clone, Copy)]
struct Digest(u64, u64);

impl Default for Digest {
    fn default() -> Self {
        Digest(0xcbf2_9ce4_8422_2325, 0x6c62_272e_07bb_0142)
    }
}

impl Digest {
    fn add(&mut self, bytes: &[u8]) {
        for &b in bytes.iter().chain(&[0xff]) {
            self.0 = (self.0 ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            self.1 = (self.1 ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3 ^ 0x1000);
        }
    }
    fn hex(self) -> String {
        format!("{:016x}{:016x}", self.0, self.1)
    }
}

/// Where a case's observation is kept: keyed by its embedding (whatever
/// its `def`'s name), oracle and events, and the library.
fn cache_file(dir: &Path, library: &str, c: &LeanCase) -> PathBuf {
    let mut h = Digest::default();
    h.add(library.as_bytes());
    h.add(
        c.program
            .replacen(&format!("def {} ", c.name), "def _ ", 1)
            .as_bytes(),
    );
    h.add(c.oracle.as_bytes());
    for e in &c.events {
        h.add(e.as_bytes());
    }
    if c.web_host {
        h.add(b"web");
    }
    dir.join("cache").join(format!("{}.txt", h.hex()))
}

/// Stage `lines` to a thread-unique temp path and atomically rename into `file`.
fn write_cache(file: &Path, lines: &[String]) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = file.with_extension(format!("{}-{serial}.tmp", std::process::id()));
    if std::fs::write(&tmp, lines.join("\n")).is_ok() {
        if std::fs::rename(&tmp, file).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn memo_with_library(
    dir: &Path,
    library: &str,
    module: &str,
    f: impl FnOnce() -> Result<Vec<String>, String>,
) -> Result<Vec<String>, String> {
    let mut h = Digest::default();
    h.add(library.as_bytes());
    h.add(module.as_bytes());
    let file = dir.join("cache").join(format!("{}.txt", h.hex()));
    if let Ok(t) = std::fs::read_to_string(&file) {
        return Ok(t.lines().map(str::to_string).collect());
    }
    let lines = f()?;
    write_cache(&file, &lines);
    Ok(lines)
}

/// What `f` answers for a generated module's text, kept under `dir` with
/// [`CACHE`] on and answered from there while the module and the library
/// are unchanged.
pub fn memo(
    dir: &Path,
    module: &str,
    f: impl FnOnce() -> Result<Vec<String>, String>,
) -> Result<Vec<String>, String> {
    let Some(library) = caching() else {
        return f();
    };
    memo_with_library(dir, library, module, f)
}

/// Run `cases` in one Lean process; each case's observation lines, in
/// order. `dir` keeps the generated module for a failure's reproduction.
/// With [`CACHE`] on, a case whose embedding, oracle, events and library
/// are those of a case run before is answered from what that run printed
/// (Lean's run is deterministic), and only the rest reach Lean.
pub fn run(cases: &[LeanCase], dir: &Path, tag: &str) -> Result<Vec<Vec<String>>, String> {
    let Some(library) = caching() else {
        return run_uncached(cases, dir, tag);
    };
    let files: Vec<PathBuf> = cases.iter().map(|c| cache_file(dir, library, c)).collect();
    let mut results: Vec<Option<Vec<String>>> = files
        .iter()
        .map(|f| {
            std::fs::read_to_string(f)
                .ok()
                .map(|t| t.lines().map(str::to_string).collect())
        })
        .collect();
    let missing: Vec<usize> = (0..cases.len()).filter(|&i| results[i].is_none()).collect();
    if !missing.is_empty() {
        let todo: Vec<LeanCase> = missing
            .iter()
            .map(|&i| crate::clone_case(&cases[i]))
            .collect();
        let fresh = run_uncached(&todo, dir, tag)?;
        for (&i, lines) in missing.iter().zip(fresh) {
            // Whole or not at all: a reader never sees half an observation.
            write_cache(&files[i], &lines);
            results[i] = Some(lines);
        }
    }
    Ok(results.into_iter().map(Option::unwrap_or_default).collect())
}

fn run_uncached(cases: &[LeanCase], dir: &Path, tag: &str) -> Result<Vec<Vec<String>>, String> {
    if cases.is_empty() {
        return Ok(Vec::new());
    }
    let text = run_module_uncached(&module(cases), dir, tag)?;
    let mut results: Vec<Vec<String>> = Vec::new();
    for line in text {
        if line.starts_with("#case ") {
            results.push(Vec::new());
        } else if let Some(last) = results.last_mut() {
            last.push(line);
        }
    }
    if results.len() != cases.len() {
        return Err(format!(
            "{tag}: expected {} cases, got {}",
            cases.len(),
            results.len()
        ));
    }
    Ok(results)
}

/// Run a generated module's `main` in one Lean process; its output lines,
/// kept and reused by [`memo`] when caching is on. `dir` keeps the module
/// for a failure's reproduction.
pub fn run_module(module: &str, dir: &Path, tag: &str) -> Result<Vec<String>, String> {
    memo(dir, module, || run_module_uncached(module, dir, tag))
}

/// [`run_module`], never cached.
pub fn run_module_uncached(module: &str, dir: &Path, tag: &str) -> Result<Vec<String>, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // One module per process and batch: runs side by side never share one.
    let file = dir.join(format!("{tag}-{}.lean", std::process::id()));
    std::fs::write(&file, module).map_err(|e| format!("{}: {e}", file.display()))?;
    let out = Command::new(lake())
        .args(["env", "lean", "--run"])
        .arg(&file)
        .current_dir(project())
        .output()
        .map_err(|e| format!("lake env lean: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{}: lean failed:\n{}{}",
            file.display(),
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect())
}

/// Print `Number.jsToString` of each double (by its bits) in one Lean
/// process: the semantics' number printing, for comparison with the
/// runner's `format_number` over many values at once.
pub fn numbers(bits: &[u64], dir: &Path) -> Result<Vec<String>, String> {
    let data: Vec<String> = bits.iter().map(|b| format!("{b:016x}")).collect();
    let module = format!(
        "import Contract.OracleText\nopen Contract\n\ndef data : String := \"{}\"\n\n\
         def main : IO Unit := do\n  for w in data.splitOn \" \" do\n    \
         match OracleText.hexN 16 0 w.toList with\n    \
         | .some (b, _) => IO.println (Number.jsToString (F64.ofBits (UInt64.ofNat b)))\n    \
         | .none => IO.println \"?\"\n",
        data.join(" ")
    );
    run_module(&module, dir, "numbers")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concurrent_memo_writes_do_not_truncate_cache_or_leave_tmp_files() {
        let dir = std::env::temp_dir().join(format!("difftest-leanrun-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let payload: Vec<String> = (0..120)
            .map(|i| format!("line-{i:03} observation"))
            .collect();
        for round in 0..30 {
            let module = format!("def round_{round} := ()");
            let barrier = std::sync::Barrier::new(8);
            std::thread::scope(|scope| {
                for _ in 0..8 {
                    scope.spawn(|| {
                        barrier.wait();
                        let got =
                            memo_with_library(&dir, "test-lib", &module, || Ok(payload.clone()))
                                .unwrap();
                        assert_eq!(got, payload);
                    });
                }
            });
            let cached = memo_with_library(&dir, "test-lib", &module, || {
                panic!("cache entry for round {round} should exist")
            })
            .unwrap();
            assert_eq!(cached, payload);
        }
        let leftover_tmp: Vec<_> = std::fs::read_dir(dir.join("cache"))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.path().extension().is_some_and(|ext| ext == "tmp"))
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            leftover_tmp.is_empty(),
            "leftover tmp files: {leftover_tmp:?}"
        );
    }

    #[test]
    #[ignore = "async lane: needs the Lean toolchain"]
    fn stdlib_equations_fit_the_default_heartbeat_budget() {
        build_targets(&["Contract.Eval"]).unwrap();
        let dir = crate::work_dir().join("stdlib-equations");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(format!("equations-{}.lean", std::process::id()));
        std::fs::write(
            &file,
            r#"import Contract.Eval

example (env : Contract.Env) :
    Contract.stdlib env "performanceNow" [] = .ok (.num env.now) := by
  simp only [Contract.stdlib]

example (env : Contract.Env) :
    Contract.routing env "push" [] = .error (.unsupported "roster entry `push`") := by
  simp only [Contract.routing]
  rfl
"#,
        )
        .unwrap();
        // Lazy equation generation uses the command-line options, not `set_option`.
        let out = Command::new(lake())
            .args(["env", "lean", "-DmaxHeartbeats=200000"])
            .arg(&file)
            .current_dir(project())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn web_host_sets_program_web_and_separates_cache_keys() {
        let native = LeanCase {
            name: "p0".into(),
            program: "def p0 : Contract.Program := {}".into(),
            oracle: String::new(),
            events: Vec::new(),
            web_host: false,
        };
        let web = LeanCase {
            web_host: true,
            ..crate::clone_case(&native)
        };
        assert!(module(&[crate::clone_case(&native)]).contains("Observe.runScript p0 p0_oracle"));
        assert!(module(&[crate::clone_case(&web)])
            .contains("Observe.runScript { p0 with web := true } p0_oracle"));
        let dir = Path::new("/tmp/difftest-cache-test");
        assert_ne!(
            cache_file(dir, "lib", &native),
            cache_file(dir, "lib", &web)
        );
    }

    #[test]
    #[ignore = "async lane: needs the Lean toolchain"]
    fn lean_agrees_with_runner_for_both_native_and_web_link_routing() {
        build().unwrap();
        let source = "\
routes nav
  home \"/\" render=build
  other \"/other\" render=build

component App
  action follow(url: string)
    nav = go(nav, url)
  view
    main
      text `${depth(nav)}` testId=\"depth\"
      if top(nav).name == \"other\"
        link href=\"/\" press=follow(\"/\") testId=\"to-home\"
          text \"Home\"
      else
        link href=\"/other\" press=follow(\"/other\") testId=\"to-other\"
          text \"Other\"
";
        let events = vec![
            crate::script::Event::Tap("to-other".into()),
            crate::script::Event::InputLand,
            crate::script::Event::Tap("to-home".into()),
            crate::script::Event::InputLand,
        ];
        for (web_host, expected_depth) in [(false, "1"), (true, "3")] {
            let case = crate::script::Case {
                name: format!("revisit-web-{web_host}"),
                seed: Some(1),
                source: source.into(),
                events: events.clone(),
                path: None,
                stored: false,
                prerendered: false,
                web_host,
                location: String::new(),
                launch: Default::default(),
                answers: Vec::new(),
            };
            let outcome = crate::check(vec![case], 1, "web-link-test")
                .unwrap()
                .remove(0);
            assert!(
                matches!(outcome.verdict, crate::Verdict::Agree),
                "web_host={web_host}: {:?}",
                outcome.verdict
            );
            let (rust, lean) = outcome.observations.unwrap();
            let last_rust = crate::chunks(&rust).pop().unwrap();
            let last_lean = crate::chunks(&lean).pop().unwrap();
            let depth_line = format!("view \"depth\" \"{expected_depth}\"");
            assert!(last_rust.contains(&depth_line), "{last_rust:?}");
            assert!(last_lean.contains(&depth_line), "{last_lean:?}");
        }
    }
}

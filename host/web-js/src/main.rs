//! `exact-web-js js <app.contract | app.plan> -o <dir>` — the JS target's
//! compiler backend: a plan (compiled here, or a baked `app.plan` from
//! `host/web/build.mjs`, whose resources carry their build-time answers)
//! becomes `app.js` (an ES module over `rt.js`) and `app.css` (the static
//! rows, as the live web host's CSS); a Contract's plan is written beside
//! them as `app.plan`.
//!
//! It lives beside the web host rather than in `contract`'s CLI because it
//! reuses the host's element and CSS rules (`exact_web::host::template`),
//! and `exact-web` already depends on `contract`.

#[cfg(test)]
mod aria_tests;
mod base_scale;
#[cfg(test)]
mod base_scale_tests;
#[cfg(test)]
mod budget_tests;
mod calls;
mod canvas;
mod class_hash;
mod code;
mod compile_serve;
#[cfg(test)]
mod csp_contract_tests;
#[cfg(test)]
mod defer_tests;
mod emit;
#[cfg(test)]
mod emit_tests;
#[cfg(test)]
mod engine_contract_tests;
mod events;
#[cfg(test)]
mod events_tests;
mod faces;
mod facts;
mod fns;
mod hoist;
#[cfg(test)]
mod input_tests;
mod inspect;
#[cfg(test)]
mod inspect_tests;
#[cfg(test)]
mod lower_tests;
mod measures;
#[cfg(test)]
mod measures_tests;
mod media;
mod modes;
#[cfg(test)]
mod modes_tests;
#[cfg(test)]
mod module_tests;
#[cfg(test)]
mod navigation_tests;
mod node_table;
#[cfg(test)]
mod owned_tests;
mod paint;
#[cfg(test)]
mod paint_tests;
#[cfg(test)]
mod portal_tests;
mod presence;
#[cfg(test)]
mod presence_tests;
#[cfg(test)]
mod reader_tests;
mod reads;
mod sized;
mod style;
mod svg_lengths;
mod svg_use;
mod symbols;
mod timelines;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

/// An empty directory `<name>-<pid>` under the temp dir, removed when dropped.
#[cfg(test)]
struct TestDir(std::path::PathBuf);

#[cfg(test)]
impl TestDir {
    fn new(name: &str) -> TestDir {
        let dir = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        TestDir(dir)
    }
}

#[cfg(test)]
impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
impl std::ops::Deref for TestDir {
    type Target = std::path::Path;
    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

const USAGE: &str = "usage: exact-web-js js <app.contract | app.plan> -o <dir> [--dump] [--sites] [--dev-reload] [--sizes] [--app <dir>] [--entries <dir>] [--app-types] [--frame <file>] [--answers <file>]\n       exact-web-js normalize-grants <file>\n       exact-web-js design <app.contract> <design text file, or - for stdin>\n       exact-web-js design-serve <app.contract>\n       exact-web-js inspect-table <app.plan> <out.json>\n       exact-web-js declarations <app.plan> -o <dir> --app <dir> [--entries <dir>] --rust-sources <JSON array> [--app-types] [--web]";

/// `inspect-table <app.plan> <out.json>` (LLP 1122 T2b, the JS target): the
/// plan's inspect table (inspect.rs), made when the dev loop is first asked
/// for it, not by every build: seconds for a large app.
fn inspect_table(plan: &str, out: &str) -> ExitCode {
    exact_web::link(exact_web_capabilities::ALL);
    exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
    let _every = modes::every(true);
    let written = std::fs::read(plan)
        .map_err(|e| e.to_string())
        .and_then(|bytes| exact_plan::Plan::decode(&bytes).map_err(|e| format!("{e}")))
        .and_then(|plan| emit::Sites::new(&plan).and_then(|sites| inspect::table(&plan, &sites)))
        .and_then(|table| std::fs::write(out, table).map_err(|e| e.to_string()));
    written.map_or_else(|e| fail(format!("{plan}: {e}")), |()| ExitCode::SUCCESS)
}

/// `design <app.contract> <file | ->` (LLP 1121 stage 4, commit 6): a scrub's
/// design, the text (`-`: stdin) compiled in place of the app's design file, as a
/// development build's `dev-design.json` says it, on stdout. Nothing is
/// written.
fn scrub_design(input: &std::path::Path, text: &str) -> ExitCode {
    exact_web::link(exact_web_capabilities::ALL);
    exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
    let read = if text == "-" {
        std::io::read_to_string(std::io::stdin())
    } else {
        std::fs::read_to_string(text)
    };
    let (Some(path), Ok(text)) = (contract::design_path(input), read) else {
        return fail(format!(
            "{}: no design, or the text unreadable",
            input.display()
        ));
    };
    match contract::with_design_text(&path, text, || {
        contract::compile_web_js(input, None, None, false).0
    }) {
        Ok((plan, _)) => {
            let _every = modes::every(true);
            println!("{}", modes::design(&plan));
            ExitCode::SUCCESS
        }
        Err(errors) => {
            for e in errors {
                eprintln!("{e}");
            }
            ExitCode::from(1)
        }
    }
}

/// Read each frame against its own entry and plan. A folded scrub reuses the published
/// plan and starts from the last committed values, including edits applied in place.
fn frame_designs(input: &std::path::Path, request: &serde_json::Value) -> serde_json::Value {
    use serde_json::{json, Value};
    let read = |frame: &Value| -> Option<Value> {
        let text = request["text"].as_str();
        if let Some(text) = text {
            let path = contract::design_path(input)?;
            let entry = std::path::Path::new(frame["entry"].as_str()?);
            let (result, _) = contract::with_design_text(&path, text.into(), || {
                contract::compile_web_js(input, None, Some(entry), false)
            });
            return result.ok().map(|(plan, _)| {
                let _ = exact_runner::bridge::role_overrides(&plan);
                modes::design(&plan)
            });
        }
        let bytes = std::fs::read(frame["plan"].as_str()?).ok()?;
        let plan = exact_plan::Plan::decode(&bytes).ok()?;
        let mut values: Vec<(String, Vec<String>)> =
            serde_json::from_value(frame["base"].clone()).ok()?;
        values.extend(
            serde_json::from_value::<Vec<(String, Vec<String>)>>(request["patch"].clone()).ok()?,
        );
        let next = patched(&plan, &values)?;
        let _ = exact_runner::bridge::role_overrides(&next);
        let mut design = modes::design(&next);
        design["structure"] = json!(modes::structure_of(&plan, &next));
        Some(design)
    };
    let designs: Vec<_> = request["frames"]
        .as_array()
        .into_iter()
        .flatten()
        .map(read)
        .collect();
    json!({"id": request["id"], "designs": designs})
}

/// `design-serve <app.contract>` (LLP 1121 D13): a scrub's frames, resident.
/// One JSON request a line on stdin, `{id, key, patch: [[name, [css…]]…]}`:
/// the app compiled once with its design file as it is on disk (again when
/// `key`, the shape and digest of the design the dev loop runs, is not the
/// one it holds),
/// each patched row's value set per full app tuple on that plan, answered
/// `{id, digest, structure, tokens}`: the patched design's digest, its
/// structure (`modes::structure`, which the dev loop's scrub refuses a
/// change of) and the rows of the tokens it patched, as `design` gives them.
/// `{id, fallback}` when it cannot patch the frame (the plan it compiled is
/// not `key`'s, or a row would gain or lose its slices), `{id, error}` when
/// the app does not compile. Nothing is written.
fn design_serve(input: &std::path::Path) -> ExitCode {
    use std::io::{BufRead, Write};
    exact_web::link(exact_web_capabilities::ALL);
    exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
    let _every = modes::every(true);
    let mut held: Option<(String, exact_plan::Plan, modes::Declared)> = None;
    let mut out = std::io::stdout();
    // What this process holds of the wide colour table between frames:
    // nothing (a plan keeps its colours as text).
    let holder = exact_kernel::style::wide::Holder::new();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let request: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
        let id = request["id"].clone();
        if request["frames"].is_array() {
            let _ = writeln!(out, "{}", frame_designs(input, &request));
            let _ = out.flush();
            holder.publish(exact_kernel::style::wide::WideMark::default());
            continue;
        }
        let key = request["key"].as_str().unwrap_or_default().to_string();
        if held.as_ref().is_none_or(|(k, ..)| *k != key) {
            held = None;
            match contract::compile_web_js(input, None, None, false).0 {
                Ok((plan, _)) => {
                    let tokens = exact_runner::design::tokens(&plan);
                    let digest = format!(
                        "{} {}",
                        exact_runner::design::shape(&plan),
                        exact_runner::design::digest(&tokens)
                    );
                    let declared = modes::Declared::of(&plan);
                    held = Some((digest, plan, declared));
                }
                Err(errors) => {
                    let message: Vec<String> = errors.iter().map(ToString::to_string).collect();
                    let _ = writeln!(
                        out,
                        "{}",
                        serde_json::json!({"id": id, "error": message.join("\n")})
                    );
                    continue;
                }
            }
        }
        let reply = match &held {
            Some((digest, plan, declared)) if *digest == key => {
                let values: Vec<(String, Vec<String>)> =
                    serde_json::from_value(request["patch"].clone()).unwrap_or_default();
                let names: Vec<String> = values.iter().map(|(n, _)| n.clone()).collect();
                patched(plan, &values).map_or_else(
                    || serde_json::json!({"id": id, "fallback": true}),
                    |next| {
                        // The runner's theme-table cache knows a plan by its
                        // buffers, which a patched copy may reuse: started over.
                        let _ = exact_runner::bridge::role_overrides(&next);
                        let tokens = exact_runner::design::tokens(&next);
                        let structure = modes::structure_of(plan, &next);
                        serde_json::json!({"id": id, "digest": exact_runner::design::digest(&tokens), "structure": structure, "tokens": modes::rows(&next, declared, Some(&names))})
                    },
                )
            }
            _ => serde_json::json!({"id": id, "fallback": true}),
        };
        let _ = writeln!(out, "{reply}");
        let _ = out.flush();
        // The frame's wide colours are text in its reply now: this process
        // holds none, so the table may sweep them (a sweep waits for a
        // holder, and this one's empty mark closes the frame's batch).
        holder.publish(exact_kernel::style::wide::WideMark::default());
    }
    ExitCode::SUCCESS
}

/// `plan` with each row of `values` set per full app tuple (the first its
/// value), or none when a row would gain or lose its slices. A name with no
/// row changes nothing.
fn patched(plan: &exact_plan::Plan, values: &[(String, Vec<String>)]) -> Option<exact_plan::Plan> {
    let mut plan = plan.clone();
    for (name, css) in values {
        let Some(i) = plan.theme.iter().position(|r| plan.str(r.name) == name) else {
            continue;
        };
        let first = css.first()?;
        let (start, len) = (
            plan.theme[i].slices.start as usize,
            plan.theme[i].slices.len as usize,
        );
        let varies = css.iter().any(|c| c != first);
        if varies != (len > 0) || varies && css.len() != len {
            return None;
        }
        let mut intern = |text: &str| {
            plan.strings.push(text.to_string());
            exact_plan::StrId(plan.strings.len() as u32 - 1)
        };
        let value = intern(first);
        let slices: Vec<exact_plan::StrId> = if varies {
            css.iter().map(|c| intern(c)).collect()
        } else {
            Vec::new()
        };
        plan.theme[i].value = value;
        for (k, s) in slices.into_iter().enumerate() {
            plan.theme_slices[start + k].value = s;
        }
    }
    Some(plan)
}

fn refuse_web_listed(input: &str, plan: &exact_plan::Plan) -> Result<(), String> {
    match exact_runner::runner::scan_listed(plan) {
        Ok(Some(m)) => Err(format!("{input}:0:0 [web-listed-input] `{m}` declares a listed `origin.input`, which is unavailable on the web")),
        Err(e) => Err(format!("{input}:0:0 [web-listed-input] {e}")),
        Ok(None) => Ok(()),
    }
}

fn fail(e: impl std::fmt::Display) -> ExitCode {
    eprintln!("{e}");
    ExitCode::from(1)
}

fn read_web_plans(
    p: &Path,
    depth: u8,
    check: bool,
    mut out: Option<(&Path, &mut BTreeMap<String, exact_plan::Plan>)>,
) -> Result<(), String> {
    let f = p.display().to_string();
    let io = |e: std::io::Error| format!("{f}: {e}");
    let m = match std::fs::symlink_metadata(p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && depth == 0 => return Ok(()),
        other => other.map_err(io)?,
    };
    if m.file_type().is_symlink() || depth > 32 {
        return Err(format!("{f}: refused staged path"));
    }
    // A `.plan` name is a plan to read: a directory there is refused, not walked as an empty tree.
    let plan_leaf = depth > 0 && p.extension().is_some_and(|x| x == "plan");
    if m.is_dir() && !plan_leaf {
        for e in std::fs::read_dir(p).map_err(io)? {
            let e = e.map_err(io)?;
            let (c, ft) = (e.path(), e.file_type().map_err(io)?);
            if !ft.is_file() || c.extension().is_some_and(|x| x == "plan") {
                read_web_plans(
                    &c,
                    depth + 1,
                    check,
                    out.as_mut().map(|(d, m)| (*d, &mut **m)),
                )?;
            }
        }
        return Ok(());
    }
    if depth == 0 {
        return Err(format!("{f}: expected a directory"));
    }
    if !m.is_file() {
        return Err(format!("{f}: expected a regular file"));
    }
    let b = std::fs::read(p).map_err(io)?;
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let plan = match exact_plan::Plan::decode(&b) {
        Err(exact_plan::PlanError::WrongEntry) => exact_plan::Plan::decode_snapshot(&b, stem),
        other => other,
    }
    .map_err(|e| format!("{f}: {e}"))?;
    check.then(|| refuse_web_listed(&f, &plan)).transpose()?;
    if let Some((_, map)) =
        out.filter(|(d, _)| p.parent() == Some(d) && plan.snapshot_refresh.is_some())
    {
        map.insert(stem.to_owned(), plan);
    }
    Ok(())
}

const ENTRY_MANIFEST: &str = ".exact-entry-plans.json";

struct PendingEntries {
    files: Vec<(String, Vec<u8>)>,
    owned: BTreeSet<String>,
    had_manifest: bool,
}

fn prepare_entries(dir: &Path, entries: &Entries) -> Result<PendingEntries, String> {
    let files = match entries {
        Entries::Compiled(m) => contract::snapshot::entry_files(m),
        Entries::Decoded(_) => Vec::new(),
    };
    let manifest = dir.join(ENTRY_MANIFEST);
    let (owned, had_manifest) = match std::fs::symlink_metadata(&manifest) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (BTreeSet::new(), false),
        Err(e) => return Err(format!("{}: {e}", manifest.display())),
        Ok(m) if m.file_type().is_symlink() || !m.is_file() => {
            return Err(format!("{}: refused entry manifest", manifest.display()));
        }
        Ok(_) => {
            let bytes =
                std::fs::read(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
            let list: Vec<String> = serde_json::from_slice(&bytes)
                .map_err(|e| format!("{}: {e}", manifest.display()))?;
            if let Some(rel) = list
                .iter()
                .find(|rel| !contract::snapshot::is_entry_file(rel))
            {
                return Err(format!(
                    "{}: names `{rel}`, which the compiler never writes; remove the manifest or use a clean -o directory",
                    manifest.display()
                ));
            }
            (list.into_iter().collect(), true)
        }
    };
    // Every file in either tree must be one this compiler wrote, even when this app writes no
    // entry: a later build from `app.plan` reads these trees as the app's entries.
    for sub in ["plans", "activities"] {
        let sub_dir = dir.join(sub);
        match std::fs::symlink_metadata(&sub_dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", sub_dir.display())),
            Ok(m) if m.file_type().is_symlink() || !m.is_dir() => {
                return Err(format!("{}: expected a directory", sub_dir.display()));
            }
            Ok(_) => {}
        }
        for entry in
            std::fs::read_dir(&sub_dir).map_err(|e| format!("{}: {e}", sub_dir.display()))?
        {
            let entry = entry.map_err(|e| format!("{}: {e}", sub_dir.display()))?;
            let ft = entry
                .file_type()
                .map_err(|e| format!("{}: {e}", entry.path().display()))?;
            let name = entry.file_name();
            let rel = format!("{sub}/{}", name.to_string_lossy());
            if ft.is_symlink() || !ft.is_file() || !owned.contains(&rel) {
                return Err(format!(
                    "{}: contains unowned entry `{}`; remove it or use a clean -o directory",
                    sub_dir.display(),
                    name.to_string_lossy()
                ));
            }
        }
    }
    Ok(PendingEntries {
        files,
        owned,
        had_manifest,
    })
}

fn write_fresh_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .ok_or_else(|| format!("{}: missing parent directory", path.display()))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("{}: invalid file name", path.display()))?;
    if let Ok(m) = std::fs::symlink_metadata(path) {
        if m.file_type().is_symlink() || !m.is_file() {
            return Err(format!("{}: expected a regular file", path.display()));
        }
    }
    let mut created = None;
    for _ in 0..64 {
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let tmp = parent.join(format!(".{name}.{}.{seq}.tmp", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(file) => {
                created = Some((tmp, file));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("{}: {e}", tmp.display())),
        }
    }
    let (tmp, mut file) =
        created.ok_or_else(|| format!("{}: could not allocate temporary file", path.display()))?;
    let write_res = file
        .write_all(bytes)
        .and_then(|()| file.flush())
        .map_err(|e| format!("{}: {e}", tmp.display()));
    drop(file);
    if let Err(err) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("{}: {e}", path.display()));
    }
    Ok(())
}

enum EntryOp<'a> {
    Remove(&'a Path),
    Write(&'a Path, &'a [u8]),
    RemoveEmptyDir(&'a Path),
}

impl PendingEntries {
    fn write(self, dir: &Path) -> Result<(), String> {
        if self.files.is_empty() && !self.had_manifest {
            return Ok(());
        }
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        self.write_with(dir, |op| match op {
            EntryOp::Remove(path) => match std::fs::symlink_metadata(path) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(e) => Err(format!("{}: {e}", path.display())),
                Ok(m) if m.file_type().is_symlink() || !m.is_file() => {
                    Err(format!("{}: refused non-regular file", path.display()))
                }
                Ok(_) => std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display())),
            },
            EntryOp::Write(path, bytes) => {
                if let Some(parent) = path.parent().filter(|p| *p != dir) {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("{}: {e}", parent.display()))?;
                    let m = std::fs::symlink_metadata(parent)
                        .map_err(|e| format!("{}: {e}", parent.display()))?;
                    if m.file_type().is_symlink() || !m.is_dir() {
                        return Err(format!("{}: expected a directory", parent.display()));
                    }
                }
                write_fresh_file(path, bytes)
            }
            EntryOp::RemoveEmptyDir(sub) => {
                let _ = std::fs::remove_dir(sub);
                Ok(())
            }
        })
    }

    fn write_with(
        self,
        dir: &Path,
        mut apply: impl FnMut(EntryOp<'_>) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.files.is_empty() && !self.had_manifest {
            return Ok(());
        }
        let manifest = dir.join(ENTRY_MANIFEST);
        let new_paths: BTreeSet<&str> = self.files.iter().map(|(rel, _)| rel.as_str()).collect();
        let union: Vec<&str> = self
            .owned
            .iter()
            .map(String::as_str)
            .chain(new_paths.iter().copied())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        if !union.is_empty() {
            apply(EntryOp::Write(
                &manifest,
                &serde_json::to_vec(&union).unwrap(),
            ))?;
        }
        // Remove stale owned names before installing replacements so a case-only rename
        // on a case-insensitive volume does not unlink the newly written replacement.
        for rel in &self.owned {
            if !new_paths.contains(rel.as_str()) {
                apply(EntryOp::Remove(&dir.join(rel)))?;
            }
        }
        for (rel, bytes) in &self.files {
            apply(EntryOp::Write(&dir.join(rel), bytes))?;
        }
        for sub in ["plans", "activities"] {
            let prefix = format!("{sub}/");
            if !new_paths.iter().any(|rel| rel.starts_with(&prefix))
                && self.owned.iter().any(|rel| rel.starts_with(&prefix))
            {
                apply(EntryOp::RemoveEmptyDir(&dir.join(sub)))?;
            }
        }
        if new_paths.is_empty() {
            apply(EntryOp::Remove(&manifest))?;
        } else {
            let final_paths: Vec<&str> = new_paths.into_iter().collect();
            apply(EntryOp::Write(
                &manifest,
                &serde_json::to_vec(&final_paths).unwrap(),
            ))?;
        }
        Ok(())
    }
}

enum Entries {
    Compiled(BTreeMap<String, contract::snapshot::Entry>),
    Decoded(BTreeMap<String, exact_plan::Plan>),
}

fn load_entries(
    path: &Path,
    entries_root: Option<&Path>,
    app: Option<&Path>,
    from_plan: bool,
    check: bool,
) -> Result<Entries, String> {
    if from_plan {
        let mut out = BTreeMap::new();
        let root = match entries_root {
            Some(r) => {
                let m =
                    std::fs::symlink_metadata(r).map_err(|e| format!("{}: {e}", r.display()))?;
                if m.file_type().is_symlink() || !m.is_dir() {
                    return Err(format!("{}: refused staged path", r.display()));
                }
                Some(r)
            }
            None => path.parent(),
        };
        if let Some(root) = root {
            let plans = root.join("plans");
            read_web_plans(&plans, 0, check, Some((&plans, &mut out)))?;
            read_web_plans(&root.join("activities"), 0, check, None)?;
            contract::snapshot::check_entry_trees(root)?;
        }
        return Ok(Entries::Decoded(out));
    }
    let Some(app) = app else {
        return Ok(Entries::Decoded(BTreeMap::new()));
    };
    let compiled = contract::snapshot::entries(app)?;
    if check {
        for e in compiled.values() {
            let source = app.join(e.declaration.source());
            refuse_web_listed(&source.display().to_string(), &e.plan)?;
        }
    }
    Ok(Entries::Compiled(compiled))
}

/// A selected entry calls the app's data module with its own source signatures.
/// The module is authored against every source in the app, including widget refreshes.
/// `rust_sources`: those a Rust module beside app.ts answers, which app.ts does not.
fn write_declarations(
    dir: &Path,
    input: &str,
    app: Option<&Path>,
    plan: &exact_plan::Plan,
    app_types: bool,
    rust_sources: &[String],
    entries: &Entries,
) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let contract_path = app
        .map(|dir| dir.join("app.contract"))
        .or_else(|| (!input.ends_with(".plan")).then(|| std::path::PathBuf::from(input)));
    let exports = contract_path.as_deref().and_then(contract::design_exports);
    let owner;
    let data = if app_types {
        let path = app
            .ok_or("--app-types requires --app <dir>")?
            .join("app.contract");
        owner = contract::compile_path_all_unchecked(&path, false)
            .map_err(|errors| {
                errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n")
            })?
            .0;
        std::fs::write(
            dir.join("entry-answer.ts"),
            contract::typescript_entry_answer(plan)?,
        )
        .map_err(|e| e.to_string())?;
        &owner
    } else {
        plan
    };
    let declared = match entries {
        Entries::Compiled(m) => contract::snapshot::source_plan(m, data)?,
        Entries::Decoded(m) => contract::snapshot::source_plan(m, data)?,
    };
    let declarations = contract::typescript_exporting(&declared, exports.as_deref(), rust_sources)?;
    std::fs::write(dir.join("app.contract.d.ts"), declarations).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    contract::output::blocking_output();
    if let Err(e) = contract::root::find_for_executable() {
        eprintln!("exact-web-js: {e}");
        return ExitCode::from(2);
    }
    // `--sites` (a development build): each element names its plan node, and
    // a Contract compiled here leaves its source map beside the plan.
    let all: Vec<String> = std::env::args().skip(1).collect();
    if let [cmd, file] = all.as_slice() {
        if cmd == "frame-designs" {
            exact_web::link(exact_web_capabilities::ALL);
            exact_kernel::style::roles::set_column(exact_kernel::style::roles::Column::Neutral);
            let _every = modes::every(true);
            let Ok(request) = serde_json::from_reader(std::io::stdin().lock()) else {
                return ExitCode::from(2);
            };
            println!("{}", frame_designs(std::path::Path::new(file), &request));
            return ExitCode::SUCCESS;
        }
        if cmd == "design-serve" {
            return design_serve(std::path::Path::new(file));
        }
        if cmd == "normalize-grants" {
            return match std::fs::read_to_string(file) {
                Ok(spec) => {
                    // The native bake's refusal too (js/bake/src/lib.rs), so
                    // the web build fails where a native one would.
                    match exact_runner::auth::session_grant_refusal(&spec) {
                        Some(refusal) => println!("{}", serde_json::json!({ "error": refusal })),
                        None => println!("{}", exact_runner::grants::normalized_json(&spec)),
                    }
                    ExitCode::SUCCESS
                }
                Err(error) => fail(format!("{file}: {error}")),
            };
        }
    }
    if let [cmd, input, text] = all.as_slice() {
        if cmd == "design" {
            return scrub_design(std::path::Path::new(input), text);
        }
        if cmd == "inspect-table" {
            return inspect_table(input, text);
        }
    }
    if all.as_slice() == ["compile-serve"] {
        return compile_serve::serve();
    }
    if all.first().map(String::as_str) == Some("check-web-plan") && all.len() >= 2 {
        return all[1..]
            .iter()
            .try_for_each(|f| read_web_plans(Path::new(f), 1, true, None))
            .map_or_else(fail, |()| ExitCode::SUCCESS);
    }
    compile_serve::run_cli(all)
}

/// An emit refusal that names its plan node (`node 12: …`), resolved through
/// the development source map to the declaration and its call sites.
fn at_source(refusal: &str, map: &contract::SourceMap) -> Option<contract::CompileError> {
    let (node, message) = refusal.strip_prefix("node ")?.split_once(": ")?;
    let site = exact_plan::NodesId(node.parse().ok()?);
    let located = map.bake_error(&contract::BakeError::Lint {
        id: "web-target",
        message: message.to_string(),
        site: Some(site),
    });
    located.file.is_some().then_some(located)
}

fn dump_plan(plan: &exact_plan::Plan) {
    use crate::code::{Scope, Uses};
    use exact_kernel::NodeType;
    let mut uses = Uses::default();
    let s = Scope::default();
    let f = |code: exact_plan::Code, uses: &mut Uses, scope: &Scope, params: usize| {
        code::function(plan, plan.code(code), scope, params, uses)
            .unwrap_or_else(|e| format!("<{e}>"))
    };
    eprintln!("router: {:?}", plan.router);
    for (i, r) in plan.slots.iter().enumerate() {
        eprintln!(
            "slot {i} {} = {}",
            plan.str(r.name),
            f(r.init, &mut uses, &s, 0)
        );
    }
    for (i, r) in plan.derives.iter().enumerate() {
        eprintln!(
            "derive {i} {} = {}",
            plan.str(r.name),
            f(r.body, &mut uses, &s, 0)
        );
    }
    for (i, r) in plan.resources.iter().enumerate() {
        eprintln!(
            "resource {i} {} = {}(..{})",
            plan.str(r.name),
            plan.str(r.source),
            r.args.len
        );
    }
    let a = Scope {
        action: true,
        ..Scope::default()
    };
    for (i, r) in plan.actions.iter().enumerate() {
        eprintln!(
            "action {i} {} = {}",
            plan.str(r.name),
            f(r.body, &mut uses, &a, r.params.len as usize)
        );
    }
    for (i, r) in plan.regions.iter().enumerate() {
        eprintln!(
            "region {i} {:?} parent {:?} arm {:?} order {} arms {:?}",
            r.kind, r.parent, r.arm, r.order, r.arms
        );
    }
    for (i, n) in plan.nodes.iter().enumerate() {
        eprintln!(
            "node {i} type {:?} parent {:?} arm {:?} order {} bindings {} handlers {}",
            NodeType::from_wire(n.node_type),
            n.parent,
            n.arm,
            n.order,
            n.bindings.len,
            n.handlers.len
        );
    }
}

#[test]
fn data_bind_plan_keeps_signatures_within_logic_message_limit() {
    let huge_ui_enum = "x".repeat(exact_runner::MAX_HOST_WORK_BYTES);
    let source = format!(
        r#"shape Greeting
  text: string

component App
  state label: enum<"Ready", "{huge_ui_enum}"> = "Ready"
  resource greeting = greeting("A") as shape Greeting
  view
    column
      text label
      text greeting.text
"#
    );
    let mut plan = contract::compile(&source).unwrap();
    plan.app_id = "example.bind".into();
    let bytes = plan.for_data_bind().encode();
    assert!(bytes.len() + 9 <= exact_runner::MAX_HOST_WORK_BYTES);
    let bound = exact_plan::Plan::decode(&bytes).unwrap();
    assert_eq!(bound.app_id, "example.bind");
    assert_eq!(bound.sources.len(), 1);
    assert_eq!(bound.str(bound.sources[0].name), "greeting");
    let param_ty = bound.type_(bound.source_params[bound.sources[0].params.start as usize].ty);
    assert_eq!(param_ty.kind, exact_plan::TypeKind::String);
    let ty = bound.type_(bound.sources[0].ty);
    assert_eq!(bound.str(ty.name), "Greeting");
    let field = &bound.fields[ty.fields.start as usize];
    assert_eq!(bound.str(field.name), "text");
    assert!(bound.strings.iter().all(|s| s.len() < 1024));
}

/// Each of the kernel's colour roles but CSS's system colours, by its name as
/// `-exact-<name>` writes it, as the page's CSS writes the role under the
/// app's theme (LLP 1094.000 D19, LLP 1095).
fn drag_roles(plan: &exact_plan::Plan) -> serde_json::Map<String, serde_json::Value> {
    let _theme = exact_kernel::style::theme::bind(&exact_runner::bridge::theme_table(plan));
    let mut roles = serde_json::Map::new();
    for (id, role) in exact_kernel::COLOR_ROLES.iter().enumerate() {
        let Ok(id) = u8::try_from(id) else { break };
        if exact_kernel::style::roles::is_css_system(role) {
            continue;
        }
        let mut css = String::new();
        exact_kernel::gradient::color_css(&mut css, exact_kernel::ColorValue::Role(id));
        roles.insert(role.name.to_ascii_lowercase(), css.into());
    }
    roles
}

/// The compiler's warnings a web build prints: all but `lower-env-in-owner`, as on the web `env()` is the browser's own
/// form, read where a box meets the edge (LLP 1123 D17).
fn web_warnings(mut warned: Vec<contract::CompileError>) -> Vec<contract::CompileError> {
    warned.retain(|w| w.id != "lower-env-in-owner");
    warned
}

#[cfg(test)]
mod web_warnings_tests {
    /// A route that reads the window's `env()` is warned for by the compiler, and not by a web build.
    #[test]
    fn a_web_build_leaves_env_in_a_route_unwarned() {
        let dir = std::env::temp_dir().join(format!("exact-web-warnings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.contract");
        std::fs::write(&path, "routes nav\n  home \"/\"\n\ncomponent App\n  view\n    main navigationKey=`${top(nav).id}` navigationBack=\"back\"\n      for e in stack(nav) key=e.id\n        column navigationKey=`${e.id}`\n          header\n            text \"Home\" role=\"heading\" aria-level=1\n          column padding-top=\"env(safe-area-inset-top)\"\n").unwrap();
        let (_, warned) = contract::compile_path_all_with_warnings(&path, false);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(
            warned.iter().any(|w| w.id == "lower-env-in-owner"),
            "{warned:?}"
        );
        assert!(!super::web_warnings(warned)
            .iter()
            .any(|w| w.id == "lower-env-in-owner"));
    }

    #[test]
    fn pending_entries_case_only_rename_preserves_replacement_on_case_insensitive_volume() {
        use std::collections::{BTreeMap, BTreeSet};
        use std::path::Path;
        let dir = Path::new("/out");
        let rel_of = |p: &Path| {
            p.strip_prefix(dir)
                .unwrap()
                .to_str()
                .unwrap()
                .replace('\\', "/")
        };
        let mut fs: BTreeMap<String, (String, Vec<u8>)> = BTreeMap::from([
            (
                "plans/card.plan".into(),
                ("plans/card.plan".into(), b"old".to_vec()),
            ),
            (
                "plans/widgets.json".into(),
                ("plans/widgets.json".into(), b"old-reg".to_vec()),
            ),
        ]);
        let mut ops: Vec<(&'static str, String)> = Vec::new();
        let pending = super::PendingEntries {
            files: vec![
                ("plans/Card.plan".into(), b"new".to_vec()),
                ("plans/widgets.json".into(), b"new-reg".to_vec()),
            ],
            owned: BTreeSet::from(["plans/card.plan".into(), "plans/widgets.json".into()]),
            had_manifest: true,
        };
        pending
            .write_with(dir, |op| {
                match op {
                    super::EntryOp::Remove(p) => {
                        let r = rel_of(p);
                        ops.push(("rm", r.clone()));
                        fs.remove(&r.to_ascii_lowercase());
                    }
                    super::EntryOp::Write(p, b) => {
                        let r = rel_of(p);
                        ops.push(("write", r.clone()));
                        fs.insert(r.to_ascii_lowercase(), (r, b.to_vec()));
                    }
                    super::EntryOp::RemoveEmptyDir(_) => {}
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(
            fs.get("plans/card.plan"),
            Some(&("plans/Card.plan".into(), b"new".to_vec()))
        );
        assert_eq!(
            fs.get("plans/widgets.json"),
            Some(&("plans/widgets.json".into(), b"new-reg".to_vec()))
        );
        let rm_at = ops
            .iter()
            .position(|o| *o == ("rm", "plans/card.plan".into()))
            .unwrap();
        let write_at = ops
            .iter()
            .position(|o| *o == ("write", "plans/Card.plan".into()))
            .unwrap();
        assert!(rm_at < write_at, "ops={ops:?}");
    }
}

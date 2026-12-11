//! The compiler as one call.
//!
//! @ref LLP 1004 D2 (the driver) / D4 (constant resources are compiled data)
//! / D6 (the corpus)
//!
//! `compile` runs the four passes and returns a validated plan whose bytes
//! are a pure function of the source. `bake` then boots the runner once
//! against the app's data source and writes every resource's boot value into
//! the plan, so the first frame on a device needs no host and no seam. The
//! compiler is, for one frame, a host.
// One audited `#[allow(unsafe_code)]` lives in `output::blocking_output`.
#![deny(unsafe_code)]
#![deny(missing_docs)]
mod build_advice;
use build_advice::compile_path_all_warned_with;
pub mod controls;
pub use build_advice::{
    compile_frame_with_warnings, compile_path_advised, compile_path_for_target_with_warnings,
    compile_path_in_app_with_warnings, compile_web_js, compile_web_js_details, information,
    resource_clock_warnings, surface_findings, warning_rank, web_only, web_only_line,
    web_only_said, Advised, WebJsDetails,
};

mod activities;
mod bake_lint;
mod excerpt;
mod fence;
pub use excerpt::excerpt;

/// Whether an attribute writes paint rows alone (LLP 1122 D14): `set-row`
/// edits one; a `@media` row, a layout row, a prop or a handler is the author's.
/// The source map marks a written row that is not (`layout`).
pub fn paint_row(a: &contract_syntax::Attr) -> bool {
    if contract_syntax::media::media_of(&a.name).is_some() {
        return false;
    }
    let rows = contract_lower::tags::rows(a);
    !rows.is_empty() && !rows.iter().any(|r| r.affects_layout())
}
mod declaration;
/// A faced tool's signature and digest (LLP 1133.023 D8).
pub mod faces;
pub mod functions;
pub mod gallery;
mod gpu_requirements;
mod grants;
/// The Lean backend: a program as a term of `semantics/` (LLP-free; see
/// `semantics/README.md`).
pub mod lean;
mod logic;
mod manifest;
mod map;
mod midi;
mod module_events;
mod module_rust;
mod modules;
pub mod native;
mod orientationlock;
pub mod output;
pub mod package_gpu;
mod package_views;
pub mod picker;
mod resolve;
mod retained;
pub mod root;
mod shape_schema;
pub mod web_bake;
pub use retained::{check_path_reusing, retention_build, Check, Kept, Retained, Stop};
mod properties;
mod reach;
mod rust;
mod sources;
mod strings;
mod surface;
use surface::fact_shape;
mod symbols;
pub use contract_analyze::SuggestionCheck;
pub use properties::{
    check_and_resolve_test_substitutes, check_properties, check_properties_path, check_suggestions,
    check_suggestions_path, check_test_substitutes, properties, property_program,
    resolve_properties_path, resolve_test_states_path, tests, tests_with_defaults,
};
pub mod test_cache;
mod tests_json;
pub use tests_json::{authored_json, properties_json, test_json, tests_json};
pub mod forma_gen;
pub mod forma_levels;
pub mod forma_params;
/// `uses` (LLP 1121 stage 4, commit 6): where the app reads a token.
pub mod forma_uses;
pub mod snapshot;
pub mod terminal;
mod typescript;
pub mod watch;
pub mod watch_sync;
pub use contract_lower::inputs::{with_observer as with_input_observer, InputRead};
pub use contract_lower::platform_reach::bake_target;
pub(crate) fn observe_file(path: &Path) {
    contract_lower::inputs::observe(path, InputRead::Bytes);
}
pub(crate) fn observe_listing(path: &Path) {
    contract_lower::inputs::observe(path, InputRead::Listing);
}
pub(crate) fn observed_is_file(path: &Path) -> bool {
    observe_file(path);
    path.is_file()
}
pub(crate) fn observed_read_to_string(path: &Path) -> std::io::Result<String> {
    observe_file(path);
    std::fs::read_to_string(path)
}
pub use contract_lower::vocab::{collection_edge_refusal, collection_visible_range_refusal};
use contract_lower::{Profile, SourceOutput};
pub use contract_types::strings::Strings;
/// The data seam, re-exported for an app's build script: the bake asks the
/// crate its grants for the compatibility id (`Caltrain.grants()`).
pub use exact_runner::DataSource;
mod preload;
mod rerun;
pub use logic::{
    apple_linked, fold_service, linked_uses, linux_entry, native_storage_constructor, rust_entry,
    rust_entry_composed, rust_entry_naming, web_linked, web_rust_mode,
};
pub use manifest::{Activity, Choices, Configuration, Manifest, Parameter, RustData, Widget};
pub use manifest::{Control, ControlAction};
pub use map::{compile_for_comparison, plan_digest, ComparisonInput, SourceMap};
pub use module_rust::{build_module_rust, module_rust, module_rust_path};
pub use preload::preload_expression;
pub use rerun::{
    rerun_if_appears, rerun_if_changed, watch_native_build, watch_sources, NativeWatch,
};
pub use resolve::Origin;
pub use rust::{build_rust, compile_path_for_rust, rust, write_output};
pub use sources::{
    code_beside, design_name_error, design_path, with_contract_texts, with_design_text, GraphBase,
    Package, Source, SourceGraph,
};
pub use symbols::{
    editor_elements_json, editor_symbols_json, symbols_json, ElementFilters, PartialSymbols,
};
pub use typescript::{
    design_exports, typescript, typescript_entry_answer, typescript_exporting, typescript_sources,
};
/// The app's strings tables (LLP 1060 D1), `None` for an app without a
/// `strings` directory, every refusal in one message: the bake reads grant
/// purposes from them (LLP 1069.008 D1).
pub fn strings_tables(app_root: &Path) -> Result<Option<std::sync::Arc<Strings>>, String> {
    strings::load(app_root, &app_root.join("app.contract")).map_err(|all| {
        all.iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n")
    })
}
use contract_syntax::{File, Span};
use exact_kernel::Kernel;
use exact_plan::builder::PlanBuilder;
use exact_plan::{Plan, ResourcesId};
use exact_runner::{Runner, RunnerError};
use std::path::{Path, PathBuf};
/// A refusal from `bake`: the runner's, or the layout lint's (LLP 1017 P1d).
#[derive(Debug)]
pub enum BakeError {
    /// The runner refused to boot or to settle.
    Runner(RunnerError),
    /// The first frame, laid out at [`LINT_VIEWPORT`], shows a layout that
    /// cannot be what the author meant.
    Lint {
        /// Stable id: `bake-scroll-unbounded`, `bake-zero-size`, `bake-layout`,
        /// `bake-binding-trap`.
        id: &'static str,
        /// What and where — the node by its `testId` when it has one.
        message: String,
        /// The offending plan node, when a measured node caused the refusal.
        /// A development source map resolves it to the authored declaration.
        site: Option<exact_plan::NodesId>,
    },
}
impl std::fmt::Display for BakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            // A TypeScript source that read storage at build (the prelude's refusal;
            // authoring bench: an iOS bake panicked where the web build had not).
            BakeError::Runner(RunnerError::Data {
                resource,
                error: exact_runner::DataError::Unavailable(m),
            }) if m == "storage is unavailable during bake" => write!(
                f,
                "`{resource}` read storage while baking, where there is none ({m}): catch \
                 the refusal in the source (`e.code === 'bake'` in TypeScript) and answer a \
                 placeholder; every host asks the source again at launch"
            ),
            BakeError::Runner(RunnerError::Plan(
                e @ (exact_plan::PlanError::BadCount { .. }
                | exact_plan::PlanError::SiteTooDeep { .. }),
            )) => write!(f, "{e}"),
            BakeError::Runner(e) => write!(f, "{e:?}"),
            BakeError::Lint { id, message, .. } => write!(f, "[{id}] {message}"),
        }
    }
}
impl std::error::Error for BakeError {}
impl From<RunnerError> for BakeError {
    fn from(e: RunnerError) -> Self {
        BakeError::Runner(e)
    }
}
/// The viewport the lint lays the first frame out at: a phone, in points.
pub const LINT_VIEWPORT: (f32, f32) = (390.0, 844.0);
/// A related authored location, with its own independently resolved file.
#[derive(Debug, Clone, PartialEq)]
pub struct RelatedLocation {
    /// Original token range and compilation-local file identity.
    pub span: Span,
    /// Resolved source path, absent for standalone source text.
    pub file: Option<PathBuf>,
    /// Why this declaration or binding is relevant.
    pub note: String,
}
/// Any rejection from any pass, with its stable id and span.
#[derive(Debug, Clone, PartialEq)]
pub struct CompileError {
    /// Which pass.
    pub pass: &'static str,
    /// Stable id.
    pub id: String,
    /// What went wrong.
    pub message: String,
    /// Original token range, including its compilation-local source identity.
    pub span: Span,
    /// Resolved file path, absent for standalone source text or a failure outside a source file.
    pub file: Option<Box<Path>>,
    /// Other authored declarations or bindings involved in this rejection.
    pub related: Box<[RelatedLocation]>,
}
impl CompileError {
    /// A warning (LLP 1116 D6): lowering's non-fatal diagnostic, which fails
    /// no build and no test and is reported after the refusals.
    pub fn warning(e: contract_lower::LowerError) -> CompileError {
        CompileError {
            pass: "warning",
            ..CompileError::from(e)
        }
    }
    /// Whether this is a warning, not a refusal.
    pub fn is_warning(&self) -> bool {
        self.pass == "warning"
    }
    /// A machine-readable diagnostic (LLP 1035.005 D2). Columns are one-based
    /// UTF-8 byte offsets with an exclusive end; zero means no source range.
    /// Standalone source has a null file. Every related location owns its file;
    /// no location is guessed from message text. `severity` is `"error"` for
    /// a refusal and `"warning"` for a warning (LLP 1116 D6).
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "id": self.id,
            "severity": if self.is_warning() { "warning" } else { "error" },
            "message": self.message,
            "file": self.file.as_ref().map(|file| file.to_string_lossy()),
            "line": self.span.line,
            "col": self.span.col,
            "end_col": self.span.end_col,
            "related": self.related.iter().map(|related| serde_json::json!({
                "file": related.file.as_ref().map(|file| file.to_string_lossy()),
                "line": related.span.line,
                "col": related.span.col,
                "end_col": related.span.end_col,
                "note": related.note,
            })).collect::<Vec<_>>(),
        })
        .to_string()
    }
}
impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(file) = &self.file {
            write!(f, "{}:", file.display())?;
        }
        let severity = if self.is_warning() { "warning " } else { "" };
        write!(f, "{} {severity}[{}] {}", self.span, self.id, self.message)?;
        for related in self.related.iter() {
            write!(f, "\n  ")?;
            if let Some(file) = &related.file {
                write!(f, "{}:", file.display())?;
            }
            write!(f, "{}: {}", related.span, related.note)?;
        }
        Ok(())
    }
}
impl std::error::Error for CompileError {}
macro_rules! from_pass {
    ($ty:path, $pass:expr) => {
        impl From<$ty> for CompileError {
            fn from(e: $ty) -> Self {
                CompileError {
                    pass: $pass,
                    id: e.id.to_string(),
                    message: e.message,
                    span: e.span,
                    file: None,
                    related: Box::new([]),
                }
            }
        }
    };
}
macro_rules! from_pass_related {
    ($ty:path, $pass:expr) => {
        impl From<$ty> for CompileError {
            fn from(error: $ty) -> Self {
                Self {
                    pass: $pass,
                    id: error.id.into(),
                    message: error.message,
                    span: error.span,
                    file: None,
                    related: error
                        .related
                        .into_iter()
                        .map(|related| RelatedLocation {
                            span: related.span,
                            file: None,
                            note: related.note,
                        })
                        .collect(),
                }
            }
        }
    };
}
from_pass_related!(contract_syntax::SyntaxError, "syntax");
from_pass!(contract_types::TypeError, "types");
from_pass_related!(contract_analyze::AnalyzeError, "analyze");
from_pass!(contract_lower::LowerError, "lower");
/// A source text's components' `param.` names as their tokens (LLP 1121
/// D15), as the loader writes them for a file; a text with no path is
/// `app.contract`, as an app's root is. A text with no path has no members
/// files either, so one that names any is refused.
pub(crate) fn params(file: &mut contract_syntax::File) -> Result<(), CompileError> {
    sources::standalone_members(file)?;
    contract_syntax::sums::elaborate(file)?;
    for c in &mut file.components {
        c.params
            .identity
            .get_or_insert_with(|| format!("app.contract#{}", c.name));
    }
    let mut refused = contract_lower::params::rewrite(file);
    refused.extend(contract_lower::params::unused(file));
    match refused.into_iter().next() {
        Some(e) => Err(e.into()),
        None => Ok(()),
    }
}
/// A source text's `var()`s as its tokens (LLP 1153 D6), as the loader
/// writes them for a file, from the one design a text has, its inline
/// `theme`: the first row refused, or the warning for a fallback dropped.
fn vars(file: &mut contract_syntax::File) -> Result<Vec<CompileError>, CompileError> {
    let tokens = contract_lower::var_tokens::Tokens::of(None, &[], file.theme.as_ref())
        .with_runtime([&*file]);
    let found = contract_lower::var_tokens::rewrite(file, &tokens);
    if let Some(e) = found.refused.into_iter().next() {
        return Err(e.into());
    }
    let fallback = contract_lower::var_tokens::fallback_warning(&found.fallbacks);
    let undeclared = contract_lower::var_tokens::undeclared_warning(&found.undeclared);
    Ok(fallback
        .into_iter()
        .chain(undeclared)
        .map(CompileError::warning)
        .collect())
}
/// Compile standalone text to a validated plan. Use [`compile_path`] for relative imports.
pub fn compile(src: &str) -> Result<Plan, CompileError> {
    compile_text(src, SourceOutput::Places)
}
fn compile_text(src: &str, output: SourceOutput) -> Result<Plan, CompileError> {
    let mut file = contract_syntax::parse(src)?;
    contract_syntax::resolve_clock_timelines(&mut file)?;
    params(&mut file)?;
    vars(&mut file)?;
    if let Some(u) = file.uses.first() {
        return Err(CompileError {
            pass: "use",
            id: "contract-use-unresolved".into(),
            message: format!(
                "`use {} from \"{}\"` needs this file's own path to resolve: compile it with `contract build <file>` (`compile_path`)",
                u.names.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(", "),
                u.path
            ),
            span: u.span,
            file: None,
            related: Box::new([]),
        });
    }
    // Media alone: a text has no app, so no `file_handlers` (LLP 1069.002 D1).
    picker::check(&file, None)
        .and(orientationlock::check(&file, None))
        .map_err(first)?;
    compile_file_output(&file, None, None, output, Profile::Web)
        .map(|(plan, _)| plan)
        .map_err(first)
}
/// [`compile`], with the warnings beside its result (LLP 1116 D6): every
/// one the text earns once it type-checks, whether it then compiled or not.
pub fn compile_warned(src: &str) -> (Result<Plan, CompileError>, Vec<CompileError>) {
    let mut warned = Vec::new();
    let result = contract_syntax::parse(src)
        .map_err(CompileError::from)
        .and_then(|mut file| {
            contract_syntax::resolve_clock_timelines(&mut file)?;
            params(&mut file)?;
            warned.extend(vars(&mut file)?);
            picker::check(&file, None)
                .and(orientationlock::check(&file, None))
                .map_err(first)?;
            compile_file_warned(
                &file,
                contract_lower::Roots::default(),
                None,
                false,
                Profile::Web,
                Some((
                    &contract_lower::WarningSelection::new(contract_lower::MAX_WARNINGS, [src]),
                    &mut warned,
                )),
                None,
            )
            .map(|(plan, _)| plan)
            .map_err(first)
        });
    (result, warned)
}
/// [`compile`] for a terminal entry (LLP 1101): the terminal admission
/// profile first, then the plan with the terminal's field sheet — what
/// [`compile_path_terminal`] does for a file, for a test's source text.
pub fn compile_terminal(src: &str) -> Result<Plan, CompileError> {
    let mut file = contract_syntax::parse(src)?;
    contract_syntax::resolve_clock_timelines(&mut file)?;
    params(&mut file)?;
    vars(&mut file)?;
    terminal::check(&file).map_err(first)?;
    picker::check(&file, None)
        .and(orientationlock::check(&file, None))
        .map_err(first)?;
    compile_file_output(&file, None, None, false, Profile::Terminal)
        .map(|(plan, _)| plan)
        .map_err(first)
}
/// Compile a file by path, resolving every `use … from "./other.contract"`
/// (LLP 1017 P8): the used file is loaded the same way, transitively, and
/// all of its declarations — shapes, styles, components — are merged into
/// the using file after its own, each file's names its own (LLP 1091), so
/// the using file's first component stays the root and a used component is
/// a child. The named declaration must exist in the used file; one name
/// brought from two files' declarations, however alike, is refused; a cycle
/// is refused.
pub fn compile_path(path: &Path) -> Result<Plan, CompileError> {
    compile_path_source(path, &read_source(path)?)
}
/// Compile a file with the development map of the nodes it produces.
pub fn compile_path_mapped(path: &Path) -> Result<(Plan, SourceMap), CompileError> {
    compile_path_source_mapped(path, &read_source(path)?)
}
fn read_source(path: &Path) -> Result<String, CompileError> {
    let read = sources::contract_text(path).map_or_else(|| std::fs::read_to_string(path), Ok);
    let src = read.map_err(|e| CompileError {
        pass: "use",
        id: "contract-use-unreadable".into(),
        message: e.to_string(),
        span: Span::default(),
        file: Some(path.into()),
        related: Box::new([]),
    })?;
    Ok(src)
}
/// Compile source bytes with their file path for relative `use` and font
/// resolution. Unlike [`compile_path`], this never re-reads the root file;
/// callers that watch a file can compile the exact snapshot they observed.
pub fn compile_path_source(path: &Path, src: &str) -> Result<Plan, CompileError> {
    compile_path_source_all(path, src, false)
        .map(|(plan, _)| plan)
        .map_err(first)
}
/// Distinct error limit for passes that bound their independent diagnostics.
pub const MAX_DIAGNOSTICS: usize = 20;
/// Compile a file as [`compile_path`] does, collecting independent refusals in
/// each pass. Later passes run when their prerequisites hold.
/// `mapped` also returns the development map.
pub fn compile_path_all(
    path: &Path,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let src = read_source(path).map_err(|e| vec![e])?;
    compile_path_source_all(path, &src, mapped)
}

/// [`compile_path_all`] over the exact observed root source snapshot, as
/// [`compile_path_source`] is over the first refusal: a watcher reports every
/// refusal of the bytes it saw without reading the file again.
pub fn compile_path_source_all(
    path: &Path,
    src: &str,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    compile_path_checked(path, src, mapped, true, Profile::Web)
}

fn first(mut all: Vec<CompileError>) -> CompileError {
    all.swap_remove(0)
}

/// Compile the exact observed root source snapshot and retain its source map.
/// Relative imports and fonts resolve as in [`compile_path_source`].
pub fn compile_path_source_mapped(
    path: &Path,
    src: &str,
) -> Result<(Plan, SourceMap), CompileError> {
    compile_path_source_all(path, src, true)
        .map(|(plan, map)| (plan, map.expect("map requested")))
        .map_err(first)
}

/// Every source compiling `path` reads, the root first, with where each came
/// from, and the loader's refusals if it stopped (LLP 1091 D10): what a
/// capture copies, a watcher watches, and a deploy freezes.
pub fn source_graph(path: &Path) -> SourceGraph {
    source_graph_base(path).map_or_else(|refused| *refused, |base| base.tail())
}

/// [`source_graph`]'s Contract half ([`sources::GraphBase`]), which reads no design file, or its refusal (the root
/// unreadable) as the whole graph: the design server's walk keeps it across a design-only edit.
pub fn source_graph_base(path: &Path) -> Result<GraphBase, Box<SourceGraph>> {
    graph_base_for(path, None, contract_lower::image_svg_paths)
}

/// The inputs to a web frame built in its owning app.
pub fn frame_source_graph(path: &Path, frame: &Path) -> SourceGraph {
    graph_base_for(path, Some(frame), contract_lower::image_svg_paths)
        .map_or_else(|refused| *refused, |base| base.tail())
}

fn graph_base_for(
    path: &Path,
    frame: Option<&Path>,
    image_paths: impl FnOnce(&File) -> Vec<String>,
) -> Result<GraphBase, Box<SourceGraph>> {
    // The server's planned text of the root, where it has one (stage 8 D).
    let refused = |message: String| SourceGraph {
        errors: vec![CompileError {
            pass: "use",
            id: "contract-use-unreadable".into(),
            message,
            span: Span::default(),
            file: Some(path.into()),
            related: Box::new([]),
        }],
        ..SourceGraph::default()
    };
    let src = match sources::contract_text(path).map_or_else(|| std::fs::read_to_string(path), Ok) {
        Ok(src) => src,
        Err(e) => return Err(Box::new(refused(format!("{}: {e}", path.display())))),
    };
    let source_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    match source_root.canonicalize() {
        Ok(app_root) => Ok(sources::graph_base(
            path,
            &src,
            &app_root,
            frame,
            image_paths,
        )),
        Err(e) => Err(Box::new(refused(format!("{}: {e}", source_root.display())))),
    }
}

/// The `.contract` files beside the root at `path` (not tests) that no
/// `use` from it reaches: another entry, or a file nothing uses yet.
pub fn unreached(path: &Path) -> Vec<PathBuf> {
    let graph = source_graph(path);
    let root = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    sources::unreached(&root, |p| graph.sources.iter().any(|s| s.path == p))
}

/// A file [`fix_uses`] wrote, and the `use` lines it wrote there.
pub type WrittenUses = (PathBuf, Vec<String>);

/// Write the `use` lines each file of the program rooted at `path` lacks
/// (LLP 1091 D1), as `contract-use-missing` names them: each file written,
/// with its lines, and the refusals no line answers (a name two files
/// declare, a generated name), which stay the author's.
pub fn fix_uses(path: &Path) -> Result<(Vec<WrittenUses>, Vec<CompileError>), Vec<CompileError>> {
    let source_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let unreadable = |p: &Path, e: std::io::Error| CompileError {
        pass: "use",
        id: "contract-use-unreadable".into(),
        message: format!("{}: {e}", p.display()),
        span: Span::default(),
        file: Some(p.into()),
        related: Box::new([]),
    };
    let app_root = source_root
        .canonicalize()
        .map_err(|e| vec![unreadable(source_root, e)])?;
    let mut written: Vec<WrittenUses> = Vec::new();
    // A written line can only bring names, never hide one, so a second
    // pass finds nothing new; the third is a bound, not a loop.
    for _ in 0..3 {
        let src = read_source(path).map_err(|e| vec![e])?;
        let fixes = sources::use_fixes(path, &src, &app_root)?;
        let mut wrote = false;
        let mut refused = Vec::new();
        for fix in fixes {
            // Never a file outside the app, whatever path reached it.
            let inside = fix
                .path
                .canonicalize()
                .is_ok_and(|p| p.starts_with(&app_root));
            if !fix.unresolved.is_empty() || fix.lines.is_empty() || !inside {
                refused.push(fix.error.clone());
            }
            if fix.lines.is_empty() || !inside {
                continue;
            }
            let before =
                std::fs::read_to_string(&fix.path).map_err(|e| vec![unreadable(&fix.path, e)])?;
            let after = sources::apply_uses(&before, &fix.lines);
            if after != before {
                std::fs::write(&fix.path, &after).map_err(|e| vec![unreadable(&fix.path, e)])?;
                written.push((fix.path, fix.lines.into_iter().map(|l| l.text).collect()));
                wrote = true;
            }
        }
        if !wrote {
            return Ok((written, refused));
        }
    }
    Ok((written, Vec::new()))
}

/// Canvas surface arguments checked against a game's emitted declaration
/// (`.shells/surfaces.json`, written by its last GPU build), apart from the
/// compile: the author's commands report them as warnings while the game's
/// Rust is newer than the declaration, and `contract types`/`rust` never
/// stop on them (the platformer's diary, R4). A bake checks them as errors,
/// against the declaration its GPU build has just written.
pub struct SurfaceFindings {
    /// Every call the declaration refuses.
    pub findings: Vec<CompileError>,
    /// The game source newer than the declaration, when one is.
    pub newer: Option<PathBuf>,
}

/// Compile a terminal entry (LLP 1101 D2): the terminal profile's refusals,
/// every one, then the ordinary compile.
pub fn compile_path_terminal(path: &Path) -> Result<Plan, Vec<CompileError>> {
    let src = read_source(path).map_err(|e| vec![e])?;
    let app_root = app_root(path)?;
    let (file, sources) = sources::load(path, &src, &app_root)?;
    terminal::check(&file).map_err(|all| {
        all.into_iter()
            .map(|e| sources.resolve(e))
            .collect::<Vec<_>>()
    })?;
    compile_path_checked(path, &src, false, true, Profile::Terminal).map(|(plan, _)| plan)
}

/// Compile an app's watch entry (LLP 1126.002 D4): its own file, whose first
/// component is the root, refused by the watch's admission (D9) and then
/// compiled as a whole live plan with the main plan's checks, less the iOS
/// navigation bar's (LLP 1141.004 D1), as a terminal entry is its own file
/// (LLP 1101 D2).
pub fn compile_watch(app: &Path, entry: &manifest::WatchEntry) -> Result<Plan, Vec<CompileError>> {
    let path = app.join(&entry.source);
    let src = read_source(&path).map_err(|e| vec![e])?;
    let (file, sources) = sources::load(&path, &src, &app_root(&path)?)?;
    watch::check(&file).map_err(|all| {
        all.into_iter()
            .map(|e| sources.resolve(e))
            .collect::<Vec<_>>()
    })?;
    watch::check_component(&file, &path, entry).map_err(|e| vec![e])?;
    compile_path_warned(
        &path,
        &src,
        false,
        true,
        Profile::Watch,
        None,
        None,
        None,
        None,
        Some(app),
    )
    .map(|(plan, _)| plan)
}

/// The buttons whose `aria-keyshortcuts` chord types a key the game's
/// `Actions` also bind (LLP 1132 D11), as warnings: on every host the
/// shortcut takes that press, the key with exactly the chord's modifiers,
/// first, so the world does not hear it while the button shows; the key
/// with other modifiers still reaches the world. With a stale or missing
/// `.shells/keys.json`, a warning saying so. In an app with a Windows host,
/// the chords that never reach it there (LLP 1115.004 D9.6). Empty for an
/// app that declares no shortcut.
pub fn shortcut_findings(path: &Path) -> Result<Vec<CompileError>, Vec<CompileError>> {
    let src = read_source(path).map_err(|e| vec![e])?;
    let app_root = app_root(path)?;
    let (file, sources) = sources::load(path, &src, &app_root)?;
    Ok(shortcut_warnings(&file, &app_root)
        .into_iter()
        .map(|e| sources.resolve(e))
        .collect())
}

fn shortcut_warnings(file: &contract_syntax::File, app_root: &Path) -> Vec<CompileError> {
    if !contract_analyze::declares_shortcuts(file) {
        return Vec::new();
    }
    let mut out: Vec<CompileError> = match windows_host(app_root) {
        true => contract_analyze::check_windows_shortcuts(file)
            .into_iter()
            .map(|e| CompileError {
                pass: "warning",
                ..e.into()
            })
            .collect(),
        false => Vec::new(),
    };
    out.extend(game_shortcut_warnings(file, app_root));
    out
}

/// Whether the app has a Windows host: `app.json` declares `host.windows`,
/// or the app has a Windows crate (`windows/Cargo.toml`) to build one.
fn windows_host(app_root: &Path) -> bool {
    app_root.join("windows/Cargo.toml").is_file()
        || Manifest::read(app_root)
            .is_ok_and(|manifest| manifest.json.pointer("/host/windows").is_some())
}

fn game_shortcut_warnings(file: &contract_syntax::File, app_root: &Path) -> Vec<CompileError> {
    let keys = app_root.join(".shells/keys.json");
    let stale = |message: String| CompileError {
        pass: "warning",
        id: "analyze-shortcut-keys-stale".into(),
        message,
        span: Span::default(),
        file: Some(keys.as_path().into()),
        related: Box::new([]),
    };
    // A game built before its GPU build wrote the keys: say so, rather
    // than check against none.
    if !keys.is_file() {
        return match app_root.join(".shells/surfaces.json").is_file() {
            true => vec![stale("no .shells/keys.json, so button shortcuts are not checked against the game's `Actions`; a web or native build writes it".into())],
            false => Vec::new(),
        };
    }
    let mut out: Vec<CompileError> =
        contract_analyze::check_shortcut_keys(file, &surface::keys(app_root))
            .into_iter()
            .map(|e| CompileError {
                pass: "warning",
                ..e.into()
            })
            .collect();
    if let Some(newer) = surface::newer_rust_than(app_root, ".shells/keys.json") {
        out.push(stale(format!(
            ".shells/keys.json is older than {}: it names the keys of the game's last GPU build; a web or native build rewrites it",
            newer.display()
        )));
    }
    out
}

/// Lower a plan for declaration generation, without the surface-argument check,
/// which the author's commands make apart ([`surface_findings`]).
pub fn compile_path_all_unchecked(
    path: &Path,
    mapped: bool,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    compile_path_all_warned_with(path, None, mapped, false, None, Profile::Web, None, None).0
}

/// What a build's result and warnings are: the plan or the refusals, and
/// beside either the warnings (LLP 1116 D6), which never fail it.
pub type Warned = (
    Result<(Plan, Option<SourceMap>), Vec<CompileError>>,
    Vec<CompileError>,
);

/// Lower a runner plan without surface-argument checks, with warnings beside the result
/// (LLP 1116 D6), in rank order, whether lowering succeeded or refused.
/// A file the type checker refuses has none.
pub fn compile_path_all_warned(path: &Path, mapped: bool) -> Warned {
    compile_path_all_warned_with(path, None, mapped, false, None, Profile::Web, None, None)
}

/// [`compile_path_all`], surface arguments checked, with the warnings beside
/// the result as [`compile_path_all_warned`] gives them: what a build (the
/// web's, a bake) prints, so they reach whoever ran it and not only
/// `contract build` (LLP 1116.004 D7).
pub fn compile_path_all_with_warnings(path: &Path, mapped: bool) -> Warned {
    compile_path_all_warned_with(path, None, mapped, true, None, Profile::Web, None, None)
}

pub(crate) fn canonical_dir(dir: &Path, file: &Path) -> Result<PathBuf, Vec<CompileError>> {
    dir.canonicalize().map_err(|e| {
        vec![CompileError {
            pass: "use",
            id: "contract-use-unreadable".into(),
            message: format!("{}: {e}", dir.display()),
            span: Span::default(),
            file: Some(file.into()),
            related: Box::new([]),
        }]
    })
}

pub(crate) fn app_root(path: &Path) -> Result<PathBuf, Vec<CompileError>> {
    let source_root = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    canonical_dir(source_root, path)
}

fn compile_path_checked(
    path: &Path,
    src: &str,
    mapped: impl Into<SourceOutput>,
    surfaces: bool,
    profile: Profile,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    compile_path_warned(
        path, src, mapped, surfaces, profile, None, None, None, None, None,
    )
}

pub(crate) struct WebJsCapture {
    pub(crate) want_graph: bool,
    pub(crate) entry_app: Option<PathBuf>,
    pub(crate) graph: Option<SourceGraph>,
    pub(crate) entries: Option<Result<std::collections::BTreeMap<String, snapshot::Entry>, String>>,
}

enum CompileCapture<'a> {
    Swift(&'a mut Option<String>),
    Watch(rerun::WatchOutput),
    WebJs(&'a mut WebJsCapture),
}

#[allow(clippy::too_many_arguments)]
fn compile_path_warned(
    path: &Path,
    src: &str,
    mapped: impl Into<SourceOutput>,
    surfaces: bool,
    profile: Profile,
    target: Option<&str>,
    warned: Option<&mut Vec<CompileError>>,
    frame: Option<&Path>,
    capture: Option<CompileCapture<'_>>,
    app_dir: Option<&Path>,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    let app_root = app_root(path)?;
    let manifest = reach::ManifestScope::resolve(path, &app_root, app_dir)?;
    // A file's syntax refusals do not stop the passes after it: they check
    // what parsed, and the refusals lead what they report (`Refused::join`).
    let mut refused = sources::Refused::default();
    let loaded = sources::load_partial_with(
        path,
        src,
        &app_root,
        Some(&manifest.dir),
        &mut refused,
        None,
        frame,
    );
    let mut own = Vec::new();
    let mut web_capture = None;
    let capture = match capture {
        Some(CompileCapture::WebJs(slot)) => {
            web_capture = Some(slot);
            None
        }
        other => other,
    };
    let mut entry_loaded: Option<(PathBuf, File, Vec<PathBuf>)> = None;
    let compiled = loaded.and_then(|(file, sources)| {
        let watch = match capture {
            Some(CompileCapture::Swift(output)) => {
                *output = forma_gen::swift_names(&file);
                None
            }
            Some(CompileCapture::Watch(output)) if refused.errors.is_empty() => Some(output),
            _ => None,
        };
        if let Some(slot) = web_capture.as_deref_mut() {
            if slot.want_graph {
                slot.graph = Some(sources::graph_from_loaded(path, &app_root, &file, &sources));
            }
            if frame.is_none() && refused.errors.is_empty() {
                if let Some(app_dir) = slot.entry_app.as_deref() {
                    let same_entry = app_dir
                        .canonicalize()
                        .ok()
                        .zip(path.canonicalize().ok())
                        .is_some_and(|(a, p)| a.join("app.contract") == p);
                    if same_entry
                        && Manifest::read(app_dir).is_ok_and(|m| snapshot::has_entries(&m))
                    {
                        let mut paths = sources.paths().to_vec();
                        if let Some(first) = paths.first_mut() {
                            if let Ok(canon) = path.canonicalize() {
                                *first = canon;
                            }
                        }
                        entry_loaded = Some((app_dir.to_path_buf(), file.clone(), paths));
                    }
                }
            }
        }
        let selection = warned.as_ref().map(|_| {
            manifest.warning_selection(
                usize::MAX,
                sources.texts.iter().map(AsRef::as_ref),
                profile,
                target,
            )
        });
        let warned = selection.as_ref().map(|selection| (selection, &mut own));
        compile_loaded(
            path,
            &app_root,
            &manifest,
            file,
            sources,
            mapped,
            surfaces,
            profile,
            warned,
            watch,
            &mut refused,
        )
    });
    if compiled.is_ok() && refused.errors.is_empty() {
        if let (Some(slot), Some((app_dir, file, paths))) = (web_capture, entry_loaded) {
            let compiled_entries = Manifest::read(&app_dir).and_then(|m| {
                snapshot::compile_entries_loaded(&app_dir, &m, Some((file, paths))).map_err(
                    |errors| {
                        errors
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("\n")
                    },
                )
            });
            slot.entries = Some(compiled_entries);
        }
    }
    // A warning about a program some of which was refused may be about what
    // is missing: none is said until the syntax is whole.
    if let Some(warned) = warned.filter(|_| refused.errors.is_empty()) {
        warned.extend(own);
    }
    refused.join(compiled)
}

#[allow(clippy::too_many_arguments)]
fn compile_loaded(
    path: &Path,
    app_root: &Path,
    manifest: &reach::ManifestScope,
    file: File,
    sources: sources::Sources,
    mapped: impl Into<SourceOutput>,
    surfaces: bool,
    profile: Profile,
    warned: Option<(&contract_lower::WarningSelection, &mut Vec<CompileError>)>,
    watch: Option<rerun::WatchOutput>,
    refused: &mut sources::Refused,
) -> Result<(Plan, Option<SourceMap>), Vec<CompileError>> {
    debug_assert!(refused.data_words.is_empty());
    if let Some((selection, _)) = warned {
        debug_assert_eq!(Some(selection.targets()), manifest.targets.get().copied());
    }
    let manifest_dir = &manifest.dir;
    let views = native::check(
        &file,
        manifest_dir,
        profile,
        &sources,
        &mut refused.data_words,
    )?;
    let _declared = contract_lower::DeclaredViews::set(
        (views.iter())
            .map(|v| (v.tag.clone(), v.declared.clone()))
            .collect(),
    );
    let components = sources.frame_components.as_deref();
    picker::check(&file, Some(manifest_dir))
        .and(orientationlock::check(&file, Some(manifest_dir)))
        .and(snapshot::placed::check(&file, manifest_dir, components))
        .map_err(|all| {
            all.into_iter()
                .map(|e| sources.resolve(e))
                .collect::<Vec<_>>()
        })?;
    // Surface findings join the compile's own refusals; neither hides the other.
    let surface: Vec<CompileError> = match surfaces.then(|| surface::arguments(manifest_dir)) {
        Some(declared) => match declared.map_err(|e| vec![e])? {
            Some(declared) => contract_analyze::check_surface_arguments(&file, &declared)
                .err()
                .unwrap_or_default()
                .into_iter()
                .map(|e| sources.resolve(e.into()))
                .collect(),
            None => Vec::new(),
        },
        None => Vec::new(),
    };
    let joined = |mut all: Vec<CompileError>| {
        all.extend(surface.iter().cloned());
        CompileError::distinct(all, MAX_DIAGNOSTICS)
    };
    retained::keep_paths(sources.paths());
    let strings = strings::load(manifest_dir, path).map_err(joined)?;
    let mut own = match warned {
        Some(_) => grants::check(&file, manifest_dir, strings.as_deref()),
        None => Vec::new(),
    };
    if warned.is_some() {
        own.extend(shortcut_warnings(&file, manifest_dir));
        let fallbacks = contract_lower::var_tokens::fallback_warning(&sources.var_fallbacks);
        own.extend(fallbacks.map(CompileError::warning));
        let undeclared = contract_lower::var_tokens::undeclared_warning(&sources.var_undeclared);
        own.extend(undeclared.map(CompileError::warning));
    }
    let compiled = compile_file_warned(
        &file,
        contract_lower::Roots {
            assets: Some(app_root),
            assets_real: sources.real_dir.as_deref(),
            manifest: Some(manifest_dir),
        },
        strings,
        mapped,
        profile,
        warned.as_ref().map(|(selection, _)| (*selection, &mut own)),
        // A refused entry leaves Cargo's watch scan to find image paths from source.
        watch.filter(|_| refused.data_words.is_empty()),
    );
    if let Some((_, warned)) = warned {
        warned.extend(own.into_iter().map(|e| sources.resolve(e)));
        *warned = CompileError::distinct(std::mem::take(warned), usize::MAX);
    }
    let (mut plan, sites) = compiled.map_err(|all| {
        joined(
            all.into_iter()
                .map(|e| {
                    if e.file.is_some() {
                        e
                    } else {
                        sources.resolve(e)
                    }
                })
                .collect::<Vec<_>>(),
        )
    })?;
    if !surface.is_empty() {
        return Err(CompileError::distinct(surface, MAX_DIAGNOSTICS));
    }
    let placed = package_views::placed(&plan);
    for v in views.iter().filter(|v| placed.contains(&v.tag)) {
        let binds: Vec<&str> = v.binds.iter().map(String::as_str).collect();
        plan.add_view(
            &v.tag,
            (&v.extension, &v.package),
            v.displayed,
            &binds,
            &v.agent,
        );
    }
    native::implementation_imports(path, manifest_dir, &mut plan)?;
    reach::from_manifest(path, manifest, profile, &file, &mut plan)?;
    declaration::origin::check_plan(Some(path), &plan)?;
    Ok((plan, sites.map(|sites| SourceMap::new(sites, sources))))
}

impl From<CompileError> for Vec<CompileError> {
    fn from(e: CompileError) -> Self {
        vec![e]
    }
}

fn compile_file_output(
    file: &File,
    asset_root: Option<&Path>,
    strings: Option<std::sync::Arc<contract_types::strings::Strings>>,
    mapped: impl Into<SourceOutput>,
    profile: Profile,
) -> Result<(Plan, Option<contract_lower::Sites>), Vec<CompileError>> {
    compile_file_warned(
        file,
        contract_lower::Roots::same(asset_root),
        strings,
        mapped,
        profile,
        None,
        None,
    )
}

/// [`compile_file_output`], adding to `warned`, when given, the warnings of
/// a file the type checker accepts (LLP 1116 D6). After analysis succeeds,
/// warnings use lowering's typography and control decisions, even if lowering
/// refuses. An analysis failure uses the checked tree alone. A compile nobody
/// reads warnings from does not look for them.
fn compile_file_warned(
    file: &File,
    roots: contract_lower::Roots<'_>,
    strings: Option<std::sync::Arc<contract_types::strings::Strings>>,
    mapped: impl Into<SourceOutput>,
    profile: Profile,
    warned: Option<(&contract_lower::WarningSelection, &mut Vec<CompileError>)>,
    watch: Option<rerun::WatchOutput>,
) -> Result<(Plan, Option<contract_lower::Sites>), Vec<CompileError>> {
    // Each pass runs on what the one before it accepted, and reports all of
    // its own refusals.
    fn each<E: Into<CompileError>>(
        all: Vec<E>,
        hint: impl Fn(CompileError) -> CompileError,
    ) -> Vec<CompileError> {
        CompileError::distinct(all.into_iter().map(|e| hint(e.into())), MAX_DIAGNOSTICS)
    }
    let output = mapped.into();
    let mapped = output == SourceOutput::Mapped;
    let hint = |error| symbols::authored_action_hint(file, error);
    // Lowering needs what types and analysis establish; when either refuses,
    // what it would find without them (tags, attribute names, literal values)
    // is reported in the same run.
    let with_lint = |mut all: Vec<CompileError>| {
        all.extend(
            contract_lower::lint(file)
                .into_iter()
                .map(CompileError::from),
        );
        CompileError::distinct(all, MAX_DIAGNOSTICS)
    };
    contract_analyze::check_routes_root(file, true).map_err(CompileError::from)?;
    // The design server's retention build reuses the last types and
    // expansion when the program is what they were checked from
    // (`retained`); any other build checks them.
    let held = strings.clone();
    let checked = match retained::reuse(file, &held, mapped) {
        Some((types, expanded)) if !retained::verifying() => contract_types::Checked {
            file,
            types,
            expanded,
        },
        reused => {
            let fresh =
                contract_types::check_all(file, mapped, contract_lower::tags::style, strings)
                    .map_err(|all| {
                        // Reused types where checking again refuses: stale.
                        if reused.is_some() {
                            retained::refused_fresh();
                        }
                        with_lint(each(all, hint))
                    })?;
            if let Some((types, expanded)) = &reused {
                retained::verify((&fresh.types, &fresh.expanded), (types, expanded));
            }
            fresh
        }
    };
    if let Some(watch) = watch {
        let images = contract_lower::image_svg_paths_from_view(&checked.expanded.root.view);
        let _ = watch.send((file.clone(), images));
    }
    let analysis = contract_analyze::check_all(&checked);
    let mut lower_warnings = Vec::new();
    let result = match analysis {
        Ok(analysis) => contract_lower::lower_all(
            &checked,
            &analysis,
            roots,
            output,
            profile,
            warned
                .as_ref()
                .map(|(selection, _)| (*selection, &mut lower_warnings)),
        )
        .map_err(|all| each(all, |e| e))
        .and_then(|built| {
            // A component nothing uses is not lowered; its literal values
            // are checked as the lint checks them (LLP 1156.005 D3).
            let unused = contract_lower::lint_unused(file, &checked.types);
            if !unused.is_empty() {
                return Err(each(unused, |e| e));
            }
            // @ref LLP 1123 D6 — no path from a geometry fact to what moves it
            let refused = fence::check(&checked);
            if !refused.is_empty() {
                return Err(each(refused, |e| e));
            }
            if let Some(app) = roots.assets {
                package_gpu::check(app, &checked.expanded.root.view)?;
            }
            Ok(built)
        }),
        Err(all) => {
            if let Some((selection, _)) = &warned {
                lower_warnings = contract_lower::warnings(&checked, selection);
            }
            Err(with_lint(each(all, hint)))
        }
    };
    if let Some((_, warned)) = warned {
        warned.extend(lower_warnings.into_iter().map(CompileError::warning));
        *warned = CompileError::distinct(std::mem::take(warned), usize::MAX);
    }
    retained::keep(file, &held, mapped, checked);
    result
}

/// Boot the plan once against `data` and write every resource's boot value
/// into the plan as compiled data. The result still validates and its bytes
/// are a pure function of (source, data).
pub fn bake<D: DataSource>(plan: Plan, data: D) -> Result<Plan, BakeError> {
    bake_with_warnings(plan, data).map(|(plan, _)| plan)
}

type Baked = Result<(Plan, Vec<String>), BakeError>;
/// Bake the first frame and retain warnings about calls deferred until launch.
pub fn bake_with_warnings<D: DataSource>(mut plan: Plan, data: D) -> Baked {
    let runner = boot_for_bake(
        &mut plan,
        data,
        true,
        "/",
        exact_runner::Delivery::default(),
    )?;
    let dated = runner.resources_tainted_for_bake();
    let mut b = PlanBuilder::from_plan(plan);
    let pending: Vec<String> = runner.pending().into_iter().map(|(n, _)| n).collect();
    // A resource over a list compiles nothing: its elements are the
    // launch's to ask (LLP 1017.000 P4c), and they follow the plan's rows.
    for i in 0..runner.declared_resources().len() {
        if runner.plan().resources[i].each.len != 0 {
            continue;
        }
        let name = runner
            .plan()
            .str(runner.plan().resources[i].name)
            .to_string();
        // A resource that observed secrets or external storage is the device's to answer,
        // not the build's (LLP 1018 D4): the bake's store is empty by
        // construction, so what is compiled for it is the empty-store answer
        // — the fresh install's first frame, never a developer's session —
        // and the row says so (`reader`, LLP 1027 D4 as ruled 2026-09-03),
        // so the runner treats that value as a placeholder: a kept answer
        // from the device beats it, and a data source not ready at boot is
        // asked again at `data_ready`.
        if runner.resource_reads_store(&name) {
            b.set_resource_reader(ResourcesId(i as u32), true);
        }
        // @ref LLP 1048.003 D6 — a source that answers later at build shows
        // its placeholder there; that is not its answer, so a launch asks it.
        // @ref LLP 1054.000.002 D4 — nor is any placeholder, even one shown
        // without a ticket (a source not ready).
        // @ref LLP 1069.005 D2 — nor is an answer that drew randomness or read a
        // device fact: its value would be the build host's shared by every install.
        // @ref LLP 1027.000.000 D2 — nor is an answer asked at the bake's
        // date, which is unknown (zero): a launch would show it as the
        // device's, as a fresh install's "edited 20743d ago".
        if pending.contains(&name)
            || runner.resource_is_placeholder(&name)
            || runner.resource_draws_entropy(&name)
            || runner.resource_reads_fact(&name)
            || dated.get(i) == Some(&true)
        {
            continue;
        }
        if let Some(v) = runner.resource(&name) {
            b.set_resource_initial(ResourcesId(i as u32), v);
            // @ref LLP 1038 D5 — the compiled value is keyed by evaluated arguments.
            b.set_resource_initial_args(
                ResourcesId(i as u32),
                runner.resource_args(&name).expect("settled resource"),
            );
        }
    }
    // @ref LLP 1035.005.004 D8 — and the answers of the boot render's instances.
    runner.bake_launch_answers(&mut b, &dated);
    b.finish()
        .map(|plan| (plan, runner.bake_warnings().to_vec()))
        .map_err(|e| BakeError::Runner(RunnerError::Plan(e)))
}

pub(crate) fn boot_for_bake<D: DataSource>(
    plan: &mut Plan,
    data: D,
    answered: bool,
    location: &str,
    delivery: exact_runner::Delivery,
) -> Result<Runner<D>, BakeError> {
    if plan.app_id.is_empty() {
        plan.app_id = data.app_id().to_string();
    }
    let variant = (plan.app_id != data.app_id())
        .then(|| manifest::selected_base(&plan.app_id))
        .flatten()
        .filter(|base| base == data.app_id())
        .map(|base| std::mem::replace(&mut plan.app_id, base));
    if (plan.resources.iter()).any(|r| r.initial.len > 0 || r.initial_args.len > 0) {
        *plan = plan.without_compiled_values();
    }
    let runner = first_frame(plan, data, answered, location, delivery);
    if let Some(id) = variant {
        plan.app_id = id;
    }
    runner
}

/// The bake's refusals before any source answers — the web's JS target
/// (LLP 1071), whose page asks its data module after it boots: the same
/// shape checks and the same layout lint, at the same point, so the web
/// loop fails where a native bake would (files diary F13). The frame linted
/// is the one that page shows first — every app source not yet answering,
/// each resource at its placeholder. What only an answer shows is the
/// native bake's alone, and a boot that needs an answer to finish (an
/// `else source()` row) is not refused here: Rust-owned rows are checked at
/// build by [`web_bake::bake`], and TypeScript-owned rows at page boot.
pub fn check(plan: &Plan) -> Result<(), BakeError> {
    struct Unanswered {
        placeholders: std::collections::BTreeSet<usize>,
    }
    impl DataSource for Unanswered {
        fn ready(&self) -> bool {
            true
        }
        fn query(
            &mut self,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_plan::Value, exact_runner::DataError> {
            Err(exact_runner::DataError::Unavailable(format!(
                "{source} answers in the page, not at build"
            )))
        }
        fn answer_for(
            &mut self,
            target: exact_runner::Target,
            store: &mut exact_runner::Store,
            source: &str,
            _: &[exact_plan::Value],
        ) -> Result<exact_runner::Answer, exact_runner::DataError> {
            let message = format!("{source} answers in the page, not at build");
            let is_placeholder = match target {
                exact_runner::Target::Resource(i) => self
                    .placeholders
                    .contains(&store.resource_site().unwrap_or(i)),
                _ => false,
            };
            if is_placeholder {
                Err(exact_runner::DataError::Unavailable(message))
            } else {
                Err(exact_runner::DataError::DeferredAtBake {
                    message,
                    warning: false,
                    fact: false,
                })
            }
        }
    }
    let placeholders = plan
        .resources
        .iter()
        .filter_map(|r| r.placeholder.map(|p| p.0 as usize))
        .collect();
    // Only the unanswered source is excused: a trap, a shape, a derive's
    // type or anything else the boot refuses fails here as a bake fails
    // (review C2).
    match first_frame(
        plan,
        Unanswered { placeholders },
        false,
        "/",
        exact_runner::Delivery::default(),
    ) {
        Err(BakeError::Runner(RunnerError::Data {
            error: exact_runner::DataError::Unavailable(_),
            ..
        }))
        | Ok(_) => Ok(()),
        Err(refused) => Err(refused),
    }
}

/// The checks every build runs before it uses a plan, ending at the first
/// frame laid out and linted: the runner, booted on `data`, for the bake.
/// `answered` is false for [`check`]'s frame, whose placeholders say
/// nothing about the content a layout verdict may rest on.
fn first_frame<D: DataSource>(
    plan: &Plan,
    data: D,
    answered: bool,
    location: &str,
    delivery: exact_runner::Delivery,
) -> Result<Runner<D>, BakeError> {
    use exact_runner::{delivery, page, transport, viewport};
    fact_shape(
        plan,
        exact_runner::midi::SOURCE,
        exact_runner::midi::FIELDS,
        "bake-midi-field",
    )?;
    midi::shape(plan)?;
    fact_shape(
        plan,
        "exactActivities",
        &[
            "activities",
            "frequentPushesEnabled",
            "linked",
            "pushToStartToken",
            "pushToStartActivities",
        ],
        "bake-activities-field",
    )?;
    activities::shape(plan)?;
    let facts: [(&str, &[&str], &str); 4] = [
        (delivery::SOURCE, &delivery::FIELDS, "bake-delivery-field"),
        (viewport::SOURCE, viewport::FIELDS, "bake-viewport-field"),
        (page::SOURCE, page::FIELDS, "bake-page-field"),
        (transport::SOURCE, transport::FIELDS, "bake-transport-field"),
    ];
    for (source, fields, id) in facts {
        fact_shape(plan, source, fields, id)?;
    }
    surface::geometry_shapes(plan)?; // @ref LLP 1123 D6 — the geometry facts
    surface::shape(plan)?;
    // The bake answers `presented` false: no picture of it was presented.
    let was = exact_runner::page::set_awaits_present(true);
    let kernel = if answered {
        Kernel::with_monospace()
    } else {
        Kernel::with_monospace_on_demand()
    };
    let runner = Runner::boot_with_delivery(
        plan.clone(),
        data,
        kernel,
        None,
        Vec::new(),
        delivery,
        exact_runner::Viewport::sized(LINT_VIEWPORT.0 as f64, LINT_VIEWPORT.1 as f64),
        location,
    );
    exact_runner::page::set_awaits_present(was);
    let mut runner = runner?;
    if answered {
        let dated = runner.resources_tainted_for_bake();
        runner.check_bake(&dated)?;
    }
    // A binding that traps on the baked answers fails the build, where the
    // runner would unset its row and go on (LLP 1017.003 D3).
    if let Some(line) = runner.journal().find(|l| l.contains(" trapped Trap(")) {
        let site = line
            .split("(site ")
            .nth(1)
            .and_then(|s| s.split(')').next());
        return Err(BakeError::Lint {
            id: "bake-binding-trap",
            message: line.to_string(),
            site: site.and_then(|s| s.parse().ok()).map(exact_plan::NodesId),
        });
    }
    bake_lint::lint(&mut runner, answered)?;
    Ok(runner)
}

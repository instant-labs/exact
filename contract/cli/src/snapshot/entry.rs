//! Compile an entry's reachable component tree with typed, replaceable data. No request, timer or handler enters this plan.

use super::{check, referenced_styles, refusal};
use crate::{
    manifest::{Activity, Configuration, WatchEntry, Widget, WATCH_KIND},
    modules::same,
    CompileError, Manifest,
};
use contract_syntax::{Attr, Binding, Expr, File, Node, ShapeDecl, Span, TypeExpr};
use exact_plan::Plan;
use serde_json::Value;
use std::{collections::BTreeMap, path::Path, sync::Arc};

/// A compiled entry and the manifest that supplies its placeholder and refresh.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The author declaration.
    pub declaration: Declaration,
    /// Pure render plan, with a typed `snapshot_props` or `snapshot_state` slot.
    pub plan: Plan,
}

impl std::borrow::Borrow<Plan> for Entry {
    fn borrow(&self) -> &Plan {
        &self.plan
    }
}

/// The entry kind determines whether a timeline refresh exists.
#[derive(Debug, Clone)]
pub enum Declaration {
    /// A timeline-driven widget.
    Widget(Widget),
    /// An activity updated by its app or backend.
    Activity(Activity),
    /// The app's watch entry: a live plan, not a snapshot (LLP 1126.002 D4).
    Watch(WatchEntry),
}

impl Declaration {
    /// The Contract file the entry compiles from, relative to the app's directory.
    pub fn source(&self) -> &str {
        match self {
            Declaration::Widget(_) | Declaration::Activity(_) => "app.contract",
            Declaration::Watch(w) => &w.source,
        }
    }
}

pub(super) struct RenderEntry<'a> {
    pub(super) kind: &'a str,
    pub(super) component: &'a str,
    pub(super) props: &'a str,
    pub(super) preview: &'a Value,
    pub(super) families: &'a [String],
    pub(super) refresh: Option<&'a str>,
    pub(super) configuration: Option<&'a Configuration>,
}

/// Compile every entry without changing or compiling the running app's plan.
pub fn compile_entries(
    app: &Path,
    manifest: &Manifest,
) -> Result<BTreeMap<String, Entry>, Vec<CompileError>> {
    compile_entries_loaded(app, manifest, None)
}

/// Whether `manifest` declares any widget, live activity, or watch entry.
pub(crate) fn has_entries(manifest: &Manifest) -> bool {
    !manifest.widgets().unwrap_or_default().is_empty()
        || !manifest.live_activities().unwrap_or_default().is_empty()
        || manifest.watch().ok().flatten().is_some()
}

/// Compile every entry, reusing an already-loaded `(File, Sources)` for
/// `app.contract` when supplied so the app's source graph is loaded once.
pub(crate) fn compile_entries_loaded(
    app: &Path,
    manifest: &Manifest,
    loaded: Option<(File, Vec<std::path::PathBuf>)>,
) -> Result<BTreeMap<String, Entry>, Vec<CompileError>> {
    let widgets = manifest
        .widgets()
        .map_err(|m| refusal("snapshot-manifest", m, Span::default()))?;
    let activities = manifest
        .live_activities()
        .map_err(|m| refusal("snapshot-manifest", m, Span::default()))?;
    let watch = manifest
        .watch()
        .map_err(|m| refusal("watch-manifest", m, Span::default()))?;
    if widgets.is_empty() && activities.is_empty() && watch.is_none() {
        return Ok(BTreeMap::new());
    }
    let app = app
        .canonicalize()
        .map_err(|e| refusal("snapshot-app", e.to_string(), Span::default()))?;
    let app = app.as_path();
    let path = app.join("app.contract");
    let (file, resolve_paths): (File, Vec<std::path::PathBuf>) = match loaded {
        Some((file, paths)) => (file, paths),
        None => {
            let src = crate::read_source(&path)?;
            let (file, sources) = crate::sources::load(&path, &src, app)?;
            (file, sources.paths().to_vec())
        }
    };
    let resolve_error = |mut e: CompileError| {
        if let Some(p) = resolve_paths.get(e.span.source_id as usize) {
            e.file.get_or_insert_with(|| p.as_path().into());
        }
        for related in e.related.iter_mut() {
            if let Some(p) = resolve_paths.get(related.span.source_id as usize) {
                related.file = Some(p.clone());
            }
        }
        e
    };
    let apply_header = |plan: &mut Plan| {
        crate::reach::apply_manifest_header(manifest, plan)
            .map_err(|(_, m)| vec![refusal("snapshot-manifest", m, Span::default())])
    };
    let mut entries = BTreeMap::new();
    let mut errors = Vec::new();
    for widget in widgets {
        match compile_widget(file.clone(), &widget, Some(app)) {
            Ok(mut plan) => {
                apply_header(&mut plan)?;
                entries.insert(
                    widget.kind.clone(),
                    Entry {
                        declaration: Declaration::Widget(widget),
                        plan,
                    },
                );
            }
            Err(all) => errors.extend(all.into_iter().map(resolve_error)),
        }
    }
    for activity in activities {
        match super::activities::compile_file(file.clone(), &activity, Some(app)) {
            Ok(mut plan) => {
                apply_header(&mut plan)?;
                entries.insert(
                    activity.kind.clone(),
                    Entry {
                        declaration: Declaration::Activity(activity),
                        plan,
                    },
                );
            }
            Err(all) => errors.extend(all.into_iter().map(resolve_error)),
        }
    }
    if let Some(watch) = watch {
        match crate::compile_watch(app, &watch) {
            Ok(mut plan) => {
                if watch.sync.selected() {
                    let phone = crate::compile_path(&path).map_err(|e| vec![e])?;
                    crate::watch_sync::plans(&watch.sync, &phone, &plan)
                        .map_err(|m| refusal("watch-sync", m, Span::default()))?;
                }
                apply_header(&mut plan)?;
                entries.insert(
                    WATCH_KIND.to_owned(),
                    Entry {
                        declaration: Declaration::Watch(watch),
                        plan,
                    },
                );
            }
            Err(all) => errors.extend(all),
        }
    }
    if errors.is_empty() {
        Ok(entries)
    } else {
        Err(CompileError::distinct(errors, usize::MAX))
    }
}

/// Whether `entry_files` can produce `rel`: the only names a build may replace or remove as its own.
pub fn is_entry_file(rel: &str) -> bool {
    let kind = |name: &str, suffix: &str| {
        name.strip_suffix(suffix)
            .is_some_and(exact_plan::entry_identifier)
    };
    match rel.split_once('/') {
        Some(("plans", name)) => {
            matches!(name, "widgets.json" | "activities.json") || kind(name, ".plan")
        }
        Some(("activities", name)) => kind(name, ".schema.json") || kind(name, ".d.ts"),
        _ => false,
    }
}

/// Refuse in `root`'s `plans/` and `activities/` what `entry_files` cannot have written there: a name
/// [`is_entry_file`] does not admit, or anything but a regular file.
pub fn check_entry_trees(root: &Path) -> Result<(), String> {
    for tree in ["plans", "activities"] {
        let dir = root.join(tree);
        let io = |e: std::io::Error| format!("{}: {e}", dir.display());
        let list = match std::fs::read_dir(&dir) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            other => other.map_err(io)?,
        };
        for e in list {
            let e = e.map_err(io)?;
            let at = e.path().display().to_string();
            if !is_entry_file(&format!("{tree}/{}", e.file_name().to_string_lossy())) {
                return Err(format!("{at}: not an entry file a build writes"));
            }
            if !e.file_type().map_err(io)?.is_file() {
                return Err(format!("{at}: expected a regular file"));
            }
        }
    }
    Ok(())
}

/// Encoded entry plans and registries as `(relative_path, bytes)` under `plans/` and `activities/`.
pub fn entry_files(entries: &BTreeMap<String, Entry>) -> Vec<(String, Vec<u8>)> {
    if entries.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let registry: Vec<_> = entries
        .values()
        .filter_map(|e| match &e.declaration {
            Declaration::Widget(w) => Some(
                serde_json::json!({"kind":w.kind, "families":w.families, "watchFamilies":w.watch_families, "requiresSecrets":w.requires_secrets, "preview":w.preview, "configuration":w.configuration.as_ref().map(Configuration::json)}),
            ),
            Declaration::Activity(_) | Declaration::Watch(_) => None,
        })
        .collect();
    if !registry.is_empty() {
        out.push((
            "plans/widgets.json".into(),
            serde_json::to_vec(&registry).unwrap(),
        ));
    }
    out.extend(super::activities::files(entries));
    for (kind, entry) in entries {
        out.push((format!("plans/{kind}.plan"), entry.plan.encode()));
    }
    debug_assert!(out.iter().all(|(rel, _)| is_entry_file(rel)));
    out
}

/// Write compiled entries beside the app plan, replacing the prior entry tree.
pub fn write_entries(entries: &BTreeMap<String, Entry>, out: &Path) -> Result<(), String> {
    for sub in ["plans", "activities"] {
        let dir = out.join(sub);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
        }
    }
    for (rel, bytes) in entry_files(entries) {
        let path = out.join(&rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// The synthesized `exactViewport()` resource is checked as a written one
/// is at bake: every field of the inject's shape is one the viewport fact
/// supplies, with its type (`runner::viewport::FIELDS`).
fn viewport_shape(shape: &TypeExpr, file: &File, at: Span) -> Result<(), Vec<CompileError>> {
    const LIVE_INPUT_FIELDS: [&str; 2] = ["anyPointer", "anyHover"];
    let fail = |m: String| vec![refusal("snapshot-viewport", m, at)];
    let TypeExpr::Named(name, _) = shape else {
        return Err(fail(format!(
            "`{}` takes a shape of the viewport's fields (`width`, `height`, …), not `{}`",
            super::VIEWPORT_SLOT,
            crate::modules::written(shape)
        )));
    };
    let Some(declared) = file.shapes.iter().find(|s| &s.name == name) else {
        return Err(fail(format!("`{}`: declare shape `{name}` with the viewport's fields it reads (`width: number`, `height: number`)", super::VIEWPORT_SLOT)));
    };
    for field in &declared.fields {
        if LIVE_INPUT_FIELDS.contains(&field.name.as_str()) {
            return Err(fail(format!(
                "`{}`: `{}` requires a live host that observes pointing devices",
                super::VIEWPORT_SLOT,
                field.name
            )));
        }
        if field.name == "segments" {
            viewport_segments(&field.ty, file, at)?;
            continue;
        }
        let Some(expected) = exact_runner::viewport::field_type(&field.name) else {
            let fields: Vec<_> = exact_runner::viewport::FIELDS
                .iter()
                .copied()
                .filter(|field| !LIVE_INPUT_FIELDS.contains(field))
                .collect();
            return Err(fail(format!(
                "`{}`: `{name}` has a field `{}` the viewport fact does not supply; its fields are {}",
                super::VIEWPORT_SLOT,
                field.name,
                fields.join(", ")
            )));
        };
        let fits = match &field.ty {
            TypeExpr::Named(n, _) => n == expected,
            TypeExpr::Option(inner, _) if expected == "option<number>" => {
                matches!(inner.as_ref(), TypeExpr::Named(n, _) if n == "number")
            }
            _ => false,
        };
        if !fits {
            return Err(fail(format!("`{}`: `{name}.{}` is `{expected}` in the viewport fact; declare it `{}: {expected}`", super::VIEWPORT_SLOT, field.name, field.name)));
        }
    }
    Ok(())
}

fn viewport_segments(ty: &TypeExpr, file: &File, at: Span) -> Result<(), Vec<CompileError>> {
    let fail = |message| vec![refusal("snapshot-viewport", message, at)];
    let record = match ty {
        TypeExpr::List(inner, _) => match inner.as_ref() {
            TypeExpr::Named(name, _) => file.shapes.iter().find(|shape| &shape.name == name),
            _ => None,
        },
        _ => None,
    };
    let Some(record) = record else {
        return Err(fail("`snapshot_viewport.segments` needs a list of declared rectangle records; declare `segments: Segment[]` and `shape Segment` with numeric `x`, `y`, `width` and `height` fields".into()));
    };
    for field in &record.fields {
        if !["x", "y", "width", "height"].contains(&field.name.as_str()) {
            return Err(fail(format!("`snapshot_viewport.segments`: `{}` has a field `{}` the viewport fact does not supply; use only `x`, `y`, `width` and `height`", record.name, field.name)));
        }
        if !matches!(&field.ty, TypeExpr::Named(name, _) if name == "number") {
            return Err(fail(format!("`snapshot_viewport.segments`: `{}.{}` is `number` in the viewport fact; declare it `{}: number`", record.name, field.name, field.name)));
        }
    }
    Ok(())
}

/// Why the configuration shape `declared` cannot carry `parameters`: it has
/// one field per parameter, each one `field_fits` allows.
pub(super) fn fields_refusal(
    declared: &ShapeDecl,
    parameters: &[crate::Parameter],
) -> Option<String> {
    let slot = super::CONFIGURATION_SLOT;
    let name = &declared.name;
    if declared.fields.len() != parameters.len() {
        return Some(format!(
            "`{slot}`: `{name}` must have exactly the configuration's parameters as fields: {}",
            names(parameters)
        ));
    }
    for parameter in parameters {
        let Some(field) = declared.fields.iter().find(|f| f.name == parameter.name) else {
            return Some(format!("`{slot}`: `{name}` has no field `{}`; its fields must be the configuration's parameters: {}", parameter.name, names(parameters)));
        };
        if field_fits(parameter, &field.ty) {
            continue;
        }
        return Some(match &parameter.choices {
            crate::Choices::Fixed { values, .. } => {
                let values = values
                    .iter()
                    .map(|(v, _)| format!("\"{v}\""))
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("`{slot}`: declare `{name}.{}` as `string` or `enum<{values}>`, the parameter's values", parameter.name)
            }
            crate::Choices::Entity { kind, .. } => format!("`{slot}`: declare `{name}.{}` as `option<string>`: the id of the `{kind}` entry the person chose, and `none` until they choose", parameter.name),
        });
    }
    None
}

fn names(parameters: &[crate::Parameter]) -> String {
    parameters
        .iter()
        .map(|p| format!("`{}`", p.name))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Whether a configuration shape's field of type `ty` carries `parameter`'s
/// value: a `string` or an enum of exactly its values, or for an entity row
/// an `option<string>`, the chosen entry's id.
fn field_fits(parameter: &crate::Parameter, ty: &TypeExpr) -> bool {
    match &parameter.choices {
        crate::Choices::Fixed { values, .. } => match ty {
            TypeExpr::Named(n, _) => n == "string",
            TypeExpr::Enum(written, _) => {
                written.len() == values.len() && values.iter().all(|(v, _)| written.contains(v))
            }
            _ => false,
        },
        crate::Choices::Entity { .. } => matches!(ty, TypeExpr::Option(inner, _)
            if matches!(inner.as_ref(), TypeExpr::Named(n, _) if n == "string")),
    }
}

/// A component that injects `snapshot_configuration` reads the widget's
/// configuration: the wrapper holds it in a slot of that name, initially each
/// parameter's default, which the host replaces with the person's choices. The
/// inject and the manifest's `configuration` come together, and the shape has
/// one field per parameter: a `string` or an enum of exactly its values, or
/// for an entity parameter an `option<string>`, the chosen entry's id.
fn configuration(
    file: &File,
    widget: &RenderEntry<'_>,
    wrapper: &mut contract_syntax::Component,
) -> Result<(), Vec<CompileError>> {
    let slot = super::CONFIGURATION_SLOT;
    let fail = |m: String, at: Span| vec![refusal("snapshot-configuration", m, at)];
    let mut injected: Option<(TypeExpr, Span)> = None;
    for c in &file.components {
        for inject in c.injects.iter().filter(|p| p.name == slot) {
            let Some(ty) = &inject.ty else {
                return Err(fail(format!("`{slot}` needs its shape: `inject` with `{slot}: <shape>`, one field per configuration parameter"), inject.span));
            };
            match &injected {
                Some((first, _)) if !same(first, ty) => {
                    return Err(fail(format!("`{slot}` is declared with another shape in `{}`; every component reads the configuration through one shape", c.name), inject.span));
                }
                Some(_) => {}
                None => injected = Some((ty.clone(), inject.span)),
            }
        }
    }
    let ((ty, at), configuration) = match (injected, widget.configuration) {
        (None, None) => return Ok(()),
        (Some((_, at)), None) => {
            return Err(fail(
                if widget.refresh.is_some() {
                    format!("entry {}: `{slot}` reads a configuration the widget does not declare; add `configuration` to its app.json entry or remove the inject", widget.kind)
                } else {
                    format!("entry {}: a Live Activity has no configuration; remove the `{slot}` inject", widget.kind)
                },
                at,
            ))
        }
        (None, Some(_)) => {
            return Err(fail(format!("entry {}: its `configuration` is read by no component; inject `{slot}: <shape>` in `{}` (or one it uses) or remove the configuration", widget.kind, widget.component), Span::default()))
        }
        (Some(found), Some(configuration)) => (found, configuration),
    };
    let parameters = configuration.parameters.as_slice();
    let shape = match &ty {
        TypeExpr::Named(name, _) => file.shapes.iter().find(|s| &s.name == name),
        _ => None,
    };
    let Some(declared) = shape else {
        return Err(fail(
            format!(
                "`{slot}` takes a shape declared with one field per configuration parameter: {}",
                names(parameters)
            ),
            at,
        ));
    };
    if let Some(refused) = fields_refusal(declared, parameters) {
        return Err(fail(refused, at));
    }
    let mut args = Vec::new();
    for parameter in parameters {
        let initial = match &parameter.choices {
            crate::Choices::Fixed { default, .. } => Expr::Str(default.clone(), at),
            crate::Choices::Entity { .. } => Expr::None(at),
        };
        args.push(Expr::NamedArg(
            parameter.name.clone(),
            Box::new(initial),
            at,
        ));
    }
    // The shape's field order, which the record constructor follows.
    args.sort_by_key(|arg| match arg {
        Expr::NamedArg(field, _, _) => declared.fields.iter().position(|f| &f.name == field),
        _ => None,
    });
    wrapper.states.push(Binding {
        name: slot.into(),
        expr: Expr::Call(declared.name.clone(), args, at),
        span: at,
    });
    wrapper.provides.push(Binding {
        name: slot.into(),
        expr: Expr::Ident(slot.into(), at),
        span: at,
    });
    Ok(())
}

/// Compile a source-text fixture's entry under the same profile as the bake.
pub fn compile(src: &str, widget: &Widget) -> Result<Plan, Vec<CompileError>> {
    let file = contract_syntax::parse(src).map_err(CompileError::from)?;
    crate::sources::standalone_members(&file)?;
    compile_widget(file, widget, None)
}

fn compile_widget(
    file: File,
    widget: &Widget,
    app: Option<&Path>,
) -> Result<Plan, Vec<CompileError>> {
    let admission_families: Vec<_> = widget
        .families
        .iter()
        .chain(&widget.watch_families)
        .cloned()
        .collect();
    compile_file(
        file,
        &RenderEntry {
            kind: &widget.kind,
            component: &widget.component,
            props: &widget.props,
            preview: &widget.preview,
            families: &admission_families,
            refresh: Some(&widget.refresh),
            configuration: widget.configuration.as_ref(),
        },
        app,
    )
}

pub(super) fn compile_file(
    mut file: File,
    widget: &RenderEntry<'_>,
    app: Option<&Path>,
) -> Result<Plan, Vec<CompileError>> {
    let fail = |m: String| refusal("snapshot-entry", m, Span::default());
    let index = file
        .components
        .iter()
        .position(|c| c.name == widget.component)
        .ok_or_else(|| {
            fail(format!(
                "entry {}: {}; name its component in app.contract",
                widget.kind,
                file.unknown_component_message(widget.component)
            ))
        })?;
    let root = file.components[index].clone();
    let shape = file
        .shapes
        .iter()
        .find(|s| s.name == widget.props)
        .ok_or_else(|| {
            fail(format!(
                "entry {}: declare props shape `{}` in app.contract",
                widget.kind, widget.props
            ))
        })?;
    if shape.fields.len() != root.props.len()
        || shape.fields.iter().any(|f| {
            !root
                .props
                .iter()
                .any(|p| p.name == f.name && p.ty.as_ref().is_some_and(|ty| same(ty, &f.ty)))
        })
    {
        return Err(vec![fail(format!("entry {}: `{}` props must match every field and type of `{}`; edit the component props or manifest shape", widget.kind, root.name, widget.props))]);
    }
    let slot_name = if widget.refresh.is_some() {
        super::PROPS_SLOT
    } else {
        super::STATE_SLOT
    };
    let span = root.span;
    let preview = preview(
        widget.preview,
        &TypeExpr::Named(widget.props.to_string(), span),
        &file,
        0,
    )
    .map_err(|m| fail(format!("entry {} preview: {m}", widget.kind)))?;
    file.retain_component_tree(index);
    let routes = file.routes.take();
    file.tests.clear();
    file.launch.clear();
    file.sounds.clear();
    file.keyframes.clear();
    file.timelines.clear();
    // Styles and functions may be shared with the app; only declarations the
    // entry reaches are checked, so an unrelated app animation is harmless.
    let (styles, mut errors) = referenced_styles(&file);
    if let Err(refused) = check(&file, &styles) {
        errors.extend(refused);
    }
    let mut families = Vec::new();
    let mut has_external_refs = !file.modules.is_empty();
    let mut font_attrs = |attrs: &[Attr]| {
        for a in attrs.iter().filter(|a| a.name == "font-family") {
            literal_fonts(&a.value, &mut families);
        }
    };
    for c in &file.components {
        Node::walk(&c.view).for_each(|n| {
            if let Node::Element { tag, attrs, .. } = n {
                if matches!(tag.as_str(), "image" | "video" | "audio" | "canvas" | "svg") {
                    has_external_refs = true;
                }
                font_attrs(attrs);
            }
        });
    }
    for s in file.styles.iter().filter(|s| styles.contains(&s.name)) {
        font_attrs(&s.attrs);
    }
    // The system decodes and draws the entry in its own process, which has
    // only installed fonts: a bundled face fails the render on iOS and Android.
    // The refusal is at the use, since the app's own pages may keep the font.
    for (family, span) in families {
        let bundled = file
            .fonts
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(&family));
        if let Some(font) = bundled {
            errors.push(refusal(
                "snapshot-font-bundled",
                format!(
                    "the system draws a widget or Live Activity in a process without the app's fonts; replace `{}` with an installed or generic family such as `system-ui`",
                    font.name
                ),
                span,
            ));
        }
    }
    file.fonts.clear();
    if !errors.is_empty() {
        return Err(errors);
    }
    file.styles.retain(|s| styles.contains(&s.name));
    // No handler is admitted. Its unreferenced body must not retain helpers.
    for c in &mut file.components {
        c.actions.clear();
    }
    let functions = std::mem::take(&mut file.fns);
    loop {
        let calls = contract_syntax::scope::calls(&mut file);
        let before = file.fns.len();
        for f in &functions {
            if calls.contains(&f.name) && !file.fns.iter().any(|used| used.name == f.name) {
                file.fns.push(f.clone());
            }
        }
        if file.fns.len() == before {
            break;
        }
    }
    let shapes = std::mem::take(&mut file.shapes);
    loop {
        let mut used = contract_syntax::scope::type_names(&mut file);
        used.extend(contract_syntax::scope::calls(&mut file));
        used.insert(widget.props.to_string());
        let before = file.shapes.len();
        for s in &shapes {
            if used.contains(&s.name) && !file.shapes.iter().any(|kept| kept.name == s.name) {
                file.shapes.push(s.clone());
            }
        }
        if file.shapes.len() == before {
            break;
        }
    }
    if contract_syntax::scope::calls(&mut file).contains("path") {
        if routes.as_ref().is_some_and(|r| r.slot == slot_name) {
            return Err(vec![refusal("snapshot-props-name", format!("rename the `{slot_name}` router; the snapshot reader reserves that binding for entry data"), routes.as_ref().unwrap().span)]);
        }
        // A URL shares the app's checked patterns, never its page data sources.
        file.routes = routes.map(|mut routes| {
            for row in &mut routes.rows {
                row.fields.clear();
            }
            routes
        });
    }
    let mut wrapper = contract_syntax::parse("component Snapshot\n  view\n    view\n")
        .expect("wrapper")
        .components
        .remove(0);
    wrapper.name = format!("__snapshot_{}", widget.kind);
    wrapper.states.push(Binding {
        name: slot_name.into(),
        expr: preview,
        span,
    });
    wrapper.view = vec![Node::Use {
        name: root.name,
        args: root
            .props
            .iter()
            .map(|p| Attr {
                name: p.name.clone(),
                value: Expr::Member(
                    Arc::new(Expr::Ident(slot_name.into(), span)),
                    p.name.clone(),
                    span,
                ),
                span,
                written: true,
            })
            .collect(),
        children: vec![],
        span,
    }];
    // A component that injects `snapshot_viewport` reads the family's content
    // size: the wrapper declares the fact and provides it (LLP 1126 D3). The
    // shape is the injecting components' own, and must be one shape.
    let mut viewport: Option<(TypeExpr, Span)> = None;
    for c in &file.components {
        for inject in c.injects.iter().filter(|p| p.name == super::VIEWPORT_SLOT) {
            let Some(ty) = &inject.ty else {
                return Err(vec![refusal(
                    "snapshot-viewport",
                    format!(
                        "`{}` needs its shape: `inject` with `{}: <shape>` of `width` and `height`",
                        super::VIEWPORT_SLOT,
                        super::VIEWPORT_SLOT
                    ),
                    inject.span,
                )]);
            };
            match &viewport {
                Some((first, _)) if !same(first, ty) => {
                    return Err(vec![refusal("snapshot-viewport", format!("`{}` is declared with another shape in `{}`; every component reads the family's size through one shape", super::VIEWPORT_SLOT, c.name), inject.span)]);
                }
                Some(_) => {}
                None => viewport = Some((ty.clone(), inject.span)),
            }
        }
    }
    if let Some((shape, at)) = viewport {
        viewport_shape(&shape, &file, at)?;
        wrapper.resources.push(contract_syntax::ResourceDecl {
            name: super::VIEWPORT_SLOT.into(),
            source: exact_runner::viewport::SOURCE.into(),
            args: vec![],
            identity: None,
            shape,
            placeholder: None,
            each: None,
            transient: false,
            keep: false,
            gate: None,
            role: contract_syntax::ResourceRole::Primary,
            span: at,
        });
        wrapper.provides.push(Binding {
            name: super::VIEWPORT_SLOT.into(),
            expr: Expr::Ident(super::VIEWPORT_SLOT.into(), at),
            span: at,
        });
    }
    configuration(&file, widget, &mut wrapper)?;
    file.components.insert(0, wrapper);
    super::paragraphs::check(&file, widget.families)?;
    let strings = match app {
        Some(app) => crate::strings::load(app, &app.join("app.contract"))?,
        None => None,
    };
    let plan = compile_entry_plan_cached(&file, app, strings, has_external_refs)?;
    let props = plan
        .slots
        .iter()
        .find(|slot| plan.str(slot.name) == slot_name)
        .expect("props slot")
        .ty;
    let mut plan = plan;
    let mut configuration_ty = None;
    if let Some(configuration) = widget.configuration {
        // LLP 1126: the boot slot keeps the fixed vocabulary even when the inject
        // reads strings. Its first enum member is the current fallback for a saved choice.
        // An entity field holds any entry's id, so it has no vocabulary.
        let slot = plan
            .slots
            .iter()
            .position(|s| plan.str(s.name) == super::CONFIGURATION_SLOT)
            .unwrap();
        let fields = plan
            .type_(plan.slots[slot].ty)
            .fields
            .iter()
            .map(|id| plan.str(plan.field(id).name).to_owned())
            .collect::<Vec<_>>();
        let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
        let fields = fields
            .iter()
            .map(|name| {
                let parameter = configuration
                    .parameters
                    .iter()
                    .find(|p| &p.name == name)
                    .unwrap();
                let ty = match &parameter.choices {
                    crate::Choices::Fixed { values, default } => {
                        let mut ordered = vec![default.clone()];
                        ordered.extend(
                            values
                                .iter()
                                .map(|(v, _)| v)
                                .filter(|v| *v != default)
                                .cloned(),
                        );
                        builder.string_enum(&ordered)
                    }
                    crate::Choices::Entity { .. } => {
                        let id = builder.primitive(exact_plan::TypeKind::String);
                        builder.option(id)
                    }
                };
                (name.as_str(), ty)
            })
            .collect::<Vec<_>>();
        // Unnamed, so the declarations of two widgets with different
        // configurations cannot print one shape under a shared name.
        let ty = builder.record("", &fields);
        plan = builder
            .finish()
            .map_err(|e| vec![fail(format!("invalid configuration: {e}"))])?;
        plan.slots[slot].ty = ty;
        configuration_ty = Some(ty);
    }
    if let Some(refresh) = widget.refresh {
        let mut builder = exact_plan::builder::PlanBuilder::from_plan(plan);
        let number = builder.primitive(exact_plan::TypeKind::Number);
        let entry = builder.record(
            "SnapshotTimelineEntry",
            &[("date", number), ("props", props)],
        );
        let timeline = builder.list(entry);
        // A configured widget's refresh also receives its placement's choices.
        let params: Vec<_> = [number].into_iter().chain(configuration_ty).collect();
        let refresh = builder.source(refresh, &params, timeline);
        plan = builder
            .finish()
            .map_err(|e| vec![fail(format!("invalid refresh signature: {e}"))])?;
        plan.snapshot_refresh = Some(refresh);
    } else {
        super::activities::placements(&mut plan)?;
    }
    plan.snapshot_entry = widget.kind.to_owned();
    // The snapshot reader exercises the same validating decoder as its host.
    let plan = Plan::decode_snapshot(&plan.encode(), widget.kind)
        .map_err(|e| vec![fail(format!("invalid snapshot plan: {e}"))])?;
    super::inline::check(&plan, widget.families, span)?;
    crate::declaration::origin::check_plan(app.map(|d| d.join("app.contract")).as_deref(), &plan)?;
    Ok(plan)
}

fn preview(v: &Value, ty: &TypeExpr, file: &File, depth: usize) -> Result<Expr, String> {
    if depth > 64 {
        return Err("props nest more than 64 levels".into());
    }
    let span = ty.span();
    let bad = || {
        format!(
            "{v} does not match {}; supply preview props of the declared shape",
            crate::modules::written(ty)
        )
    };
    Ok(match ty {
        TypeExpr::Named(name, _) => match name.as_str() {
            "number" => Expr::Number(v.as_f64().ok_or_else(bad)?, span),
            "string" => Expr::Str(v.as_str().ok_or_else(bad)?.into(), span),
            "bool" => Expr::Bool(v.as_bool().ok_or_else(bad)?, span),
            _ => {
                let shape = file
                    .shapes
                    .iter()
                    .find(|s| s.name == *name)
                    .ok_or_else(bad)?;
                let object = v.as_object().ok_or_else(bad)?;
                let args = shape
                    .fields
                    .iter()
                    .map(|f| {
                        let value = object
                            .get(&f.name)
                            .ok_or_else(|| format!("missing `{}`; add it to preview", f.name))?;
                        Ok(Expr::NamedArg(
                            f.name.clone(),
                            Box::new(
                                preview(value, &f.ty, file, depth + 1)
                                    .map_err(|message| format!("`{}`: {message}", f.name))?,
                            ),
                            span,
                        ))
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                if object.len() != shape.fields.len() {
                    return Err(bad());
                }
                Expr::Call(name.clone(), args, span)
            }
        },
        TypeExpr::Enum(values, _) => Expr::Str(
            v.as_str()
                .filter(|s| values.iter().any(|v| v == s))
                .ok_or_else(bad)?
                .into(),
            span,
        ),
        TypeExpr::List(inner, _) => Expr::Typed(
            Box::new(Expr::List(
                v.as_array()
                    .ok_or_else(bad)?
                    .iter()
                    .map(|v| preview(v, inner, file, depth + 1))
                    .collect::<Result<_, _>>()?,
                span,
            )),
            ty.clone(),
            span,
        ),
        TypeExpr::Option(inner, _) => Expr::Typed(
            Box::new(if v.is_null() {
                Expr::None(span)
            } else {
                Expr::Some(Box::new(preview(v, inner, file, depth + 1)?), span)
            }),
            ty.clone(),
            span,
        ),
    })
}

fn literal_fonts(e: &Expr, fonts: &mut Vec<(String, Span)>) {
    match e {
        Expr::Str(stack, span) => fonts.extend(
            stack
                .split(',')
                .map(|n| (n.trim().trim_matches(['"', '\'']).to_string(), *span)),
        ),
        Expr::Ternary(_, yes, no, _) => {
            literal_fonts(yes, fonts);
            literal_fonts(no, fonts);
        }
        Expr::Match { some, none, .. } => {
            literal_fonts(some, fonts);
            literal_fonts(none, fonts);
        }
        Expr::Let { body, .. } => literal_fonts(body, fonts),
        _ => {}
    }
}

const MAX_ENTRY_PLANS: usize = 64;

#[derive(PartialEq)]
struct EntryPlanKey {
    app: Option<std::path::PathBuf>,
    file: File,
    strings: Option<Arc<contract_types::strings::Strings>>,
}

fn entry_plan_key(
    file: &File,
    app: Option<&Path>,
    strings: &Option<Arc<contract_types::strings::Strings>>,
) -> EntryPlanKey {
    let mut key_file = file.clone();
    key_file.names.names.clear();
    key_file.names.sources.clear();
    key_file.names.view_ranges.clear();
    EntryPlanKey {
        app: app.map(Path::to_path_buf),
        file: key_file,
        strings: strings.clone(),
    }
}

fn compile_entry_plan_cached(
    file: &File,
    app: Option<&Path>,
    strings: Option<Arc<contract_types::strings::Strings>>,
    has_external_refs: bool,
) -> Result<Plan, Vec<CompileError>> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<Vec<(EntryPlanKey, Plan)>>> = OnceLock::new();

    if crate::sources::parse_cache::disabled() || has_external_refs {
        return crate::compile_file_output(file, app, strings, false, contract_lower::Profile::Web)
            .map(|(plan, _)| plan);
    }

    let key = entry_plan_key(file, app, &strings);
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut guard) = cache.lock() {
        if let Some(pos) = guard.iter().position(|(k, _)| k == &key) {
            let entry = guard.remove(pos);
            let plan = entry.1.clone();
            guard.push(entry);
            return Ok(plan);
        }
    }

    let (plan, _) =
        crate::compile_file_output(file, app, strings, false, contract_lower::Profile::Web)?;
    if let Ok(mut guard) = cache.lock() {
        if let Some(pos) = guard.iter().position(|(k, _)| k == &key) {
            guard.remove(pos);
        } else if guard.len() >= MAX_ENTRY_PLANS {
            guard.remove(0);
        }
        guard.push((key, plan.clone()));
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    fn viewport(fields: &str, shapes: &str) -> Result<exact_plan::Plan, Vec<crate::CompileError>> {
        let src = crate::snapshot::tests::source(
            "    text title",
            &format!("shape Viewport\n{fields}\n{shapes}"),
            "  inject\n    snapshot_viewport: Viewport\n",
        );
        crate::snapshot::compile(&src, &crate::snapshot::tests::widget())
    }

    #[test]
    fn snapshot_pixel_ratio_is_optional_numeric() {
        let mut failures = Vec::new();
        for ty in [
            "option<number>",
            "number",
            "string",
            "option<string>",
            "number[]",
        ] {
            let result = viewport(&format!("  devicePixelRatio: {ty}"), "").map(|_| ());
            let correct = if ty == "option<number>" {
                result.is_ok()
            } else {
                result.as_ref().is_err_and(|errors| {
                    errors.iter().any(|e| {
                        e.id == "snapshot-viewport"
                            && e.message
                                .contains("declare it `devicePixelRatio: option<number>`")
                    })
                })
            };
            if !correct {
                failures.push(format!("{ty}: {result:?}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn snapshot_segments_have_numeric_rectangle_fields() {
        let mut failures = Vec::new();
        for (ty, fields, repair) in [
            (
                "Segment[]",
                "  x: number\n  y: number\n  width: number\n  height: number",
                "",
            ),
            ("Segment[]", "  height: number\n  x: number", ""),
            ("string", "  width: number", "segments: Segment[]"),
            ("Segment", "  width: number", "segments: Segment[]"),
            ("number[]", "  width: number", "segments: Segment[]"),
            (
                "option<Segment[]>",
                "  width: number",
                "segments: Segment[]",
            ),
            ("Segment[][]", "  width: number", "segments: Segment[]"),
            ("Missing[]", "  width: number", "segments: Segment[]"),
            ("Segment[]", "  x: string", "declare it `x: number`"),
            (
                "Segment[]",
                "  width: option<number>",
                "declare it `width: number`",
            ),
            (
                "Segment[]",
                "  left: number",
                "use only `x`, `y`, `width` and `height`",
            ),
        ] {
            let result = viewport(
                &format!("  segments: {ty}"),
                &format!("shape Segment\n{fields}"),
            )
            .map(|_| ());
            let correct = if repair.is_empty() {
                result.is_ok()
            } else {
                result.as_ref().is_err_and(|errors| {
                    errors
                        .iter()
                        .any(|e| e.id == "snapshot-viewport" && e.message.contains(repair))
                })
            };
            if !correct {
                failures.push(format!("{ty} with {fields}: {result:?}"));
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn snapshot_refuses_live_pointing_fields() {
        use crate::snapshot::{
            compile,
            tests::{source, widget},
        };

        for (field, ty) in [("anyPointer", "string[]"), ("anyHover", "string")] {
            let src = source(
                "    text title",
                &format!("shape Viewport\n  {field}: {ty}"),
                "  inject\n    snapshot_viewport: Viewport\n",
            );
            assert!(
                compile(&src, &widget()).is_err_and(|errors| {
                    errors.iter().any(|e| {
                        e.id == "snapshot-viewport"
                            && e.message
                                .contains(&format!("`{field}` requires a live host"))
                    })
                }),
                "{field}"
            );
        }
    }

    #[test]
    fn snapshot_safe_area_fields_are_numbers() {
        let mut failures = Vec::new();
        for field in [
            "safeAreaTop",
            "safeAreaRight",
            "safeAreaBottom",
            "safeAreaLeft",
        ] {
            for ty in ["number", "string"] {
                let src = crate::snapshot::tests::source(
                    &format!("    text snapshot_viewport.{field}.toString()"),
                    &format!("shape Viewport\n  {field}: {ty}"),
                    "  inject\n    snapshot_viewport: Viewport\n",
                );
                let result = crate::snapshot::compile(&src, &crate::snapshot::tests::widget());
                if ty == "number" {
                    if let Err(errors) = result {
                        failures.push(format!("{field}: number was refused: {errors:?}"));
                    }
                } else if !result.is_err_and(|errors| {
                    errors.iter().any(|error| {
                        error.id == "snapshot-viewport"
                            && error
                                .message
                                .contains(&format!("declare it `{field}: number`"))
                    })
                }) {
                    failures.push(format!("{field}: string needs a numeric repair"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn entry_plan_cache_reuses_unchanged_widget_and_invalidates_on_widget_edit() {
        let widget = crate::snapshot::tests::widget();
        let make = |app_label: &str, widget_label: &str| {
            format!(
                "shape {}\n  title: string\ncomponent App\n  view\n    text \"{app_label}\"\ncomponent {}\n  props\n    title: string\n  view\n    column gap=8\n      text \"{widget_label}\"\n      text title\n",
                widget.props, widget.component
            )
        };
        let p1 = crate::snapshot::compile(&make("App v1", "Header A"), &widget)
            .expect("v1")
            .encode();
        let p2 = crate::snapshot::compile(&make("App v2", "Header A"), &widget)
            .expect("v2")
            .encode();
        assert_eq!(p1, p2, "unrelated App edit must preserve widget plan bytes");

        let p3 = crate::snapshot::compile(&make("App v2", "Header B"), &widget)
            .expect("v3")
            .encode();
        assert_ne!(p2, p3, "widget edit must invalidate cached widget plan");
    }
}

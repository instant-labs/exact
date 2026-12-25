//! Prove IDs and native references from plan sites and their component calls.
use super::{binding, literal, Printer};
use crate::{expr::Scope, plan::Plan, resource::quote};
use exact_kernel_style::PropId;
use exact_plan::{Code, NodesId, Opcode, RegionKind, Value};
use std::collections::{BTreeMap, BTreeSet};

#[path = "field_ids.rs"]
pub(crate) mod field;

const ALERT_PREFIX: &str = "_exact_alert_";

type MountedView = (
    exact_core_engine::SsrViewId,
    Vec<exact_core_engine::SsrInstanceStep>,
);

#[derive(Default)]
pub(crate) struct MountedIds {
    pub(super) references: Vec<(String, NodesId, PropId)>,
    pub(super) names: BTreeMap<String, (usize, NodesId, PropId)>,
    pub(super) first_alert: BTreeMap<usize, exact_core_engine::SsrViewId>,
    pub(super) by_site: std::cell::OnceCell<std::collections::BTreeMap<usize, Vec<MountedView>>>,
}

impl MountedIds {
    // A shared declaration can print once per call. Generated alert IDs
    // have no declaration in the plan, even on a page without shared calls.
    pub(super) fn declare(&mut self, plan: &Plan, name: String, site: NodesId, id: PropId) {
        if !plan.facts.mounted_refs
            && (!plan.component_defs.is_empty() || name.starts_with(ALERT_PREFIX))
        {
            self.names.entry(name).or_insert((0, site, id)).0 += 1;
        }
    }
}

pub(crate) fn arms(plan: &Plan, site: usize) -> Vec<exact_plan::ArmsId> {
    let node = plan.node(NodesId(site as u32));
    let mut arms: Vec<_> = plan.arm_path(node.arm).map(|(id, _)| id).collect();
    arms.reverse();
    arms
}
pub(crate) fn repeated_site(plan: &crate::plan::Plan, site: usize) -> bool {
    let n = plan.node(exact_plan::NodesId(site as u32));
    plan.repeated(n.arm)
}
pub(crate) fn repeated_id(plan: &Plan, site: usize) -> Option<String> {
    plan.facts
        .dialog_row_ids
        .borrow()
        .get(&site)
        .cloned()
        .or_else(|| {
            repeated_site(plan, site)
                .then(|| literal(plan, site, PropId::Id))
                .flatten()
        })
}

pub(crate) fn instance_id(plan: &Plan, from: usize, site: usize, name: &str) -> String {
    let arm = plan.node(NodesId(site as u32)).arm;
    if !plan.repeated(arm) {
        return quote(name);
    }
    let keys = if arm == plan.node(NodesId(from as u32)).arm {
        "$ids".to_owned()
    } else {
        format!("$ids.slice(0,{})", plan.repeat_regions(arm).count())
    };
    let prefix = quote(&format!("{name}@{site}:"));
    format!("{prefix}+encodeURIComponent(JSON.stringify({keys}))")
}
fn route_owner(plan: &crate::plan::Plan, site: usize) -> Option<usize> {
    crate::mode::ancestry(plan, Some(NodesId(site as u32)))
        .map(|id| id.0 as usize)
        .find(|&id| literal(plan, id, PropId::NavigationKey).is_some())
}
fn id_scope(plan: &crate::plan::Plan, site: usize) -> crate::expr::Scope {
    let n = plan.node(exact_plan::NodesId(site as u32));
    Scope::at_arm(plan, n.arm)
}
// An injective template of the list key names one possible row. Other data
// expressions cannot prove a unique target and retain the named refusal.
fn keyed_template(plan: &Plan, site: usize, id: PropId) -> Option<(String, String)> {
    let binding = binding(plan, site, id)?;
    let context = arms(plan, site);
    let region = plan.region(plan.arm(*context.last()?).region);
    if region.kind != exact_plan::RegionKind::Each {
        return None;
    }
    let scope = id_scope(plan, site);
    let value = crate::expr::lower(plan, binding.expr, &scope).ok()?;
    let key = crate::expr::lower(plan, region.key, &scope).ok()?;
    let literals: Vec<_> = exact_plan::bytecode::instructions(plan.code(binding.expr))
        .filter_map(|i| i.ok())
        .filter(|i| i.op == exact_plan::Opcode::Str)
        .map(|i| plan.str(exact_plan::StrId(i.args[0] as u32)).to_string())
        .chain(std::iter::once(String::new()))
        .collect();
    for key_value in [&key, &format!("String({key})")] {
        for prefix in &literals {
            for suffix in &literals {
                let mut expected = key_value.to_string();
                if !prefix.is_empty() {
                    expected = format!("({}+{expected})", crate::resource::quote(prefix));
                }
                if !suffix.is_empty() {
                    expected = format!("({expected}+{})", crate::resource::quote(suffix));
                }
                if value == expected {
                    return Some((prefix.clone(), suffix.clone()));
                }
            }
        }
    }
    None
}
fn possible_id(plan: &crate::plan::Plan, site: usize, name: &str) -> bool {
    if literal(plan, site, PropId::Id).as_deref() == Some(name) {
        return true;
    }
    if let Some((prefix, suffix)) = keyed_template(plan, site, PropId::Id) {
        return name
            .strip_prefix(&prefix)
            .and_then(|s| s.strip_suffix(&suffix))
            .is_some();
    }
    let Some(binding) = binding(plan, site, PropId::Id) else {
        return false;
    };
    let mut found = false;
    crate::expr::finite(plan, binding.expr, &id_scope(plan, site), &mut |v| {
        found |= v.text() == name;
        Ok(crate::resource::quote(v.text()))
    })
    .is_ok()
        && found
}
fn existing_target(
    plan: &crate::plan::Plan,
    from: Option<usize>,
    name: &str,
) -> Result<usize, String> {
    let ids = declarations(plan);
    // Candidate names depend on the declarations. Visibility depends on the caller.
    let mut cache = ids.candidates.borrow_mut();
    let candidates = cache.entry(name.to_owned()).or_insert_with(|| {
        let mut sites = ids.constants.get(name).cloned().unwrap_or_default();
        sites.extend(&ids.dynamic);
        sites.sort_unstable();
        sites.dedup();
        sites.retain(|&site| possible_id(plan, site, name));
        sites
    });
    let context = from.map(|i| arms(plan, i)).unwrap_or_default();
    let visible: Vec<_> = candidates
        .iter()
        .copied()
        .filter(|&i| {
            let target = arms(plan, i);
            (target.is_empty()
                || keyed_template(plan, i, PropId::Id).is_some()
                || (from.is_some() && context.starts_with(&target)))
                && from.is_none_or(|source| {
                    route_owner(plan, i).is_none()
                        || route_owner(plan, i) == route_owner(plan, source)
                })
        })
        .collect();
    match visible.as_slice() {
        [only] => Ok(*only),
        [] if candidates.iter().any(|&site| conditional(plan, site)) => Err(conditional_target(name)),
        [] => Err(format!("id reference {name:?} from site {from:?} matches target sites {candidates:?}; give exactly one target in the same row or one unconditional target")),
        matches => Err(duplicate(plan, name, matches)),
    }
}

/// A constant expansion, or the literal edges of a text template. An
/// unproved expression may name any ID consistent with those edges.
#[derive(Clone)]
pub(crate) enum IdText {
    Constant(String),
    Edges { prefix: String, suffix: String },
}

impl IdText {
    pub(crate) fn concat(left: Option<Self>, right: Option<Self>) -> Self {
        if let (Some(Self::Constant(left)), Some(Self::Constant(right))) = (&left, &right) {
            return Self::Constant(format!("{left}{right}"));
        }
        let prefix = match left {
            Some(Self::Constant(prefix) | Self::Edges { prefix, .. }) => prefix,
            None => String::new(),
        };
        let suffix = match right {
            Some(Self::Constant(suffix) | Self::Edges { suffix, .. }) => suffix,
            None => String::new(),
        };
        Self::Edges { prefix, suffix }
    }

    fn could_be(&self, name: &str) -> bool {
        match self {
            Self::Constant(value) => value == name,
            Self::Edges { prefix, suffix } => name.starts_with(prefix) && name.ends_with(suffix),
        }
    }

    // collect_ids rules out literal exN prefixes. A substitution can still
    // complete the mount prefix, as in `${key}-a-label` or `e${key}label`.
    fn could_be_prefixed(&self, name: &str) -> bool {
        let Self::Edges { prefix, suffix } = self else {
            return false;
        };
        let Some(rest) = "ex".strip_prefix(prefix) else {
            return false;
        };
        if name.ends_with(suffix) {
            return true;
        }
        let Some(start) = suffix.strip_suffix(name).and_then(|s| s.strip_suffix('-')) else {
            return false;
        };
        let letters = start.trim_end_matches(|c: char| c.is_ascii_digit());
        start.is_empty() || (letters != start && rest.ends_with(letters))
    }
}

fn mount_prefix(name: &str) -> bool {
    name.strip_prefix("ex")
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

// The IDs of an unconditional fixed row. A light DOM mount keeps them apart
// from a label only if every one takes the mount prefix.
fn fixed_row(plan: &Plan, site: usize) -> Option<BTreeSet<String>> {
    let row = plan.region(plan.arm(plan.node(NodesId(site as u32)).arm?).region);
    if row.arm.is_some()
        || row.kind != RegionKind::Each
        || crate::plan::direct(plan, row.key)?.op != Opcode::LoadItem
    {
        return None;
    }
    let (prefix, suffix) = keyed_template(plan, site, PropId::Id)?;
    let Some(Value::List(keys)) = crate::expr::constant(plan, row.subject, &Scope::default())
    else {
        return None;
    };
    let ids = keys.iter().map(|key| {
        let id = match key {
            Value::Number(n) => format!("{prefix}{}{suffix}", exact_core_eval::format_number(*n)),
            _ => format!("{prefix}{}{suffix}", key.as_str()?),
        };
        (!mount_prefix(&id)).then_some(id)
    });
    ids.collect()
}

#[derive(Default)]
pub(crate) struct Declarations {
    candidates: std::cell::RefCell<BTreeMap<String, Vec<usize>>>,
    fixed_rows: std::cell::RefCell<BTreeMap<usize, Option<BTreeSet<String>>>>,
    dynamic: Vec<usize>,
    constants: BTreeMap<String, Vec<usize>>,
    open: Vec<(usize, IdText)>,
    calls: std::cell::OnceCell<BTreeMap<usize, CallIds>>,
    fields: std::cell::OnceCell<field::Names>,
}

type CallIds = BTreeMap<String, usize>;

impl Declarations {
    // Only the same expression in the same body reads the same arguments on
    // every call. Leave the declaration open for all other lookups.
    fn label_ids(&self, plan: &Plan, site: usize, id: PropId) -> Option<(usize, &CallIds)> {
        if id != PropId::AccessibilityLabelledBy || plan.component_defs.is_empty() {
            return None;
        }
        let arm = plan.node(NodesId(site as u32)).arm?;
        let code = plan.code(binding(plan, site, id)?.expr);
        let &(target, _) = self.open.iter().find(|(target, _)| {
            plan.node(NodesId(*target as u32)).arm == Some(arm)
                && binding(plan, *target, PropId::Id).is_some_and(|b| plan.code(b.expr) == code)
        })?;
        Some((target, self.call_ids(plan).get(&target)?))
    }

    fn field_names(&self, plan: &Plan) -> &field::Names {
        self.fields.get_or_init(|| field::find(plan))
    }

    fn call_ids(&self, plan: &Plan) -> &BTreeMap<usize, CallIds> {
        self.calls
            .get_or_init(|| self.collect_ids(&plan.unselected()))
    }

    fn collect_ids(&self, plan: &Plan) -> BTreeMap<usize, CallIds> {
        let callers = Scope::id_calls(plan);
        let mut calls = BTreeMap::new();
        let mut scopes = BTreeMap::new();
        for &(site, _) in &self.open {
            let Some(arm) = plan.node(NodesId(site as u32)).arm else {
                continue;
            };
            let Some(copies) = scopes.entry(arm).or_insert_with(|| callers(arm)) else {
                continue;
            };
            let code = binding(plan, site, PropId::Id).unwrap().expr;
            if let Some(names) = call_texts(plan, copies, code) {
                calls.insert(site, names);
            }
        }
        // A light DOM mount skips its exN- prefix on names that already
        // carry it. Either side of a collision could be a call argument.
        let prefixes = self.open.iter().map(|(_, text)| match text {
            IdText::Constant(s) | IdText::Edges { prefix: s, .. } => s,
        });
        let mut names = calls
            .values()
            .flat_map(CallIds::keys)
            .chain(self.constants.keys())
            .chain(prefixes);
        if names.any(|s| mount_prefix(s)) {
            calls.clear();
        }
        calls
    }

    fn check_label(
        &self,
        plan: &Plan,
        target: usize,
        names: &CallIds,
        name: &str,
    ) -> Result<(), String> {
        if names.get(name) != Some(&1) {
            return Err(repeated_target(name));
        }
        if let Some(&other) = self.constants.get(name).and_then(|sites| sites.first()) {
            return Err(duplicate(plan, name, &[target, other]));
        }
        let calls = self.call_ids(plan);
        for (other, text) in &self.open {
            match calls.get(other) {
                Some(calls) if *other != target && calls.contains_key(name) => {
                    return Err(duplicate(plan, name, &[target, *other]));
                }
                None if text.could_be(name) || text.could_be_prefixed(name) => {
                    let mut rows = self.fixed_rows.borrow_mut();
                    let ids = rows
                        .entry(*other)
                        .or_insert_with(|| fixed_row(&plan.unselected(), *other));
                    let Some(ids) = ids else {
                        return Err(ambiguous(name));
                    };
                    // A virtual list prints only its first rows for MountedIds to check.
                    if ids.contains(name) {
                        return Err(duplicate(plan, name, &[target, *other]));
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn call_texts(plan: &Plan, copies: &[Scope], code: Code) -> Option<CallIds> {
    let mut names = CallIds::new();
    for scope in copies {
        let IdText::Constant(text) = crate::expr::id_text(plan, code, scope)? else {
            return None;
        };
        // Host-generated IDs need not have an authored declaration.
        if text.is_empty()
            || text.starts_with("_exact_")
            || text == "exact-root"
            || text.bytes().any(|c| c == b'@' || c.is_ascii_whitespace())
        {
            return None;
        }
        *names.entry(text).or_default() += 1;
    }
    Some(names)
}

fn declarations<'a>(plan: &'a Plan) -> &'a Declarations {
    plan.facts.id_declarations.get_or_init(|| {
        let proof = plan.unselected();
        let ids = Scope::proof_scan();
        let mut declarations = Declarations::default();
        for (site, node) in plan.nodes.iter().enumerate() {
            let Some(id) = binding(plan, site, PropId::Id) else {
                continue;
            };
            // Computed IDs and row keys still need the current scope's proof.
            if crate::routes::split::literal_value(plan, id.expr).is_none()
                || repeated_site(plan, site)
            {
                declarations.dynamic.push(site);
            }
            let scope = ids.clone().in_arms(&proof, node.arm);
            match crate::expr::id_text(&proof, id.expr, &scope) {
                Some(IdText::Constant(text)) => {
                    declarations.constants.entry(text).or_default().push(site);
                }
                proof => declarations.open.push((
                    site,
                    proof.unwrap_or(IdText::Edges {
                        prefix: String::new(),
                        suffix: String::new(),
                    }),
                )),
            }
        }
        declarations
    })
}

// Two unconditional walks of the router's tabs have the same unique names.
// Check the actual IDs against every other declaration, including open templates.
fn tab_panel_reference(plan: &Plan, site: usize) -> bool {
    let tab_row = |site| match arms(plan, site).as_slice() {
        [arm] => crate::route_scroll::router_tabs(plan, plan.arm(*arm).region),
        _ => false,
    };
    if !tab_row(site) || literal(plan, site, PropId::AccessibilityRole).as_deref() != Some("tab") {
        return false;
    }
    let Some(template) = keyed_template(plan, site, PropId::AccessibilityControls) else {
        return false;
    };
    let ids = declarations(plan);
    let Some((target, _)) = ids.open.iter().find(|(target, _)| {
        tab_row(*target)
            && crate::output::is_tabpanel(plan, *target)
            && keyed_template(plan, *target, PropId::Id).as_ref() == Some(&template)
    }) else {
        return false;
    };
    let (prefix, suffix) = template;
    let mut tabs = plan.routes.iter().filter(|route| route.tab).peekable();
    tabs.peek().is_some()
        && tabs.all(|route| {
            let name = format!("{prefix}{}{suffix}", plan.str(route.name));
            !name.bytes().any(|b| b.is_ascii_whitespace())
                && !ids.constants.contains_key(&name)
                && ids
                    .open
                    .iter()
                    .all(|(other, text)| other == target || !text.could_be(&name))
        })
}

fn conditional(plan: &Plan, site: usize) -> bool {
    plan.arm_path(plan.node(NodesId(site as u32)).arm)
        .any(|(_, id)| plan.region(id).kind != RegionKind::Each)
}

// `web_mounted_references` resolves the reference in the browser instead.
const MOUNTED_FIX: &str =
    "or set \"web_mounted_references\": true in app.json to resolve it after mount";

pub(super) fn nonconstant() -> String {
    format!("id reference is not constant; use a literal id or the matching id of a target in the same keyed row, {MOUNTED_FIX}")
}

fn conditional_target(name: &str) -> String {
    format!("id reference {name:?} target is conditional; place the target outside the conditional, {MOUNTED_FIX}")
}

const DUPLICATE_DIALOG_FIX: &str = "For alternate layouts, put the conditional inside one dialog. If the dialogs can appear together, give each a distinct id.";

fn has_tag(plan: &Plan, site: usize, tag: &str) -> bool {
    let node = plan.node(NodesId(site as u32));
    crate::projection::nodes::plan_element(plan, &node).is_ok_and(|(element, _)| element == tag)
}

fn duplicate(plan: &Plan, name: &str, sites: &[usize]) -> String {
    if let Some(map) = plan.idref_sources {
        if let Some(origin) = map.node(sites[0]) {
            if sites.iter().all(|&site| map.node(site) == Some(origin)) {
                return repeated_target(name);
            }
        }
    }
    let subject =
        format!("id reference {name:?} constant id is declared more than once at sites {sites:?}");
    if sites.iter().all(|&site| has_tag(plan, site, "dialog")) {
        return format!("{subject}. {DUPLICATE_DIALOG_FIX}");
    }
    format!("{subject}; give every target a distinct id")
}

fn repeated_target(name: &str) -> String {
    format!("id reference {name:?} target repeats with the same id in several copies; pass each copy a different constant prefix")
}

fn ambiguous(name: &str) -> String {
    format!("id reference {name:?} non-constant id could take the same value; use a constant id or distinct literal prefix or suffix")
}

fn unique_constant(plan: &Plan, name: &str) -> Result<usize, String> {
    let declarations = declarations(plan);
    let sites = declarations
        .constants
        .get(name)
        .map_or(&[][..], Vec::as_slice);
    let site = match sites {
        [site] => *site,
        [] => {
            return Err(format!(
            "id reference {name:?} has no constant target; declare a target with that constant id"
        ))
        }
        _ => return Err(duplicate(plan, name, sites)),
    };
    if declarations
        .open
        .iter()
        .any(|(_, text)| text.could_be(name))
    {
        return Err(ambiguous(name));
    }
    Ok(site)
}

fn ancestors<'a>(plan: &'a Plan, site: usize) -> impl Iterator<Item = usize> + 'a {
    let node = plan.node(NodesId(site as u32));
    crate::mode::ancestry(plan, crate::mode::parent(plan, &node)).map(|id| id.0 as usize)
}

fn dialog_copy(plan: &Plan, source: usize, target: usize) -> Option<Vec<exact_plan::ArmsId>> {
    let context = arms(plan, target);
    (context == arms(plan, source)).then_some(context)
}

fn native_dialog_command(
    plan: &Plan,
    source: usize,
    target: usize,
    name: &str,
) -> Result<(), String> {
    let context = dialog_copy(plan, source, target).ok_or_else(|| conditional_target(name))?;
    // A routed component can mount inside its visit's guard. Its own
    // declaration and button must be unconditional inside that visit.
    let rows: Vec<_> = context
        .iter()
        .filter_map(|&arm| {
            let region = plan.arm(arm).region;
            (plan.region(region).kind == RegionKind::Each).then_some(region)
        })
        .collect();
    let router_stack = match rows.as_slice() {
        [tabs, entries] => crate::route_scroll::entry_tabs(plan, *entries) == Some(Some(*tabs)),
        [_] | [] | [_, _, _, ..] => false,
    };
    let visit_root = router_stack
        && ancestors(plan, target).any(|site| {
            arms(plan, site) == context
                && crate::active::visit_row(plan, &plan.node(NodesId(site as u32))).is_some()
        });
    if !visit_root {
        if conditional(plan, target) {
            return Err(conditional_target(name));
        }
        if repeated_site(plan, target) {
            return Err(repeated_target(name));
        }
    }
    let owner = ancestors(plan, source).find(|&site| has_tag(plan, site, "dialog"));
    if owner != Some(target) {
        return Err(format!("id reference {name:?} is outside its dialog copy; put the command button inside the dialog whose id it names"));
    }
    Ok(())
}

fn text_constant(plan: &Plan, site: usize, code: Code) -> Option<String> {
    let proof = plan.unselected();
    match crate::expr::id_text(&proof, code, &id_scope(&proof, site))? {
        IdText::Constant(text) => Some(text),
        IdText::Edges { .. } => None,
    }
}

#[derive(PartialEq, serde::Deserialize)]
pub(crate) struct ComponentCopy {
    component: String,
    chain: Vec<serde_json::Value>,
}

fn component_copies<'a>(plan: &'a Plan<'_>) -> Result<&'a std::sync::Arc<[ComponentCopy]>, String> {
    if let Some(copies) = plan.facts.dialog_copies.get() {
        return Ok(copies);
    }
    #[derive(serde::Deserialize)]
    struct Sites {
        nodes: Vec<ComponentCopy>,
    }
    let map = plan
        .idref_sources
        .ok_or("showModal needs mapped component copies")?;
    let copies: Sites = serde_json::from_str(&map.json(&plan.encode()))
        .map_err(|why| format!("showModal needs mapped component copies: {why}"))?;
    Ok(plan.facts.dialog_copies.get_or_init(|| copies.nodes.into()))
}

pub(crate) fn share_dialog_copies(plan: &Plan, authored: &Plan) -> Result<(), String> {
    if authored.idref_sources.is_some() {
        let copies = component_copies(authored)?;
        plan.facts.dialog_copies.get_or_init(|| copies.clone());
    }
    Ok(())
}

pub(crate) struct DialogTarget {
    pub site: usize,
    pub scoped: bool,
}

pub(crate) fn command_target(
    plan: &Plan,
    source: Option<usize>,
    name: &str,
    tag: &str,
    command: &str,
) -> Result<DialogTarget, String> {
    let subject = format!("browser Command {command} target {name:?}");
    let matches_tag = |site| has_tag(plan, site, tag);
    let non_dialog = || format!("{subject} must name a dialog. Give that id to a dialog.");
    let outside = || {
        format!("{subject} is outside the handler's dialog copy. \
            Put the button in the dialog's component, row and conditional arm. \
            You can pass the action down to the wrapper as a prop. \
            To resolve references app-wide after the turn commits, set \"web_mounted_references\": true in app.json.")
    };
    let Some(source) =
        source.filter(|_| plan.idref_sources.is_some() || plan.facts.dialog_copies.get().is_some())
    else {
        let target = target_site(plan, None, name)?;
        if !matches_tag(target) {
            return Err(non_dialog());
        }
        if !arms(plan, target).is_empty() {
            return Err(outside());
        }
        return Ok(DialogTarget {
            site: target,
            scoped: false,
        });
    };
    let copies = component_copies(plan)?;
    let sites = declarations(plan)
        .constants
        .get(name)
        .map_or(&[][..], Vec::as_slice);
    let own = |site| {
        copies
            .get(site)
            .is_some_and(|copy| Some(copy) == copies.get(source))
    };
    if let Ok(site) = existing_target(plan, None, name) {
        if own(site) && matches_tag(site) && arms(plan, site).is_empty() {
            if !sites.is_empty() {
                unique_constant(plan, name)?;
            }
            return Ok(DialogTarget {
                site,
                scoped: false,
            });
        }
    }
    let mut dialogs = sites
        .iter()
        .copied()
        .filter(|&site| own(site) && matches_tag(site));
    if let Some(site) = dialogs.next() {
        if dialogs.next().is_some() {
            return Err(format!(
                "{subject} is declared by more than one dialog in this copy. {DUPLICATE_DIALOG_FIX}"
            ));
        }
        if arms(plan, site).is_empty() {
            // Standalone ids share one DOM namespace, including across component copies.
            target_site(plan, None, name)?;
            return Ok(DialogTarget {
                site,
                scoped: false,
            });
        }
        if dialog_copy(plan, source, site).is_some() {
            if !repeated_site(plan, site) {
                if sites.iter().filter(|&&site| matches_tag(site)).count() > 1 {
                    return Err(format!("{subject} is shared by more than one dialog copy. Give each copy a distinct id."));
                }
                unique_constant(plan, name)?;
            }
            return Ok(DialogTarget { site, scoped: true });
        }
        return Err(outside());
    }
    if sites.iter().any(|&site| matches_tag(site)) {
        return Err(outside());
    }
    if !sites.is_empty() {
        return Err(non_dialog());
    }
    Err(format!(
        "{subject} needs a matching dialog. Declare a dialog with that constant id."
    ))
}

pub(crate) fn target_site(plan: &Plan, from: Option<usize>, name: &str) -> Result<usize, String> {
    let existing = existing_target(plan, from, name);
    if existing.is_ok() || from.is_some() || !declarations(plan).constants.contains_key(name) {
        return existing;
    }
    let site = unique_constant(plan, name)?;
    if conditional(plan, site) {
        return Err(conditional_target(name));
    }
    Ok(site)
}

pub(super) fn reference_target(
    plan: &Plan,
    site: usize,
    id: PropId,
    name: &str,
) -> Result<usize, String> {
    if id == PropId::Commandfor && literal(plan, site, id).is_none() {
        let binding = binding(plan, site, id).ok_or("reference binding is absent")?;
        if text_constant(plan, site, binding.expr).is_some() {
            let target = unique_constant(plan, name)?;
            native_dialog_command(plan, site, target, name)?;
            return Ok(target);
        }
    }
    // A keyed template can match the name without naming the label in this call.
    let ids = declarations(plan);
    if let Some((target, names)) = ids.label_ids(plan, site, id) {
        ids.check_label(plan, target, names, name)?;
        return Ok(target);
    }
    existing_target(plan, Some(site), name)
}

pub(super) fn alert_id(plan: &Plan, site: usize) -> Result<String, String> {
    if let Some(text) = literal(plan, site, PropId::Id) {
        return Ok(text);
    }
    let Some(id) = binding(plan, site, PropId::Id) else {
        return Ok(format!("{ALERT_PREFIX}{site}"));
    };
    let name = text_constant(plan, site, id.expr)
        .ok_or("alert title id is not constant; give the title a constant id")?;
    unique_constant(plan, &name)?;
    if repeated_site(plan, site) {
        return Err(repeated_target(&name));
    }
    Ok(name)
}

#[allow(
    clippy::too_many_arguments,
    reason = "Shares the property printer's inputs."
)]
pub(super) fn expression(
    plan: &Plan,
    site: usize,
    id: PropId,
    value: &str,
    name: &str,
    printer: Printer,
    scope: &Scope,
    retained: impl FnOnce() -> Result<String, String>,
) -> Result<String, String> {
    if plan.facts.mounted_refs {
        return Ok(format!("'data-exact-ref-{name}':{value}"));
    }
    let resolve = |text: &str| -> Result<String, String> {
        if printer == Printer::Reference && text.split_ascii_whitespace().count() > 1 {
            return Err(format!("property {} needs one id", id.name()));
        }
        let mut values = Vec::new();
        for name in text.split_ascii_whitespace() {
            let target = reference_target(plan, site, id, name)?;
            values.push(if repeated_id(plan, target).is_some() {
                instance_id(plan, site, target, name)
            } else {
                quote(&field::published(plan, target, name))
            });
        }
        Ok(if values.is_empty() {
            "\"\"".into()
        } else {
            values.join("+' '+")
        })
    };

    let lowered = if let Ok(text) = serde_json::from_str::<String>(value) {
        resolve(&text)?
    } else {
        let binding = binding(plan, site, id).ok_or("reference binding is absent")?;
        if let Some(text) = (id == PropId::Commandfor)
            .then(|| text_constant(plan, site, binding.expr))
            .flatten()
        {
            resolve(&text)?
        } else if let Some((target, names)) = declarations(plan).label_ids(plan, site, id) {
            for name in names.keys() {
                declarations(plan).check_label(plan, target, names, name)?;
            }
            field::live(plan, target, retained()?)
        } else {
            // The texts of two ids are compared, so neither may hide behind a call.
            let mut text = scope.clone();
            text.functions = false;
            let reference = crate::expr::lower(plan, binding.expr, &text)?;
            match crate::expr::finite(plan, binding.expr, scope, &mut |v| resolve(v.text())) {
                Ok((value, _)) => value,
                Err(why) if why.starts_with("id reference ") || why.starts_with("property ") => {
                    return Err(why);
                }
                Err(_)
                    if id == PropId::AccessibilityControls && tab_panel_reference(plan, site) =>
                {
                    retained()?
                }
                Err(_) => {
                    let context = arms(plan, site);
                    let targets: Vec<_> = declarations(plan)
                        .dynamic
                        .iter()
                        .copied()
                        .filter(|&target| {
                            arms(plan, target) == context
                                && keyed_template(plan, target, PropId::Id).is_some()
                                && super::binding(plan, target, PropId::Id).is_some_and(|b| {
                                    crate::expr::lower(plan, b.expr, &text).as_deref()
                                        == Ok(reference.as_str())
                                })
                        })
                        .collect();
                    let &[target] = targets.as_slice() else {
                        return Err(nonconstant());
                    };
                    field::live(plan, target, retained()?)
                }
            }
        }
    };
    Ok(super::script_attribute(name, &lowered))
}

//! Build-time selection of the optional browser role keys (LLP 1172.011 E6).
use crate::events::Template;
use crate::{expr, plan::Plan, projection::props};
use exact_kernel_style::{NodeType, PropId, RoleAxis, ROLE_KEYS};
use exact_plan::{ArmsId, NodesId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Selection {
    pub(crate) script: Option<Script>,
    pub(crate) authored: BTreeSet<u32>,
    guarded_openers: BTreeSet<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Keys {
    Tabs,
    Guarded,
    /// Only panel links require roving focus. Other fixed lists keep native Tab order.
    Panels,
    Roving,
    Menus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Script {
    pub(crate) keys: Option<Keys>,
    pub(crate) press: bool,
    /// Close an automatic menu popover when Tab leaves it.
    pub(crate) menu: bool,
    pub(crate) fieldset: bool,
    /// A tab can replace another in its list. The one that names the same panel keeps the stop.
    pub(crate) replace: bool,
}

impl Selection {
    // A split route can share its listener with a sibling that needs arrow keys.
    pub(crate) fn for_script(&self, script: Option<Script>) -> Self {
        if script.and_then(|s| s.keys).is_none() {
            return Self {
                script: self.script,
                ..Self::default()
            };
        }
        self.clone()
    }

    pub(crate) fn menus(&self) -> bool {
        self.script.and_then(|s| s.keys) == Some(Keys::Menus)
    }

    // An arrow's held click opens its menu on that arrow's item. Later arrows find the menu
    // open and only tell which end takes the focus.
    pub(crate) fn replay_arrow(&self) -> &'static str {
        crate::control_emission::pick(self.menus(), "if(e._exactArrow)e._exactArrow();else ")
    }

    pub(crate) fn marker(&self, site: u32) -> Option<&'static str> {
        if self.authored.contains(&site) {
            Some("data-exact-key")
        } else if self.guarded_openers.contains(&site) {
            Some("data-exact-keyup")
        } else {
            None
        }
    }
}

pub(crate) fn select(plan: &Plan) -> Selection {
    let all = select_arms(plan, plan.facts.route_arms.clone().unwrap_or_default());
    all.for_script(all.script)
}

// Match the browser's invoker precedence. A bound target can change on a later turn.
fn opens_menu(plan: &Plan, site: usize, menus: &BTreeSet<u32>) -> bool {
    let targets = |prop| {
        props::has_prop(plan, site, prop)
            && props::direct(plan, site, prop)
                .and_then(|name| props::idref::target_site(plan, Some(site), name).ok())
                .is_none_or(|id| menus.contains(&(id as u32)))
    };
    if props::has_prop(plan, site, PropId::Commandfor) {
        let shows = props::binding(plan, site, PropId::Command).is_some_and(|binding| {
            crate::plan::literal_string(plan, binding.expr).is_none_or(|c| {
                c.eq_ignore_ascii_case("show-popover") || c.eq_ignore_ascii_case("toggle-popover")
            })
        });
        if shows && targets(PropId::Commandfor) {
            return true;
        }
        // A mounted command target can disappear while the popover target stays.
        if !plan.facts.mounted_refs {
            return false;
        }
    }
    !props::direct(plan, site, PropId::Popovertargetaction)
        .is_some_and(|a| a.eq_ignore_ascii_case("hide"))
        && targets(PropId::Popovertarget)
}

fn values(plan: &Plan, site: usize, prop: PropId) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    if let Some(binding) = props::binding(plan, site, prop) {
        let mut scope = expr::Scope::at_arm(plan, plan.node(exact_plan::NodesId(site as u32)).arm);
        scope.finite_items = true;
        scope.validate_only = prop != PropId::AccessibilityRole;
        let found = expr::finite(plan, binding.expr, &scope, &mut |value| {
            if let Some(name) = value.as_str() {
                names.insert(name.to_owned());
            }
            Ok(String::new())
        });
        if prop == PropId::Popover && found.is_err() {
            // An open-ended binding can name an automatic popover.
            names.insert("auto".into());
        }
    }
    names
}

#[derive(Clone, Default, Eq, Ord, PartialEq, PartialOrd)]
struct MemberPath {
    returns: Vec<(Option<NodesId>, Option<ArmsId>)>,
    owners: Vec<usize>,
    owned: bool,
    varying: bool,
    in_fieldset: bool,
    inherits: bool,
}

struct Owner {
    site: NodesId,
    changing: bool,
    replaceable: bool,
    in_fieldset: bool,
}

pub(crate) fn select_arms(plan: &Plan, mut arms: BTreeMap<u32, usize>) -> Selection {
    if !crate::plan::has_prop(plan.bindings.iter(), PropId::AccessibilityRole)
        && !crate::plan::has_prop(plan.bindings.iter(), PropId::AccessibilityElementsHidden)
    {
        return Selection::default();
    }
    let mut lists = BTreeMap::new();
    let mut panel_sites = BTreeSet::new();
    let mut mounted_ids = BTreeSet::new();
    let mut members = Vec::new();
    let mut automatic = BTreeSet::new();
    let mut keyup_sites = BTreeSet::new();
    let mut authored = BTreeSet::new();
    for &(id, arm) in expr::constant_guards(plan) {
        arms.entry(id).or_insert(arm);
    }
    let mut guarded = plan.unselected();
    guarded.facts.route_arms = (!arms.is_empty()).then_some(arms);
    let press = crate::press_keys::selected(&guarded);
    for (id, node) in plan.nodes.iter().enumerate() {
        let button = node.node_type == NodeType::Control as u8
            || node.node_type == NodeType::Pressable as u8;
        let focusable = button
            || node.node_type == NodeType::TextInput as u8
            || node.node_type == NodeType::Text as u8 && props::has_prop(plan, id, PropId::Href);
        if (!focusable && !props::has_prop(plan, id, PropId::AccessibilityRole))
            || !crate::regions::included(&guarded, node.parent, node.arm)
        {
            continue;
        }
        let roles = values(&guarded, id, PropId::AccessibilityRole);
        if roles.contains("tabpanel") {
            panel_sites.insert(id);
            // A mounted reference may name a panel in a different conditional arm.
            if plan.facts.mounted_refs {
                mounted_ids.extend(values(&guarded, id, PropId::Id));
            }
        }
        let mut handles_keys = false;
        let mut keyup = false;
        for handler in node.handlers.iter() {
            if let Ok(row) = crate::active::events::admit(plan.handler(handler).event) {
                handles_keys |= matches!(row.dom, "keydown" | "keyup" | "keypress");
                keyup |= row.dom == "keyup";
            }
        }
        if keyup && (button || roles.contains("toolbar")) {
            keyup_sites.insert(id as u32);
        }
        if roles.contains("menu")
            && values(&guarded, id, PropId::Popover)
                .iter()
                .any(|kind| kind.is_empty() || kind.eq_ignore_ascii_case("auto"))
        {
            automatic.insert(id as u32);
        }
        if roles
            .iter()
            .any(|r| r == "toolbar" || ROLE_KEYS.iter().any(|k| k.role == r))
        {
            if handles_keys && !roles.contains("toolbar") {
                authored.insert(id as u32);
            }
            lists.insert(id as u32, roles);
        } else if focusable {
            members.push((id, roles, handles_keys, button));
        }
    }
    let controls_panel = |site| {
        !panel_sites.is_empty()
            && values(&guarded, site, PropId::AccessibilityControls)
                .iter()
                .flat_map(|names| names.split_ascii_whitespace())
                .any(|name| {
                    mounted_ids.contains(name)
                        || props::idref::target_site(plan, Some(site), name)
                            .is_ok_and(|target| panel_sites.contains(&target))
                })
    };
    let fieldsets = guarded.disabled_fieldsets();
    let mut legends = BTreeSet::new();
    for &group in fieldsets {
        let group = NodesId(group);
        if let Some((id, _)) = plan
            .nodes_at(Some(group), plan.node(group).arm)
            .find(|(id, _)| props::direct(plan, *id, PropId::SemanticTag) == Some("legend"))
        {
            legends.insert(NodesId(id as u32));
        }
    }
    let mut callers = BTreeMap::<ArmsId, Vec<_>>::new();
    let mut outlets = BTreeMap::<_, Vec<_>>::new();
    // Follow shared bodies through each use so the caller owns its members' keys.
    if !lists.is_empty() {
        for slot in &plan.component_slots {
            if crate::regions::included(&guarded, slot.parent, slot.arm) {
                outlets
                    .entry(slot.def)
                    .or_default()
                    .push((slot.parent, slot.arm));
            }
        }
        for site in &plan.component_uses {
            let root = plan.component_def(site.def).arm;
            let arm = plan.caller_arm(site);
            if crate::regions::included(&guarded, site.parent, arm) {
                callers.entry(root).or_default().push((site.parent, arm));
            }
        }
    }
    let mut panels = BTreeSet::new();
    let mut roving = BTreeSet::new();
    let mut replacing = BTreeSet::new();
    let mut held = BTreeSet::new();
    let mut guarded_openers = BTreeSet::new();
    let mut fieldset = false;
    // A single fixed menu item has no arrow destination.
    let mut seen_menus = BTreeSet::new();
    let mut paths = Vec::new();
    let mut owners = Vec::new();
    for (id, roles, handles_keys, button) in members {
        let has = |prop| props::binding(plan, id, prop).is_some();
        let indexed = has(PropId::TabIndex);
        let node = plan.node(NodesId(id as u32));
        let opener =
            !automatic.is_empty() && !keyup_sites.is_empty() && opens_menu(plan, id, &automatic);
        if opener && keyup_sites.contains(&(id as u32)) {
            guarded_openers.insert(id as u32);
        }
        let mut seen = BTreeMap::new();
        paths.push((
            node.parent,
            node.arm,
            MemberPath {
                owned: !button,
                ..Default::default()
            },
        ));
        while let Some((at, arm, mut path)) = paths.pop() {
            let parent = crate::mode::dom_parent(plan, at, arm);
            let mut child = None;
            for parent in crate::mode::ancestry(plan, parent) {
                if fieldsets.contains(&parent.0) {
                    path.in_fieldset = true;
                    path.inherits |=
                        !has(PropId::Href) && child.is_none_or(|id| !legends.contains(&id));
                }
                child = Some(parent);
                if opener && keyup_sites.contains(&parent.0) {
                    // A shared button can also appear outside this toolbar.
                    guarded_openers.insert(if arm == node.arm { id as u32 } else { parent.0 });
                }
                // Only the nearest group owns the keys. Every surrounding menu holds focus.
                if let Some(groups) = lists.get(&parent.0) {
                    held.insert(parent.0);
                    if !path.owned {
                        let replaceable = path.varying || arm != plan.node(parent).arm;
                        path.owners.push(owners.len());
                        owners.push(Owner {
                            site: parent,
                            changing: replaceable,
                            replaceable,
                            in_fieldset: false,
                        });
                        path.owned = groups.len() == 1;
                    }
                }
            }
            for &index in &path.owners {
                owners[index].in_fieldset |= path.in_fieldset;
                owners[index].changing |= path.inherits;
            }
            if callers.is_empty() {
                continue;
            }
            let Some((root, _)) = plan.arm_path(arm).last() else {
                continue;
            };
            path.varying |= arm != Some(root);
            // Two paths to the same menu suffice for arrows. Bound repeated calls
            // and outlets without expanding all instances of a shared tree.
            let count = seen.entry((root, path.clone())).or_insert(0);
            if *count == 2 {
                continue;
            }
            *count += 1;
            let next = if let Some(call) = plan.fill_call(root) {
                // Cross the actual outlet, then leave the body through this use only.
                path.returns.push((call.parent, plan.caller_arm(call)));
                outlets.get(&call.def)
            } else if let Some((at, arm)) = path.returns.pop() {
                paths.push((at, arm, path));
                continue;
            } else {
                callers.get(&root)
            };
            for &(at, arm) in next.into_iter().flatten() {
                paths.push((at, arm, path.clone()));
            }
        }
        let changing = indexed || has(PropId::Disabled) || has(PropId::AccessibilityDisabled);
        for owner in owners.drain(..) {
            let parent = owner.site;
            let groups = &lists[&parent.0];
            let changing = changing || owner.changing;
            let tab = groups.contains("tablist") && roles.contains("tab");
            let radio = groups.contains("radiogroup") && roles.contains("radio");
            let menu = groups.contains("menu");
            fieldset |= owner.in_fieldset;
            if handles_keys && (tab || radio || menu) {
                authored.insert(parent.0);
            }
            if tab && owner.replaceable && has(PropId::AccessibilityControls) {
                replacing.insert(parent.0);
            }
            let several = menu && !seen_menus.insert(parent.0);
            if (tab || menu) && changing
                || radio
                || groups.contains("toolbar") && indexed
                || several
            {
                roving.insert(parent.0);
            } else if tab && controls_panel(id) {
                panels.insert(parent.0);
            }
        }
    }
    let mut keys = None;
    let menu = !automatic.is_disjoint(&held);
    for (id, groups) in lists {
        if authored.contains(&id) {
            continue;
        }
        if roving.contains(&id) {
            keys = Some(Keys::Roving);
        } else if panels.contains(&id) && keys != Some(Keys::Roving) {
            keys = Some(Keys::Panels);
        } else if groups.contains("tablist") && keys.is_none() {
            keys = Some(if authored.is_empty() {
                Keys::Tabs
            } else {
                Keys::Guarded
            });
        }
    }
    if automatic
        .intersection(&seen_menus)
        .any(|id| !authored.contains(id))
    {
        keys = Some(Keys::Menus);
    } else {
        guarded_openers.clear();
    }
    let script = (keys.is_some() || menu || press).then_some(Script {
        keys,
        menu,
        fieldset,
        replace: !replacing.is_subset(&authored),
        press,
    });
    Selection {
        script,
        authored,
        guarded_openers,
    }
}

pub(crate) fn emit(
    html: &mut Vec<u8>,
    root: Option<&str>,
    script: Script,
    import_map: Option<&mut std::ops::Range<usize>>,
) {
    use crate::control_emission::optional;

    let inline = |js: String, separate_menu| {
        let mut out = String::with_capacity(js.len() + "<script></script>".len());
        out.push_str("<script>");
        if let Some(id) = root {
            // A script inside a shadow tree has no currentScript.
            let host = crate::resource::quote(id);
            out.push_str(&format!("(()=>{{const h=document.getElementById({host});const r=document.currentScript?h:h?.shadowRoot;"));
            out.push_str(if separate_menu {
                "if(!r||r._exactMenu)return;r._exactMenu=1;"
            } else {
                "if(!r||h.hasAttribute('data-exact-tabs'))return;h.setAttribute('data-exact-tabs','');"
            });
        }
        out.push_str(&js);
        out.push_if(root.is_some(), "})();");
        out.push_str("</script>");
        out
    };
    let keys = install(
        Script {
            menu: false,
            ..script
        },
        root.is_some(),
    );
    let early = optional(script.menu, || {
        let target = if root.is_some() { "r" } else { "document" };
        inline(menu_listener(target), !keys.is_empty())
    });
    let keys = optional(!keys.is_empty(), || inline(keys, false));
    html.reserve_exact(early.len() + keys.len() + crate::output::DOCUMENT_END.len());
    // Listen before the first menu can open. A command can open a submenu
    // without leaving an invoker attribute that tells us the opening order.
    if script.menu {
        const END: &[u8] = b"</head>";
        let at = if root.is_some() {
            0
        } else {
            html.windows(END.len())
                .position(|w| w == END)
                .expect("a published document has a head")
        };
        html.splice(at..at, early.bytes());
        // Transaction maps precede this script in the head. Region maps follow it in the body.
        if let Some(range) = import_map.filter(|range| range.start >= at) {
            range.start += early.len();
            range.end += early.len();
        }
    }
    html.extend_from_slice(keys.as_bytes());
}

// The web projects only focusable button and link members. Plain toolbars
// keep authored keys. An explicit index identifies their roving buttons.
fn rules(panels: bool) -> String {
    let mut rules = serde_json::json!({"toolbar": {"selector": "[tabindex]"}});
    for row in ROLE_KEYS {
        let mut selectors = row.member_tags.join(",");
        if selectors.is_empty() {
            selectors =
                crate::resource::comma(row.member_roles.iter().map(|r| format!("[role={r}]")));
        }
        let axis = match row.axis {
            RoleAxis::Both => "both",
            RoleAxis::Horizontal => "horizontal",
            RoleAxis::Vertical => "vertical",
        };
        rules[row.role] = serde_json::json!({
            "selector": selectors, "direct": !row.descendants, "axis": axis,
            "orient": row.orientation, "press": row.press,
        });
        if let Some(props::Disposition::Attribute(name, ..)) = row.tab_entry.map(props::disposition)
        {
            rules[row.role]["entry"] = name.into();
        }
    }
    // Other groups still bound a panel list's membership, but need no key rules of their own.
    for (role, row) in rules.as_object_mut().unwrap() {
        row.as_object_mut()
            .unwrap()
            .retain(|_, value| (!panels || role == "tablist") && value.as_bool() != Some(false));
    }
    rules.to_string()
}

fn menu_listener(root: &str) -> String {
    // The browser moves focus once the key's dispatch is over, when the event has no phase.
    // Alt+Tab switches windows, where the focus goes nowhere, but reaches buttons in Safari.
    // The lowest menu between the popover that lost focus and the one that gained it closes.
    let mut out = String::from("(root=>{");
    out.extend(include_str!("menu-tab.js").lines().map(str::trim));
    out.push_str(&format!("}})({root});"));
    out
}

fn install(script: Script, fragment: bool) -> String {
    let root = if fragment { "r" } else { "document" };
    let mut out = String::new();
    if script.press {
        out.push_str(&crate::press_keys::install(root));
    }
    if script.menu {
        out.push_str(&menu_listener(root));
    }
    let Some(selected) = script.keys else {
        return out;
    };
    let menus = selected == Keys::Menus;
    let roving = matches!(selected, Keys::Panels | Keys::Roving | Keys::Menus);
    if roving {
        let panels = selected == Keys::Panels;
        out.push_str(&format!(
            "(()=>{{const root={root},rules={};",
            rules(panels)
        ));
        let recovery =
            crate::routes::select_template(include_str!("tab-recovery.js"), "panels", panels);
        let recovery = crate::routes::select_template(&recovery, "menus", menus);
        let recovery = crate::routes::select_template(&recovery, "replace", script.replace);
        let recovery = crate::control_emission::disabled_guard(&recovery, script.fieldset);
        // Measuring a group lays the page out, which the frame on screen has done already: a group waits for the frame
        // after the next one, unless it holds the focus, and a key, which moves the focus by what the groups say,
        // measures the waiting ones first. A group that does not show yet has no stop to keep, so its controls keep
        // their own until it shows, and a stop the script wrote itself says nothing new.
        out.extend(recovery.lines().map(str::trim));
    }
    let mut keys = include_str!("tab-keys.js").to_owned();
    for (part, selected) in [
        ("fragment", fragment),
        ("menus", menus),
        ("guarded", selected != Keys::Tabs),
        ("roving", roving),
    ] {
        keys = crate::routes::select_template(&keys, part, selected);
    }
    out.extend(keys.lines().map(str::trim));
    out.push_if(roving, "})();");
    out
}

pub(crate) fn idempotent_inline_install(script: Script) -> String {
    format!(
        "if(!r._exactTabs){{r._exactTabs=1;{}}}",
        install(script, false)
    )
}

#[cfg(test)]
#[path = "tab_keys_tests.rs"]
mod tests;

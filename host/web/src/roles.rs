//! ARIA roles and the list semantics projected by the web host.

use super::document::{navigable_for, Source};
use super::element::{tab_stop, tag_of};
use exact_kernel::{NodeFacts, PropId, PropValue, SortedMap, ViewId, ARIA_ROLES};
use exact_plan::EventKind;

/// The ARIA role an element has natively (HTML-AAM), which a page must not
/// restate: a button's `button`, a checkbox's `checkbox`, a link's `link`, a
/// single select's `combobox` (a restated one makes an accessibility checker
/// demand `aria-expanded`, which the native control never carries). `attr`
/// reads the element's other attributes. The JS target applies the same rule
/// ahead of time (host/web-js/src/rows.rs) and for bound roles (host/web-js/tree.js).
pub fn implicit_role<'a>(
    element: &str,
    attr: impl Fn(&str) -> Option<&'a str>,
) -> Option<&'static str> {
    match (element, attr("type")) {
        ("button", _) => Some("button"),
        ("input", Some(t)) if t.eq_ignore_ascii_case("checkbox") => Some("checkbox"),
        ("input", Some(t)) if t.eq_ignore_ascii_case("radio") => Some("radio"),
        ("a", _) if attr("href").is_some() => Some("link"),
        ("progress", _) => Some("progressbar"),
        ("select", _) if attr("multiple").is_none() => Some("combobox"),
        _ => None,
    }
}

pub(super) fn implicit_role_from_props(
    element: &str,
    props: &SortedMap<String, String>,
    protocol: Option<&str>,
) -> Option<&'static str> {
    implicit_role(element, |name| match name {
        "href" => props
            .get(name)
            .map(String::as_str)
            .filter(|h| navigable_for(h, protocol)),
        "multiple" => props.get(name).map(String::as_str).filter(|&v| v == "true"),
        _ => props.get(name).map(String::as_str),
    })
}

fn role(node: &NodeFacts<'_>) -> Option<&'static str> {
    let value = node.props.str(PropId::AccessibilityRole)?;
    value
        .split(['\t', '\n', '\x0c', '\r', ' '])
        .find_map(|word| {
            ARIA_ROLES
                .iter()
                .copied()
                .find(|r| r.eq_ignore_ascii_case(word))
        })
}

pub(super) fn list_item_role(owner: &NodeFacts<'_>, row: Option<&NodeFacts<'_>>) -> &'static str {
    list_item_role_for(list_owner_role(owner), row.and_then(role))
}

fn list_owner_role(owner: &NodeFacts<'_>) -> Option<&'static str> {
    match owner.props.str(PropId::AccessibilityRole) {
        Some(_) => role(owner),
        None => Some("list"),
    }
}

fn list_item_role_for(owner: Option<&str>, row: Option<&str>) -> &'static str {
    if matches!(owner, Some("list" | "directory")) && row != Some("listitem") {
        "listitem"
    } else {
        "presentation"
    }
}

fn native_menu_item(node: &NodeFacts<'_>, tag: &str, protocol: Option<&str>) -> bool {
    match tag {
        "button" => true,
        "a" => node
            .props
            .link()
            .is_some_and(|h| navigable_for(h, protocol)),
        _ => false,
    }
}

// A nested layer or item ends the outer menu's ownership, as in lists.js.
pub(super) fn menu_for_children(
    node: &NodeFacts<'_>,
    tag: &str,
    menu: bool,
    protocol: Option<&str>,
) -> bool {
    let written = node.props.str(PropId::AccessibilityRole);
    written == Some("menu")
        || menu
            && !written.is_some_and(|r| r.starts_with("menuitem"))
            && node.props.get(PropId::Popover).is_none()
            && tag != "dialog"
            && !native_menu_item(node, tag, protocol)
}

fn implicit_role_of(
    node: &NodeFacts<'_>,
    tag: &str,
    protocol: Option<&str>,
) -> Option<&'static str> {
    implicit_role(tag, |name| match name {
        "type" => node.props.str(PropId::Type),
        "href" => node.props.link().filter(|h| navigable_for(h, protocol)),
        "multiple" => (node.props.bool(PropId::Multiple) == Some(true)).then_some(""),
        _ => None,
    })
}

/// Whether `node` was lowered from Contract's `link` tag with an authored `role`
/// (`SemanticTag == "link"`), so a `<button>` without `href` keeps `role="button"` (#2782).
pub fn is_authored_link_node(plan: &exact_plan::Plan, node: &exact_plan::NodesRow) -> bool {
    use exact_plan::Opcode;
    use exact_runner::vm::instructions;
    node.bindings.iter().map(|b| plan.binding(b)).any(|b| {
        if b.kind != exact_plan::BindingKind::Prop || b.id != PropId::SemanticTag as u16 {
            return false;
        }
        let (code, _) = plan.read_code(plan.code(b.expr));
        let mut it = instructions(code);
        matches!(
            (it.next(), it.next(), it.next()),
            (Some(Ok(a)), Some(Ok(r)), None)
                if a.op == Opcode::Str
                    && r.op == Opcode::Return
                    && plan.str(exact_plan::StrId(a.args[0] as u32)) == "link"
        )
    })
}

/// Whether `node`'s `link` role comes only from lowering's implied `fixed_props`
/// (no authored `role=` binding). Per LLP 1115.000 D3.5 / #2782, such a link carries
/// no explicit `role="link"` when its `href` is absent, empty, or refused.
pub fn implied_link_role(plan: &exact_plan::Plan, node: &exact_plan::NodesRow) -> bool {
    use exact_plan::Opcode;
    use exact_runner::vm::instructions;
    let mut role_written = false;
    let mut implied_link = false;
    for b in node.bindings.iter().map(|b| plan.binding(b)) {
        if b.kind != exact_plan::BindingKind::Prop || b.id != PropId::AccessibilityRole as u16 {
            continue;
        }
        if b.written {
            role_written = true;
        } else {
            let (code, _) = plan.read_code(plan.code(b.expr));
            let mut it = instructions(code);
            if matches!(
                (it.next(), it.next(), it.next()),
                (Some(Ok(a)), Some(Ok(r)), None)
                    if a.op == Opcode::Str
                        && r.op == Opcode::Return
                        && plan.str(exact_plan::StrId(a.args[0] as u32)) == "link"
            ) {
                implied_link = true;
            }
        }
    }
    implied_link && !role_written
}

/// Remove the implied `"role": "link"` from `props` when `site` is a `link` with no
/// authored `role=`. Returns whether `site` has an implied `link` role.
pub fn strip_implied_link_role(
    plan: &exact_plan::Plan,
    site: Option<exact_plan::NodesId>,
    props: &mut SortedMap<String, String>,
) -> bool {
    let implied = site.is_some_and(|s| implied_link_role(plan, &plan.node(s)));
    if implied && props.get("role").map(String::as_str) == Some("link") {
        props.remove("role");
    }
    implied
}

/// Whether the web makes the element `tag` a `menuitem`: a native item of
/// the menu it is in whose role is its own (lists.js `writeMenuItemRole`).
/// The served page carries it, so a position written on the item means
/// what it says before menu-rows.js loads.
pub(super) fn menu_item(
    node: &NodeFacts<'_>,
    tag: &str,
    in_menu: bool,
    implied_link: bool,
    protocol: Option<&str>,
) -> bool {
    let written = (!implied_link)
        .then(|| node.props.str(PropId::AccessibilityRole))
        .flatten();
    let keeps_button = tag == "button"
        && node.props.str(PropId::SemanticTag) == Some("link")
        && written == Some("button");
    in_menu
        && native_menu_item(node, tag, protocol)
        && (written.is_none()
            || (written == implicit_role_of(node, tag, protocol) && !keeps_button))
}

fn row_focusable(
    node: &NodeFacts<'_>,
    tag: &str,
    first_root: Option<ViewId>,
    handlers: &SortedMap<ViewId, Vec<EventKind>>,
) -> bool {
    if matches!(tag, "input" | "button" | "select" | "textarea") {
        if node.props.bool(PropId::Disabled) == Some(true) {
            return false;
        }
        return tag != "input"
            || !node
                .props
                .str(PropId::Type)
                .is_some_and(|t| t.eq_ignore_ascii_case("hidden"));
    }
    let hears = handlers.get(&node.id).map_or(&[][..], Vec::as_slice);
    matches!(node.props.get(PropId::TabIndex), Some(PropValue::Int(_)))
        || node.props.get(PropId::PanelHref).is_some()
        || tab_stop(tag, first_root == Some(node.id), hears)
}

fn row_role(
    node: &NodeFacts<'_>,
    phrasing: bool,
    menu: bool,
    first_root: Option<ViewId>,
    handlers: &SortedMap<ViewId, Vec<EventKind>>,
    implied_link: bool,
    protocol: Option<&str>,
) -> Option<&'static str> {
    let tag = tag_of(node, phrasing);
    if menu_item(node, tag, menu, implied_link, protocol) {
        return Some("menuitem");
    }
    let implicit =
        implicit_role_of(node, tag, protocol).or_else(|| (tag == "article").then_some("article"));
    let authored = (!implied_link).then(|| role(node)).flatten();
    match authored {
        // WAI-ARIA 1.2 §5.2.8.1: a focusable element ignores `none`/`presentation` and keeps its native role.
        Some("none" | "presentation") => {
            if implicit.is_some() && row_focusable(node, tag, first_root, handlers) {
                implicit
            } else {
                Some("none")
            }
        }
        Some(authored) => Some(authored),
        None => implicit,
    }
}

fn named_swipe_content<'a>(
    src: &'a impl Source,
    parent: ViewId,
    name: &str,
    remaining_depth: u32,
    menu: bool,
    phrasing: bool,
    protocol: Option<&str>,
) -> Option<(NodeFacts<'a>, bool, bool)> {
    if remaining_depth == 0 {
        return None;
    }
    src.children(parent).iter().find_map(|&id| {
        let child = src.facts(id)?;
        if child.props.str(PropId::ListItemKey).is_some() {
            // A nested virtual row owns its own position.
            return None;
        }
        if child.props.str(PropId::Id) == Some(name) {
            return Some((child, menu, phrasing));
        }
        let tag = tag_of(&child, phrasing);
        let menu = menu_for_children(&child, tag, menu, protocol);
        named_swipe_content(
            src,
            id,
            name,
            remaining_depth - 1,
            menu,
            phrasing || super::element::phrasing_only(tag),
            protocol,
        )
    })
}

fn role_bearer(
    wrapper: ViewId,
    owner_role: Option<&str>,
    wrapper_role: &str,
    row: Option<(ViewId, Option<&str>)>,
    swipe: Option<(ViewId, Option<&str>)>,
) -> Option<ViewId> {
    if wrapper_role == "listitem" {
        return Some(wrapper);
    }
    let roles = exact_kernel::props::list_item_roles(owner_role?);
    [row, swipe]
        .into_iter()
        .flatten()
        .find_map(|(id, r)| r.is_some_and(|r| roles.contains(&r)).then_some(id))
}

const POSITION_ATTRS: [&str; 2] = ["aria-posinset", "aria-setsize"];
type Attr = (String, Option<String>);

/// A virtualized row's position, for the element that bears it.
#[derive(Clone, Copy)]
pub(super) struct RowProjection {
    bearer: ViewId,
    position: i64,
    count: i64,
}

impl RowProjection {
    /// Writes the position on `id` when it bears it; the projection is still
    /// owed to a descendant otherwise.
    pub(super) fn apply(self, id: ViewId, attrs: &mut Vec<Attr>) -> Option<Self> {
        if self.bearer != id {
            return Some(self);
        }
        attrs.retain(|(name, _)| !POSITION_ATTRS.contains(&name.as_str()));
        for (name, value) in POSITION_ATTRS.into_iter().zip([self.position, self.count]) {
            attrs.push((name.into(), Some(value.to_string())));
        }
        attrs.push(("data-exact-list-position".into(), None));
        None
    }
}

/// Keep the runner's props for the live batch and project the position onto the HTML role bearer.
pub(super) fn virtual_row(
    src: &impl Source,
    wrapper: &NodeFacts<'_>,
    owner: &NodeFacts<'_>,
    in_menu: bool,
    phrasing: bool,
    focus: (&SortedMap<ViewId, Vec<EventKind>>, Option<ViewId>),
    implied: &dyn Fn(ViewId) -> bool,
    protocol: Option<&str>,
    attrs: &mut Vec<Attr>,
) -> Option<RowProjection> {
    let (handlers, first_root) = focus;
    let owner_role = list_owner_role(owner);
    let row = src
        .children(wrapper.id)
        .first()
        .and_then(|&id| src.facts(id));
    let wrapper_role = list_item_role_for(owner_role, row.as_ref().and_then(role));
    attrs.retain_mut(|(name, value)| {
        if name == "role" {
            *value = Some(wrapper_role.into());
        }
        !POSITION_ATTRS.contains(&name.as_str())
    });
    let row_info = row.as_ref().map(|r| {
        (
            r.id,
            row_role(
                r,
                phrasing,
                in_menu,
                first_root,
                handlers,
                implied(r.id),
                protocol,
            ),
        )
    });
    let swipe_info = row.as_ref().and_then(|r| {
        let name = r
            .props
            .str(PropId::SwipeContent)
            .filter(|s| !s.is_empty())?;
        let row_tag = tag_of(r, phrasing);
        let (content, content_menu, content_phrasing) = named_swipe_content(
            src,
            r.id,
            name,
            exact_kernel::MAX_DEPTH,
            menu_for_children(r, row_tag, in_menu, protocol),
            phrasing || super::element::phrasing_only(row_tag),
            protocol,
        )?;
        Some((
            content.id,
            row_role(
                &content,
                content_phrasing,
                content_menu,
                first_root,
                handlers,
                implied(content.id),
                protocol,
            ),
        ))
    });
    match (
        wrapper.props.get(PropId::AccessibilityPosInSet),
        wrapper.props.get(PropId::AccessibilitySetSize),
    ) {
        (Some(PropValue::Int(position)), Some(PropValue::Int(count))) => {
            debug_assert!((1..=*count).contains(position));
            role_bearer(wrapper.id, owner_role, wrapper_role, row_info, swipe_info).map(|bearer| {
                RowProjection {
                    bearer,
                    position: *position,
                    count: *count,
                }
            })
        }
        _ => None,
    }
}

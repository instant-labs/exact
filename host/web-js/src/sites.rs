//! The plan's child sites, in the order the runner mounts them.
use exact_kernel::{NodeType, PropId};
use exact_plan::{BindingKind, EventKind, NodesId, Plan, RegionKind, RenderPolicy};
use exact_web::host::template::Parts;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug)]
pub enum Site {
    Node(u32),
    Region(u32),
}

/// The plan's child sites, grouped as the runner groups them.
pub struct Sites {
    pub root: u32,
    by_node: Vec<Vec<Site>>,
    by_arm: Vec<Vec<Site>>,
}

impl Sites {
    pub fn new(plan: &Plan) -> Result<Sites, String> {
        let mut by_node: Vec<Vec<(u32, u8, u32, Site)>> = vec![Vec::new(); plan.nodes.len()];
        let mut by_arm: Vec<Vec<(u32, u8, u32, Site)>> = vec![Vec::new(); plan.arms.len()];
        let mut root = None;
        for (i, n) in plan.nodes.iter().enumerate() {
            let e = (n.order, 0, i as u32, Site::Node(i as u32));
            // A site's group is (parent, arm): an arm's roots have no parent;
            // a deeper site names its parent node and its enclosing arm.
            match (n.parent, n.arm) {
                (Some(p), _) => by_node[p.0 as usize].push(e),
                (None, Some(a)) => by_arm[a.0 as usize].push(e),
                (None, None) => {
                    if root.replace(i as u32).is_some() {
                        return Err("more than one root".into());
                    }
                }
            }
        }
        for (i, r) in plan.regions.iter().enumerate() {
            let e = (r.order, 1, i as u32, Site::Region(i as u32));
            match (r.parent, r.arm) {
                (Some(p), _) => by_node[p.0 as usize].push(e),
                (None, Some(a)) => by_arm[a.0 as usize].push(e),
                (None, None) => return Err("a region at the root".into()),
            }
        }
        let sort = |v: Vec<Vec<(u32, u8, u32, Site)>>| {
            v.into_iter()
                .map(|mut l| {
                    l.sort_by_key(|e| (e.0, e.1, e.2));
                    l.into_iter().map(|e| e.3).collect()
                })
                .collect()
        };
        Ok(Sites {
            root: root.ok_or("no root")?,
            by_node: sort(by_node),
            by_arm: sort(by_arm),
        })
    }
    pub fn of_node(&self, n: u32) -> &[Site] {
        &self.by_node[n as usize]
    }
    pub fn of_arm(&self, a: u32) -> &[Site] {
        &self.by_arm[a as usize]
    }
}

#[derive(Clone, Default)]
pub(super) struct MountShape {
    pub repeated: bool,
    pub slot: Option<std::ops::Range<usize>>,
}

/// Count references to a subtree across distinct parent shapes. Two copies of
/// one component need a mount for its root. A child used only there is
/// already shared by that mount. The emitter checks the generated bodies
/// before sharing them, including bindings and closed-over variables.
pub(super) fn repeated_nodes(plan: &Plan, sites: &Sites) -> Vec<MountShape> {
    #[derive(Hash, Eq, PartialEq)]
    enum Kind {
        Node(u8, Vec<(BindingKind, u16)>, Vec<EventKind>),
        Region(RegionKind, Vec<usize>),
    }
    #[derive(Default)]
    struct Shapes {
        index: HashMap<(Kind, Vec<usize>), usize>,
        uses: Vec<usize>,
        nodes: Vec<(u32, usize)>,
    }
    impl Shapes {
        fn visit(&mut self, plan: &Plan, sites: &Sites, site: Site) -> usize {
            let mut children = Vec::new();
            let kind = match site {
                Site::Node(i) => {
                    let n = plan.node(exact_plan::NodesId(i));
                    for &child in sites.of_node(i) {
                        children.push(self.visit(plan, sites, child));
                    }
                    Kind::Node(
                        n.node_type,
                        n.bindings
                            .iter()
                            .map(|b| {
                                let b = plan.binding(b);
                                (b.kind, b.id)
                            })
                            .collect(),
                        n.handlers.iter().map(|h| plan.handler(h).event).collect(),
                    )
                }
                Site::Region(i) => {
                    let r = plan.region(exact_plan::RegionsId(i));
                    let mut ends = Vec::new();
                    for arm in r.arms.iter() {
                        for &child in sites.of_arm(arm.0) {
                            children.push(self.visit(plan, sites, child));
                        }
                        ends.push(children.len());
                    }
                    Kind::Region(r.kind, ends)
                }
            };
            let n = self.index.len();
            let id = *self
                .index
                .entry((kind, children))
                .or_insert_with_key(|(_, children)| {
                    for &child in children {
                        self.uses[child] += 1;
                    }
                    self.uses.push(0);
                    n
                });
            if let Site::Node(i) = site {
                self.nodes.push((i, id));
            }
            id
        }
    }
    let mut shapes = Shapes::default();
    shapes.visit(plan, sites, Site::Node(sites.root));
    // Where the same node surrounds different children, retain its common
    // leading and trailing subtrees. Each caller mounts the children between them.
    let mut variants: HashMap<&Kind, Vec<(usize, &[usize])>> = HashMap::new();
    for ((kind, children), &shape) in &shapes.index {
        if matches!(kind, Kind::Node(..)) {
            variants.entry(kind).or_default().push((shape, children));
        }
    }
    let mut slots = vec![None; shapes.uses.len()];
    for group in variants.values().filter(|group| group.len() > 1) {
        // Two cards can share their header and footer even when another
        // container of the same type has different children at both ends.
        if !share_edges(group, &mut slots) {
            let mut frames = HashMap::<_, Vec<_>>::new();
            for &(shape, children) in group {
                if let (Some(first), Some(last)) = (children.first(), children.last()) {
                    frames
                        .entry((first, last))
                        .or_default()
                        .push((shape, children));
                }
            }
            for frame in frames.values().filter(|f| f.len() > 1) {
                share_edges(frame, &mut slots);
            }
        }
    }
    let mut repeated = vec![MountShape::default(); plan.nodes.len()];
    for (node, shape) in shapes.nodes {
        repeated[node as usize] = MountShape {
            repeated: shapes.uses[shape] > 1,
            slot: slots[shape].clone(),
        };
    }
    repeated
}

/// Set the slot between the common children. Return whether any child stays in the frame.
fn share_edges(group: &[(usize, &[usize])], slots: &mut [Option<std::ops::Range<usize>>]) -> bool {
    let first = group[0].1;
    let mut prefix = first.len();
    let mut suffix = first.len();
    let mut shortest = first.len();
    for &(_, children) in &group[1..] {
        shortest = shortest.min(children.len());
        prefix = first[..prefix]
            .iter()
            .zip(children)
            .take_while(|(a, b)| a == b)
            .count();
        suffix = first
            .iter()
            .rev()
            .take(suffix)
            .zip(children.iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
    }
    suffix = suffix.min(shortest - prefix);
    for &(shape, children) in group {
        slots[shape] = Some(prefix..children.len() - suffix);
    }
    prefix + suffix > 0
}

/// Mark each arm a resource or task owner crosses when it mounts. A site
/// with a parent mounts under that node, even in a hand-built plan.
pub(super) fn instance_paths(plan: &Plan) -> Vec<bool> {
    let mut paths = vec![false; plan.arms.len()];
    let mut nodes = std::collections::HashSet::new();
    let owners = plan
        .resources
        .iter()
        .filter_map(|r| r.owner)
        .chain(plan.timers.iter().filter_map(|t| t.owner));
    for owner in owners {
        let mut arm = Some(owner);
        while let Some(id) = arm {
            if std::mem::replace(&mut paths[id.0 as usize], true) {
                break;
            }
            let region = plan.region(plan.arm(id).region);
            let mut parent = region.parent;
            arm = region.arm;
            while let Some(id) = parent {
                if !nodes.insert(id) {
                    arm = None;
                    break;
                }
                let node = plan.node(id);
                (parent, arm) = (node.parent, node.arm);
            }
        }
    }
    paths
}

fn ineligible_slice_tag(tag: &str) -> bool {
    matches!(
        tag,
        "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "td"
            | "th"
            | "caption"
            | "colgroup"
            | "col"
            | "option"
            | "optgroup"
    )
}

fn ineligible_slice_parent_tag(tag: &str) -> bool {
    matches!(
        tag,
        "table" | "thead" | "tbody" | "tfoot" | "tr" | "select" | "optgroup" | "colgroup"
    )
}

/// Mark single-element subtrees that may yield between adoption slices (`sl` in
/// `mount.js`, LLP 1048.001 D5). Only plans with rendered routes and without
/// `portal` emit `sl`; small containers stay unwrapped.
pub(super) fn sliceable_nodes(
    plan: &Plan,
    sites: &Sites,
    parts: &[Option<Parts>],
    panels: &[NodesId],
    routes: &[NodesId],
    portals: bool,
    status_owner: impl Fn(u32) -> bool,
) -> Vec<bool> {
    let mut slice = vec![false; plan.nodes.len()];
    let rendered = plan
        .routes
        .iter()
        .any(|r| r.notfound || r.render != RenderPolicy::Client);
    if !rendered || portals {
        return slice;
    }

    fn site_weight(plan: &Plan, sites: &Sites, site: Site, memo: &mut [u32]) -> u32 {
        match site {
            Site::Node(n) => {
                let cached = memo[n as usize];
                if cached != 0 {
                    return cached;
                }
                let mut w: u32 = 1;
                for &child in sites.of_node(n) {
                    w = w.saturating_add(site_weight(plan, sites, child, memo));
                }
                memo[n as usize] = w;
                w
            }
            Site::Region(r) => {
                let row = plan.region(exact_plan::RegionsId(r));
                let mut best = 0u32;
                for arm in row.arms.iter() {
                    let mut sum = 0u32;
                    for &child in sites.of_arm(arm.0) {
                        sum = sum.saturating_add(site_weight(plan, sites, child, memo));
                    }
                    best = best.max(sum);
                }
                1 + best
            }
        }
    }

    let mut weights = vec![0u32; plan.nodes.len()];
    site_weight(plan, sites, Site::Node(sites.root), &mut weights);

    let is_markdown = |n: u32| -> bool {
        let row = plan.node(NodesId(n));
        row.node_type == NodeType::Text as u8
            && row.bindings.iter().any(|b| {
                let b = plan.binding(b);
                b.kind == BindingKind::Prop
                    && b.id == PropId::Markup as u16
                    && matches!(
                        crate::style::literal(plan, plan.code(b.expr)),
                        Some(v) if v.as_str() == Some("markdown")
                    )
            })
    };

    let parent_ok = |parent: Option<NodesId>| -> bool {
        let Some(p) = parent else { return true };
        if is_markdown(p.0) {
            return false;
        }
        parts
            .get(p.0 as usize)
            .and_then(|o| o.as_ref())
            .is_none_or(|part| !ineligible_slice_parent_tag(&part.tag))
    };

    let node_ok = |n: u32| -> bool {
        if n == sites.root || status_owner(n) {
            return false;
        }
        if panels.binary_search(&NodesId(n)).is_ok() || routes.binary_search(&NodesId(n)).is_ok() {
            return false;
        }
        let Some(part) = parts.get(n as usize).and_then(|o| o.as_ref()) else {
            return false;
        };
        let Some(nt) = NodeType::from_wire(plan.node(NodesId(n)).node_type) else {
            return false;
        };
        if nt == NodeType::Head || format!("{nt:?}").starts_with("Svg") {
            return false;
        }
        !ineligible_slice_tag(&part.tag)
    };

    let mut mark_list = |list: &[Site], parent: Option<NodesId>| {
        if list.len() < 2 || !parent_ok(parent) {
            return;
        }
        let total: u32 = list
            .iter()
            .map(|&s| site_weight(plan, sites, s, &mut weights))
            .fold(0u32, u32::saturating_add);
        if total < 32 {
            return;
        }
        let min_child = if list.len() >= 16 { 2 } else { 6 };
        for &s in list {
            if let Site::Node(n) = s {
                if weights[n as usize] >= min_child && node_ok(n) {
                    slice[n as usize] = true;
                }
            }
        }
    };

    for n in 0..plan.nodes.len() as u32 {
        mark_list(sites.of_node(n), Some(NodesId(n)));
    }
    for a in 0..plan.arms.len() as u32 {
        let region = plan.region(plan.arm(exact_plan::ArmsId(a)).region);
        mark_list(sites.of_arm(a), region.parent);
    }
    slice
}

/// The deferred nodes (`defer`), and the nodes that are or hold one. A node that holds one takes no
/// repeated mount, and a deferred node keeps its own element name (`e<node>`) in a shared mount
/// function, so each deferred body is written once under its own plan node.
pub(super) struct DeferredNodes {
    pub nodes: Vec<bool>,
    pub holders: Vec<bool>,
}

pub(super) fn deferred_nodes(plan: &Plan, sites: &Sites) -> DeferredNodes {
    fn visit(plan: &Plan, sites: &Sites, site: Site, out: &mut DeferredNodes) -> bool {
        let children = match site {
            Site::Node(i) => {
                let deferred = plan
                    .node(exact_plan::NodesId(i))
                    .bindings
                    .iter()
                    .map(|b| plan.binding(b))
                    .any(|b| b.kind == BindingKind::Prop && b.id == PropId::Defer as u16);
                out.nodes[i as usize] = deferred;
                let mut holds = deferred;
                for &child in sites.of_node(i) {
                    holds |= visit(plan, sites, child, out);
                }
                out.holders[i as usize] = holds;
                return holds;
            }
            Site::Region(r) => plan
                .region(exact_plan::RegionsId(r))
                .arms
                .iter()
                .flat_map(|arm| sites.of_arm(arm.0)),
        };
        let mut holds = false;
        for &child in children {
            holds |= visit(plan, sites, child, out);
        }
        holds
    }
    let mut out = DeferredNodes {
        nodes: vec![false; plan.nodes.len()],
        holders: vec![false; plan.nodes.len()],
    };
    visit(plan, sites, Site::Node(sites.root), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use crate::emit::emit;

    fn plan(src: &str) -> exact_plan::Plan {
        contract::compile(src).expect("compile")
    }

    #[test]
    fn emits_sl_only_for_heavy_rendered_subtrees() {
        let panels = "          Panel(label=tab)\n".repeat(20);
        let rendered = format!(
            "routes nav\n  home \"/\" render=build\n\ncomponent App\n  state tab = \"home\"\n  view\n    column\n      if tab == \"home\"\n        column\n{panels}\ncomponent Panel\n  props\n    label: string\n  view\n    column\n      text label\n      text \"B\"\n      text \"C\"\n      text \"D\"\n      text \"E\"\n"
        );
        let out = emit(&plan(&rendered), false, false).expect("emit rendered");
        assert!(
            out.js.contains("sl("),
            "rendered heavy grid should emit sl()"
        );

        let static_panels = "          StaticPanel()\n".repeat(20);
        let static_rendered = format!(
            "routes nav\n  home \"/\" render=build\n\ncomponent App\n  state tab = \"home\"\n  view\n    column\n      if tab == \"home\"\n        column\n{static_panels}\ncomponent StaticPanel\n  view\n    column\n      text \"A\"\n      text \"B\"\n      text \"C\"\n      text \"D\"\n      text \"E\"\n"
        );
        let static_out = emit(&plan(&static_rendered), false, false).expect("emit static rendered");
        assert!(
            static_out.js.contains("st(") && !static_out.js.contains("sl("),
            "purely static heavy grid should collapse into O(1) st() without sl()"
        );

        let client_only = rendered.replace("render=build", "render=client");
        let out = emit(&plan(&client_only), false, false).expect("emit client");
        assert!(
            !out.js.contains("sl("),
            "client-only route must not emit sl()"
        );

        let small = "routes nav\n  home \"/\" render=build\n\ncomponent App\n  view\n    column\n      text \"Hi\"\n      text \"There\"\n";
        let out = emit(&plan(small), false, false).expect("emit small");
        assert!(
            !out.js.contains("sl("),
            "small rendered page must not emit sl()"
        );

        let small_notfound = "routes nav\n  home \"/\"\n  notfound\n\ncomponent App\n  view\n    column\n      if top(nav).name == \"notfound\"\n        column\n          header padding=16 gap=8 background-color=\"#fff\"\n            text \"Not Found\" font-size=24 font-weight=700\n          column padding=16 gap=12\n            text \"Missing\" font-size=16 color=\"#333\"\n            text \"There is no page here\" font-size=14\n            link href=\"/\" padding=8\n              text \"Go Home\"\n      else\n        text \"Home\"\n";
        let out = emit(&plan(small_notfound), false, false).expect("emit small notfound");
        assert!(
            !out.js.contains("sl("),
            "small notfound page with static styles must not emit sl()"
        );

        let table_rows = "          tr\n            td\n              text \"A\"\n            td\n              text \"B\"\n            td\n              text \"C\"\n            td\n              text \"D\"\n            td\n              text \"E\"\n".repeat(12);
        let table = format!(
            "routes nav\n  home \"/\" render=build\n\ncomponent App\n  view\n    table\n      tbody\n{table_rows}"
        );
        let out = emit(&plan(&table), false, false).expect("emit table");
        assert!(
            !out.js.contains("sl("),
            "table-internal rows must not be wrapped in sl()"
        );
    }
}

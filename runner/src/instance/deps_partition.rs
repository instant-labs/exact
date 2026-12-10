//! Transitive root-input read masks and bottom-up static/dynamic node
//! partitioning over [`Deps`].

use super::{out_of, Bits, Deps, Input, Reads};
use exact_plan::Plan;

/// Transitive closure of a [`Reads`] set down to root mutable inputs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransitiveReads {
    /// Dense root input bits: `0..S_root` root slots, `S_root..S_root+R_root` root resources,
    /// `S_root+R_root..S_root+R_root+M_root` root mutations.
    pub bits: Bits,
    /// Whether the evaluation clock (`performance.now()`) is transitively read.
    pub clock: bool,
    /// Whether an unrepresentable, frame-escaping, or enclosing-owned read prevents partitioning.
    pub opaque: bool,
}

/// Node partition flag: node or descendant reads a non-constant input or contains a region.
pub const PART_READS_DYNAMIC: u8 = 1;
/// Node partition flag: node or descendant attaches one or more event handlers.
pub const PART_HAS_HANDLERS: u8 = 2;
/// Node partition flag: node or descendant uses a runtime hook (host element, portal, scroll, focus, etc.).
pub const PART_HAS_RUNTIME_HOOK: u8 = 4;
/// Node partition flag: entire subtree has no dynamic reads, no handlers, no runtime hooks, and no regions.
pub const PART_STATIC_SUBTREE: u8 = 8;

/// Bottom-up partition of `plan.nodes` classifying dynamic reads, handlers, runtime hooks,
/// and purely static subtrees.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodePartition {
    /// Per-node bitmask of `PART_*` flags, indexed by `NodesId::0`.
    pub flags: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitScope {
    Arm(exact_plan::ArmsId),
    Node(exact_plan::NodesId),
}

impl Deps {
    /// Fixed-point closure of `reads` over derives and resources down to dense root input bits
    /// (`0..S_root` root slots, `S_root..S_root+R_root` root resources,
    /// `S_root+R_root..S_root+R_root+M_root` root mutations, plus `clock` and `opaque`).
    #[cfg(test)]
    pub fn transitive_inputs(&self, reads: &Reads) -> TransitiveReads {
        self.transitive_inputs_with(reads, None)
    }

    fn transitive_inputs_with(
        &self,
        reads: &Reads,
        within: Option<(&Plan, UnitScope)>,
    ) -> TransitiveReads {
        let Some(layout) = self.layout else {
            return TransitiveReads {
                bits: Bits::default(),
                clock: false,
                opaque: reads.opaque,
            };
        };
        let mut out = TransitiveReads::default();
        let mut work: Vec<&Reads> = vec![reads];
        let mut seen_derives = vec![false; layout.derives];
        let mut seen_resources = vec![false; layout.resources];
        while let Some(r) = work.pop() {
            if r.opaque || r.frames != 0 {
                out.opaque = true;
                return out;
            }
            if within.is_none() && (r.row_slots || r.owned_reads) {
                out.opaque = true;
                return out;
            }
            for input in self.inputs(r) {
                match input {
                    Input::Slot(i) => {
                        if let Some(bit) = self.slot_root_bit.get(i).copied().flatten() {
                            out.bits.set(bit);
                            if let Some((fmt, loc)) = self.format_locale_pair {
                                if i == fmt {
                                    if let Some(loc_bit) =
                                        self.slot_root_bit.get(loc).copied().flatten()
                                    {
                                        out.bits.set(loc_bit);
                                    }
                                }
                            }
                        } else if let Some((plan, scope)) = within {
                            let inside =
                                plan.slots
                                    .get(i)
                                    .and_then(|s| s.owner)
                                    .is_some_and(|owner| {
                                        arm_depth_within(plan, owner, scope).is_some()
                                    });
                            if !inside {
                                out.opaque = true;
                                return out;
                            }
                        } else {
                            out.opaque = true;
                            return out;
                        }
                    }
                    Input::Derive(d) => {
                        if d < seen_derives.len() {
                            if !seen_derives[d] {
                                seen_derives[d] = true;
                                if let Some(body) = self.derives.get(d) {
                                    work.push(body);
                                }
                            }
                        } else {
                            out.opaque = true;
                            return out;
                        }
                    }
                    Input::Resource(ri)
                    | Input::PendingResource(ri)
                    | Input::CurrentResource(ri)
                    | Input::FailedResource(ri) => {
                        if let Some(bit) = self.resource_root_bit.get(ri).copied().flatten() {
                            out.bits.set(bit);
                            if ri < seen_resources.len() && !seen_resources[ri] {
                                seen_resources[ri] = true;
                                if let Some(args) = self.resource_args.get(ri) {
                                    work.push(args);
                                }
                                if let Some(each) = self.resource_each.get(ri) {
                                    work.push(each);
                                }
                                if let Some(gate) = self.resource_gate.get(ri) {
                                    work.push(gate);
                                }
                            }
                        } else if let Some((plan, scope)) = within {
                            let inside = plan
                                .resources
                                .get(ri)
                                .and_then(|res| res.owner)
                                .is_some_and(|owner| {
                                    arm_depth_within(plan, owner, scope).is_some()
                                });
                            if !inside {
                                out.opaque = true;
                                return out;
                            }
                        } else {
                            out.opaque = true;
                            return out;
                        }
                    }
                    Input::PendingMutation(mi) => {
                        if let Some(bit) = self.mutation_root_bit.get(mi).copied().flatten() {
                            out.bits.set(bit);
                        } else if let Some((plan, scope)) = within {
                            let inside =
                                plan.mutations
                                    .get(mi)
                                    .and_then(|m| m.owner)
                                    .is_some_and(|owner| {
                                        arm_depth_within(plan, owner, scope).is_some()
                                    });
                            if !inside {
                                out.opaque = true;
                                return out;
                            }
                        } else {
                            out.opaque = true;
                            return out;
                        }
                    }
                    Input::Clock => {
                        out.clock = true;
                    }
                }
            }
        }
        out
    }

    fn resolve_frames(
        &self,
        plan: &Plan,
        base: &Reads,
        start_arm: Option<exact_plan::ArmsId>,
    ) -> Reads {
        let mut out = base.clone();
        let mut cur_arm = start_arm;
        while out.frames != 0 {
            let Some(arm) = cur_arm else {
                out.opaque = true;
                break;
            };
            let region_id = plan.arms[arm.0 as usize].region;
            let region = plan.region(region_id);
            let reads_here = out.frames & 1 != 0;
            out.frames = out_of(out.frames, 1);
            out.positions = out_of(out.positions, 1);
            cur_arm = region.arm;
            if reads_here {
                out.merge(&self.subjects[region_id.0 as usize]);
                if region.kind == exact_plan::RegionKind::Each {
                    out.union(&self.keys[region_id.0 as usize], 1);
                }
            }
        }
        out
    }

    fn unit_transitive_inputs(
        &self,
        plan: &Plan,
        base: &Reads,
        start_arm: Option<exact_plan::ArmsId>,
        scope: UnitScope,
    ) -> TransitiveReads {
        let mut combined = base.clone();
        for (si, slot) in plan.slots.iter().enumerate() {
            if let Some(owner) = slot.owner {
                if let Some(depth) = arm_depth_within(plan, owner, scope) {
                    combined.union(&self.slot_inits[si], depth);
                }
            }
        }
        for (ri, res) in plan.resources.iter().enumerate() {
            if let Some(owner) = res.owner {
                if let Some(depth) = arm_depth_within(plan, owner, scope) {
                    combined.union(&self.resource_args[ri], depth);
                    combined.union(&self.resource_each[ri], depth);
                    combined.union(&self.resource_gate[ri], depth);
                }
            }
        }
        let resolved = self.resolve_frames(plan, &combined, start_arm);
        self.transitive_inputs_with(&resolved, Some((plan, scope)))
    }

    pub(crate) fn arm_transitive_inputs(
        &self,
        plan: &Plan,
        arm: exact_plan::ArmsId,
    ) -> TransitiveReads {
        let Some(base) = self
            .arms
            .at
            .get(arm.0 as usize)
            .map(|&i| &self.arms.reads[i as usize])
        else {
            return TransitiveReads {
                bits: Bits::default(),
                clock: false,
                opaque: true,
            };
        };
        self.unit_transitive_inputs(plan, base, Some(arm), UnitScope::Arm(arm))
    }

    pub(crate) fn node_transitive_inputs(
        &self,
        plan: &Plan,
        node: exact_plan::NodesId,
    ) -> TransitiveReads {
        let Some(base) = self
            .nodes
            .at
            .get(node.0 as usize)
            .map(|&i| &self.nodes.reads[i as usize])
        else {
            return TransitiveReads {
                bits: Bits::default(),
                clock: false,
                opaque: true,
            };
        };
        let start_arm = plan.node(node).arm;
        self.unit_transitive_inputs(plan, base, start_arm, UnitScope::Node(node))
    }

    /// Compute the bottom-up [`NodePartition`] over `plan.nodes`.
    pub fn node_partition(
        &self,
        plan: &Plan,
        children: &crate::instance::SiteIndex,
    ) -> NodePartition {
        let mut node_flags = vec![0u8; plan.nodes.len()];
        if self.layout.is_none() {
            return NodePartition { flags: node_flags };
        }
        let mut region_flags = vec![0u8; plan.regions.len()];
        let mut node_extra_bindings: Vec<Vec<usize>> = vec![Vec::new(); plan.nodes.len()];
        for look in &plan.looks {
            for b in look.bindings.iter() {
                node_extra_bindings[look.node.0 as usize].push(b.0 as usize);
            }
        }
        for media in &plan.media {
            for b in media.bindings.iter() {
                node_extra_bindings[media.node.0 as usize].push(b.0 as usize);
            }
        }
        const PROPAGATE: u8 = PART_READS_DYNAMIC | PART_HAS_HANDLERS | PART_HAS_RUNTIME_HOOK;
        let mut stack: Vec<(crate::instance::Site, bool)> = children
            .children(None, None)
            .iter()
            .map(|(_, s)| (*s, false))
            .collect();
        while let Some((site, done)) = stack.pop() {
            if !done {
                stack.push((site, true));
                match site {
                    crate::instance::Site::Node(n) => {
                        for &(_, kid) in children.children(Some(n), plan.node(n).arm) {
                            stack.push((kid, false));
                        }
                    }
                    crate::instance::Site::Region(r) => {
                        for arm in plan.region(r).arms.iter() {
                            for &(_, kid) in children.children(None, Some(arm)) {
                                stack.push((kid, false));
                            }
                        }
                    }
                }
                continue;
            }
            match site {
                crate::instance::Site::Node(n) => {
                    let node = plan.node(n);
                    let mut flags = 0u8;
                    let reads_dynamic = node
                        .bindings
                        .iter()
                        .any(|b| !self.bindings[b.0 as usize].is_constant())
                        || node_extra_bindings[n.0 as usize]
                            .iter()
                            .any(|&b| !self.bindings[b].is_constant())
                        || node.surface.is_some_and(|s| {
                            plan.surface(s)
                                .args
                                .iter()
                                .any(|a| !self.surface_args[a.0 as usize].is_constant())
                        });
                    if reads_dynamic {
                        flags |= PART_READS_DYNAMIC;
                    }
                    if node.handlers.len > 0 {
                        flags |= PART_HAS_HANDLERS;
                    }
                    if node_has_runtime_hook(plan, n) {
                        flags |= PART_HAS_RUNTIME_HOOK;
                    }
                    for &(_, kid) in children.children(Some(n), node.arm) {
                        match kid {
                            crate::instance::Site::Node(cn) => {
                                flags |= node_flags[cn.0 as usize] & PROPAGATE;
                            }
                            crate::instance::Site::Region(cr) => {
                                flags |=
                                    PART_READS_DYNAMIC | (region_flags[cr.0 as usize] & PROPAGATE);
                            }
                        }
                    }
                    if (flags & PROPAGATE) == 0 {
                        flags |= PART_STATIC_SUBTREE;
                    }
                    node_flags[n.0 as usize] = flags;
                }
                crate::instance::Site::Region(r) => {
                    let mut flags = PART_READS_DYNAMIC;
                    for arm in plan.region(r).arms.iter() {
                        for &(_, kid) in children.children(None, Some(arm)) {
                            match kid {
                                crate::instance::Site::Node(cn) => {
                                    flags |= node_flags[cn.0 as usize] & PROPAGATE;
                                }
                                crate::instance::Site::Region(cr) => {
                                    flags |= region_flags[cr.0 as usize] & PROPAGATE;
                                }
                            }
                        }
                    }
                    region_flags[r.0 as usize] = flags;
                }
            }
        }
        NodePartition { flags: node_flags }
    }
}

fn arm_depth_within(plan: &Plan, mut arm: exact_plan::ArmsId, scope: UnitScope) -> Option<u32> {
    let mut depth = 0u32;
    loop {
        if scope == UnitScope::Arm(arm) {
            return Some(depth);
        }
        let region = plan.region(plan.arms[arm.0 as usize].region);
        depth = depth.saturating_add(1);
        let mut cur = region.parent;
        while let Some(n) = cur {
            if scope == UnitScope::Node(n) {
                return Some(depth);
            }
            cur = plan.node(n).parent;
        }
        arm = region.arm?;
    }
}

fn pack_smi_words(tr: &TransitiveReads, clock_bit: usize) -> Option<Vec<u32>> {
    if tr.opaque {
        return None;
    }
    let mut words: Vec<u32> = Vec::new();
    let mut set_bit = |bit: usize| {
        let wi = bit / 31;
        if words.len() <= wi {
            words.resize(wi + 1, 0);
        }
        words[wi] |= 1u32 << (bit % 31);
    };
    for bit in tr.bits.set_indices() {
        set_bit(bit);
    }
    if tr.clock {
        set_bit(clock_bit);
    }
    while words.last() == Some(&0) {
        words.pop();
    }
    Some(words)
}

fn node_has_runtime_hook(plan: &Plan, n: exact_plan::NodesId) -> bool {
    let node = plan.node(n);
    if node.surface.is_some() {
        return true;
    }
    if matches!(
        exact_kernel::NodeType::from_wire(node.node_type),
        Some(
            exact_kernel::NodeType::Head
                | exact_kernel::NodeType::NativeView
                | exact_kernel::NodeType::Canvas
                | exact_kernel::NodeType::WebView
                | exact_kernel::NodeType::Video
                | exact_kernel::NodeType::TextInput
                | exact_kernel::NodeType::Control
                | exact_kernel::NodeType::List
                | exact_kernel::NodeType::ScrollView
        )
    ) {
        return true;
    }
    for b in node.bindings.iter() {
        let row = plan.binding(b);
        if row.kind != exact_plan::BindingKind::Prop {
            continue;
        }
        let Some(prop) = exact_kernel::PropId::from_wire(row.id) else {
            continue;
        };
        if matches!(
            prop,
            exact_kernel::PropId::Portal
                | exact_kernel::PropId::Defer
                | exact_kernel::PropId::ScrollDocument
                | exact_kernel::PropId::ScrollTop
                | exact_kernel::PropId::ScrollLeft
                | exact_kernel::PropId::ScrollFollowEnd
                | exact_kernel::PropId::ScrollZoom
                | exact_kernel::PropId::ScrollRestoration
                | exact_kernel::PropId::ScrollStart
                | exact_kernel::PropId::Autofocus
                | exact_kernel::PropId::ContextPopover
                | exact_kernel::PropId::ContextTarget
                | exact_kernel::PropId::Popover
                | exact_kernel::PropId::Popovertarget
                | exact_kernel::PropId::ReorderFor
                | exact_kernel::PropId::ReorderGroup
                | exact_kernel::PropId::HeightDragFor
                | exact_kernel::PropId::TransformDragFor
                | exact_kernel::PropId::SharedElement
                | exact_kernel::PropId::Wakelock
                | exact_kernel::PropId::Orientationlock
                | exact_kernel::PropId::Markup
                | exact_kernel::PropId::Atoms
                | exact_kernel::PropId::Draggable
                | exact_kernel::PropId::Hatch
                | exact_kernel::PropId::Virtualized
                | exact_kernel::PropId::NavigationKey
                | exact_kernel::PropId::NavigationBack
                | exact_kernel::PropId::NavigationScroll
                | exact_kernel::PropId::NavigationSplit
                | exact_kernel::PropId::NavigationPresentation
                | exact_kernel::PropId::SwipeLeading
                | exact_kernel::PropId::SwipeTrailing
                | exact_kernel::PropId::Commandfor
                | exact_kernel::PropId::FocusGuide
                | exact_kernel::PropId::AccessibilityKeyShortcuts
                | exact_kernel::PropId::Editable
        ) || (prop == exact_kernel::PropId::Href && plan.router.is_some())
        {
            return true;
        }
    }
    false
}

impl crate::instance::SiteIndex {
    /// Node partition flag: node or descendant reads a non-constant input or contains a region.
    pub const PART_READS_DYNAMIC: u8 = PART_READS_DYNAMIC;
    /// Node partition flag: node or descendant attaches one or more event handlers.
    pub const PART_HAS_HANDLERS: u8 = PART_HAS_HANDLERS;
    /// Node partition flag: node or descendant uses a runtime hook (host element, portal, scroll, focus, etc.).
    pub const PART_HAS_RUNTIME_HOOK: u8 = PART_HAS_RUNTIME_HOOK;
    /// Node partition flag: entire subtree has no dynamic reads, no handlers, no runtime hooks, and no regions.
    pub const PART_STATIC_SUBTREE: u8 = PART_STATIC_SUBTREE;

    /// Transitive root-input read mask for `arm` packed as 31-bit SMI words (`None` means opaque,
    /// `Some(empty)` means zero dynamic reads).
    pub fn arm_transitive_mask(&self, plan: &Plan, arm: exact_plan::ArmsId) -> Option<Vec<u32>> {
        let deps = self.deps();
        let tr = deps.arm_transitive_inputs(plan, arm);
        pack_smi_words(&tr, deps.root_bit_count)
    }

    /// Transitive root-input read mask for `node` packed as 31-bit SMI words (`None` means opaque,
    /// `Some(empty)` means zero dynamic reads).
    pub fn node_transitive_mask(&self, plan: &Plan, node: exact_plan::NodesId) -> Option<Vec<u32>> {
        let deps = self.deps();
        let tr = deps.node_transitive_inputs(plan, node);
        pack_smi_words(&tr, deps.root_bit_count)
    }

    /// Bottom-up per-node partition flags (`PART_*`), indexed by `NodesId::0`.
    pub fn node_partition_flags(&self, plan: &Plan) -> Vec<u8> {
        self.deps().node_partition(plan, self).flags
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitive_inputs_and_node_partition_classify_arms_and_subtrees() {
        let plan = contract::compile(
            r#"component App
  state query = ""
  state filter = "all"
  state showLanding = true
  derive chained = `${filter}!`
  resource results = search(query) as shape string
  action noop()
    let x = 1
  view
    column
      view
        text "Static Hero"
      button "Go" press=noop
      if showLanding
        text chained
      else
        text results
"#,
        )
        .unwrap();
        let sites = crate::instance::SiteIndex::new(&plan);
        let deps = sites.deps();
        // Root bit layout: slots [0=query, 1=filter, 2=showLanding], resources [3=results].
        assert_eq!(deps.root_bit_count, 4);
        let derive_tr = deps.transitive_inputs(&deps.derives[0]);
        assert!(!derive_tr.opaque && !derive_tr.clock);
        assert_eq!(derive_tr.bits.set_indices().collect::<Vec<_>>(), vec![1]);
        assert_eq!(plan.regions.len(), 1);
        let arms: Vec<_> = plan.regions[0].arms.iter().collect();
        assert_eq!(arms.len(), 2);
        // Arm 0 reads `chained` -> transitively slot 1 (`filter`), disjoint from slot 0 (`query`).
        let arm0 = sites.arm_transitive_mask(&plan, arms[0]).unwrap();
        assert_eq!(arm0, vec![1 << 1]);
        // Arm 1 reads `results` -> resource bit 3 AND transitively slot 0 (`query`).
        let arm1 = sites.arm_transitive_mask(&plan, arms[1]).unwrap();
        assert_eq!(arm1, vec![(1 << 0) | (1 << 3)]);

        // Node partition: static container is PART_STATIC_SUBTREE; button has PART_HAS_HANDLERS;
        // root column contains a region and a handler so it is dynamic and has handlers.
        let part = deps.node_partition(&plan, &sites);
        assert_eq!(part.flags.len(), plan.nodes.len());
        assert!(
            part.flags.iter().any(|&f| f == PART_STATIC_SUBTREE),
            "static hero view/text must be marked static subtree: {:?}",
            part.flags
        );
        assert!(
            part.flags
                .iter()
                .any(|&f| (f & PART_HAS_HANDLERS) != 0 && (f & PART_STATIC_SUBTREE) == 0),
            "button must be marked with handlers: {:?}",
            part.flags
        );
        let root_idx = plan
            .nodes
            .iter()
            .position(|n| n.parent.is_none() && n.arm.is_none())
            .unwrap();
        let root_flags = part.flags[root_idx];
        assert_ne!(root_flags & PART_READS_DYNAMIC, 0);
        assert_ne!(root_flags & PART_HAS_HANDLERS, 0);
        assert_eq!(root_flags & PART_STATIC_SUBTREE, 0);
    }
}

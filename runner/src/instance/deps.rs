//! The dependency table: what every binding, site, derive and resource
//! argument reads, scanned once for an immutable program.
//!
//! @ref LLP 1005 §8 (the Deps table and dirty-set sweep)
//!
//! An input is a root slot, a derive, a resource, a status flag or the
//! clock: one bit each in [`Bits`]. What a code body reads of its enclosing
//! scopes is a mask of relative frame depths (bit 0 is the innermost frame in
//! force where it runs; bit 63 stands for every frame from there out). A row
//! slot is a slot bit too, but its value lives in one row: [`RowWrites`]
//! names the rows an action wrote. A site's reads are the union over its subtree,
//! with frame masks shifted out of the scopes the subtree introduces, so an
//! update can skip a site when nothing its subtree reads has changed.

use crate::held::Held;
use crate::vm::{self, Env, RowSlots};
use exact_plan::{Code, Opcode, Plan, Stdlib, Value};

/// A set of input bits, held up to its last word with a bit set: most of a
/// plan's bodies read nothing that changes (a literal style row), and those
/// hold no words at all.
#[derive(Debug, Clone, Default, Eq)]
pub struct Bits(Box<[u64]>);

impl Bits {
    fn grow(&mut self, words: usize) {
        if words > self.0.len() {
            let mut grown = std::mem::take(&mut self.0).into_vec();
            grown.resize(words, 0);
            self.0 = grown.into_boxed_slice();
        }
    }
    pub(crate) fn set(&mut self, i: usize) {
        self.grow(i / 64 + 1);
        self.0[i / 64] |= 1 << (i % 64);
    }
    pub(crate) fn get(&self, i: usize) -> bool {
        self.0.get(i / 64).is_some_and(|w| w & (1 << (i % 64)) != 0)
    }
    fn set_indices(&self) -> impl Iterator<Item = usize> + '_ {
        self.0
            .iter()
            .copied()
            .enumerate()
            .flat_map(|(word_index, mut word)| {
                std::iter::from_fn(move || {
                    if word == 0 {
                        return None;
                    }
                    let index = word.trailing_zeros() as usize;
                    word &= word - 1;
                    Some(word_index * 64 + index)
                })
            })
    }

    pub(crate) fn union(&mut self, other: &Bits) {
        self.grow(
            other
                .0
                .iter()
                .rposition(|w| *w != 0)
                .map_or(0, |last| last + 1),
        );
        for (a, b) in self.0.iter_mut().zip(other.0.iter()) {
            *a |= b;
        }
    }
    pub(crate) fn intersects(&self, other: &Bits) -> bool {
        self.0.iter().zip(other.0.iter()).any(|(a, b)| a & b != 0)
    }
    pub(crate) fn is_empty(&self) -> bool {
        self.0.iter().all(|w| *w == 0)
    }
}

/// Hashed as [`PartialEq`] compares: up to the last word with a bit set.
impl std::hash::Hash for Bits {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        let words = self
            .0
            .iter()
            .rposition(|w| *w != 0)
            .map_or(0, |last| last + 1);
        self.0[..words].hash(state);
    }
}

/// Equal when they hold the same bits, whatever words each holds.
impl PartialEq for Bits {
    fn eq(&self, other: &Bits) -> bool {
        let (short, long) = match self.0.len() <= other.0.len() {
            true => (&self.0, &other.0),
            false => (&other.0, &self.0),
        };
        short[..] == long[..short.len()] && long[short.len()..].iter().all(|w| *w == 0)
    }
}

/// Where each kind of input sits in [`Bits`].
#[derive(Debug, Clone, Copy)]
struct Layout {
    slots: usize,
    derives: usize,
    resources: usize,
    mutations: usize,
}

impl Layout {
    fn derive(&self, i: usize) -> usize {
        self.slots + i
    }
    fn resource(&self, i: usize) -> usize {
        self.slots + self.derives + i
    }
    fn pending_resource(&self, i: usize) -> usize {
        self.slots + self.derives + self.resources + i
    }
    fn current_resource(&self, i: usize) -> usize {
        self.slots + self.derives + 2 * self.resources + i
    }
    fn pending_mutation(&self, i: usize) -> usize {
        self.slots + self.derives + 3 * self.resources + i
    }
    fn failed_resource(&self, i: usize) -> usize {
        self.slots + self.derives + 3 * self.resources + self.mutations + i
    }
    fn clock(&self) -> usize {
        self.slots + self.derives + 4 * self.resources + self.mutations
    }
    fn width(&self) -> usize {
        self.clock() + 1
    }
}

/// What one code body, or the union over a subtree, reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct Reads {
    /// Inputs, by [`Layout`].
    pub(crate) bits: Bits,
    /// Enclosing frames read, by relative depth (bit 63: that far or farther).
    pub(crate) frames: u64,
    /// The fields of the innermost frame's value read (bit `k` for field
    /// `k`, bit 63 for 63 and past; every bit when read other than one
    /// field at a time): LLP 1017.003 D6. Meaningful with bit 0 of `frames`.
    pub(crate) fields: u64,
    /// Enclosing frames whose POSITION is read (`each item, i in list`,
    /// LoadIndex), by relative depth as `frames`: bit 0 says a row's body
    /// reads its own position, at any depth, so a row that moved must
    /// re-evaluate (LLP 1062 D8); one that reads none keeps its bindings.
    pub(crate) positions: u64,
    /// Whether any row slot is among `bits`.
    pub(crate) row_slots: bool,
    /// Whether any arm-owned resource or mutation is read.
    pub(crate) owned_reads: bool,
    /// Reads a parameter or has an effect: never skipped.
    pub(crate) opaque: bool,
}

impl Reads {
    /// Reads no input, frame, row slot or parameter: the same value always.
    pub(crate) fn is_constant(&self) -> bool {
        !self.opaque
            && !self.row_slots
            && !self.owned_reads
            && self.frames == 0
            && self.bits.is_empty()
    }

    /// Fold another read set at the same frame depth into `self`.
    pub(crate) fn merge(&mut self, other: &Reads) {
        self.union(other, 0);
    }

    fn union(&mut self, other: &Reads, shift: u32) {
        self.bits.union(&other.bits);
        let frames = out_of(other.frames, shift);
        if shift == 0 {
            self.fields |= other.fields;
        } else if frames & 1 != 0 {
            // A scope further in read this frame as an outer one: which
            // fields is not recorded that far out.
            self.fields = !0;
        }
        self.frames |= frames;
        self.positions |= out_of(other.positions, shift);
        self.row_slots |= other.row_slots;
        self.owned_reads |= other.owned_reads;
        self.opaque |= other.opaque;
    }
    /// Reads nothing that can change: the value it had at creation stands.
    #[cfg(test)]
    pub(crate) fn constant(&self) -> bool {
        self.bits.is_empty() && self.frames == 0 && !self.opaque
    }
    /// Whether these reads, a row's body's, read the row's own position:
    /// opaque reads count, since a scan that stops at code it can't decode
    /// knows no more of them.
    pub(crate) fn reads_position(&self) -> bool {
        self.positions & 1 != 0 || self.opaque
    }
    /// The same reads seen from `shift` scopes further out.
    pub(crate) fn frames_outside(&self, shift: u32) -> u64 {
        out_of(self.frames, shift)
    }
}

/// A frame mask seen from `shift` scopes further out. Bit 63 means "that far
/// or farther", so it spreads over every depth it may now stand for.
fn out_of(frames: u64, shift: u32) -> u64 {
    if shift == 0 {
        return frames;
    }
    let shift = shift.min(63);
    let far = if frames >> 63 != 0 {
        !0 << (63 - shift)
    } else {
        0
    };
    (frames >> shift) | far
}

/// A dirty-frame mask seen from one scope further in, whose own frame is
/// `dirty`; bit 63 stays set once set.
pub(crate) fn into_scope(frames: u64, dirty: bool) -> u64 {
    (frames << 1) | (frames & (1 << 63)) | u64::from(dirty)
}

/// Read sets by index, each distinct set held once: most of a plan's
/// bindings are literal rows, which read nothing, and most of the rest read
/// what another reads (euxy: 5,651 bindings, 85 distinct sets).
#[derive(Debug, Default)]
pub(crate) struct ReadsTable {
    /// Each index's place in `reads`; 0 is the empty set.
    at: Vec<u32>,
    reads: Vec<Reads>,
}

impl FromIterator<Reads> for ReadsTable {
    fn from_iter<I: IntoIterator<Item = Reads>>(all: I) -> Self {
        let all = all.into_iter();
        let mut at = Vec::with_capacity(all.size_hint().0);
        let mut places: std::collections::HashMap<Reads, u32> = Default::default();
        for reads in all {
            let place = match reads == Reads::default() {
                true => 0,
                false => {
                    let next = places.len() as u32 + 1;
                    *places.entry(reads).or_insert(next)
                }
            };
            at.push(place);
        }
        let mut reads = vec![Reads::default(); places.len() + 1];
        for (set, place) in places {
            reads[place as usize] = set;
        }
        ReadsTable { at, reads }
    }
}

#[cfg(test)]
impl ReadsTable {
    /// Index `i`'s reads as a scan that stopped at undecodable code leaves
    /// them (`opaque`), for a test of a body nothing more is known of.
    pub(crate) fn set_opaque(&mut self, i: usize) {
        let mut reads = self[i].clone();
        reads.opaque = true;
        self.reads.push(reads);
        self.at[i] = (self.reads.len() - 1) as u32;
    }
}

impl std::ops::Index<usize> for ReadsTable {
    type Output = Reads;
    fn index(&self, i: usize) -> &Reads {
        &self.reads[self.at[i] as usize]
    }
}

/// Per binding, surface argument, site, derive and resource argument list.
#[derive(Debug, Default)]
pub struct Deps {
    layout: Option<Layout>,
    pub(crate) bindings: ReadsTable,
    pub(crate) surface_args: ReadsTable,
    /// A node's own reads and every descendant's, relative to the node.
    pub(crate) nodes: ReadsTable,
    /// A region's subject, relative to the region.
    pub(crate) subjects: ReadsTable,
    /// A region's key, relative to the row (bit 0 is the item).
    pub(crate) keys: ReadsTable,
    /// Exactly the innermost row's position; identities survive item changes.
    pub(crate) index_keys: Vec<bool>,
    /// A region's arms' sites, relative to the row or arm frame.
    pub(crate) bodies: ReadsTable,
    /// Each arm's sites, relative to the arm frame (before merging into `bodies`).
    pub(crate) arms: ReadsTable,
    /// Subject, key and body, relative to the region.
    pub(crate) regions: ReadsTable,
    /// Each derive's body.
    pub(crate) derives: Vec<Reads>,
    /// Each resource's arguments together. For a keyed resource family
    /// (`r.each.len != 0`), parameter 0 is the element itself, so only its
    /// non-element inputs are tracked here.
    pub(crate) resource_args: Vec<Reads>,
    /// Each keyed resource family's `list` and `key` expressions together
    /// (excluding parameter 0 in `key`, which is the element of `list`).
    pub(crate) resource_each: Vec<Reads>,
    /// Each resource's `when` gate expression.
    pub(crate) resource_gate: Vec<Reads>,
    /// Per-argument non-element reads for each keyed resource family
    /// (`r.each.len != 0`), in evaluation order (empty for non-family resources).
    pub(crate) resource_family_args: Vec<Vec<Reads>>,
    /// Dense root input bit index for each slot (`None` for arm-owned slots).
    pub(super) slot_root_bit: Vec<Option<usize>>,
    /// Dense root input bit index for each resource (`None` for arm-owned resources).
    pub(super) resource_root_bit: Vec<Option<usize>>,
    /// Dense root input bit index for each mutation (`None` for arm-owned mutations).
    pub(super) mutation_root_bit: Vec<Option<usize>>,
    /// Total count of root input bits (`S_root + R_root + M_root`); the clock uses this index when packed.
    pub(super) root_bit_count: usize,
    /// `(format_slot, locale_slot)` when `plan.format` derives from `plan.locale`.
    pub(super) format_locale_pair: Option<(usize, usize)>,
    /// Initializer reads for each slot (used when an arm-owned slot sits inside a lazy unit).
    pub(super) slot_inits: ReadsTable,
    /// Whether any body above, or a resource's `when`, list or key, reads the
    /// clock.
    pub(crate) reads_clock: bool,
}

/// One input a settlement body reads, decoded from [`Reads::bits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// A root or row-owned state slot.
    Slot(usize),
    /// A settled derive value.
    Derive(usize),
    /// A resource's settled value.
    Resource(usize),
    /// A resource's pending flag.
    PendingResource(usize),
    /// A resource's current flag.
    CurrentResource(usize),
    /// A mutation's pending flag and failure state.
    PendingMutation(usize),
    /// A resource's failure state.
    FailedResource(usize),
    /// The evaluation clock.
    Clock,
}

/// A region body's dependencies shared by the native and JavaScript list engines.
#[derive(Debug)]
pub struct RowDependencies {
    /// Plan inputs read anywhere in the row's subtree.
    pub inputs: Vec<Input>,
    /// Enclosing frames, excluding the row itself (bit 63 includes every greater depth).
    pub outer_frames: u64,
    /// Reads whose inputs cannot be represented by the dependency table.
    pub opaque: bool,
}

impl Deps {
    pub(super) fn row_dependencies(&self, region: usize) -> RowDependencies {
        let reads = &self.bodies[region];
        RowDependencies {
            inputs: self.inputs(reads).collect(),
            outer_frames: reads.frames_outside(1),
            opaque: reads.opaque,
        }
    }

    /// Scan every body once and fold sites bottom-up over `children`.
    pub(crate) fn new(plan: &Plan, children: &super::SiteIndex) -> Self {
        let layout = Layout {
            slots: plan.slots.len(),
            derives: plan.derives.len(),
            resources: plan.resources.len(),
            mutations: plan.mutations.len(),
        };
        let mut derive_reads = Vec::with_capacity(plan.derives.len());
        for d in &plan.derives {
            derive_reads.push(scan(plan, layout, d.body, d.owner, &derive_reads, false));
        }
        let scan_root = |code: Code, arm| scan(plan, layout, code, arm, &derive_reads, false);
        let scan_member = |code: Code| scan(plan, layout, code, None, &derive_reads, true);
        let mut binding_arms = vec![None; plan.bindings.len()];
        let mut surface_arms = vec![None; plan.surface_args.len()];
        for node in plan.nodes.iter() {
            for b in node.bindings.iter() {
                binding_arms[b.0 as usize] = node.arm;
            }
            if let Some(surface) = node.surface {
                for a in plan.surface(surface).args.iter() {
                    surface_arms[a.0 as usize] = node.arm;
                }
            }
        }
        let mut node_extra_bindings: Vec<Vec<exact_plan::BindingsId>> =
            vec![Vec::new(); plan.nodes.len()];
        for look in &plan.looks {
            let arm = plan.node(look.node).arm;
            for b in look.bindings.iter() {
                binding_arms[b.0 as usize] = arm;
                node_extra_bindings[look.node.0 as usize].push(b);
            }
        }
        for media in &plan.media {
            let arm = plan.node(media.node).arm;
            for b in media.bindings.iter() {
                binding_arms[b.0 as usize] = arm;
                node_extra_bindings[media.node.0 as usize].push(b);
            }
        }
        let mut next_root_bit = 0usize;
        let slot_root_bit: Vec<Option<usize>> = plan
            .slots
            .iter()
            .map(|s| {
                if s.owner.is_none() {
                    let bit = next_root_bit;
                    next_root_bit += 1;
                    Some(bit)
                } else {
                    None
                }
            })
            .collect();
        let resource_root_bit: Vec<Option<usize>> = plan
            .resources
            .iter()
            .map(|r| {
                if r.owner.is_none() {
                    let bit = next_root_bit;
                    next_root_bit += 1;
                    Some(bit)
                } else {
                    None
                }
            })
            .collect();
        let mutation_root_bit: Vec<Option<usize>> = plan
            .mutations
            .iter()
            .map(|m| {
                if m.owner.is_none() {
                    let bit = next_root_bit;
                    next_root_bit += 1;
                    Some(bit)
                } else {
                    None
                }
            })
            .collect();
        let root_bit_count = next_root_bit;
        let format_locale_pair = plan
            .format
            .zip(plan.locale)
            .map(|(f, l)| (f.0 as usize, l.0 as usize));
        let slot_inits: ReadsTable = plan
            .slots
            .iter()
            .map(|s| scan_root(s.init, s.owner))
            .collect();
        let mut resource_args = Vec::with_capacity(plan.resources.len());
        let mut resource_family_args = Vec::with_capacity(plan.resources.len());
        for r in &plan.resources {
            let mut reads = Reads::default();
            let member = r.each.len != 0;
            let mut per_arg = if member {
                Vec::with_capacity(r.args.len as usize)
            } else {
                Vec::new()
            };
            for a in r.args.iter() {
                let code = plan.arg(a).expr;
                let part = if member {
                    let scanned = scan_member(code);
                    per_arg.push(scanned.clone());
                    scanned
                } else {
                    scan_root(code, None)
                };
                reads.union(&part, 0);
            }
            resource_args.push(reads);
            resource_family_args.push(per_arg);
        }
        let mut deps = Deps {
            layout: Some(layout),
            bindings: plan
                .bindings
                .iter()
                .zip(binding_arms)
                .map(|(b, arm)| scan_root(b.expr, arm))
                .collect(),
            surface_args: plan
                .surface_args
                .iter()
                .zip(surface_arms)
                .map(|(a, arm)| scan_root(a.expr, arm))
                .collect(),
            nodes: ReadsTable::default(),
            subjects: plan
                .regions
                .iter()
                .map(|r| scan_root(r.subject, r.arm))
                .collect(),
            keys: plan
                .regions
                .iter()
                .map(|r| scan_root(r.key, r.arms.iter().next()))
                .collect(),
            index_keys: plan
                .regions
                .iter()
                .map(|r| is_index_key(plan, r.key, r.arms.iter().next()))
                .collect(),
            bodies: ReadsTable::default(),
            arms: ReadsTable::default(),
            regions: ReadsTable::default(),
            derives: derive_reads.clone(),
            resource_args,
            resource_each: plan
                .resources
                .iter()
                .map(|r| {
                    let mut reads = Reads::default();
                    if let Some((list, key)) = plan.resource_each(r) {
                        reads.union(&scan_root(list, None), 0);
                        reads.union(&scan_member(key), 0);
                    }
                    reads
                })
                .collect(),
            resource_gate: plan
                .resources
                .iter()
                .map(|r| {
                    let mut reads = Reads::default();
                    for g in r.gate.iter() {
                        reads.union(&scan_root(plan.arg(g).expr, None), 0);
                    }
                    reads
                })
                .collect(),
            resource_family_args,
            slot_root_bit,
            resource_root_bit,
            mutation_root_bit,
            root_bit_count,
            format_locale_pair,
            slot_inits,
            reads_clock: false,
        };
        deps.reads_clock = [
            &deps.bindings,
            &deps.surface_args,
            &deps.subjects,
            &deps.keys,
        ]
        .into_iter()
        .flat_map(|table| &table.reads)
        .chain(&deps.derives)
        .chain(&deps.resource_args)
        .chain(&deps.resource_each)
        .chain(&deps.resource_gate)
        .any(|reads| reads.bits.get(layout.clock()));
        // Post-order over the site tree without recursing to the plan's depth;
        // the sites' reads are tabled once every one is known.
        let mut nodes = vec![Reads::default(); plan.nodes.len()];
        let mut arms = vec![Reads::default(); plan.arms.len()];
        let mut bodies = vec![Reads::default(); plan.regions.len()];
        let mut regions = vec![Reads::default(); plan.regions.len()];
        let mut stack: Vec<(super::Site, bool)> = children
            .children(None, None)
            .iter()
            .map(|(_, s)| (*s, false))
            .collect();
        while let Some((site, done)) = stack.pop() {
            let kids = |site| match site {
                super::Site::Node(n) => children.children(Some(n), plan.node(n).arm).to_vec(),
                super::Site::Region(r) => plan
                    .region(r)
                    .arms
                    .iter()
                    .flat_map(|arm| children.children(None, Some(arm)).iter().copied())
                    .collect(),
            };
            if !done {
                stack.push((site, true));
                stack.extend(kids(site).into_iter().map(|(_, s)| (s, false)));
                continue;
            }
            let of = |site| match site {
                super::Site::Node(n) => &nodes[n.0 as usize],
                super::Site::Region(r) => &regions[r.0 as usize],
            };
            match site {
                super::Site::Node(n) => {
                    let node = plan.node(n);
                    let mut reads = Reads::default();
                    for b in node.bindings.iter() {
                        reads.union(&deps.bindings[b.0 as usize], 0);
                    }
                    for &b in &node_extra_bindings[n.0 as usize] {
                        reads.union(&deps.bindings[b.0 as usize], 0);
                    }
                    if let Some(surface) = node.surface {
                        for a in plan.surface(surface).args.iter() {
                            reads.union(&deps.surface_args[a.0 as usize], 0);
                        }
                    }
                    for (_, kid) in kids(site) {
                        reads.union(of(kid), 0);
                    }
                    nodes[n.0 as usize] = reads;
                }
                super::Site::Region(r) => {
                    let i = r.0 as usize;
                    let mut body = Reads::default();
                    for arm in plan.region(r).arms.iter() {
                        let mut arm_reads = Reads::default();
                        for &(_, kid) in children.children(None, Some(arm)) {
                            arm_reads.union(of(kid), 0);
                        }
                        body.union(&arm_reads, 0);
                        arms[arm.0 as usize] = arm_reads;
                    }
                    let mut all = deps.subjects[i].clone();
                    all.union(&deps.keys[i], 1);
                    all.union(&body, 1);
                    bodies[i] = body;
                    regions[i] = all;
                }
            }
        }
        deps.nodes = nodes.into_iter().collect();
        deps.arms = arms.into_iter().collect();
        deps.bodies = bodies.into_iter().collect();
        deps.regions = regions.into_iter().collect();
        deps
    }

    /// Record one executed VM instruction's input reads into `reads`.
    ///
    /// Used when evaluating a keyed resource family's `list` and `key`
    /// expressions so untaken branches do not create spurious dependencies.
    pub(crate) fn record_observed(
        &self,
        plan: &Plan,
        reads: &mut Reads,
        ins: &vm::Instruction,
        allow_param0: bool,
    ) {
        let layout = self.layout.expect("built from a plan");
        let index = ins.args[0] as usize;
        match ins.op {
            Opcode::LoadSlot => {
                reads.bits.set(index);
                reads.row_slots |= plan.slots.get(index).is_none_or(|s| s.owner.is_some());
            }
            Opcode::LoadDerive => {
                // Unsettled derives run inline under the same observer; only
                // settled derives live in `Progress::derives`.
                if plan.unsettled_body(index as u32).is_none() {
                    reads.bits.set(layout.derive(index));
                }
            }
            Opcode::LoadResource => reads.bits.set(layout.resource(index)),
            Opcode::PendingResource => reads.bits.set(layout.pending_resource(index)),
            Opcode::CurrentResource => reads.bits.set(layout.current_resource(index)),
            Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation => {
                reads.bits.set(layout.pending_mutation(index));
            }
            Opcode::FailedResource | Opcode::FailureResource => {
                reads.bits.set(layout.failed_resource(index));
            }
            Opcode::Call if Stdlib::from_wire(index as u8) == Some(Stdlib::PerformanceNow) => {
                reads.bits.set(layout.clock());
            }
            Opcode::Call if is_opaque_stdlib(index as u8) => reads.opaque = true,
            Opcode::LoadItem | Opcode::LoadBound | Opcode::LoadIndex => {
                reads.frames |= 1 << index.min(63);
            }
            Opcode::LoadParam if allow_param0 && index == 0 => {}
            Opcode::LoadParam
            | Opcode::StoreSlot
            | Opcode::Command
            | Opcode::Send
            | Opcode::Refresh => reads.opaque = true,
            _ => {}
        }
    }

    /// What one code body reads, as the table's rows are scanned.
    pub(crate) fn reads_of(&self, plan: &Plan, code: Code) -> Reads {
        scan(
            plan,
            self.layout.expect("built from a plan"),
            code,
            None,
            &self.derives,
            false,
        )
    }

    /// The inputs `reads` names, in bit order.
    pub(crate) fn inputs<'a>(&self, reads: &'a Reads) -> impl Iterator<Item = Input> + 'a {
        let l = self.layout.expect("built from a plan");
        reads
            .bits
            .set_indices()
            .take_while(move |i| *i < l.width())
            .map(move |i| {
                let (d, r, pr, cr) = (
                    l.derive(0),
                    l.resource(0),
                    l.pending_resource(0),
                    l.current_resource(0),
                );
                let (pm, failed, clock) = (l.pending_mutation(0), l.failed_resource(0), l.clock());
                match i {
                    _ if i < d => Input::Slot(i),
                    _ if i < r => Input::Derive(i - d),
                    _ if i < pr => Input::Resource(i - r),
                    _ if i < cr => Input::PendingResource(i - pr),
                    _ if i < pm => Input::CurrentResource(i - cr),
                    _ if i < failed => Input::PendingMutation(i - pm),
                    _ if i < clock => Input::FailedResource(i - failed),
                    _ => Input::Clock,
                }
            })
    }

    /// Mark resource `i`'s value, flags and failure changed in `bits`.
    pub(crate) fn mark_resource(&self, bits: &mut Bits, i: usize) {
        let layout = self.layout.expect("built from a plan");
        bits.set(layout.resource(i));
        bits.set(layout.pending_resource(i));
        bits.set(layout.current_resource(i));
        bits.set(layout.failed_resource(i));
    }

    /// Mark mutation `i`'s pending flag and failure changed in `bits`.
    pub(crate) fn mark_mutation(&self, bits: &mut Bits, i: usize) {
        let layout = self.layout.expect("built from a plan");
        bits.set(layout.pending_mutation(i));
    }

    /// The inputs that differ between what the tree last showed and `env`.
    pub(crate) fn changed(&self, seen: &Seen, env: &Env<'_>) -> Bits {
        let layout = self.layout.expect("built from a plan");
        let mut bits = Bits::default();
        for (i, (old, new)) in seen.slots.iter().zip(env.slots).enumerate() {
            if !crate::compare::equivalent(old, new) {
                bits.set(i);
            }
        }
        let same = |a: &Option<Value>, b: &Option<Value>| match (a, b) {
            (Some(a), Some(b)) => crate::compare::same(a, b),
            (None, None) => true,
            _ => false,
        };
        for (i, (old, new)) in seen.derives.iter().zip(env.derives).enumerate() {
            if !same(old, new) {
                bits.set(layout.derive(i));
            }
        }
        for (i, (old, new)) in seen.resources.iter().zip(env.resources).enumerate() {
            if old.is_some() != new.is_some() {
                // `pending`/`current`/`failed` trap `Pending` while a resource
                // has no value, so presence transitions affect flag readers too.
                self.mark_resource(&mut bits, i);
            } else if let (Some(a), Some(b)) = (old, new) {
                if !Held::same(a, b) {
                    bits.set(layout.resource(i));
                }
            }
        }
        for (i, (old, new)) in seen
            .pending_resources
            .iter()
            .zip(env.pending_resources)
            .enumerate()
        {
            if old != new {
                bits.set(layout.pending_resource(i));
            }
        }
        // `current(x)` tracks its own flag bit (LLP 1161.001), independent of
        // the resource's value and `pending(x)`.
        for (i, (old, new)) in seen
            .current_resources
            .iter()
            .zip(env.current_resources)
            .enumerate()
        {
            if old != new {
                bits.set(layout.current_resource(i));
            }
        }
        // A child's sends have rows after the declared ones, whose readers
        // the runner names (`mark_mutation`, LLP 1035.005.004 D6).
        for (i, (old, new)) in seen
            .pending_mutations
            .iter()
            .zip(env.pending_mutations)
            .take(layout.mutations)
            .enumerate()
        {
            if old != new || seen.failed_mutations.get(i) != env.failed_mutations.get(i) {
                bits.set(layout.pending_mutation(i));
            }
        }
        for (i, old) in seen.failed_resources.iter().enumerate() {
            // Its message too: `failure(x)` reads it (LLP 1109 D3).
            if *old != crate::failure::state(env.failed_resources, env.failed_why, i) {
                bits.set(layout.failed_resource(i));
            }
        }
        if seen.now_ms.to_bits() != env.now_ms.to_bits() {
            bits.set(layout.clock());
        }
        bits
    }
}

#[path = "deps_partition.rs"]
mod partition;

fn is_index_key(plan: &Plan, code: Code, arm: Option<exact_plan::ArmsId>) -> bool {
    let (code, owner) = plan.read_code(plan.code(code));
    if owner.is_some_and(|owner| plan.frame_cut(arm, owner) != Some(0)) {
        return false;
    }
    let mut code = vm::instructions(code);
    matches!(code.next(), Some(Ok(i)) if i.op == Opcode::LoadIndex && i.args[0] == 0)
        && matches!(code.next(), Some(Ok(i)) if i.op == Opcode::Return)
        && code.next().is_none()
}

fn is_opaque_stdlib(wire: u8) -> bool {
    matches!(
        Stdlib::from_wire(wire),
        Some(
            Stdlib::SharedFiles
                | Stdlib::ShareId
                | Stdlib::Open
                | Stdlib::Push
                | Stdlib::Replace
                | Stdlib::Back
                | Stdlib::Select
                | Stdlib::Go
        )
    )
}

fn scan(
    plan: &Plan,
    layout: Layout,
    code: Code,
    arm: Option<exact_plan::ArmsId>,
    rows: &[Reads],
    allow_param0: bool,
) -> Reads {
    let mut reads = Reads::default();
    let mut bodies = vec![plan.code(code)];
    let mut seen_fns = std::collections::BTreeSet::new();
    while let Some(bytes) = bodies.pop() {
        let mut code = vm::instructions(bytes).peekable();
        while let Some(instruction) = code.next() {
            let Ok(i) = instruction else {
                reads.opaque = true;
                return reads;
            };
            let index = i.args[0] as usize;
            match i.op {
                Opcode::LoadSlot => {
                    reads.bits.set(index);
                    reads.row_slots |= plan.slots.get(index).is_none_or(|s| s.owner.is_some());
                }
                Opcode::LoadDerive => match plan.unsettled_body(index as u32) {
                    None => reads.bits.set(layout.derive(index)),
                    Some(row) => {
                        let Some(body) = rows.get(index) else {
                            reads.opaque = true;
                            continue;
                        };
                        let mut body = body.clone();
                        match plan.frame_cut(arm, row.owner) {
                            Some(cut) => {
                                let shift = |mask: u64| {
                                    if cut < 64 {
                                        (mask << cut)
                                            | if cut > 0 && mask >> (64 - cut) != 0 {
                                                1 << 63
                                            } else {
                                                0
                                            }
                                    } else if mask == 0 {
                                        0
                                    } else {
                                        1 << 63
                                    }
                                };
                                body.frames = shift(body.frames);
                                body.positions = shift(body.positions);
                                if cut != 0 {
                                    body.fields = 0;
                                }
                            }
                            None => {
                                body.opaque = true;
                                body.frames = !0;
                            }
                        }
                        reads.union(&body, 0);
                    }
                },
                Opcode::CallFn => {
                    if index < plan.fn_count() {
                        if seen_fns.insert(index) {
                            let row = plan.fn_row(exact_plan::FnsId(index as u32));
                            bodies.push(plan.shared(row.body));
                        }
                    } else {
                        reads.opaque = true;
                    }
                }
                Opcode::LoadResource => {
                    reads.bits.set(layout.resource(index));
                    reads.owned_reads |=
                        plan.resources.get(index).is_some_and(|r| r.owner.is_some());
                }
                Opcode::PendingResource => {
                    reads.bits.set(layout.pending_resource(index));
                    reads.owned_reads |=
                        plan.resources.get(index).is_some_and(|r| r.owner.is_some());
                }
                Opcode::CurrentResource => {
                    reads.bits.set(layout.current_resource(index));
                    reads.owned_reads |=
                        plan.resources.get(index).is_some_and(|r| r.owner.is_some());
                }
                Opcode::PendingMutation | Opcode::FailedMutation | Opcode::FailureMutation => {
                    reads.bits.set(layout.pending_mutation(index));
                    reads.owned_reads |=
                        plan.mutations.get(index).is_some_and(|m| m.owner.is_some());
                }
                Opcode::FailedResource | Opcode::FailureResource => {
                    reads.bits.set(layout.failed_resource(index));
                    reads.owned_reads |=
                        plan.resources.get(index).is_some_and(|r| r.owner.is_some());
                }
                Opcode::Call if Stdlib::from_wire(index as u8) == Some(Stdlib::PerformanceNow) => {
                    reads.bits.set(layout.clock())
                }
                // A share's files and acknowledged share id arrive after the location
                // (LLP 1133.024 D3): no input the scan sees changes with them.
                // Router transition verbs can record a journal refusal during
                // evaluation (`RouterContext::refuse_once`), so skipping them would
                // drop journal entries that full evaluation records.
                Opcode::Call if is_opaque_stdlib(index as u8) => reads.opaque = true,
                Opcode::LoadItem | Opcode::LoadBound | Opcode::LoadIndex => {
                    reads.frames |= 1 << index.min(63);
                    if i.op == Opcode::LoadIndex {
                        reads.positions |= 1 << index.min(63);
                    }
                    if index == 0 {
                        // One field of the innermost frame's value, or all of it
                        // (its position, LLP 1062 D8, counts as all of it).
                        reads.fields |= match code.peek() {
                            Some(Ok(next))
                                if i.op != Opcode::LoadIndex && next.op == Opcode::Field =>
                            {
                                1 << next.args[0].min(63)
                            }
                            _ => !0,
                        };
                    }
                }
                Opcode::LoadParam if allow_param0 && index == 0 => {}
                Opcode::LoadParam
                | Opcode::StoreSlot
                | Opcode::Command
                | Opcode::Send
                | Opcode::Refresh => reads.opaque = true,
                _ => {}
            }
        }
    }
    reads
}

/// What the tree last showed: the inputs an update compares against.
#[derive(Debug, Default, Clone)]
pub struct Seen {
    slots: Vec<Value>,
    derives: Vec<Option<Value>>,
    resources: Vec<Option<Held>>,
    pending_resources: Vec<bool>,
    current_resources: Vec<bool>,
    pending_mutations: Vec<bool>,
    failed_mutations: Vec<Option<crate::failure::Failure>>,
    failed_resources: Vec<Option<crate::failure::Failure>>,
    now_ms: f64,
}

impl Seen {
    /// Resource `i` is now `held`, the same value for every reader
    /// ([`Held::released`]): what the tree showed holds it no more.
    pub(crate) fn release(&mut self, i: usize, held: &Held) {
        if let Some(Some(old)) = self.resources.get_mut(i) {
            if Held::same(old, held) {
                *old = held.clone();
            }
        }
    }

    pub(crate) fn of(env: &Env<'_>) -> Self {
        Seen {
            slots: env.slots.to_vec(),
            derives: env.derives.to_vec(),
            resources: env.resources.to_vec(),
            pending_resources: env.pending_resources.to_vec(),
            current_resources: env.current_resources.to_vec(),
            pending_mutations: env.pending_mutations.to_vec(),
            failed_mutations: env.failed_mutations.to_vec(),
            failed_resources: crate::failure::states(env.failed_resources, env.failed_why),
            now_ms: env.now_ms,
        }
    }
}

/// Rows an action wrote since the last update: each row's slots and the
/// rows enclosing it, by identity. A row-slot write dirties only its row.
#[derive(Debug, Default, Clone)]
pub struct RowWrites {
    /// Every row on the written rows' scope chains.
    pub(crate) path: Vec<usize>,
    /// `(row, slot)` for each write.
    pub(crate) writes: Vec<(usize, u32)>,
}

impl RowWrites {
    /// The identity of a row's slot storage.
    pub(crate) fn id(row: &RowSlots) -> usize {
        std::rc::Rc::as_ptr(row) as *const () as usize
    }
    /// Record that `slot` of the innermost row in `frames` owning it was written.
    pub(crate) fn record(&mut self, frames: &[vm::Frame], row: &RowSlots, slot: u32) {
        for frame in frames {
            if let Some(r) = &frame.row {
                let id = Self::id(r);
                if !self.path.contains(&id) {
                    self.path.push(id);
                }
            }
        }
        let id = Self::id(row);
        if !self.path.contains(&id) {
            self.path.push(id);
        }
        self.writes.push((id, slot));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn inputs_decode_sparse_bits_in_layout_order() {
        let deps = Deps {
            layout: Some(Layout {
                slots: 65,
                derives: 64,
                resources: 3,
                mutations: 2,
            }),
            ..Default::default()
        };
        let mut reads = Reads::default();
        assert_eq!(deps.inputs(&reads).next(), None);
        for bit in [191, 143, 140, 128, 63, 138, 135, 129, 64, 132, 65] {
            reads.bits.set(bit);
        }
        assert_eq!(
            deps.inputs(&reads).collect::<Vec<_>>(),
            [
                Input::Slot(63),
                Input::Slot(64),
                Input::Derive(0),
                Input::Derive(63),
                Input::Resource(0),
                Input::PendingResource(0),
                Input::CurrentResource(0),
                Input::PendingMutation(0),
                Input::FailedResource(0),
                Input::Clock,
            ]
        );
    }

    use super::*;

    #[test]
    fn an_index_alias_is_positional_only_in_its_owners_frame() {
        use exact_plan::{asm::Asm, builder::PlanBuilder, RegionKind, TypeKind};
        let mut b = PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let number = b.primitive(TypeKind::Number);
        let unit = b.constant(&exact_plan::Value::Unit);
        let (_, outer) = b.region(RegionKind::Each, None, None, 0, unit, unit, 1);
        let (_, inner) = b.region(RegionKind::Each, None, Some(outer[0]), 0, unit, unit, 1);
        let mut body = Asm::new();
        body.load_index(0);
        let direct = b.code(body);
        let row = b.derive("position", number, direct);
        b.set_derive_unsettled(row, Some(outer[0]));
        let mut call = Asm::new();
        call.load_derive(row);
        let alias = b.code(call);
        let plan = b.finish().unwrap();
        for (code, reader, positional) in [
            (direct, outer[0], true),
            (alias, outer[0], true),
            (alias, inner[0], false),
        ] {
            assert_eq!(is_index_key(&plan, code, Some(reader)), positional);
        }
    }

    #[test]
    fn frame_masks_shift_with_a_sticky_far_bit() {
        assert_eq!(out_of(0b110, 1), 0b11);
        assert_eq!(out_of(0b1, 1), 0);
        assert_eq!(out_of(1 << 63, 1), 0b11 << 62);
        assert_eq!(into_scope(0b1, true), 0b11);
        assert_eq!(into_scope(0b1, false), 0b10);
        assert_eq!(into_scope(1 << 62, false), 1 << 63);
        assert_eq!(into_scope(1 << 63, false), 1 << 63);
    }

    #[test]
    fn position_reads_shift_as_frames_do_with_the_same_sticky_far_bit() {
        let at = |positions: u64| Reads {
            frames: positions,
            positions,
            ..Reads::default()
        };
        // An inner body reading the position one scope out: the row's own, seen from the row.
        let mut row = Reads::default();
        row.union(&at(0b10), 1);
        assert!(row.reads_position());
        assert_eq!(row.positions, row.frames);
        // Its own position read from one scope further in is not this row's.
        let mut outer = Reads::default();
        outer.union(&at(0b1), 1);
        assert!(!outer.reads_position());
        // Bit 63 is 63 scopes out or farther, as for frames: seen `shift` scopes out it spreads from 63 - shift up,
        // so it reaches this row's bit 0 once 63 shifts have passed, and no shift drops it.
        for shift in [1, 30, 62, 63, 64] {
            let mut far = Reads::default();
            far.union(&at(1 << 63), shift);
            assert_eq!(far.positions, !0 << (63 - shift.min(63)), "shift {shift}");
            assert_eq!(far.reads_position(), shift >= 63, "shift {shift}");
            assert_eq!(far.positions, far.frames);
        }
        // An opaque body counts as reading it.
        assert!(Reads {
            opaque: true,
            ..Reads::default()
        }
        .reads_position());
    }

    #[test]
    fn keyed_family_deps_exclude_item_param_and_keep_shared_and_higher_param_reads() {
        let plan = contract::compile(
            r#"component App
  state prefix = "p"
  state gateOn = true
  state tag = "v1"
  derive shown = [1, 2, 3]
  resource files = mediaPath(i, tag) for i in shown key=`${prefix}:${i}` as shape string
  resource gated = one(tag) when gateOn as shape string
  view
    text "ok"
"#,
        )
        .unwrap();
        let sites = crate::instance::SiteIndex::new(&plan);
        let deps = sites.deps();
        let each = &deps.resource_each[0];
        let args = &deps.resource_args[0];
        let gate = &deps.resource_gate[1];
        assert!(!each.opaque, "key LoadParam(0) must not make each opaque");
        assert!(!args.opaque, "args LoadParam(0) must not make args opaque");
        assert!(!gate.opaque, "gate reads only slot");
        let each_inputs: Vec<_> = deps.inputs(each).collect();
        let args_inputs: Vec<_> = deps.inputs(args).collect();
        let gate_inputs: Vec<_> = deps.inputs(gate).collect();
        assert_eq!(each_inputs, [Input::Slot(0), Input::Derive(0)]);
        assert_eq!(args_inputs, [Input::Slot(2)]);
        assert_eq!(gate_inputs, [Input::Slot(1)]);

        // Parameter 1 in a member expression still marks reads opaque.
        let mut b = exact_plan::builder::PlanBuilder::new(exact_kernel::SCHEMA_DIGEST, 1);
        let string = b.primitive(exact_plan::TypeKind::String);
        let list_ty = b.list(string);
        let mut p1 = exact_plan::asm::Asm::new();
        p1.load_param(1);
        let p1 = b.code(p1);
        let mut list_code = exact_plan::asm::Asm::new();
        list_code.load_param(0);
        let list_code = b.code(list_code);
        let mut key_code = exact_plan::asm::Asm::new();
        key_code.load_param(0);
        let key_code = b.code(key_code);
        let res = b.resource("f", "src", &[p1], list_ty, None);
        b.set_resource_each(res, list_code, key_code);
        b.node(
            exact_kernel::NodeType::View as u8,
            None,
            None,
            0,
            &[],
            &[],
            None,
        );
        let plan2 = b.finish().unwrap();
        let sites2 = crate::instance::SiteIndex::new(&plan2);
        assert!(
            sites2.deps().resource_args[0].opaque,
            "LoadParam(1) is opaque"
        );
        assert!(
            sites2.deps().resource_each[0].opaque,
            "LoadParam(0) in list is opaque"
        );

        // Item-dependent branching in keyed-family arguments and router verbs.
        let plan3 = contract::compile(
            r#"routes nav
  home "/"
  page_a "/a"

component App
  state flag = true
  resource late = get_late() as shape string
  resource direct = src(i, late) for i in [0, 1] key=i as shape string
  resource shared_branch = src(i, flag ? late : "x") for i in [0, 1] key=i as shape string
  resource item_branch = src(i, i == 0 ? late : "x") for i in [0, 1] key=i as shape string
  resource routed = routed_src(p, depth(push(nav, p))) for p in ["/a"] key=p as shape string
  view
    text "ok"
"#,
        )
        .unwrap();
        let sites3 = crate::instance::SiteIndex::new(&plan3);
        let deps3 = sites3.deps();
        assert!(deps3.resource_family_args[0].is_empty());
        assert_eq!(deps3.resource_family_args[1].len(), 2);
        assert!(
            deps3.resource_family_args[1][0].is_constant(),
            "element-only arg reads no shared inputs"
        );
        assert_eq!(
            deps3
                .inputs(&deps3.resource_family_args[1][1])
                .collect::<Vec<_>>(),
            [Input::Resource(0)],
            "shared arg reads only the declared resource"
        );
        assert!(
            deps3.resource_args[4].opaque,
            "router transition verb in keyed-family arg must be opaque"
        );
    }

    #[test]
    fn resource_flags_ignore_value_changes_but_invalidate_on_presence_transitions() {
        let plan = contract::compile(
            r#"component App
  resource item = load() as shape string
  derive p = pending(item)
  derive c = current(item)
  derive f = failed(item)
  derive v = item
  view
    text `${p}:${c}:${f}:${v}`
"#,
        )
        .unwrap();
        let sites = crate::instance::SiteIndex::new(&plan);
        let deps = sites.deps();
        let strings = crate::vm::intern(&plan);
        fn mk_env<'a>(
            plan: &'a Plan,
            strings: &'a crate::vm::Strings,
            val: &'a [Option<Held>],
            pending: &'a [bool],
            current: &'a [bool],
        ) -> Env<'a> {
            Env {
                plan,
                strings,
                router: None,
                traversal: None,
                lists: None,
                format: None,
                #[cfg(not(target_arch = "wasm32"))]
                fold_accents: None,
                geometry: None,
                slots: &[],
                derives: &[],
                resources: val.into(),
                params: &[],
                frames: &[],
                now_ms: 0.0,
                pending_resources: pending.into(),
                current_resources: current.into(),
                failed_resources: (&[None][..]).into(),
                failed_why: (&[None][..]).into(),
                pending_mutations: &[],
                failed_mutations: &[],
                store_dependent_derives: &[],
                store_dependent_resources: (&[false][..]).into(),
                child_derives: None,
            }
        }
        let v1 = [Some(Held::new(Value::str("a")))];
        let v2 = [Some(Held::new(Value::str("b")))];
        let absent: [Option<Held>; 1] = [None];
        let false_flag = [false];

        // Some("a") -> Some("b") with unchanged flags invalidates only value readers.
        let seen_some = Seen::of(&mk_env(&plan, &strings, &v1, &false_flag, &false_flag));
        let changed_val = deps.changed(
            &seen_some,
            &mk_env(&plan, &strings, &v2, &false_flag, &false_flag),
        );
        assert!(!changed_val.intersects(&deps.derives[0].bits), "pending");
        assert!(!changed_val.intersects(&deps.derives[1].bits), "current");
        assert!(!changed_val.intersects(&deps.derives[2].bits), "failed");
        assert!(changed_val.intersects(&deps.derives[3].bits), "value");

        // None -> Some("a") and Some("a") -> None flip Pending trap state for all flags.
        let seen_none = Seen::of(&mk_env(&plan, &strings, &absent, &false_flag, &false_flag));
        let appeared = deps.changed(
            &seen_none,
            &mk_env(&plan, &strings, &v1, &false_flag, &false_flag),
        );
        let vanished = deps.changed(
            &seen_some,
            &mk_env(&plan, &strings, &absent, &false_flag, &false_flag),
        );
        for bits in [appeared, vanished] {
            assert!(bits.intersects(&deps.derives[0].bits), "pending presence");
            assert!(bits.intersects(&deps.derives[1].bits), "current presence");
            assert!(bits.intersects(&deps.derives[2].bits), "failed presence");
            assert!(bits.intersects(&deps.derives[3].bits), "value presence");
        }
    }
}

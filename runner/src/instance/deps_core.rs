//! Pure dependency-free fixed-point transitive read closure and 31-bit SMI mask
//! operations shared by [`super::deps`] and extracted to Lean via Charon/Aeneas
//! (`semantics/web-extract/`).

/// Direct root-bit and transitive edge summary for one expression, derive, or resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadNode {
    /// Dense root input bit indices directly read by this node.
    pub root_bits: Vec<usize>,
    /// Indices into the derive table referenced by this node.
    pub derives: Vec<usize>,
    /// Indices into the resource table referenced by this node.
    pub resources: Vec<usize>,
    /// Whether this node directly reads the evaluation clock.
    pub clock: bool,
    /// Whether an unrepresentable or frame-escaping read prevents partitioning.
    pub opaque: bool,
}

impl ReadNode {
    /// Empty, non-opaque node reading no inputs.
    pub fn empty() -> Self {
        Self {
            root_bits: Vec::new(),
            derives: Vec::new(),
            resources: Vec::new(),
            clock: false,
            opaque: false,
        }
    }

    /// Opaque node that prevents static partitioning.
    pub fn opaque() -> Self {
        Self {
            root_bits: Vec::new(),
            derives: Vec::new(),
            resources: Vec::new(),
            clock: false,
            opaque: true,
        }
    }
}

/// Output of fixed-point transitive closure down to dense root input bits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosureResult {
    /// Collected root input bit indices (may contain duplicates before bit-packing).
    pub root_bits: Vec<usize>,
    /// Whether the evaluation clock is transitively read.
    pub clock: bool,
    /// Whether any reachable node was opaque or referenced an out-of-range edge.
    pub opaque: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WorkItem {
    Derive(usize),
    Resource(usize),
}

fn push_edges(
    node: &ReadNode,
    derive_len: usize,
    resource_len: usize,
    out_bits: &mut Vec<usize>,
    work: &mut Vec<WorkItem>,
) -> bool {
    let mut i = 0;
    while i < node.root_bits.len() {
        out_bits.push(node.root_bits[i]);
        i += 1;
    }
    let mut di = 0;
    while di < node.derives.len() {
        let d = node.derives[di];
        if d >= derive_len {
            return false;
        }
        work.push(WorkItem::Derive(d));
        di += 1;
    }
    let mut ri = 0;
    while ri < node.resources.len() {
        let r = node.resources[ri];
        if r >= resource_len {
            return false;
        }
        work.push(WorkItem::Resource(r));
        ri += 1;
    }
    true
}

/// Compute the transitive closure of `start` over `derives` and `resources`.
///
/// Terminates in at most `derives.len() + resources.len()` node expansions because
/// each derive and resource index is marked visited before its edges are pushed.
pub fn deps_closure(
    start: &ReadNode,
    derives: &[ReadNode],
    resources: &[ReadNode],
) -> ClosureResult {
    if start.opaque {
        return ClosureResult {
            root_bits: Vec::new(),
            clock: false,
            opaque: true,
        };
    }
    let mut out_bits: Vec<usize> = Vec::new();
    let mut clock = start.clock;
    let mut seen_derives: Vec<bool> = vec![false; derives.len()];
    let mut seen_resources: Vec<bool> = vec![false; resources.len()];
    let mut work: Vec<WorkItem> = Vec::new();

    if !push_edges(
        start,
        derives.len(),
        resources.len(),
        &mut out_bits,
        &mut work,
    ) {
        return ClosureResult {
            root_bits: Vec::new(),
            clock: false,
            opaque: true,
        };
    }

    while let Some(item) = work.pop() {
        let node = match item {
            WorkItem::Derive(d) => {
                if seen_derives[d] {
                    continue;
                }
                seen_derives[d] = true;
                &derives[d]
            }
            WorkItem::Resource(r) => {
                if seen_resources[r] {
                    continue;
                }
                seen_resources[r] = true;
                &resources[r]
            }
        };
        if node.opaque {
            return ClosureResult {
                root_bits: Vec::new(),
                clock: false,
                opaque: true,
            };
        }
        if node.clock {
            clock = true;
        }
        if !push_edges(
            node,
            derives.len(),
            resources.len(),
            &mut out_bits,
            &mut work,
        ) {
            return ClosureResult {
                root_bits: Vec::new(),
                clock: false,
                opaque: true,
            };
        }
    }

    ClosureResult {
        root_bits: out_bits,
        clock,
        opaque: false,
    }
}

fn set_smi_bit(words: &mut Vec<u32>, bit: usize) {
    let wi = bit / 31;
    let shift = (bit % 31) as u32;
    while words.len() <= wi {
        words.push(0);
    }
    words[wi] |= 1u32 << shift;
}

/// Pack root input bit indices and an optional clock bit into dense 31-bit SMI words.
/// Returns `None` when `opaque` is true, and `Some(vec![])` when no bits are set.
pub fn pack_smi_words(
    bits: &[usize],
    clock: bool,
    clock_bit: usize,
    opaque: bool,
) -> Option<Vec<u32>> {
    if opaque {
        return None;
    }
    let mut words: Vec<u32> = Vec::new();
    let mut i = 0;
    while i < bits.len() {
        set_smi_bit(&mut words, bits[i]);
        i += 1;
    }
    if clock {
        set_smi_bit(&mut words, clock_bit);
    }
    while !words.is_empty() && words[words.len() - 1] == 0 {
        words.pop();
    }
    Some(words)
}

/// Whether a read mask `rd` overlaps a write mask `wr` (`None` means opaque,
/// `Some(&[])` means empty). Empty masks never overlap, even with opaque masks.
#[allow(dead_code)]
pub fn masks_overlap(rd: Option<&[u32]>, wr: Option<&[u32]>) -> bool {
    let rd_empty = match rd {
        Some(w) => w.is_empty(),
        None => false,
    };
    let wr_empty = match wr {
        Some(w) => w.is_empty(),
        None => false,
    };
    if rd_empty || wr_empty {
        return false;
    }
    let (Some(rw), Some(ww)) = (rd, wr) else {
        return true;
    };
    let len = if rw.len() < ww.len() {
        rw.len()
    } else {
        ww.len()
    };
    let mut i = 0;
    while i < len {
        if (rw[i] & ww[i]) != 0 {
            return true;
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closure_follows_derives_resources_and_cycles_without_looping() {
        let derives = vec![
            ReadNode {
                root_bits: vec![1],
                derives: vec![1],
                resources: vec![],
                clock: false,
                opaque: false,
            },
            ReadNode {
                root_bits: vec![],
                derives: vec![0],
                resources: vec![0],
                clock: true,
                opaque: false,
            },
        ];
        let resources = vec![ReadNode {
            root_bits: vec![3, 31],
            derives: vec![],
            resources: vec![],
            clock: false,
            opaque: false,
        }];
        let start = ReadNode {
            root_bits: vec![0],
            derives: vec![0],
            resources: vec![],
            clock: false,
            opaque: false,
        };
        let res = deps_closure(&start, &derives, &resources);
        assert!(!res.opaque);
        assert!(res.clock);
        let packed = pack_smi_words(&res.root_bits, res.clock, 62, res.opaque).unwrap();
        assert_eq!(packed, vec![(1 << 0) | (1 << 1) | (1 << 3), 1 << 0, 1 << 0]);
    }

    #[test]
    fn closure_ignores_unreachable_opaque_nodes_and_flags_reachable_ones() {
        let derives = vec![
            ReadNode {
                root_bits: vec![2],
                derives: vec![],
                resources: vec![],
                clock: false,
                opaque: false,
            },
            ReadNode::opaque(),
        ];
        let clean = ReadNode {
            root_bits: vec![],
            derives: vec![0],
            resources: vec![],
            clock: false,
            opaque: false,
        };
        let r0 = deps_closure(&clean, &derives, &[]);
        assert!(!r0.opaque);
        assert_eq!(
            pack_smi_words(&r0.root_bits, r0.clock, 4, r0.opaque),
            Some(vec![1 << 2])
        );

        let dirty = ReadNode {
            root_bits: vec![],
            derives: vec![1],
            resources: vec![],
            clock: false,
            opaque: false,
        };
        let r1 = deps_closure(&dirty, &derives, &[]);
        assert!(r1.opaque);
        assert_eq!(pack_smi_words(&r1.root_bits, r1.clock, 4, r1.opaque), None);
    }

    #[test]
    fn overlap_handles_empty_opaque_and_multiword_masks() {
        assert!(!masks_overlap(Some(&[]), None));
        assert!(!masks_overlap(None, Some(&[])));
        assert!(masks_overlap(None, Some(&[1])));
        assert!(masks_overlap(Some(&[1]), None));
        assert!(!masks_overlap(Some(&[1, 0]), Some(&[2, 1])));
        assert!(masks_overlap(Some(&[0, 4]), Some(&[1, 4])));
    }
}

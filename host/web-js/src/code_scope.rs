use std::collections::{BTreeMap, BTreeSet};

/// What names a body may read, from where it is compiled.
#[derive(Clone, Default)]
pub struct Scope {
    /// JavaScript label, evaluated only in the trap catch; whether it poisons a tree update.
    pub evaluation: Option<(String, bool)>,
    /// JavaScript getters for the enclosing region frames, innermost last:
    /// (item, index, bound).
    pub frames: Vec<Frame>,
    /// Arm-owned derives are lexical bindings. Their local names are independent of the plan row.
    pub local_derives: std::rc::Rc<BTreeMap<usize, (String, usize)>>,
    /// Enclosing status-owner elements: node index -> (local element name, scope depth).
    pub status_owners: std::rc::Rc<BTreeMap<u32, (String, usize)>>,
    /// Emit root getters, handlers and literals as operands a shared body can take as arguments.
    pub capture: bool,
    /// Sites after variable-length slot content have no fixed offset from the enclosing mount.
    pub capture_sites: bool,
    /// Whether this is an action body (writes and commands are allowed).
    pub action: bool,
    /// A shared at-read body accepts its reader's budget.
    pub unsettled: bool,
    /// The JavaScript object holding the row slots in force (LLP 1017 P4c:
    /// a slot owned by a `for` lives on its row), by slot index.
    pub rows: Option<String>,
    /// Row slots available in this scope, excluding slots owned by descendants.
    pub row_slots: BTreeSet<usize>,
    /// Enclosing arms whose owned state, resources and mutations live on `rows`.
    pub owned_arms: BTreeSet<u32>,
    /// The JavaScript expression of the instance path in force, where the
    /// plan has a child's resource (LLP 1035.005.004 D8): each region
    /// crossed, with its arm or its row's key.
    pub path: Option<String>,
}

impl Scope {
    pub fn operand(&self, js: String) -> String {
        if self.capture {
            format!("\0v:{js}\0")
        } else {
            js
        }
    }

    pub(crate) fn row_member(&self, rows: &str, name: String) -> String {
        if self.capture {
            format!(
                "{rows}[{}]",
                self.operand(serde_json::to_string(&name).unwrap())
            )
        } else {
            format!("{rows}.{name}")
        }
    }

    pub fn derive(&self, i: usize) -> String {
        match self.local_derives.get(&i) {
            Some((name, depth)) if self.capture && *depth > 0 => binder_ref(*depth, "d_L", name),
            Some((name, _)) => name.clone(),
            None => self.operand(format!("d_{i}")),
        }
    }

    pub(crate) fn frame_binding(&self, name: &str, depth: usize) -> String {
        if self.capture && depth > 0 {
            binder_ref(depth, name, "")
        } else {
            name.to_string()
        }
    }

    pub(crate) fn each_index(&self, region: exact_plan::RegionsId) -> Option<String> {
        let f = self
            .frames
            .iter()
            .rev()
            .find(|f| f.region == Some(region))?;
        Some(self.frame_binding(f.index.as_deref()?, f.depth))
    }

    pub(crate) fn status_owner(&self, node: u32) -> String {
        match self.status_owners.get(&node) {
            Some((name, depth)) if self.capture && *depth > 0 => lexical_operand(name, *depth),
            Some((name, _)) => name.clone(),
            None => format!("e{node}"),
        }
    }
}

/// A nested mount may take this binding as an argument up to its declaring scope.
pub(crate) fn lexical_operand(name: &str, depth: usize) -> String {
    format!("\0l{depth}:{name}\0")
}

/// A depth-indexed lexical binder declared at `depth` (`templates.rs` normalizes
/// declarations inside a shared mount to relative depths and shifts inlined copies).
pub(crate) fn binder_decl(depth: usize, prefix: &str, suffix: &str) -> String {
    format!("\0D{depth}:{prefix}:{suffix}\0")
}

/// A reference to a depth-indexed lexical binder declared at `depth`.
pub(crate) fn binder_ref(depth: usize, prefix: &str, suffix: &str) -> String {
    format!("\0R{depth}:{prefix}:{suffix}\0")
}

/// Signals and settled derives ignore arguments. An at-read derive charges
/// its caller's budget and reports the instruction that read it.
pub(crate) fn getter_args(capture: bool, shared: bool, pc: Option<&str>) -> String {
    if capture {
        let op = if shared { 'b' } else { 'g' };
        format!("\0{op}:{}\0", pc.unwrap_or(""))
    } else if let Some(pc) = pc {
        let budget = if shared { "$budget" } else { "undefined" };
        format!("({budget},{pc})")
    } else {
        "()".into()
    }
}

/// One region frame's getters.
#[derive(Clone, Default)]
pub struct Frame {
    pub item: Option<String>,
    pub index: Option<String>,
    pub bound: Option<String>,
    /// Lexical scope depth declaring this frame's bindings (`templates.rs`), or 0 when local.
    pub depth: usize,
    /// Enclosing `each` region, for matching stack loops (`navigation::split_marker`).
    pub region: Option<exact_plan::RegionsId>,
}

/// A step from a resource's value toward a text it shows: a record's field, or every element of the list a `for` row
/// iterates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Step {
    Field(usize),
    Each,
}

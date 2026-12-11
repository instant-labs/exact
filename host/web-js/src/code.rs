//! Plan bytecode → JavaScript.
//!
//! The VM (`runner/src/vm.rs`) is a stack machine with forward jumps only, so
//! a body translates one instruction at a time: straight-line code builds
//! expressions on a symbolic stack; at a jump, a label or a side effect the
//! stack is flushed to registers (`s0`, `s1`, …, one per depth), and a
//! forward jump is a `break` out of a labeled block that ends at its target.
//! Locals are `l<index>` (the VM's absolute locals index). A `Map`/`Filter`
//! callback body is its own arrow function over `l<base>`, `l<base+1>`.
//!
//! Values: numbers, strings and bools are JavaScript's; a record or list is
//! an array; `none` is `null` and `some(x)` is `x` (the checker refuses an
//! option directly inside an option, LLP 1090 D2); unit is `null`.
//!
//! The runner's evaluation bounds (LLP 1090 D1, D3) are checked where the VM
//! checks them, in its order: a body with a list step (a `Map`, `Filter`,
//! `join`, or a list builder, LLP 1088 §9.1) is *metered*, its function
//! counting steps in a local `$s` from 0,
//! so each call is one evaluation; a `Map`/`Filter` is a loop that steps and
//! sums its result's extent; a `Record`/`List` is `K`, a `Concat` `cc`, and
//! the roster's string builders take their pc (budget.js).

use exact_plan::{Opcode, Plan, Stdlib};
use exact_runner::vm::{instructions, Instruction};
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

/// Runtime names the generated code uses (for the import lists).
#[derive(Default)]
pub struct Uses {
    /// Resource fields read as Markdown, also prepared before an unopened view mounts: the resource, then the steps to
    /// the text.
    pub markdown_paths: BTreeSet<(usize, Vec<Step>)>,
    pub names: BTreeSet<String>,
    /// The host commands the plan's actions name (LLP 1047.002 D1): the ones
    /// commands.js exports are imported from it by name and handed to the
    /// runtime, so a command no action names is never linked.
    pub commands: BTreeSet<String>,
    /// budget.js's (LLP 1090 D3).
    pub budget: BTreeSet<String>,
    /// How many times generated code named one of budget.js's: a body
    /// that named none cannot trap.
    pub metered: usize,
    /// Whether any evaluation in this plan can throw a commit-refusing trap.
    pub commit_trap: bool,
    /// Module-scope constants, by name: JavaScript built once from the plan
    /// that many sites share (LLP 1071 §7, generated code at scale).
    pub consts: BTreeMap<String, String>,
    /// The constants `share` made, by value.
    pub shared: BTreeMap<String, String>,
    /// Translated shared `Plan.fns` helper definitions, keyed by row index
    /// (ascending order is callee-first, LLP 1005 §2).
    pub fns: BTreeMap<usize, crate::fns::FnDef>,
}

impl Uses {
    pub fn rt(&mut self, name: &str) -> String {
        self.names.insert(name.to_string());
        name.to_string()
    }

    pub fn budget(&mut self, name: &str) -> String {
        self.metered += 1;
        self.budget.insert(name.to_string());
        name.to_string()
    }

    /// `name`, a module-scope constant of `value`'s JavaScript (built once).
    pub fn constant(&mut self, name: &str, value: impl FnOnce() -> String) -> String {
        self.consts.entry(name.to_string()).or_insert_with(value);
        name.to_string()
    }

    /// `value`'s JavaScript as a module-scope constant, one per distinct
    /// value (`$$<kind><n>`, a name no other generated code takes).
    pub fn share(&mut self, kind: char, value: String) -> String {
        if let Some(name) = self.shared.get(&value) {
            return name.clone();
        }
        let name = format!("$${kind}{}", self.shared.len());
        self.consts.insert(name.clone(), value.clone());
        self.shared.insert(value, name.clone());
        name
    }
}

pub use crate::fns::touches_rows;
use crate::fns::{checked, metered, stepped};

/// Whether evaluating `code` (including transitive unsettled rows) can throw a VM `Trap`.
pub(crate) fn row_can_trap(plan: &Plan, code: &[u8]) -> bool {
    exact_runner::vm::transitive_instructions(plan, code)
        .flatten()
        .any(|i| match i.op {
            Opcode::Map
            | Opcode::Filter
            | Opcode::Record
            | Opcode::List
            | Opcode::Concat
            | Opcode::NativeProps
            | Opcode::CallFn => true,
            Opcode::LoadDerive => plan.at_read_body(i.args[0] as u32).is_some(),
            Opcode::Call => Stdlib::from_wire(i.args[0] as u8)
                .is_some_and(|f| f == Stdlib::Join || stepped(f as u64) || checked(f)),
            _ => false,
        })
}

/// A JavaScript function expression for `code` (`() => …`, or `(p0, …) =>`
/// with `params` parameters).
pub fn function(
    plan: &Plan,
    code: &[u8],
    scope: &Scope,
    params: usize,
    uses: &mut Uses,
) -> Result<String, String> {
    let ins: Vec<Instruction> = instructions(code)
        .collect::<Result<_, _>>()
        .map_err(|t| format!("malformed code: {t:?}"))?;
    let before = uses.metered;
    let loads = ins
        .iter()
        .filter(|i| i.op == Opcode::LoadDerive && plan.at_read_body(i.args[0] as u32).is_some())
        .count();
    let fn_budget = crate::fns::calls_budgeted_fn(plan, &ins);
    let shared = scope.unsettled || fn_budget || loads > 1 || loads != 0 && metered(&ins);
    let mut t = Translator {
        shared,
        plan,
        scope,
        uses,
        code_len: code.len(),
        out: String::new(),
        stack: Vec::new(),
        max_depth: 0,
        locals: 0,
        max_local: None,
        base_local: 0,
        value_fn: false,
        fn_limit: None,
        fn_depth: 0,
    };
    let body = t.range(&ins, 0, ins.len())?;
    let ps: Vec<String> = (0..params).map(|i| format!("p{i}")).collect();
    let head = format!("({})", ps.join(","));
    if shared || metered(&ins) {
        let out = t.out.strip_suffix("return;").unwrap_or(&t.out);
        let ret = match body {
            Body::Expr(e) => format!("return {e};"),
            Body::Stmts => String::new(),
        };
        let (head, init) = if scope.unsettled {
            ("($budget)".to_string(), "")
        } else if shared {
            (head, "let $budget={s:0,n:0,d:0};")
        } else {
            (head, "let $s=0;")
        };
        let f = format!("{head}=>{{{init}{}{out}{ret}}}", t.decls());
        return Ok(evaluated(f, scope, before, uses));
    }
    let f = wrap(&head, &t, body);
    Ok(evaluated(f, scope, before, uses))
}

/// `code` as one JavaScript expression evaluated where it is written: the
/// expression itself for straight-line code, else an immediately called
/// function.
pub fn expression(
    plan: &Plan,
    code: &[u8],
    scope: &Scope,
    uses: &mut Uses,
) -> Result<String, String> {
    let f = function(plan, code, scope, 0, uses)?;
    Ok(called_expression(f))
}

pub fn called_expression(f: String) -> String {
    match f.strip_prefix("()=>") {
        Some(e) if !e.starts_with('{') => e.to_string(),
        _ => format!("({f})()"),
    }
}

pub fn evaluated(f: String, scope: &Scope, before: usize, uses: &mut Uses) -> String {
    let Some((label, instance)) = &scope.evaluation else {
        return f;
    };
    if uses.metered == before {
        return f;
    }
    let guard = uses.budget("$E");
    uses.commit_trap = true;
    let (head, body) = f.split_once("=>").expect("function");
    let body = if body.starts_with('{') {
        body[1..body.len() - 1].to_string()
    } else {
        format!("return {body};")
    };
    format!(
        "{head}=>{{try{{{body}}}catch($e){{{guard}($e,{label},{});}}}}",
        *instance as u8
    )
}

/// A scope whose label is only constructed if this evaluation traps.
pub fn evaluation(scope: &Scope, label: String, instance: bool) -> Scope {
    Scope {
        evaluation: Some((
            scope.operand(serde_json::to_string(&label).unwrap()),
            instance,
        )),
        ..scope.clone()
    }
}

fn wrap(head: &str, t: &Translator<'_>, body: Body) -> String {
    match body {
        Body::Expr(e) if t.out.is_empty() => format!("{head}=>{}", paren_object(&e)),
        _ => {
            let out = t.out.strip_suffix("return;").unwrap_or(&t.out);
            format!("{head}=>{{{}{out}}}", t.decls())
        }
    }
}

pub(crate) fn paren_object(e: &str) -> String {
    if e.starts_with('{') {
        format!("({e})")
    } else {
        e.to_string()
    }
}

pub(crate) enum Body {
    /// Straight-line code whose whole result is one expression.
    Expr(String),
    /// Statements were written to `out` (ending in a return or not).
    Stmts,
}

pub(crate) struct Translator<'a> {
    shared: bool,
    plan: &'a Plan,
    scope: &'a Scope,
    uses: &'a mut Uses,
    code_len: usize,
    out: String,
    stack: Vec<String>,
    max_depth: usize,
    locals: u16,
    max_local: Option<u16>,
    base_local: u16,
    value_fn: bool,
    fn_limit: Option<usize>,
    fn_depth: usize,
}

#[derive(Clone, Copy)]
struct Ternary {
    then_from: usize,
    then_to: usize,
    else_from: usize,
    else_to: usize,
    drops: u16,
}

#[derive(Clone, Copy)]
enum TernaryState {
    Unchecked,
    Rejected,
    Valid(Ternary),
}

/// Linear-time recognizer for pure two-way choices (`JumpIfFalse else_pc;
/// <then>; Jump join_pc; <else>`) over `ins[from..to]` (#2745, #2968).
struct TernaryScan<'a> {
    plan: &'a Plan,
    ins: &'a [Instruction],
    from: usize,
    to: usize,
    end_pc: usize,
    jump_sources: Vec<(usize, usize)>,
    memo: Vec<TernaryState>,
    ternaries: BTreeMap<usize, Ternary>,
}

impl<'a> TernaryScan<'a> {
    fn new(plan: &'a Plan, ins: &'a [Instruction], from: usize, to: usize, end_pc: usize) -> Self {
        let len = to - from;
        let mut jump_sources = vec![(usize::MAX, 0); len];
        let mut i = from;
        while i < to {
            let x = &ins[i];
            match x.op {
                Opcode::Jump | Opcode::JumpIfFalse | Opcode::JumpIfNone => {
                    let target = x.args[0] as usize;
                    if let Ok(rel) = ins[from..to].binary_search_by_key(&target, |inst| inst.pc) {
                        let entry = &mut jump_sources[rel];
                        entry.0 = entry.0.min(x.pc);
                        entry.1 = entry.1.max(x.pc);
                    }
                }
                Opcode::Map | Opcode::Filter => {
                    let end = x.args[0] as usize;
                    while i + 1 < to && ins[i + 1].pc < end {
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        Self {
            plan,
            ins,
            from,
            to,
            end_pc,
            jump_sources,
            memo: vec![TernaryState::Unchecked; len],
            ternaries: BTreeMap::new(),
        }
    }

    fn index_of(&self, lo: usize, pc: usize) -> Option<usize> {
        self.ins[lo..self.to]
            .binary_search_by_key(&pc, |x| x.pc)
            .ok()
            .map(|rel| lo + rel)
    }

    fn ternary_in(&mut self, i: usize, limit_to: usize) -> Option<Ternary> {
        self.intrinsic(i).filter(|t| t.else_to <= limit_to)
    }

    fn intrinsic(&mut self, i: usize) -> Option<Ternary> {
        let slot = i - self.from;
        match self.memo[slot] {
            TernaryState::Valid(t) => return Some(t),
            TernaryState::Rejected => return None,
            TernaryState::Unchecked => {}
        }
        let result = self.compute(i);
        self.memo[slot] = match result {
            Some(t) => {
                self.ternaries.insert(i, t);
                TernaryState::Valid(t)
            }
            None => TernaryState::Rejected,
        };
        result
    }

    fn compute(&mut self, i: usize) -> Option<Ternary> {
        if self.ins[i].op != Opcode::JumpIfFalse {
            return None;
        }
        let else_pc = self.ins[i].args[0] as usize;
        let else_idx = self.index_of(i + 1, else_pc)?;
        if else_idx < i + 2 {
            return None;
        }
        let jump_idx = else_idx - 1;
        if self.ins[jump_idx].op != Opcode::Jump {
            return None;
        }
        let join_pc = self.ins[jump_idx].args[0] as usize;
        if join_pc <= else_pc {
            return None;
        }
        let join_idx = if let Some(idx) = self.index_of(else_idx, join_pc) {
            idx
        } else if join_pc == self.end_pc {
            self.to
        } else {
            return None;
        };
        if join_idx <= else_idx {
            return None;
        }
        // Reject any jump entering the middle of the ternary from outside it.
        let cond_pc = self.ins[i].pc;
        let (e_lo, e_hi) = self.jump_sources[else_idx - self.from];
        if e_lo != cond_pc || e_hi != cond_pc {
            return None;
        }
        let (j_lo, j_hi) = self.jump_sources[jump_idx - self.from];
        if j_lo != usize::MAX && (j_lo <= cond_pc || j_hi >= join_pc) {
            return None;
        }
        let (then_drops, t_lo, t_hi) = self.expr_arm_drops(i + 1, jump_idx, true)?;
        if t_lo != usize::MAX && (t_lo <= cond_pc || t_hi >= join_pc) {
            return None;
        }
        let (else_drops, el_lo, el_hi) = self.expr_arm_drops(else_idx, join_idx, false)?;
        if el_lo != usize::MAX && (el_lo <= cond_pc || el_hi >= join_pc) {
            return None;
        }
        if then_drops != else_drops {
            return None;
        }
        Some(Ternary {
            then_from: i + 1,
            then_to: jump_idx,
            else_from: else_idx,
            else_to: join_idx,
            drops: then_drops,
        })
    }

    /// Single-expression arm check returning `(drops, min_jump_src, max_jump_src)`.
    fn expr_arm_drops(
        &mut self,
        arm_from: usize,
        arm_to: usize,
        check_first_jump: bool,
    ) -> Option<(u16, usize, usize)> {
        let mut depth: usize = 0;
        let mut drops: u16 = 0;
        let mut min_src = usize::MAX;
        let mut max_src = 0;
        let mut i = arm_from;
        while i < arm_to {
            if i > arm_from || check_first_jump {
                let (lo, hi) = self.jump_sources[i - self.from];
                min_src = min_src.min(lo);
                max_src = max_src.max(hi);
            }
            let x = &self.ins[i];
            match x.op {
                Opcode::Number
                | Opcode::Bool
                | Opcode::Str
                | Opcode::None
                | Opcode::Unit
                | Opcode::LoadSlot
                | Opcode::LoadDerive
                | Opcode::LoadResource
                | Opcode::LoadParam
                | Opcode::LoadItem
                | Opcode::LoadIndex
                | Opcode::LoadBound
                | Opcode::LoadLocal
                | Opcode::PendingResource
                | Opcode::CurrentResource
                | Opcode::FailedMutation
                | Opcode::FailureMutation
                | Opcode::FailedResource
                | Opcode::FailureResource
                | Opcode::PendingMutation => depth += 1,
                Opcode::Some | Opcode::Unwrap | Opcode::Field | Opcode::Not | Opcode::Neg => {
                    if depth < 1 {
                        return None;
                    }
                }
                Opcode::Add
                | Opcode::Concat
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Rem
                | Opcode::Lt
                | Opcode::Le
                | Opcode::Gt
                | Opcode::Ge
                | Opcode::Eq
                | Opcode::Ne => {
                    if depth < 2 {
                        return None;
                    }
                    depth -= 1;
                }
                Opcode::Record => {
                    let n = self.plan.types.get(x.args[0] as usize)?.fields.len as usize;
                    if depth < n {
                        return None;
                    }
                    depth = depth - n + 1;
                }
                Opcode::List => {
                    let n = x.args[0] as usize;
                    if depth < n {
                        return None;
                    }
                    depth = depth - n + 1;
                }
                Opcode::NativeProps => {
                    let n = (x.args[0] as usize).checked_mul(2)?;
                    if depth < n {
                        return None;
                    }
                    depth = depth - n + 1;
                }
                Opcode::Call => {
                    let f = Stdlib::from_wire(x.args[0] as u8)?;
                    if f == Stdlib::Join || stepped(f as u64) {
                        return None;
                    }
                    let n = f.arity();
                    if depth < n {
                        return None;
                    }
                    depth = depth - n + 1;
                }
                Opcode::DropLocal => drops = drops.checked_add(1)?,
                Opcode::JumpIfFalse => {
                    if depth < 1 {
                        return None;
                    }
                    depth -= 1;
                    let nested = self.ternary_in(i, arm_to)?;
                    depth += 1;
                    drops = drops.checked_add(nested.drops)?;
                    i = nested.else_to;
                    continue;
                }
                Opcode::CallFn => {
                    let fn_idx = x.args[0] as usize;
                    if fn_idx >= self.plan.fn_count()
                        || crate::fns::fn_uses_caller_scope(self.plan, fn_idx)
                    {
                        return None;
                    }
                    depth += 1;
                }
                Opcode::Jump
                | Opcode::JumpIfNone
                | Opcode::Pop
                | Opcode::BindLocal
                | Opcode::Map
                | Opcode::Filter
                | Opcode::StoreSlot
                | Opcode::Command
                | Opcode::Refresh
                | Opcode::Return
                | Opcode::Send => return None,
            }
            i += 1;
        }
        (depth == 1).then_some((drops, min_src, max_src))
    }
}

fn reg(d: usize) -> String {
    format!("s{d}")
}

impl<'a> Translator<'a> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_fn(
        shared: bool,
        plan: &'a Plan,
        scope: &'a Scope,
        uses: &'a mut Uses,
        code_len: usize,
        arity: u16,
        fn_limit: Option<usize>,
        fn_depth: usize,
    ) -> Self {
        Self {
            shared,
            plan,
            scope,
            uses,
            code_len,
            out: String::new(),
            stack: Vec::new(),
            max_depth: 0,
            locals: arity,
            max_local: None,
            base_local: arity,
            value_fn: true,
            fn_limit,
            fn_depth,
        }
    }

    pub(crate) fn out_is_empty(&self) -> bool {
        self.out.is_empty()
    }

    pub(crate) fn out(&self) -> &str {
        &self.out
    }

    pub(crate) fn decls(&self) -> String {
        let used = |r: &String| self.out.contains(&format!("{r}="));
        let mut names: Vec<String> = (0..self.max_depth).map(reg).filter(used).collect();
        if let Some(m) = self.max_local {
            names.extend((self.base_local..=m).map(|k| format!("l{k}")));
        }
        if names.is_empty() {
            String::new()
        } else {
            format!("let {};", names.join(","))
        }
    }

    /// Resource `i`'s reader: the root's `r_<i>`, or a child's on the
    /// instance in force (LLP 1035.005.004 D1).
    fn resource(&self, i: u64) -> Result<String, String> {
        if self.plan.resources[i as usize].owner.is_none() {
            return Ok(self.scope.operand(format!("r_{i}")));
        }
        let rows = (self.scope.rows.as_ref())
            .ok_or("a child's resource read with no instance in force")?;
        Ok(self.scope.row_member(rows, format!("r{i}")))
    }

    /// Mutation `i`'s object: the root's `m_<i>`, or a child's, the
    /// instance's in force (LLP 1035.005.004 D6).
    fn mutation(&self, i: u64) -> Result<String, String> {
        if self.plan.mutations[i as usize].owner.is_none() {
            return Ok(self.scope.operand(format!("m_{i}")));
        }
        let rows = (self.scope.rows.as_ref())
            .ok_or("a child's mutation used with no instance in force")?;
        Ok(self.scope.row_member(rows, format!("m{i}")))
    }

    fn push(&mut self, e: String) {
        self.stack.push(e);
        self.max_depth = self.max_depth.max(self.stack.len());
    }

    fn pop(&mut self) -> Result<String, String> {
        self.stack
            .pop()
            .ok_or_else(|| "stack underflow".to_string())
    }

    fn popn(&mut self, n: usize) -> Result<Vec<String>, String> {
        if self.stack.len() < n {
            return Err("stack underflow".into());
        }
        Ok(self.stack.split_off(self.stack.len() - n))
    }

    /// Materialize every symbolic entry into its register.
    fn flush(&mut self) {
        for (d, e) in self.stack.iter_mut().enumerate() {
            let r = reg(d);
            if *e != r {
                self.out.push_str(&format!("{r}={e};"));
                *e = r;
            }
        }
    }

    fn registers(&mut self, depth: usize) {
        self.stack = (0..depth).map(reg).collect();
        self.max_depth = self.max_depth.max(depth);
    }

    pub(crate) fn range(
        &mut self,
        ins: &[Instruction],
        from: usize,
        to: usize,
    ) -> Result<Body, String> {
        let end_pc = ins.get(to).map(|i| i.pc).unwrap_or(self.code_len);
        // Top-level jumps and pure ternaries of this range (callback bodies are their own).
        let mut scan = ins[from..to]
            .iter()
            .any(|x| x.op == Opcode::JumpIfFalse)
            .then(|| TernaryScan::new(self.plan, ins, from, to, end_pc));
        let mut targets: Vec<(usize, usize)> = Vec::new(); // (start pc, target pc)
        let mut i = from;
        while i < to {
            let x = &ins[i];
            match x.op {
                Opcode::JumpIfFalse => {
                    if let Some(t) = scan.as_mut().and_then(|s| s.ternary_in(i, to)) {
                        i = t.else_to;
                        continue;
                    }
                    let target = x.args[0] as usize;
                    match targets.iter_mut().find(|(_, t)| *t == target) {
                        Some(e) => e.0 = e.0.min(x.pc),
                        None => targets.push((x.pc, target)),
                    }
                }
                Opcode::Jump | Opcode::JumpIfNone => {
                    let target = x.args[0] as usize;
                    match targets.iter_mut().find(|(_, t)| *t == target) {
                        Some(e) => e.0 = e.0.min(x.pc),
                        None => targets.push((x.pc, target)),
                    }
                }
                Opcode::Map | Opcode::Filter => {
                    let end = x.args[0] as usize;
                    while i + 1 < to && ins[i + 1].pc < end {
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        // Laminar: a block that starts inside another and ends after it
        // opens where the other opens instead.
        loop {
            let mut changed = false;
            for a in 0..targets.len() {
                for b in 0..targets.len() {
                    let (sa, ta) = targets[a];
                    let (sb, tb) = targets[b];
                    if sa < sb && sb < ta && ta < tb {
                        targets[b].0 = sa;
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let empty = BTreeMap::new();
        let ternaries = scan.as_ref().map_or(&empty, |s| &s.ternaries);
        self.emit_range(ins, from, to, end_pc, ternaries, &targets)
    }

    fn emit_range(
        &mut self,
        ins: &[Instruction],
        from: usize,
        to: usize,
        end_pc: usize,
        ternaries: &BTreeMap<usize, Ternary>,
        targets: &[(usize, usize)],
    ) -> Result<Body, String> {
        // A block's label is its place among the function's blocks. A ternary's arm has none of its own (`targets` is
        // empty there): a jump in it makes the arm statements, and the choice is emitted as those instead.
        let label = |t: usize| match targets.iter().position(|(_, target)| *target == t) {
            Some(n) => format!("L{n}"),
            None => format!("L{t}"),
        };
        let mut depth_at: Vec<(usize, usize, u16)> = Vec::new(); // target, depth, locals
        let mut dead = false;
        let mut i = from;
        while i < to {
            let x = ins[i];
            if !targets.is_empty() {
                // Close blocks ending here, then open blocks starting here.
                let closing: Vec<usize> = targets
                    .iter()
                    .filter(|(_, t)| *t == x.pc)
                    .map(|(_, t)| *t)
                    .collect();
                if !closing.is_empty() {
                    let recorded = depth_at.iter().find(|(t, _, _)| *t == x.pc).copied();
                    if dead {
                        let (_, d, l) = recorded.ok_or("unreached label")?;
                        self.registers(d);
                        self.locals = l;
                    } else {
                        self.flush();
                    }
                    for _ in &closing {
                        self.out.push('}');
                    }
                    dead = false;
                }
                let mut opening: Vec<(usize, usize)> = targets
                    .iter()
                    .filter(|(s, _)| *s == x.pc)
                    .copied()
                    .collect();
                opening.sort_by_key(|e| std::cmp::Reverse(e.1));
                for (_, t) in &opening {
                    self.out.push_str(&format!("{}:{{", label(*t)));
                }
            }
            if dead {
                return Err(format!("unreachable code at pc {}", x.pc));
            }
            let mut record = |me: &mut Self, target: usize| {
                depth_at.push((target, me.stack.len(), me.locals));
            };
            match x.op {
                Opcode::Number => self.push(self.scope.operand(number(x.number))),
                Opcode::Bool => self.push(
                    self.scope
                        .operand(if x.args[0] != 0 { "!0" } else { "!1" }.into()),
                ),
                Opcode::Str => {
                    let s = self.plan.str(exact_plan::StrId(x.args[0] as u32));
                    let s = serde_json::to_string(s).unwrap();
                    // A long one (an icon's path) once, however many sites read it.
                    let s = if s.len() >= LONG_STRING {
                        self.uses.share('s', s)
                    } else {
                        s
                    };
                    self.push(self.scope.operand(s))
                }
                Opcode::None | Opcode::Unit => self.push("null".into()),
                Opcode::Some | Opcode::Unwrap => {}
                Opcode::LoadSlot => {
                    let slot = &self.plan.slots[x.args[0] as usize];
                    let getter = if slot.owner.is_some() {
                        let rows = self
                            .scope
                            .rows
                            .clone()
                            .ok_or("a row slot read with no row in force")?;
                        format!("{rows}[{}]", self.scope.operand(x.args[0].to_string()))
                    } else {
                        self.scope.operand(format!("s_{}", x.args[0]))
                    };
                    let args = getter_args(self.scope.capture, self.shared, None);
                    self.push(format!("{getter}{args}"))
                }
                Opcode::LoadDerive => {
                    let id = x.args[0] as u32;
                    if self.plan.at_read_body(id).is_some() {
                        self.uses.budget("$atRead");
                        let pc = x.pc.to_string();
                        let args = getter_args(self.scope.capture, self.shared, Some(&pc));
                        self.push(format!("{}{args}", self.scope.derive(id as usize)));
                    } else if let Some(row) = self.plan.cached_body(id) {
                        if row_can_trap(self.plan, self.plan.code(row.body)) {
                            self.uses.metered += 1;
                        }
                        let args = getter_args(self.scope.capture, self.shared, None);
                        if self.scope.action && row.owner.is_some() {
                            let rows = self
                                .scope
                                .rows
                                .clone()
                                .ok_or("a row derive read with no row in force")?;
                            let key = self.scope.operand(format!("\"d{id}\""));
                            self.push(format!("{rows}[{key}]{args}"));
                        } else {
                            self.push(format!("{}{args}", self.scope.derive(id as usize)));
                        }
                    } else {
                        let args = getter_args(self.scope.capture, self.shared, None);
                        self.push(format!("{}{args}", self.scope.derive(id as usize)));
                    }
                }
                Opcode::LoadResource => {
                    let r = self.resource(x.args[0])?;
                    self.push(format!("{r}()"))
                }
                Opcode::LoadParam => self.push(format!("p{}", x.args[0])),
                Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound => {
                    let d = x.args[0] as usize;
                    let f = self
                        .scope
                        .frames
                        .len()
                        .checked_sub(d + 1)
                        .and_then(|i| self.scope.frames.get(i))
                        .ok_or("a frame read outside its region")?;
                    let g = match x.op {
                        Opcode::LoadItem => &f.item,
                        Opcode::LoadIndex => &f.index,
                        _ => &f.bound,
                    }
                    .as_deref()
                    .ok_or("a frame read the frame does not hold")?;
                    let g = self.scope.frame_binding(g, f.depth);
                    self.push(format!("{g}()"))
                }
                Opcode::Field => {
                    let e = self.pop()?;
                    self.push(format!("{e}[{}]", x.args[0]))
                }
                Opcode::Record => {
                    let n = self.plan.types[x.args[0] as usize].fields.len as usize;
                    let f = self.popn(n)?;
                    let k = self.uses.budget("K");
                    self.push(format!("{k}([{}],{})", f.join(","), x.pc))
                }
                Opcode::List => {
                    let f = self.popn(x.args[0] as usize)?;
                    let k = self.uses.budget("K");
                    self.push(format!("{k}([{}],{})", f.join(","), x.pc))
                }
                Opcode::Add => self.bin("+")?,
                Opcode::Concat => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let cc = self.uses.budget("cc");
                    self.push(format!("{cc}({a},{b},{})", x.pc))
                }
                Opcode::Sub => self.bin("-")?,
                Opcode::Mul => self.bin("*")?,
                Opcode::Div => self.bin("/")?,
                Opcode::Rem => self.bin("%")?,
                Opcode::Lt => self.bin("<")?,
                Opcode::Le => self.bin("<=")?,
                Opcode::Gt => self.bin(">")?,
                Opcode::Ge => self.bin(">=")?,
                Opcode::Eq | Opcode::Ne => {
                    let b = self.pop()?;
                    let a = self.pop()?;
                    let not = x.op == Opcode::Ne;
                    if primitive(&a) || primitive(&b) {
                        self.push(format!("({a}{}{b})", if not { "!==" } else { "===" }))
                    } else {
                        let eq = self.uses.rt("equal");
                        self.push(format!("{}{eq}({a},{b})", if not { "!" } else { "" }))
                    }
                }
                Opcode::Not => {
                    let a = self.pop()?;
                    self.push(format!("!{a}"))
                }
                Opcode::Neg => {
                    let a = self.pop()?;
                    self.push(format!("(-{a})"))
                }
                Opcode::Call => {
                    let f = Stdlib::from_wire(x.args[0] as u8).ok_or("unknown stdlib entry")?;
                    let mut args = self.popn(f.arity())?;
                    if f == Stdlib::Join {
                        // Its steps, taken before it joins (vm.rs): the list's
                        // length on this evaluation's `$s`.
                        self.flush();
                        let d = self.stack.len();
                        let (list, sep) = (reg(d), reg(d + 1));
                        self.max_depth = self.max_depth.max(d + 2);
                        let (t, join) = (self.uses.budget("$T"), self.uses.budget("x_join"));
                        for (r, e) in [(&list, &args[0]), (&sep, &args[1])] {
                            if r != e {
                                self.out.push_str(&format!("{r}={e};"));
                            }
                        }
                        self.out.push_str(&format!(
                            "if(({steps}+={list}.length)>65536){t}(\"IterationLimit\",{pc});{list}={join}({list},{sep},{pc});",
                            pc = x.pc,
                            steps = if self.shared { "$budget.s" } else { "$s" }
                        ));
                        self.push(list);
                    } else if stepped(f as u64) {
                        // `concat`, `slice`, `includes` (LLP 1088 §9.1): this
                        // evaluation's `$s` in, their steps out, at the VM's
                        // point in its order.
                        self.flush();
                        let d = self.stack.len();
                        let regs: Vec<String> = (0..args.len()).map(|k| reg(d + k)).collect();
                        self.max_depth = self.max_depth.max(d + args.len());
                        for (r, e) in regs.iter().zip(&args) {
                            if r != e {
                                self.out.push_str(&format!("{r}={e};"));
                            }
                        }
                        let (st, name) = (
                            self.uses.budget("ST"),
                            self.uses.budget(&format!("x_{}", f.name())),
                        );
                        self.out.push_str(&format!(
                            "{r}={name}({},{steps},{pc});{steps}+={st};",
                            regs.join(","),
                            r = regs[0],
                            pc = x.pc,
                            steps = if self.shared { "$budget.s" } else { "$s" }
                        ));
                        self.push(regs[0].clone());
                    } else if checked(f) {
                        args.push(x.pc.to_string());
                        if f == Stdlib::EncodeRouteSegment {
                            if let Some((route, param)) =
                                exact_runner::vm::path_parameter_ins(self.plan, ins, x.pc)
                            {
                                args.push(
                                    self.scope.operand(serde_json::to_string(route).unwrap()),
                                );
                                args.push(
                                    self.scope.operand(serde_json::to_string(param).unwrap()),
                                );
                            }
                        }
                        let name = self.uses.budget(&format!("x_{}", f.name()));
                        self.push(format!("{name}({})", args.join(",")))
                    } else {
                        let name = self.uses.rt(&format!("x_{}", f.name()));
                        self.push(format!("{name}({})", args.join(",")))
                    }
                }
                Opcode::Jump => {
                    self.flush();
                    record(self, x.args[0] as usize);
                    self.out
                        .push_str(&format!("break {};", label(x.args[0] as usize)));
                    dead = true;
                }
                Opcode::JumpIfFalse => {
                    if let Some(&t) = ternaries.get(&i) {
                        let c = self.pop()?;
                        let mut arm = |a_from: usize,
                                       a_to: usize|
                         -> Result<(String, u16), String> {
                            let mut sub = Translator {
                                shared: self.shared,
                                plan: self.plan,
                                scope: self.scope,
                                uses: self.uses,
                                code_len: self.code_len,
                                out: String::new(),
                                stack: Vec::new(),
                                max_depth: 0,
                                locals: self.locals,
                                max_local: None,
                                base_local: self.locals,
                                value_fn: self.value_fn,
                                fn_limit: self.fn_limit,
                                fn_depth: self.fn_depth,
                            };
                            let arm_end_pc = ins.get(a_to).map(|x| x.pc).unwrap_or(self.code_len);
                            match sub.emit_range(ins, a_from, a_to, arm_end_pc, ternaries, &[])? {
                                Body::Expr(e) if sub.out.is_empty() => Ok((e, sub.locals)),
                                _ => Err("ternary arm emitted statements".into()),
                            }
                        };
                        let (then_e, then_locals) = arm(t.then_from, t.then_to)?;
                        let (else_e, else_locals) = arm(t.else_from, t.else_to)?;
                        debug_assert_eq!(then_locals, else_locals);
                        self.locals = then_locals;
                        self.push(format!("({c}?{then_e}:{else_e})"));
                        i = t.else_to;
                        continue;
                    }
                    let c = self.pop()?;
                    self.flush();
                    record(self, x.args[0] as usize);
                    self.out
                        .push_str(&format!("if(!{c})break {};", label(x.args[0] as usize)));
                }
                Opcode::JumpIfNone => {
                    self.flush();
                    record(self, x.args[0] as usize);
                    let top = self.stack.last().ok_or("stack underflow")?.clone();
                    self.out.push_str(&format!(
                        "if({top}==null)break {};",
                        label(x.args[0] as usize)
                    ));
                }
                Opcode::Pop => {
                    let e = self.pop()?;
                    if e.contains("$fn_") || e.starts_with("((") {
                        self.flush();
                        self.out.push_str(&format!("{e};"));
                    }
                }
                Opcode::BindLocal => {
                    let v = self.pop()?;
                    self.flush();
                    let k = self.locals;
                    self.locals += 1;
                    self.max_local = Some(self.max_local.map_or(k, |m| m.max(k)));
                    self.out.push_str(&format!("l{k}={v};"));
                }
                Opcode::LoadLocal => self.push(format!("l{}", x.args[0])),
                Opcode::DropLocal => self.locals = self.locals.saturating_sub(1),
                Opcode::Map | Opcode::Filter => {
                    let end = x.args[0] as usize;
                    let list = self.pop()?;
                    let mut j = i + 1;
                    while j < to && ins[j].pc < end {
                        j += 1;
                    }
                    let base = self.locals;
                    let mut inner = Translator {
                        shared: self.shared,
                        plan: self.plan,
                        scope: self.scope,
                        uses: self.uses,
                        code_len: self.code_len,
                        out: String::new(),
                        stack: Vec::new(),
                        max_depth: 0,
                        locals: base + 2,
                        max_local: None,
                        base_local: base + 2,
                        value_fn: false,
                        fn_limit: self.fn_limit,
                        fn_depth: self.fn_depth,
                    };
                    let body = inner.range(ins, i + 1, j)?;
                    let body = match body {
                        Body::Expr(e) if inner.out.is_empty() => paren_object(&e),
                        Body::Expr(e) => {
                            inner.out.push_str(&format!("return {e};"));
                            format!("{{{}{}}}", inner.decls(), inner.out)
                        }
                        Body::Stmts => format!("{{{}{}}}", inner.decls(), inner.out),
                    };
                    let f = format!("(l{base},l{})=>{body}", base + 1);
                    let looped = self.looped(x.op == Opcode::Map, &list, &f, x.pc);
                    self.push(looped);
                    i = j;
                    continue;
                }
                Opcode::StoreSlot => {
                    if !self.scope.action {
                        return Err("a write outside an action".into());
                    }
                    let v = self.pop()?;
                    self.flush();
                    let w = self.uses.rt("W");
                    let target = if self.plan.slots[x.args[0] as usize].owner.is_some() {
                        let rows = self
                            .scope
                            .rows
                            .clone()
                            .ok_or("a row slot write with no row in force")?;
                        format!("{rows}[{}]", self.scope.operand(x.args[0].to_string()))
                    } else {
                        self.scope.operand(format!("s_{}", x.args[0]))
                    };
                    self.out.push_str(&format!("{w}({target},{v});"));
                }
                Opcode::Command => {
                    if !self.scope.action {
                        return Err("a command outside an action".into());
                    }
                    let name = self
                        .plan
                        .str(exact_plan::StrId(x.args[0] as u32))
                        .to_string();
                    let args = self.popn(x.args[1] as usize)?;
                    self.flush();
                    // The app's chosen language (chosen.js) and a reset (persist.js)
                    // land with the action's writes, imported by a plan that runs them.
                    if name == "setLocale" || name == "@forget" {
                        let f = name.trim_start_matches('@');
                        self.out.push_str(&format!("${f}({});", args.join(",")));
                        self.uses.commands.insert(name);
                    } else {
                        self.uses.commands.insert(name.clone());
                        let c = self.uses.rt("C");
                        self.out.push_str(&format!(
                            "{c}({},[{}]);",
                            serde_json::to_string(&name).unwrap(),
                            args.join(",")
                        ));
                    }
                }
                Opcode::Refresh => {
                    self.flush();
                    let refresh = self.uses.rt("R");
                    let r = self.resource(x.args[0])?;
                    self.out.push_str(&format!("{refresh}({r});"));
                }
                Opcode::PendingResource => {
                    let r = self.resource(x.args[0])?;
                    self.push(format!("{r}.p()"))
                }
                Opcode::CurrentResource => {
                    let r = self.resource(x.args[0])?;
                    self.push(format!("{r}.c()"))
                }
                Opcode::FailedMutation => {
                    let m = self.mutation(x.args[0])?;
                    self.push(format!("{m}.f()"))
                }
                Opcode::FailureMutation => {
                    let m = self.mutation(x.args[0])?;
                    self.push(format!("{m}.e()"))
                }
                Opcode::FailedResource => {
                    let r = self.resource(x.args[0])?;
                    self.push(format!("{r}.f()"))
                }
                // `none` or the `Failure` record, `[code, message, reason]` (LLP 1109 D3).
                Opcode::FailureResource => {
                    let r = self.resource(x.args[0])?;
                    self.push(format!("{r}.e()"))
                }
                Opcode::Return => {
                    match self.stack.pop() {
                        Some(e) => {
                            // Statements already written (writes, commands) run first.
                            if self.out.is_empty() && i + 1 == to {
                                return Ok(Body::Expr(e));
                            }
                            self.out.push_str(&format!("return {e};"));
                        }
                        None => self.out.push_str(if self.value_fn {
                            "return null;"
                        } else {
                            "return;"
                        }),
                    }
                    dead = true;
                }
                Opcode::Send => {
                    if !self.scope.action {
                        return Err("a send outside an action".into());
                    }
                    let source = self
                        .plan
                        .str(exact_plan::StrId(x.args[1] as u32))
                        .to_string();
                    let args = self.popn(x.args[2] as usize)?;
                    self.flush();
                    let target = self.mutation(x.args[0])?;
                    let m = self.uses.rt("M");
                    self.out.push_str(&format!(
                        "{m}({target},{},[{}]);",
                        serde_json::to_string(&source).unwrap(),
                        args.join(",")
                    ));
                }
                Opcode::PendingMutation => {
                    let m = self.mutation(x.args[0])?;
                    self.push(format!("{m}.p()"))
                }
                // A native module's props (LLP 1024 D1): the pairs as one
                // JSON object of strings, as `stdlib::native_props` writes it.
                Opcode::NativeProps => {
                    let f = self.popn(x.args[0] as usize * 2)?;
                    let np = self.uses.budget("NP");
                    self.push(format!("{np}([{}],{})", f.join(","), x.pc))
                }
                Opcode::CallFn => {
                    let call = crate::fns::translate_call(
                        self.plan,
                        x.args[0] as usize,
                        x.args[1] as u16,
                        x.pc,
                        self.locals,
                        self.shared,
                        self.scope,
                        self.uses,
                        self.fn_limit,
                        self.fn_depth,
                    )?;
                    self.push(call);
                }
            }
            i += 1;
        }
        // A callback body ends at its `end`: its value is the stack's top.
        if end_pc != usize::MAX || to == ins.len() {
            // Close blocks that end exactly at the range's end.
            let closing = targets.iter().filter(|(_, t)| *t == end_pc).count();
            if closing > 0 {
                if dead {
                    let (_, d, l) = depth_at
                        .iter()
                        .find(|(t, _, _)| *t == end_pc)
                        .copied()
                        .ok_or("unreached label")?;
                    self.registers(d);
                    self.locals = l;
                } else {
                    self.flush();
                }
                for _ in 0..closing {
                    self.out.push('}');
                }
                dead = false;
            }
        }
        if dead {
            return Ok(Body::Stmts);
        }
        match self.stack.pop() {
            Some(e) if self.out.is_empty() => Ok(Body::Expr(e)),
            Some(e) => {
                self.out.push_str(&format!("return {e};"));
                Ok(Body::Stmts)
            }
            None => Ok(Body::Stmts),
        }
    }

    /// A `Map` or `Filter` at `pc` over `list`, its body `f`, as the VM runs
    /// one (D3): an empty list is itself and takes no step; each item takes a
    /// step, then runs the body, then adds what it keeps to the result's
    /// extent, trapping where the VM does. A filter that keeps every item is
    /// its list. What came before is flushed first, so it runs first; the
    /// result is the register at this depth.
    fn looped(&mut self, map: bool, list: &str, f: &str, pc: usize) -> String {
        self.flush();
        let r = reg(self.stack.len());
        self.max_depth = self.max_depth.max(self.stack.len() + 1);
        let t = self.uses.budget("$T");
        let (p, q, eb, u, m) = (
            self.uses.budget("$p"),
            self.uses.budget("$x"),
            self.uses.budget("EB"),
            self.uses.budget("utf8"),
            self.uses.budget("$m"),
        );
        let helper = self.uses.constant(if map { "$$map" } else { "$$flt" }, || {
            // `$c` values and `$b` bytes so far, `$e` once those bytes are exact
            // (then a part counts its own exactly); a scalar part inline.
            let kept = if map { "$k+1" } else { "$o.length" };
            let add = format!(
                "if(typeof $v===\"string\"){{$c++;$b+=$e?{u}($v):3*$v.length}}else if(typeof $v===\"object\"&&$v!==null){{$c+={p}($v,$e);$b+={eb}}}else $c++;if($c>16777216||$b>67108864&&($e||($e=1,$b={q}($o,{kept}))>67108864)){t}(\"ValueTooLarge\",$pc)"
            );
            let step = format!("if($u()>65536){t}(\"IterationLimit\",$pc);");
            let each = if map {
                format!("const $v=$f($a[$k],$k);$o[$k]=$v;{add}")
            } else {
                format!("if($f($a[$k],$k)){{const $v=$a[$k];$o.push($v);{add}}}")
            };
            let out = if map { "new Array($n)" } else { "[]" };
            // The result's extent is remembered, as the runner's `remember`.
            let done = if map {
                format!("return {m}($o,$c,$b,$e)")
            } else {
                format!("return $o.length<$n?{m}($o,$c,$b,$e):$a")
            };
            format!(
                "($a,$f,$u,$pc)=>{{const $n=$a.length;if(!$n)return $a;const $o={out};let $c=1,$b=0,$e=0;for(let $k=0;$k<$n;$k++){{{step}{each}}}{done}}}"
            )
        });
        // The step counter is the instance's or, in a body shared between instances, the budget's (`$budget.s`).
        let steps = if self.shared { "$budget.s" } else { "$s" };
        self.out
            .push_str(&format!("{r}={helper}({list},{f},()=>++{steps},{pc});"));
        r
    }

    fn bin(&mut self, op: &str) -> Result<(), String> {
        let b = self.pop()?;
        let a = self.pop()?;
        self.push(format!("({a}{op}{b})"));
        Ok(())
    }
}

/// A string literal's length (quoted) from which a module constant holds it.
const LONG_STRING: usize = 64;

/// A number as a JavaScript literal.
pub fn number(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "(-Infinity)" }.into()
    } else if n == 0.0 && n.is_sign_negative() {
        "(-0)".into()
    } else if n < 0.0 {
        format!("({n})")
    } else {
        format!("{n}")
    }
}

/// Whether a translated expression is a primitive literal, so `===` is the
/// VM's equality for it.
fn primitive(e: &str) -> bool {
    let e = e
        .strip_prefix("\0v:")
        .and_then(|operand| operand.strip_suffix('\0'))
        .filter(|operand| !operand.contains('\0'))
        .unwrap_or(e);
    e.starts_with('"')
        || e.starts_with("$$s")
        || e == "!0"
        || e == "!1"
        || e.parse::<f64>().is_ok()
        || e.starts_with("(-") && e[2..].trim_end_matches(')').parse::<f64>().is_ok()
}

#[cfg(test)]
#[path = "code_tests.rs"]
mod tests;

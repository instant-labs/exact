//! Prints a Contract `fn` once and calls it.
//!
//! The plan holds a `fn` expanded at every call, so each reader of a plan sees plain code. The
//! compiler also lists the bodies that it expanded (`Plan::outlines`). Where the code of an
//! expression holds one of them, instruction for instruction, the script calls a function.
//! Code that matches no body is printed as it stands.

use super::{
    entry, lower_checked, printer, Checked, Disposition, Entry, Helpers, Opcode, Plan, Scope,
    Stdlib,
};
use exact_plan::bytecode::{instructions, Instruction};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// Every body holds at least this many operations. The index looks at the first ones.
const LEAD: usize = 4;
/// A shorter expression costs no more than the call.
const SHORT: usize = 24;

/// The functions that a script calls, two bits for each: as an expression and as statements
/// that run its checks in order.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Functions([u64; Self::BODIES / 32]);

impl Default for Functions {
    fn default() -> Self {
        Self([0; Self::BODIES / 32])
    }
}

impl Functions {
    /// How many bodies a script can call. The compiler lists the largest savings first.
    const BODIES: usize = 2048;

    pub(super) fn with(mut self, id: u32, ordered: bool) -> Self {
        let bit = id as usize * 2 + usize::from(ordered);
        self.0[bit / 64] |= 1 << (bit % 64);
        self
    }

    pub(super) fn union(mut self, other: Self) -> Self {
        self.0.iter_mut().zip(other.0).for_each(|(a, b)| *a |= b);
        self
    }

    pub(super) fn definitions(self, plan: &Plan) -> Checked<String> {
        (0..Self::BODIES * 2)
            .filter(|bit| self.0[bit / 64] >> (bit % 64) & 1 != 0)
            .map(|bit| {
                let function = function(plan, bit as u32 / 2, bit % 2 != 0);
                Ok(function.ok_or("outlined function")?.text.clone())
            })
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct Outlines {
    bodies: Vec<Option<Rc<Body>>>,
    leads: HashMap<[Lead; LEAD], Vec<u32>>,
    functions: RefCell<HashMap<(u32, bool), Option<Rc<Function>>>>,
}

type Lead = (u8, [u64; 3], u64);

pub(super) struct Body {
    id: u32,
    /// Its operations and the `Return` that ends them.
    pub(super) ops: Vec<Instruction>,
    options: Box<[bool]>,
    /// The parameters that the body reads, in order.
    reads: Vec<usize>,
    /// The body can refuse, so an ordered caller runs it at its place.
    ordered: bool,
}

/// The body that a scope prints, and the names of its parameters.
#[derive(Clone)]
pub(super) struct Definition {
    pub(super) body: Rc<Body>,
    pub(super) params: Rc<[Entry]>,
}

struct Function {
    text: String,
    helpers: Helpers,
    result: Entry,
    traps: bool,
    /// Whether an answer without its projection can be an argument, and whether the
    /// result is then such an answer.
    projects: Option<bool>,
}

#[derive(Clone, Copy, PartialEq)]
enum Source {
    Local(usize),
    Param(u64),
}

/// The operations that one call replaces.
pub(super) struct Region {
    body: u32,
    pub(super) len: usize,
    depth: usize,
    args: Vec<Source>,
}

/// Values only: no state, no request, no row, no effect.
fn pure(i: &Instruction) -> bool {
    use Opcode as O;
    match i.op {
        O::Number | O::Bool | O::Str | O::None | O::Some | O::Unit | O::Record | O::List => true,
        O::Field | O::Unwrap | O::Pop | O::BindLocal | O::LoadLocal | O::DropLocal => true,
        O::Jump | O::JumpIfFalse | O::JumpIfNone | O::Map | O::Filter | O::CallFn => true,
        O::Call => Stdlib::from_wire(i.args[0] as u8).is_some_and(|f| {
            f != Stdlib::T && matches!(super::function(f), Disposition::Lowered(_))
        }),
        op => super::primitive_arity(op).is_some(),
    }
}

fn target(i: &Instruction) -> Option<usize> {
    use Opcode as O;
    matches!(
        i.op,
        O::Jump | O::JumpIfFalse | O::JumpIfNone | O::Map | O::Filter
    )
    .then_some(i.args[0] as usize)
}

/// An operation without the names that differ between two expansions.
fn lead(ops: &[Instruction]) -> Option<[Lead; LEAD]> {
    let key = |i: &Instruction| match i.op {
        Opcode::LoadLocal | Opcode::LoadParam => (Opcode::LoadLocal as u8, [0; 3], 0),
        op if target(i).is_some() => (op as u8, [0; 3], 0),
        op => (op as u8, i.args, i.number.to_bits()),
    };
    let ops: &[Instruction; LEAD] = ops.get(..LEAD)?.try_into().ok()?;
    Some(ops.each_ref().map(key))
}

impl Outlines {
    fn of<'a>(plan: &'a Plan<'_>) -> &'a Self {
        plan.facts.outlines.get_or_init(|| {
            let mut out = Self::default();
            for (id, row) in plan.outlines.0.iter().take(Functions::BODIES).enumerate() {
                let body = Body::new(plan, id as u32, row);
                let body = body.filter(|body| !out.repeats(body));
                if let Some(body) = &body {
                    let lead = lead(body.code()).unwrap();
                    out.leads.entry(lead).or_default().push(body.id);
                }
                out.bodies.push(body.map(Rc::new));
            }
            out
        })
    }

    /// Whether an earlier body has these operations. It then stands for both.
    fn repeats(&mut self, body: &Body) -> bool {
        let same = self.leads.get(&lead(body.code()).unwrap());
        same.into_iter().flatten().any(|&id| {
            let other = self.bodies[id as usize].as_mut().and_then(Rc::get_mut);
            let other = other.expect("a body that no scope prints yet");
            let args = (other.ops.len() == body.ops.len())
                .then(|| other.args(body.code(), 0, body.options.len()))
                .flatten();
            let Some(args) = args else {
                return false;
            };
            for (&p, arg) in other.reads.iter().zip(args) {
                if let Source::Local(own) = arg {
                    other.options[p] |= body.options[own];
                }
            }
            true
        })
    }

    /// The longest body that starts at `at`. A definition calls a shorter body or, of its own
    /// length, an earlier one. So no function can call itself.
    fn at(&self, ops: &[Instruction], at: usize, depth: usize, scope: &Scope) -> Option<Region> {
        let own = scope
            .definition
            .as_ref()
            .map(|d| (d.body.code().len(), d.body.id));
        let mut found: Option<Region> = None;
        for &id in self.leads.get(&lead(&ops[at..])?)? {
            let body = self.bodies[id as usize].as_ref()?;
            let len = body.code().len();
            if found.as_ref().is_some_and(|f| f.len >= len)
                || own.is_some_and(|(own, first)| len >= own && id >= first)
            {
                continue;
            }
            if let Some(args) = body.args(ops, at, depth) {
                found = Some(Region {
                    body: id,
                    len,
                    depth,
                    args,
                });
            }
        }
        found
    }
}

impl Body {
    fn new(plan: &Plan, id: u32, row: &exact_plan::outlines::Outline) -> Option<Self> {
        let ops: Vec<_> = instructions(&row.body).collect::<Result<_, _>>().ok()?;
        let (end, code) = ops.split_last()?;
        (end.op == Opcode::Return).then_some(())?;
        (code.len() >= LEAD && code.iter().all(pure)).then_some(())?;
        let reads = (0..row.options.len())
            .filter(|&p| {
                let mut ops = ops.iter();
                ops.any(|i| i.op == Opcode::LoadLocal && i.args[0] as usize == p)
            })
            .collect();
        Some(Self {
            id,
            ordered: ops.iter().any(|i| printer::ordered_instruction(plan, i)),
            options: row.options.clone(),
            reads,
            ops,
        })
    }

    /// What a caller holds of it.
    fn code(&self) -> &[Instruction] {
        &self.ops[..self.ops.len() - 1]
    }

    /// What each parameter reads where `ops` holds this body at `at` below `depth` locals.
    fn args(&self, ops: &[Instruction], at: usize, depth: usize) -> Option<Vec<Source>> {
        let ops = ops.get(at..at + self.code().len())?;
        let start = ops[0].pc;
        let arity = self.options.len();
        let mut args = vec![None; arity];
        for (own, i) in self.code().iter().zip(ops) {
            if i.pc - start != own.pc {
                return None;
            }
            let same = match own.op {
                Opcode::LoadLocal => {
                    let (local, id) = (own.args[0] as usize, i.args[0] as usize);
                    match args.get_mut(local) {
                        None => i.op == Opcode::LoadLocal && id == depth + local - arity,
                        Some(arg) => {
                            let source = match i.op {
                                Opcode::LoadLocal if id < depth => Source::Local(id),
                                Opcode::LoadParam => Source::Param(i.args[0]),
                                _ => return None,
                            };
                            *arg.get_or_insert(source) == source
                        }
                    }
                }
                _ if own.op != i.op => false,
                _ if target(own).is_some() => {
                    i.args[0].checked_sub(start as u64) == Some(own.args[0])
                }
                _ => own.args == i.args && own.number.to_bits() == i.number.to_bits(),
            };
            if !same {
                return None;
            }
        }
        Some(self.reads.iter().map(|&p| args[p].unwrap()).collect())
    }
}

impl Scope {
    /// The values that code of this scope starts with.
    pub(super) fn first_locals(&self) -> Vec<Entry> {
        match &self.definition {
            Some(definition) => definition.params.to_vec(),
            None => (0..self.fn_arity)
                .map(|i| entry(format!("{{{i}}}"), true))
                .collect(),
        }
    }

    /// Whether this scope prints a script. An analysis looks inside a value.
    fn prints(&self, plan: &Plan) -> bool {
        self.functions
            && !plan.facts.development
            && !self.page
            && !self.alternatives
            && !self.string_choices
            && !self.finite_items
            && !self.optional_style
            && !self.validate_only
            && !self.root_background
            && !self.authored_data.enabled()
            && self.proof_kind.is_none()
            && self.swatch.is_none()
            && self.svg_length.is_none()
            && self.numeric_style.is_none()
            && self.credential_alternatives.is_none()
    }
}

/// The calls that `ops` can make, by their first operation.
pub(super) fn regions(plan: &Plan, ops: &[Instruction], scope: &Scope) -> BTreeMap<usize, Region> {
    let mut regions = BTreeMap::new();
    if plan.outlines.0.is_empty() || !scope.prints(plan) {
        return regions;
    }
    let outlines = Outlines::of(plan);
    let jumps: Vec<_> = (ops.iter().enumerate())
        .filter_map(|(at, i)| Some((at, target(i)?)))
        .collect();
    let mut depth = scope.first_locals().len();
    // A branch or callback ends with the locals that its jump had.
    let mut ends = BTreeMap::new();
    let mut at = 0;
    while let Some(i) = ops.get(at) {
        depth = ends.remove(&i.pc).unwrap_or(depth);
        if let Some(region) = outlines.at(ops, at, depth, scope) {
            let end = at + region.len;
            // A branch or callback of the caller can end inside the same operations.
            let inside = |pc: usize| pc > i.pc && ops.get(end).is_none_or(|next| pc < next.pc);
            let whole = !jumps
                .iter()
                .any(|&(from, to)| (from < at || from >= end) && inside(to));
            if whole && function(plan, region.body, false).is_some() {
                regions.insert(at, region);
                at = end;
                continue;
            }
        }
        if let Some(target) = target(i) {
            ends.insert(target, depth);
        }
        depth = match i.op {
            Opcode::BindLocal => depth + 1,
            Opcode::DropLocal => depth - 1,
            Opcode::Map | Opcode::Filter => depth + 2,
            _ => depth,
        };
        at += 1;
    }
    regions
}

/// The operations with one read for each argument of a call.
pub(super) fn reads<'a>(
    ops: &'a [Instruction],
    regions: &BTreeMap<usize, Region>,
) -> std::borrow::Cow<'a, [Instruction]> {
    if regions.is_empty() {
        return ops.into();
    }
    let mut out = Vec::with_capacity(ops.len());
    let mut at = 0;
    while let Some(i) = ops.get(at) {
        let Some(region) = regions.get(&at) else {
            out.push(*i);
            at += 1;
            continue;
        };
        out.extend(region.args.iter().filter_map(|arg| {
            let &Source::Local(id) = arg else {
                return None;
            };
            Some(Instruction {
                op: Opcode::LoadLocal,
                args: [id as u64, 0, 0],
                ..*i
            })
        }));
        at += region.len;
    }
    out.into()
}

/// The call of `region`, or nothing where its code must stand in the caller.
pub(super) fn call(
    plan: &Plan,
    region: &Region,
    locals: &[Entry],
    ordered: bool,
    traps: &mut bool,
) -> Checked<Option<(Entry, bool)>> {
    if locals.len() != region.depth {
        return Ok(None);
    }
    let args: Vec<_> = (region.args.iter())
        .map(|arg| match *arg {
            Source::Local(id) => locals[id].clone(),
            Source::Param(id) => entry(format!("p{id}"), false),
        })
        .collect();
    let body = Outlines::of(plan).bodies[region.body as usize]
        .as_ref()
        .ok_or("outlined function")?;
    let raw = args.iter().any(|arg| arg.needs_resource_projection);
    if args.iter().any(|arg| arg.failure) {
        return Ok(None);
    }
    // An asset, an id or another literal can depend on a value that the build knows.
    if args.iter().all(|arg| arg.value.is_some()) {
        let mut scratch = false;
        let known = print(plan, body, &args, false, &mut scratch)?.0;
        if known.value.is_some() {
            return Ok(Some((known, false)));
        }
    }
    let ordered = ordered && body.ordered;
    let Some(function) = function(plan, region.body, ordered) else {
        return Ok(None);
    };
    let mut value = function.result.clone();
    if raw {
        let Some(projects) = function.projects else {
            return Ok(None);
        };
        value.needs_resource_projection = projects;
    }
    let helpers = &plan.facts.expr_helpers;
    let own = Helpers::default().with_function(region.body, ordered);
    helpers.set(helpers.get().union(function.helpers).union(own));
    *traps |= function.traps;
    let args: Vec<_> = args.into_iter().map(|arg| arg.js).collect();
    value.js = format!("{}({})", name(region.body, ordered), args.join(","));
    Ok(Some((value, ordered)))
}

fn name(id: u32, ordered: bool) -> String {
    format!("$fn{}{id}", if ordered { "o" } else { "" })
}

/// Print `body` with these values for the parameters that it reads.
fn print(
    plan: &Plan,
    body: &Rc<Body>,
    args: &[Entry],
    ordered: bool,
    traps: &mut bool,
) -> Checked<(Entry, Helpers)> {
    let mut params = vec![entry("undefined".into(), false); body.options.len()];
    for (&at, arg) in body.reads.iter().zip(args) {
        params[at] = arg.clone();
    }
    let scope = Scope {
        definition: Some(Definition {
            body: body.clone(),
            params: params.into(),
        }),
        functions: true,
        turns: ordered,
        ordered,
        ..Scope::default()
    };
    // What the body needs comes with each call, not with the first print.
    let caller = plan.facts.expr_helpers.take();
    let value = lower_checked(plan, Default::default(), &scope, None, traps, None);
    let helpers = plan.facts.expr_helpers.replace(caller);
    Ok((value?, helpers))
}

/// The function for a body, or nothing for a body that must stand in its caller.
fn function(plan: &Plan, id: u32, ordered: bool) -> Option<Rc<Function>> {
    let outlines = Outlines::of(plan);
    if let Some(function) = outlines.functions.borrow().get(&(id, ordered)) {
        return function.clone();
    }
    let body = outlines.bodies.get(id as usize)?.as_ref()?;
    let params = |raw: bool| -> Vec<_> {
        (body.reads.iter())
            .map(|&p| Entry {
                option: body.options[p],
                needs_resource_projection: raw,
                ..entry(format!("p{p}"), false)
            })
            .collect()
    };
    let mut traps = false;
    let function = print(plan, body, &params(false), ordered, &mut traps)
        .ok()
        .filter(|(value, _)| value.js.len() > SHORT)
        .map(|(value, helpers)| {
            let raw = print(plan, body, &params(true), ordered, &mut false);
            let names: Vec<_> = body.reads.iter().map(|p| format!("p{p}")).collect();
            let name = name(id, ordered);
            let params = names.join(",");
            Rc::new(Function {
                text: format!("const {name}=({params})=>{};", value.js),
                helpers,
                traps,
                projects: raw.ok().map(|(value, _)| value.needs_resource_projection),
                result: Entry {
                    js: String::new(),
                    value: None,
                    ..value
                },
            })
        });
    let mut functions = outlines.functions.borrow_mut();
    functions.insert((id, ordered), function.clone());
    function
}

/// A format that the printer selects from a literal must have that literal in the body.
pub(super) fn literal_formats(id: u32, stack: &[Entry]) -> Checked<()> {
    let f = Stdlib::from_wire(id as u8).ok_or("resource standard function")?;
    let literals: &[usize] = match f {
        Stdlib::FormatDate => &[2],
        Stdlib::FormatNumber => &[1, 2],
        Stdlib::UtcOffsetAt => &[1],
        _ => &[],
    };
    let args = stack.len().checked_sub(f.arity()).ok_or("call arguments")?;
    if literals.iter().any(|&i| stack[args + i].value.is_none()) {
        return Err("a function needs its own literal format".into());
    }
    Ok(())
}

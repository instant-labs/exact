//! The build's node table (`.gen/nodes.json`): what the runtime gives each plan node's element when it builds it, for
//! a renderer that writes the element without running the runtime (`host/render`, through `exact_web::document`
//! `NodeTables`). Its served element then has the class and marks adoption would have written (LLP 1048.000 D6).

use exact_plan::Plan;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

#[derive(Default)]
struct NodeEntry {
    class: Option<String>,
    attrs: Vec<(String, String)>,
    refs: Vec<(u16, String, u32)>,
}

#[derive(Default)]
pub(crate) struct Table(
    BTreeMap<u32, NodeEntry>,
    BTreeMap<u32, Vec<(u16, String, bool)>>,
    BTreeSet<u32>,
    BTreeMap<u32, Vec<(u16, String)>>,
    BTreeSet<u32>,
);

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl Table {
    /// Node `node`'s runtime writes `name` beside its bound style row `row`: a mark, a bound z-index's
    /// `data-exact-zi`, or the property a bound font size keeps a text style's fill in, `shell` where that fill
    /// is conditional on the control's shell. In the order the runtime's bindings run.
    pub(crate) fn bind(&mut self, node: u32, row: u16, name: &str, shell: bool) {
        let bound = self.1.entry(node).or_default();
        if !bound.iter().any(|(r, n, _)| *r == row && n == name) {
            bound.push((row, name.into(), shell));
        }
    }

    /// Node `node`'s runtime writes its bound style row `row` as binding code `code` gives it. The table keeps
    /// each text the code can give that a document can serve as written (`exact_web::document::kept_as`),
    /// where every path through the code gives a literal ([`given`]): what a path reads can be any text, one
    /// the kernel holds as it holds a literal among them. A text is not kept where the code can also give the
    /// form the kernel holds it in, as written or as an entry of the plan's theme, and a keyword that clears
    /// the row only where the code gives no other clear, which the kernel holds the same way and the runtime
    /// writes as `unset`.
    pub(crate) fn texts(&mut self, plan: &Plan, node: u32, row: u16, code: &[u8]) {
        use exact_kernel::{
            style::{roles, theme},
            StyleId, StyleValue,
        };
        let Some(id) = StyleId::from_bit(u32::from(row)) else {
            return;
        };
        let Some(mut given) = given(plan, code) else {
            return;
        };
        // A theme's name (case-sensitive) or a colour role it overrides (case-insensitive, excluding
        // tint roles) is written by the runtime's colour map, not as its literal text. At render
        // time `NodeTables::write` skips rows that read a theme token, so non-themed literals beside
        // a theme name keep their written form without colliding when the non-themed arm runs.
        let is_theme = |text: &str| {
            !text.is_empty()
                && plan.theme.iter().any(|row| {
                    let role = plan.str(row.role);
                    let tint = !role.is_empty() && roles::role(role).is_some_and(roles::tint);
                    !tint
                        && (plan.str(row.name) == text
                            || (!role.is_empty()
                                && theme::Kind::of(row.kind) == Some(theme::Kind::Color)
                                && role.eq_ignore_ascii_case(text)))
                })
        };
        given.retain(|text| !is_theme(text));
        let held = |text: &str| exact_web::document::kept_as(id, text);
        // Any non-themed literal that the runtime rewrites or keeps in another form (such as a raw
        // `rgba(...)` or `-exact-platform-color(…, #0000ff)`): do not substitute a colliding colour
        // keyword onto it.
        let direct_held: BTreeSet<String> = given
            .iter()
            .filter(|text| held(text).is_none())
            .filter_map(|text| exact_web::document::held_as(id, text))
            .collect();
        let clears = (given.iter())
            .filter(|text| StyleValue::text_unsets(text, id))
            .count();
        for text in &given {
            let told = |held: &str| {
                (held != "unset" || clears == 1)
                    && !given.contains(held)
                    && !direct_held.contains(held)
            };
            if held(text).is_some_and(|held| told(&held)) {
                let texts = self.3.entry(node).or_default();
                texts.push((row, (*text).into()));
            }
        }
    }

    /// Node `node`'s runtime writes `prop` from a binding. The table keeps it of an `id` alone.
    pub(crate) fn prop(&mut self, node: u32, prop: exact_kernel::PropId) {
        if prop == exact_kernel::PropId::Id {
            self.2.insert(node);
        }
    }

    /// Node `node`'s literal SVG `id` repeats under a `for`, so each instance has its own DOM id.
    pub(crate) fn each_id(&mut self, node: u32) {
        self.4.insert(node);
    }

    /// Node `node`'s static class name (`None` for none), `data-` attributes, and literal SVG references.
    pub(crate) fn record(
        &mut self,
        node: u32,
        class: Option<&str>,
        attrs: &[(String, String)],
        svg_refs: &[(u16, String, u32)],
    ) {
        let marks: Vec<(String, String)> = attrs
            .iter()
            .filter(|(name, _)| name.starts_with("data-"))
            .cloned()
            .collect();
        let class = class
            .filter(|c| !c.is_empty() && *c != "0")
            .map(str::to_string);
        if class.is_some() || !marks.is_empty() || !svg_refs.is_empty() {
            self.0.insert(
                node,
                NodeEntry {
                    class,
                    attrs: marks,
                    refs: svg_refs.to_vec(),
                },
            );
        }
    }

    /// The table with each node's `data-exact-media` id; `sites` says a development build's elements name their plan
    /// node. `plan` is the plan it was built from, which a reader checks against its own, and `unnamed` that plan
    /// without the app it names, which a reader whose plan names none checks.
    pub(crate) fn json(&self, plan: &Plan, media: &BTreeMap<u32, usize>, sites: bool) -> String {
        let mut all_ids: BTreeSet<u32> = self.0.keys().copied().collect();
        all_ids.extend(self.1.keys().copied());
        all_ids.extend(self.2.iter().copied());
        all_ids.extend(self.3.keys().copied());
        all_ids.extend(self.4.iter().copied());
        // Keys match `serde_json::json!` alphabetical order: media, nodes, plan, sites, unnamed.
        let mut out = String::with_capacity(all_ids.len() * 64 + 128);
        out.push_str("{\"media\":{");
        for (idx, (k, v)) in media.iter().enumerate() {
            if idx != 0 {
                out.push(',');
            }
            let _ = write!(out, "\"{k}\":{v}");
        }
        out.push_str("},\"nodes\":{");
        for (idx, &node) in all_ids.iter().enumerate() {
            if idx != 0 {
                out.push(',');
            }
            let _ = write!(out, "\"{node}\":{{\"attrs\":[");
            let entry = self.0.get(&node);
            if let Some(entry) = entry {
                for (ai, (k, v)) in entry.attrs.iter().enumerate() {
                    if ai != 0 {
                        out.push(',');
                    }
                    out.push('[');
                    push_json_str(&mut out, k);
                    out.push(',');
                    push_json_str(&mut out, v);
                    out.push(']');
                }
            }
            out.push(']');
            if let Some(bound) = self.1.get(&node) {
                out.push_str(",\"bound\":[");
                for (bi, (row, name, shell)) in bound.iter().enumerate() {
                    if bi != 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "[{row},");
                    push_json_str(&mut out, name);
                    let _ = write!(out, ",{shell}]");
                }
                out.push(']');
            }
            if let Some(class) = entry.and_then(|e| e.class.as_deref()) {
                out.push_str(",\"class\":");
                push_json_str(&mut out, class);
            } else {
                out.push_str(",\"class\":0");
            }
            if self.2.contains(&node) {
                out.push_str(",\"id\":true");
            }
            if self.4.contains(&node) {
                out.push_str(",\"eachId\":true");
            }
            if let Some(entry) = entry.filter(|e| !e.refs.is_empty()) {
                out.push_str(",\"refs\":[");
                for (ri, (row, name, target)) in entry.refs.iter().enumerate() {
                    if ri != 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "[{row},");
                    push_json_str(&mut out, name);
                    let _ = write!(out, ",{target}]");
                }
                out.push(']');
            }
            if let Some(texts) = self.3.get(&node) {
                out.push_str(",\"texts\":[");
                for (ti, (row, text)) in texts.iter().enumerate() {
                    if ti != 0 {
                        out.push(',');
                    }
                    let _ = write!(out, "[{row},");
                    push_json_str(&mut out, text);
                    out.push(']');
                }
                out.push(']');
            }
            out.push('}');
        }
        out.push_str("},\"plan\":");
        push_json_str(&mut out, &exact_web::document::plan_digest(plan));
        let _ = write!(out, ",\"sites\":{sites}");
        if let Some(unnamed) = exact_web::document::unnamed_digest(plan) {
            out.push_str(",\"unnamed\":");
            push_json_str(&mut out, &unnamed);
        }
        out.push('}');
        out
    }
}

/// The texts `code` can give, where every path through it gives a literal; `None` where a path gives what it
/// read or computed, or the code is more than literals, reads, comparisons, arithmetic, branches and locals.
fn given<'a>(plan: &'a Plan, code: &[u8]) -> Option<BTreeSet<&'a str>> {
    use exact_plan::Opcode as Op;
    #[derive(Clone)]
    enum Value<'a> {
        Text(&'a str),
        Literal,
        Read,
    }
    let ins: Vec<_> = exact_runner::vm::instructions(plan.read_code(code).0)
        .collect::<Result<_, _>>()
        .ok()?;
    let at = |pc: u64| ins.iter().position(|i| i.pc as u64 == pc);
    let mut texts = BTreeSet::new();
    let mut paths = vec![(0, Vec::<Value>::new(), Vec::<Value>::new())];
    let mut steps = 0;
    while let Some((mut next, mut stack, mut locals)) = paths.pop() {
        loop {
            steps += 1;
            let i = ins.get(next).filter(|_| steps < 4096)?;
            next += 1;
            match i.op {
                Op::Str => stack.push(Value::Text(plan.str(exact_plan::StrId(i.args[0] as u32)))),
                Op::Number | Op::Bool | Op::None => stack.push(Value::Literal),
                // An option's `some(x)` is `x` in the JS program (code.rs), and a match on one leaves it in
                // place for the arm it takes.
                Op::Some | Op::Unwrap => {}
                Op::JumpIfNone => paths.push((at(i.args[0])?, stack.clone(), locals.clone())),
                Op::LoadSlot
                | Op::LoadDerive
                | Op::LoadResource
                | Op::LoadParam
                | Op::LoadItem
                | Op::LoadBound => stack.push(Value::Read),
                Op::Field | Op::Not | Op::Neg => {
                    stack.pop()?;
                    stack.push(Value::Read);
                }
                Op::Eq
                | Op::Ne
                | Op::Lt
                | Op::Le
                | Op::Gt
                | Op::Ge
                | Op::Add
                | Op::Sub
                | Op::Mul
                | Op::Div
                | Op::Rem => {
                    stack.pop()?;
                    stack.pop()?;
                    stack.push(Value::Read);
                }
                // Either branch: the condition is not followed.
                Op::JumpIfFalse => {
                    stack.pop()?;
                    paths.push((at(i.args[0])?, stack.clone(), locals.clone()));
                }
                Op::Jump => next = at(i.args[0])?,
                Op::BindLocal => locals.push(stack.pop()?),
                Op::LoadLocal => stack.push(locals.get(i.args[0] as usize)?.clone()),
                Op::DropLocal => {
                    locals.pop()?;
                }
                Op::Pop => {
                    stack.pop()?;
                }
                Op::Return => {
                    match stack.pop()? {
                        Value::Text(text) => {
                            texts.insert(text.trim());
                        }
                        Value::Literal => {}
                        Value::Read => return None,
                    }
                    break;
                }
                _ => return None,
            }
        }
    }
    Some(texts)
}

#[cfg(test)]
#[path = "node_table_tests.rs"]
mod tests;

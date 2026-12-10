//! Regions (`when`, `match`, `each`) and the slots a component instance
//! owns: an arm's or a row's, declared where it is built, and a late root
//! slot's (LLP 1017 P4c).

use super::{surface_type_json, type_code, type_json, Em};
use crate::code::{self, Frame, Scope};
use exact_kernel::PropId;
use exact_plan::{BindingKind, Plan, RegionKind};
use std::fmt::Write as _;

/// Arm-owned cached child derives read directly by any action body.
pub(super) fn action_owned_derives(plan: &Plan) -> std::collections::BTreeSet<usize> {
    let mut out = std::collections::BTreeSet::new();
    for action in &plan.actions {
        for ins in exact_runner::vm::instructions(plan.code(action.body)).flatten() {
            if ins.op == exact_plan::Opcode::LoadDerive {
                let id = ins.args[0] as usize;
                if plan
                    .cached_body(id as u32)
                    .is_some_and(|r| r.owner.is_some())
                {
                    out.insert(id);
                }
            }
        }
    }
    out
}

impl Em<'_> {
    pub(super) fn declare_derives(
        &mut self,
        top: &Scope,
        site_attrs: bool,
    ) -> Result<String, String> {
        let plan = self.plan;
        let mut body = String::new();
        for (i, r) in plan.derives.iter().enumerate() {
            if r.unsettled {
                continue;
            }
            let f = code::function(
                plan,
                plan.code(r.body),
                &code::evaluation(top, format!("derive {:?}", plan.str(r.name)), false),
                0,
                &mut self.uses,
            )
            .map_err(|e| format!("derive {}: {e}", plan.str(r.name)))?;
            let memo = self.uses.rt("memo");
            let _ = write!(
                body,
                "const d_{i}={memo}({f},{}{});",
                serde_json::to_string(&type_code(plan, r.ty)).unwrap(),
                if site_attrs {
                    format!(",{}", serde_json::to_string(plan.str(r.name)).unwrap())
                } else {
                    String::new()
                }
            );
        }
        body.push_str(&self.unsettled(None, &mut top.clone())?);
        Ok(body)
    }

    fn unsettled(&mut self, owner: Option<u32>, scope: &mut Scope) -> Result<String, String> {
        let rows: Vec<_> = self
            .plan
            .derives
            .iter()
            .enumerate()
            .filter(|(_, row)| row.unsettled && row.owner.map(|a| a.0) == owner)
            .collect();
        if rows.is_empty() {
            return Ok(String::new());
        }
        if owner.is_some() {
            let arm_depth = self.mount_templates.scope_depth + 1;
            let names = std::rc::Rc::make_mut(&mut scope.local_derives);
            for (ordinal, &(i, _)) in rows.iter().enumerate() {
                if scope.capture {
                    names.insert(i, (format!("_{ordinal}"), arm_depth));
                } else {
                    names.insert(i, (format!("d_{i}"), 0));
                }
            }
        }
        let mut at_read_scope = scope.clone();
        at_read_scope.unsettled = true;
        at_read_scope.evaluation = None;
        at_read_scope.capture = true;
        let mut cached_scope = scope.clone();
        cached_scope.unsettled = false;
        cached_scope.evaluation = None;
        cached_scope.capture = true;
        let depth = self.mount_templates.scope_depth + 1;
        let mut read_templates = super::templates::Templates::computations(depth, "$budget");
        let mut memo_templates = super::templates::Templates::mounts(depth);
        enum Entry {
            AtRead {
                name: String,
                slot: usize,
            },
            Cached {
                index: usize,
                name: String,
                ref_name: String,
                slot: usize,
            },
        }
        let mut entries = Vec::with_capacity(rows.len());
        let mut read_parts = Vec::new();
        let mut memo_parts = Vec::new();
        for (i, row) in rows {
            let (name, ref_name) = match scope.local_derives.get(&i) {
                Some((suffix, depth)) if *depth > 0 => (
                    code::binder_decl(*depth, "d_L", suffix),
                    code::binder_ref(*depth, "d_L", suffix),
                ),
                Some((name, _)) => (name.clone(), name.clone()),
                None => {
                    let name = format!("d_{i}");
                    (name.clone(), name)
                }
            };
            if row.cached {
                let f = code::function(
                    self.plan,
                    self.plan.code(row.body),
                    &cached_scope,
                    0,
                    &mut self.uses,
                )?;
                // Resolve captures when the value is read. Its resource or another
                // getter may be declared after this one in the same scope.
                let body = f.strip_prefix("()=>").expect("cached derive function");
                let expr = memo_templates.expression(body.into());
                let slot = memo_parts.len();
                memo_parts.push(expr);
                entries.push(Entry::Cached {
                    index: i,
                    name,
                    ref_name,
                    slot,
                });
            } else {
                let f = code::function(
                    self.plan,
                    self.plan.code(row.body),
                    &at_read_scope,
                    0,
                    &mut self.uses,
                )?;
                let body = f.strip_prefix("($budget)=>").expect("at-read function");
                let expr = read_templates.expression(body.into());
                let slot = read_parts.len();
                read_parts.push(expr);
                entries.push(Entry::AtRead { name, slot });
            }
        }
        const SEP: &str = "\u{0001}";
        let (read_decls, rendered_reads) = if read_parts.is_empty() {
            (String::new(), Vec::new())
        } else {
            let (d, r) = read_templates.render(read_parts.join(SEP), scope.capture, "$read");
            (d, r.split(SEP).map(str::to_owned).collect())
        };
        let (memo_decls, rendered_memos) = if memo_parts.is_empty() {
            (String::new(), Vec::new())
        } else {
            let (d, r) = memo_templates.render(memo_parts.join(SEP), scope.capture, "$memo");
            (d, r.split(SEP).map(str::to_owned).collect())
        };
        let mut out = String::new();
        out.push_str(&read_decls);
        out.push_str(&memo_decls);
        for entry in entries {
            match entry {
                Entry::AtRead { name, slot } => {
                    let read = self.uses.budget("$atRead");
                    let expr = &rendered_reads[slot];
                    write!(out, "const {name}={read}($budget=>{expr});").unwrap();
                }
                Entry::Cached {
                    index,
                    name,
                    ref_name,
                    slot,
                } => {
                    let memo = self.uses.rt("childMemo");
                    let expr = &rendered_memos[slot];
                    write!(out, "const {name}={memo}(()=>{expr});").unwrap();
                    if let Some(rows) = &scope.rows {
                        if owner.is_some() && self.action_owned_derives.contains(&index) {
                            let key = scope.operand(format!("\"d{index}\""));
                            write!(out, "{rows}[{key}]={ref_name};").unwrap();
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    pub(super) fn region(&mut self, r: u32, parent: &str, scope: &Scope) -> Result<(), String> {
        let plan = self.plan;
        let row = &plan.regions[r as usize];
        match row.kind {
            RegionKind::When | RegionKind::Match => {
                let subject = self.subject(r, scope, Some(parent))?;
                let arm_scope_depth = self.mount_templates.scope_depth + 1;
                let bound = (row.kind == RegionKind::Match).then(|| "b".to_string());
                let bound_param = (row.kind == RegionKind::Match)
                    .then(|| code::binder_decl(arm_scope_depth, "b", ""));
                let mut inner = scope.clone();
                inner.frames.push(Frame {
                    bound: bound.clone(),
                    depth: arm_scope_depth,
                    ..Frame::default()
                });
                let mut bodies = Vec::new();
                for (k, arm) in row.arms.iter().map(|a| a.0).enumerate() {
                    let saved = std::mem::take(&mut self.out);
                    // `match`'s none arm holds no binding.
                    let mut sc = if k == 0 {
                        inner.clone()
                    } else {
                        let mut s = scope.clone();
                        s.frames.push(Frame::default());
                        s
                    };
                    sc.capture = true;
                    // The arm's own slots, started from their initializers
                    // each time it shows, dropped when it hides (LLP 1017 P4c).
                    // A tab panel's one arm (LLP 1075.003 §9.14): the dev
                    // loop carries its state by the panel's `id`, as the runner does.
                    let panel = self.dev_reload
                        && row
                            .parent
                            .is_some_and(|p| self.panels.binary_search(&p).is_ok());
                    let carry = panel.then(|| format!("{parent}.getAttribute(\"id\")"));
                    let seg = sc.operand(format!("\"/{r}:{k}\""));
                    let path = self.instance_path(&mut sc, seg, arm);
                    self.out.push_str(&path);
                    let decl = self.owned(arm, &format!("$a{arm}"), &mut sc, carry.as_deref())?;
                    self.out.push_str(&decl);
                    let outer_names = self.next_local_element;
                    self.next_local_element = Some(0);
                    let binds = !path.is_empty() || !decl.is_empty() || (k == 0 && bound.is_some());
                    if binds {
                        // This arm's bindings (getters, row state, match payload, path) are lexical
                        // operands so mounts shared outside the arm receive them from the caller.
                        self.mount_templates.scope_depth += 1;
                        let children = self.children(self.sites.of_arm(arm), "p", &sc);
                        self.mount_templates.scope_depth -= 1;
                        children?;
                    } else {
                        self.children(self.sites.of_arm(arm), "p", &sc)?;
                    }
                    self.next_local_element = outer_names;
                    let built = std::mem::replace(&mut self.out, saved);
                    let params = match (&bound_param, k) {
                        (Some(b), 0) => format!("p,{b}"),
                        _ => "p".into(),
                    };
                    bodies.push(self.mount_templates.mount(
                        &params,
                        built,
                        None,
                        Some(region_site(plan, r)),
                    ));
                }
                while bodies.len() < 2 {
                    bodies.push("0".into());
                }
                let f = self.uses.rt(if row.kind == RegionKind::When {
                    "when"
                } else {
                    "match"
                });
                let sh = self.shared_when_arg(row.arms, scope);
                let mut arm_ids = row.arms.iter();
                let m0 = arm_ids.next().map_or(super::answers::ReadMask::Zero, |a| {
                    self.answers.arm_read_mask(a.0)
                });
                let m1 = arm_ids.next().map_or(super::answers::ReadMask::Zero, |a| {
                    self.answers.arm_read_mask(a.0)
                });
                let rd = if m0 == super::answers::ReadMask::Opaque
                    && (bodies[1] == "0" || m1 == super::answers::ReadMask::Opaque)
                {
                    String::new()
                } else {
                    let rd_lit = if bodies[1] == "0" {
                        format!("[{}]", m0.to_js())
                    } else {
                        format!("[{},{}]", m0.to_js(), m1.to_js())
                    };
                    let rd_op = scope.operand(rd_lit);
                    if sh.is_empty() {
                        format!(",0,{rd_op}")
                    } else {
                        format!(",{rd_op}")
                    }
                };
                let _ = write!(
                    self.out,
                    "{f}({parent},{subject},{},{}{sh}{rd});",
                    bodies[0], bodies[1]
                );
            }
            RegionKind::Each => self.each(r, parent, scope, None)?,
        }
        Ok(())
    }

    pub fn subject(&mut self, r: u32, outer: &Scope, el: Option<&str>) -> Result<String, String> {
        let row = &self.plan.regions[r as usize];
        let kind = match row.kind {
            RegionKind::Each => "each",
            RegionKind::When => "when",
            RegionKind::Match => "match",
        };
        let scope = self.site_evaluation(
            outer,
            region_site(self.plan, r),
            format!("{kind} subject"),
            true,
        );
        let subject = if el.is_some() {
            self.mount_function(row.subject, &scope)
        } else {
            self.f(row.subject, &scope)
        }
        .map_err(|x| format!("region {r}: {x}"))?;
        let (Some(parent), Some(owners)) = (el, self.answers.status_region(r)) else {
            return Ok(subject);
        };
        let owners = super::answers::status_owners(owners, &scope);
        let guard = self.uses.rt("statusSubject");
        Ok(format!(
            "(globalThis.__exactRender?{guard}({parent},{subject},{owners}):{subject})"
        ))
    }

    /// The declaration of arm `arm`'s own slots, as `name` (the enclosing
    /// instances' slots spread in), initialized in declaration order so a
    /// later slot can read an earlier one through `name`; empty when it
    /// owns none. `carry`, the dev loop's for a tab panel's arm: an
    /// expression naming the panel, by which each is carried across a reload.
    pub(super) fn owned(
        &mut self,
        arm: u32,
        name: &str,
        scope: &mut Scope,
        carry: Option<&str>,
    ) -> Result<String, String> {
        let plan = self.plan;
        let arm_depth = self.mount_templates.scope_depth + 1;
        let local_name = scope
            .capture
            .then(|| code::binder_decl(arm_depth, "$a", ""));
        let name = local_name.as_deref().unwrap_or(name);
        // A child's resources this arm's instances own (LLP 1035.005.004 D1).
        let requests: Vec<usize> = (plan.resources.iter().enumerate())
            .filter(|(_, r)| r.owner.is_some_and(|a| a.0 == arm))
            .map(|(i, _)| i)
            .collect();
        // And its mutations (D6).
        let sends: Vec<usize> = (plan.mutations.iter().enumerate())
            .filter(|(_, m)| m.owner.is_some_and(|a| a.0 == arm))
            .map(|(i, _)| i)
            .collect();
        let tasks: Vec<usize> = plan
            .timers
            .iter()
            .enumerate()
            .filter(|(_, t)| t.owner.is_some_and(|a| a.0 == arm))
            .map(|(i, _)| i)
            .collect();
        let has_action_derives = self
            .action_owned_derives
            .iter()
            .any(|&i| plan.derives[i].owner.is_some_and(|a| a.0 == arm));
        if self.answers.slots(arm).is_empty()
            && requests.is_empty()
            && sends.is_empty()
            && tasks.is_empty()
            && !has_action_derives
        {
            return self.unsettled(Some(arm), scope);
        }
        let mut decl = match &scope.rows {
            Some(outer) => format!("const {name}={{...{outer}}};"),
            None => format!("const {name}={{}};"),
        };
        scope.rows = Some(if scope.capture {
            code::binder_ref(arm_depth, "$a", "")
        } else {
            name.to_string()
        });
        scope.owned_arms.insert(arm);
        scope
            .row_slots
            .extend(self.answers.slots(arm).iter().copied());
        decl.push_str(&self.unsettled(Some(arm), scope)?);
        for &k in self.answers.slots(arm) {
            scope.row_slots.insert(k);
            let slot = &plan.slots[k];
            let init = code::expression(
                plan,
                plan.code(slot.init),
                &self.site_evaluation(
                    scope,
                    region_site(plan, plan.arms[arm as usize].region.0),
                    format!("state {:?} initializer", plan.str(slot.name)),
                    true,
                ),
                &mut self.uses,
            )
            .map_err(|x| format!("child state {}: {x}", plan.str(slot.name)))?;
            // Typed as a root slot is: its initializer and every write
            // conform, or the runner refuses (SlotType).
            let ty = serde_json::to_string(&type_code(plan, slot.ty)).unwrap();
            let state = self.uses.rt("state");
            if let Some(panel) = carry {
                let quoted = serde_json::to_string(plan.str(slot.name)).unwrap();
                let declared = type_json(plan, slot.ty);
                let k = scope.operand(k.to_string());
                let _ = write!(
                    decl,
                    "{name}[{k}]=$devSig({quoted}+\"@\"+{panel},()=>{init},{ty},{declared},false,{state});"
                );
                continue;
            }
            let slot_name = string_name(plan, slot, scope);
            let k = scope.operand(k.to_string());
            let _ = write!(decl, "{name}[{k}]={state}(()=>{init},{ty}{slot_name});");
        }
        // Asked after the instance's state is initialized (D2).
        let path = scope.path.clone().unwrap_or_else(|| "\"\"".into());
        for i in requests {
            decl.push_str(&super::resources::owned(
                plan,
                i,
                name,
                &path,
                scope,
                self.baked,
                &mut self.uses,
            )?);
        }
        // Made after its requests, which its sends refresh.
        for i in sends {
            decl.push_str(&super::mutations::owned(
                plan,
                i,
                name,
                scope,
                &mut self.uses,
            )?);
        }
        for i in tasks {
            decl.push_str(&super::timers::task(plan, i, scope, &mut self.uses)?);
        }
        Ok(decl)
    }

    /// Extend the path only where a descendant resource or task reads it.
    fn instance_path(&mut self, scope: &mut Scope, segment: String, arm: u32) -> String {
        if !self.path_arms[arm as usize] {
            return String::new();
        }
        let outer = scope.path.clone().unwrap_or_else(|| "\"\"".into());
        let arm_depth = self.mount_templates.scope_depth + 1;
        let name = if scope.capture {
            code::binder_decl(arm_depth, "$q", "")
        } else {
            format!("$q{arm}")
        };
        scope.path = Some(if scope.capture {
            code::binder_ref(arm_depth, "$q", "")
        } else {
            name.clone()
        });
        format!("const {name}={outer}+{segment};")
    }

    pub(super) fn each_key(&mut self, r: u32, inner: &Scope) -> Result<(String, bool), String> {
        let plan = self.plan;
        let row_depth = self.mount_templates.scope_depth + 1;
        debug_assert!(inner.capture);
        let before = self.uses.metered;
        let mut scope = inner.clone();
        scope.evaluation = None;
        let key = self
            .f(plan.regions[r as usize].key, &scope)
            .map_err(|x| format!("region {r} key: {x}"))?;
        let expanded = self.mount_templates.expand_inline(&key);
        let idx = row_depth - self.mount_templates.declaration_depth() - 1;
        let pure = crate::reads::pure_key(&expanded, &format!("i{idx}"), &format!("x{idx}"));
        let key = code::called_expression(code::evaluated(
            key,
            &self.site_evaluation(inner, region_site(plan, r), "each key".into(), true),
            before,
            &mut self.uses,
        ));
        let item = code::binder_decl(row_depth, "i", "");
        let index = code::binder_decl(row_depth, "x", "");
        Ok((format!("({item},{index})=>{key}"), pure))
    }

    pub(super) fn each_frame(&self, region: exact_plan::RegionsId) -> Frame {
        Frame {
            item: Some("i".into()),
            index: Some("x".into()),
            bound: None,
            depth: self.mount_templates.scope_depth + 1,
            region: Some(region),
        }
    }

    /// A `for`, or a virtualized list's rows when `list` carries the
    /// list's options (list.js `vl`).
    pub(super) fn each(
        &mut self,
        r: u32,
        parent: &str,
        scope: &Scope,
        list: Option<String>,
    ) -> Result<(), String> {
        let plan = self.plan;
        let subject = self.subject(r, scope, Some(parent))?;
        let arm = plan.regions[r as usize].arms.start;
        let mut inner = scope.clone();
        inner.capture = true;
        inner.frames.push(self.each_frame(exact_plan::RegionsId(r)));
        let (key, pure) = self.each_key(r, &inner)?;
        let row_depth = self.mount_templates.scope_depth + 1;
        let item = code::binder_decl(row_depth, "i", "");
        let index = code::binder_decl(row_depth, "x", "");
        // The row's own slots, started from their initializers when
        // the row is created and kept with its key (LLP 1017 P4c).
        // The row's identity (`$k`, rows.js `rowKey`) names its instances.
        let path = if self.path_arms[arm as usize] && list.is_none() {
            let row_path = self.uses.rt("rowPath");
            let seg = inner.operand(format!("\"/{r}=\""));
            self.instance_path(&mut inner, format!("{seg}+{row_path}($k)"), arm)
        } else {
            String::new()
        };
        let row_key = if path.is_empty() { "" } else { ",$k" };
        let rows_decl = self.owned(arm, &format!("$r{r}"), &mut inner, None)?;
        let saved = std::mem::take(&mut self.out);
        let outer_names = self.next_local_element;
        if list.is_none() {
            self.next_local_element = Some(0);
        }
        self.out.push_str(&path);
        self.out.push_str(&rows_decl);
        self.mount_templates.scope_depth += 1;
        let children = self.children(self.sites.of_arm(arm), "p", &inner);
        self.mount_templates.scope_depth -= 1;
        children?;
        self.next_local_element = outer_names;
        let built = std::mem::replace(&mut self.out, saved);
        match list {
            Some(opts) => {
                let inputs = self.row_inputs(r, scope)?;
                self.mount_templates.scope_depth += 1;
                let text = self.logical_children(self.sites.of_arm(arm), &inner, false);
                let reveal = self.logical_children(self.sites.of_arm(arm), &inner, true);
                self.mount_templates.scope_depth -= 1;
                let text = text?;
                let reveal = reveal?;
                let probe = if reveal == "[]" {
                    String::new()
                } else {
                    let body = crate::hoist::mark(&format!(
                        "{rows_decl}for(const find of {reveal}){{const hit=find?.($id,$inspect);if(hit)return hit;}}"
                    ));
                    format!(",reveal:({item},{index},$id,$inspect)=>{{{body}}}")
                };
                let sh = self
                    .shared_arm_js(arm, scope)
                    .map(|sh| format!(",sh:{sh}"))
                    .unwrap_or_default();
                let _ = write!(
                    self.out,
                    "$vl({parent},{subject},{key},(p,{item},{index})=>{{{}}},{{...{opts},{inputs}{sh}{probe},text:({item},{index})=>{{{}}}}});",
                    crate::hoist::mark(&built),
                    crate::hoist::mark(&format!("{rows_decl}return {text};"))
                );
            }
            None => {
                let each = self.uses.rt("each");
                let sh = self.shared_arm_js(arm, scope);
                let sync = self.portal_sync_each(r, arm);
                let rd = if sync {
                    None
                } else {
                    match self.answers.arm_read_mask(arm) {
                        super::answers::ReadMask::Opaque => None,
                        mask => Some(scope.operand(mask.to_js())),
                    }
                };
                // `each`'s arguments after the row's builder, written up to the
                // last one given: whether the key is pure; the region, which a
                // development build names for inspect mode's instance paths
                // (rt.js `Eaches`, LLP 1122 T2b); the shared arm; whether this
                // list adopts all rows synchronously on a `portal` page
                // (LLP 1013.002 D7); and the row arm's transitive read mask.
                let tail = [
                    pure.then(|| "1".to_owned()),
                    self.dev_reload.then(|| scope.operand(r.to_string())),
                    sh,
                    sync.then(|| "1".to_owned()),
                    rd,
                ];
                let given = tail
                    .iter()
                    .rposition(Option::is_some)
                    .map_or(0, |at| at + 1);
                let mut extra = String::new();
                for (at, arg) in tail.iter().take(given).enumerate() {
                    let unsaid = if at == 0 { "0" } else { "void 0" };
                    let _ = write!(extra, ",{}", arg.as_deref().unwrap_or(unsaid));
                }
                let params = format!("p,{item},{index}{row_key}");
                let row =
                    self.mount_templates
                        .mount(&params, built, None, Some(region_site(plan, r)));
                let _ = write!(self.out, "{each}({parent},{subject},{key},{row}{extra});");
            }
        }
        Ok(())
    }

    /// Whether an `each` region on a page that uses `portal` must adopt all of
    /// its rows synchronously during boot rather than deferring past `AdoptBy`
    /// (LLP 1013.002 D7): any `each` inside a mover/hatch/module, or whose
    /// subtree can declare a mover (`portal`), a destination (`id`), a hatch
    /// (`hatch`), or a custom module (`NativeView`). Plain lists on the same
    /// page keep sliced adoption.
    fn portal_sync_each(&self, r: u32, arm: u32) -> bool {
        if !self.portals {
            return false;
        }
        let plan = self.plan;
        let has_any = |node: exact_plan::NodesId, props: &[PropId]| {
            plan.node(node).bindings.iter().any(|b| {
                let b = plan.binding(b);
                b.kind == BindingKind::Prop && props.iter().any(|p| b.id == *p as u16)
            })
        };
        let is_native = |node: exact_plan::NodesId| {
            plan.node(node).node_type == exact_kernel::NodeType::NativeView as u8
        };
        let mut parent_node = plan.regions[r as usize].parent;
        let mut parent_arm = plan.regions[r as usize].arm;
        loop {
            if let Some(n) = parent_node {
                if is_native(n) || has_any(n, &[PropId::Portal, PropId::Hatch]) {
                    return true;
                }
                let nr = plan.node(n);
                parent_node = nr.parent;
                parent_arm = nr.arm;
            } else if let Some(a) = parent_arm {
                let rr = &plan.regions[plan.arms[a.0 as usize].region.0 as usize];
                parent_node = rr.parent;
                parent_arm = rr.arm;
            } else {
                break;
            }
        }
        let mut stack = self.sites.of_arm(arm).to_vec();
        while let Some(site) = stack.pop() {
            match site {
                super::Site::Node(n) => {
                    let id = exact_plan::NodesId(n);
                    if is_native(id) || has_any(id, &[PropId::Portal, PropId::Id, PropId::Hatch]) {
                        return true;
                    }
                    stack.extend_from_slice(self.sites.of_node(n));
                }
                super::Site::Region(nested) => {
                    for a in plan.region(exact_plan::RegionsId(nested)).arms.iter() {
                        stack.extend_from_slice(self.sites.of_arm(a.0));
                    }
                }
            }
        }
        false
    }
}

/// A root slot's signal, `s_<i>`, from its initializer.
pub(super) fn root_slot(
    plan: &Plan,
    i: usize,
    top: &Scope,
    dev_reload: bool,
    uses: &mut code::Uses,
    body: &mut String,
) -> Result<(), String> {
    let r = &plan.slots[i];
    let init = code::expression(
        plan,
        plan.code(r.init),
        &code::evaluation(
            top,
            format!("state {:?} initializer", plan.str(r.name)),
            false,
        ),
        uses,
    )
    .map_err(|e| format!("slot {}: {e}", plan.str(r.name)))?;
    let ty = serde_json::to_string(&type_code(plan, r.ty)).unwrap();
    // A persisted slot starts from the store's value where it fits; a key absent at
    // launch stays absent until a standing commit leaves the slot at another storable
    // value (LLP 1116 D5, persist.js). Its type names an enum's members, so a stored
    // member the app no longer declares does not fit, as the runner's `conforms` has it.
    let quoted = serde_json::to_string(plan.str(r.name)).unwrap();
    let scope = if r.persist == exact_plan::PersistScope::Window {
        ",true"
    } else {
        ""
    };
    let init = if r.is_persisted() {
        format!(
            "$stored({quoted},{init},{}{scope})",
            surface_type_json(plan, r.ty)
        )
    } else {
        init
    };
    // A late slot's value is its initializer's as the boot starts (rt.js `late`)
    let init = if r.late { format!("()=>{init}") } else { init };
    if dev_reload {
        let make = if r.late { "$devLate" } else { "$devSig" };
        let declared = type_json(plan, r.ty);
        let _ = write!(body, "const s_{i}={make}({quoted},{init},{ty},{declared});");
    } else {
        let make = uses.rt(if r.late { "late" } else { "sig" });
        let name = string_name(plan, r, top);
        let _ = write!(body, "const s_{i}={make}({init},{ty}{name});");
    }
    if r.is_persisted() {
        let _ = write!(
            body,
            "$keep(s_{i},{quoted},{}{scope});",
            surface_type_json(plan, r.ty)
        );
    }
    Ok(())
}

/// A string slot's name, as `sig`'s third argument: a write past MAX_STRING
/// is refused naming it (the runner's StringTooLong, LLP 1090 D6).
fn string_name(plan: &Plan, slot: &exact_plan::SlotsRow, scope: &Scope) -> String {
    if type_code(plan, slot.ty) == "s" {
        format!(
            ",{}",
            scope.operand(serde_json::to_string(slot.declared_name(plan)).unwrap())
        )
    } else {
        String::new()
    }
}

/// Whether plan node `node` says `portal`, literal or bound, as the runner
/// reads it (`instance::portal`).
pub(super) fn bears_portal(plan: &Plan, node: exact_plan::NodesId) -> bool {
    (plan.node(node).bindings.iter()).any(|b| {
        let b = plan.binding(b);
        b.kind == BindingKind::Prop && b.id == PropId::Portal as u16
    })
}

fn region_site(plan: &Plan, mut region: u32) -> u32 {
    loop {
        let row = &plan.regions[region as usize];
        if let Some(parent) = row.parent {
            return parent.0;
        }
        let Some(arm) = row.arm else {
            return 0;
        };
        region = plan.arms[arm.0 as usize].region.0;
    }
}

#[cfg(test)]
mod tests {
    /// A persisted enum slot gives persist.js its members, so a stored member the
    /// app no longer declares is refused at boot and from another tab, as the
    /// runner's `conforms` refuses it (runner/src/runner/persist.rs).
    #[test]
    fn a_persisted_enum_slot_names_its_members_to_the_store() {
        let plan = contract::compile(
            "component App\n  state mode: enum<\"light\", \"dark\"> = \"light\" persist\n  state modes: enum<\"light\", \"dark\">[] = [] persist\n  view\n    text mode\n",
        )
        .unwrap();
        let js = crate::emit::emit(&plan, false, false).unwrap().js;
        assert!(
            js.contains(r#"$stored("mode","light",["e",["light","dark"]])"#),
            "{js}"
        );
        assert!(js.contains(r#",["[",["e",["light","dark"]]]);"#), "{js}");
        assert!(js.contains(r#""mode",["e",["light","dark"]]);"#), "{js}");
    }

    #[test]
    fn names_js_exports_persisted_slots_by_scope() {
        let plain =
            contract::compile("component App\n  state n = 0\n  view\n    text `${n}`\n").unwrap();
        let out = crate::emit::emit(&plain, false, false).unwrap();
        assert!(
            out.names.contains("export const persisted=[[],[]];"),
            "{}",
            out.names
        );

        let persisted = contract::compile(
            "component App\n  state tone = \"default\" persist\n  state draft = \"\" persist window\n  state ephem = 0\n  view\n    text `${tone}:${draft}:${ephem}`\n",
        )
        .unwrap();
        let out = crate::emit::emit(&persisted, false, false).unwrap();
        assert!(
            out.names
                .contains(r#"export const persisted=[["tone"],["draft"]];"#),
            "{}",
            out.names
        );
    }
}

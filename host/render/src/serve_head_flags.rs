use exact_plan::Plan;

/// Static scan of `head status=` reachability: returns `(any, per_route)` where
/// `any` is whether any `head` node in `plan` binds `PropId::HeadStatus`, and
/// `per_route[i]` is whether route `i` may reach such a node. Unknown guards
/// stay conservative (`true`) so early flush never commits a 200 head for a
/// route that might choose a non-200 status.
pub(super) fn plan_head_flags(plan: &Plan) -> (bool, Vec<bool>) {
    let mut per_route = vec![false; plan.routes.len()];
    let mut any = false;
    let has_tabs = plan.routes.iter().any(|r| r.tab);
    for node in plan.nodes.iter() {
        if node.node_type != exact_kernel::NodeType::Head as u8 {
            continue;
        }
        let sets_status = node.bindings.iter().any(|id| {
            let b = plan.binding(id);
            b.kind == exact_plan::BindingKind::Prop
                && b.id == exact_kernel::PropId::HeadStatus as u16
        });
        if !sets_status {
            continue;
        }
        any = true;
        if plan.routes.is_empty() {
            continue;
        }
        let Some(router) = plan.router else {
            per_route.fill(true);
            continue;
        };
        let mut chain = Vec::new();
        let mut parent_node = node.parent;
        let mut parent_arm = node.arm;
        for _ in 0..=plan.nodes.len() + plan.regions.len() {
            if let Some(p) = parent_node {
                let nr = plan.node(p);
                parent_node = nr.parent;
                parent_arm = nr.arm;
            } else if let Some(a) = parent_arm {
                let r = plan.arm(a).region;
                chain.push((r, a));
                let rr = plan.region(r);
                parent_node = rr.parent;
                parent_arm = rr.arm;
            } else {
                break;
            }
        }
        for (route_idx, flag) in per_route.iter_mut().enumerate() {
            if *flag {
                continue;
            }
            if head_reachable_for_route(plan, router, route_idx, &chain, has_tabs) {
                *flag = true;
            }
        }
    }
    (any, per_route)
}

fn route_ancestors<'a>(plan: &'a Plan, route_idx: usize) -> Vec<&'a str> {
    let mut out = Vec::new();
    let mut cur = Some(route_idx);
    for _ in 0..plan.routes.len() {
        let Some(idx) = cur else { break };
        let row = &plan.routes[idx];
        out.push(plan.str(row.name));
        cur = row.parent.map(|p| p.0 as usize);
    }
    out
}

fn head_reachable_for_route(
    plan: &Plan,
    router: exact_plan::SlotsId,
    route_idx: usize,
    chain: &[(exact_plan::RegionsId, exact_plan::ArmsId)],
    has_tabs: bool,
) -> bool {
    let top_name = plan.str(plan.routes[route_idx].name);
    for (idx, &(region_id, arm_id)) in chain.iter().enumerate() {
        let region = plan.region(region_id);
        if region.kind != exact_plan::RegionKind::When {
            continue;
        }
        let want_true = match arm_id.0.checked_sub(region.arms.start) {
            Some(0) => true,
            Some(1) => false,
            _ => continue,
        };
        let reader_arm = chain.get(idx + 1).map(|&(_, a)| a);
        let stack_depth = (!has_tabs)
            .then(|| {
                chain[idx + 1..].iter().position(|&(enc_r, _)| {
                    let enc = plan.region(enc_r);
                    enc.kind == exact_plan::RegionKind::Each
                        && is_stack_of_router(plan, plan.code(enc.subject), router, 0)
                })
            })
            .flatten();
        let code = plan.code(region.subject);
        if let Some(depth) = stack_depth {
            let ancestors = route_ancestors(plan, route_idx);
            let possible = ancestors.iter().any(|&entry_name| {
                !matches!(
                    eval_route_guard(
                        plan,
                        router,
                        code,
                        reader_arm,
                        top_name,
                        Some((depth, entry_name)),
                        0,
                    ),
                    GuardVal::Bool(b) if b != want_true
                )
            });
            if !possible {
                return false;
            }
        } else if matches!(
            eval_route_guard(plan, router, code, reader_arm, top_name, None, 0),
            GuardVal::Bool(b) if b != want_true
        ) {
            return false;
        }
    }
    true
}

fn is_stack_of_router(plan: &Plan, code: &[u8], router: exact_plan::SlotsId, depth: u8) -> bool {
    use exact_plan::{Opcode as O, Stdlib};
    if depth > 8 {
        return false;
    }
    let Ok(insns) = exact_runner::vm::instructions(code).collect::<Result<Vec<_>, _>>() else {
        return false;
    };
    match insns.as_slice() {
        [a, b, c]
            if a.op == O::LoadSlot
                && a.args[0] == u64::from(router.0)
                && b.op == O::Call
                && Stdlib::from_wire(b.args[0] as u8) == Some(Stdlib::Stack)
                && c.op == O::Return =>
        {
            true
        }
        [a, b] if a.op == O::LoadDerive && b.op == O::Return => {
            plan.derives.get(a.args[0] as usize).is_some_and(|row| {
                row.owner.is_none()
                    && is_stack_of_router(plan, plan.code(row.body), router, depth + 1)
            })
        }
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GuardVal<'a> {
    Unknown,
    LocalBool(usize, bool),
    Router,
    Entry(&'a str),
    Str(&'a str),
    Bool(bool),
}

fn eval_route_guard<'a>(
    plan: &'a Plan,
    router: exact_plan::SlotsId,
    code: &[u8],
    reader_arm: Option<exact_plan::ArmsId>,
    top_name: &'a str,
    stack_entry: Option<(usize, &'a str)>,
    depth: u8,
) -> GuardVal<'a> {
    let Ok(insns) = exact_runner::vm::instructions(code).collect::<Result<Vec<_>, _>>() else {
        return GuardVal::Unknown;
    };
    let mut steps = 0usize;
    eval_route_guard_step(
        plan,
        router,
        &insns,
        0,
        reader_arm,
        top_name,
        stack_entry,
        depth,
        Vec::new(),
        Vec::new(),
        &mut steps,
    )
}

#[allow(clippy::too_many_arguments)]
fn eval_route_guard_step<'a>(
    plan: &'a Plan,
    router: exact_plan::SlotsId,
    insns: &[exact_runner::machine::Instruction],
    mut ip: usize,
    reader_arm: Option<exact_plan::ArmsId>,
    top_name: &'a str,
    stack_entry: Option<(usize, &'a str)>,
    depth: u8,
    mut stack: Vec<GuardVal<'a>>,
    mut locals: Vec<GuardVal<'a>>,
    steps: &mut usize,
) -> GuardVal<'a> {
    use exact_plan::Opcode as O;
    while ip < insns.len() {
        *steps += 1;
        if *steps > 256 {
            return GuardVal::Unknown;
        }
        let ins = insns[ip];
        ip += 1;
        match ins.op {
            O::Bool => stack.push(GuardVal::Bool(ins.args[0] != 0)),
            O::Str => {
                if (ins.args[0] as usize) < plan.strings.len() {
                    stack.push(GuardVal::Str(
                        plan.str(exact_plan::StrId(ins.args[0] as u32)),
                    ));
                } else {
                    return GuardVal::Unknown;
                }
            }
            O::LoadSlot => {
                if ins.args[0] == u64::from(router.0) {
                    stack.push(GuardVal::Router);
                } else {
                    stack.push(GuardVal::Unknown);
                }
            }
            O::LoadDerive => {
                let val = if depth < 8 {
                    plan.derives
                        .get(ins.args[0] as usize)
                        .map_or(GuardVal::Unknown, |row| {
                            if row.owner.is_none() {
                                eval_route_guard(
                                    plan,
                                    router,
                                    plan.code(row.body),
                                    None,
                                    top_name,
                                    None,
                                    depth + 1,
                                )
                            } else if let Some(cut) = plan.frame_cut(reader_arm, row.owner) {
                                let adjusted = stack_entry.and_then(|(d, name)| {
                                    d.checked_sub(cut as usize).map(|d| (d, name))
                                });
                                eval_route_guard(
                                    plan,
                                    router,
                                    plan.code(row.body),
                                    row.owner,
                                    top_name,
                                    adjusted,
                                    depth + 1,
                                )
                            } else {
                                GuardVal::Unknown
                            }
                        })
                } else {
                    GuardVal::Unknown
                };
                stack.push(val);
            }
            O::LoadItem => match stack_entry {
                Some((d, name)) if ins.args[0] == d as u64 => stack.push(GuardVal::Entry(name)),
                _ => stack.push(GuardVal::Unknown),
            },
            O::Field => {
                let Some(obj) = stack.pop() else {
                    return GuardVal::Unknown;
                };
                match (obj, ins.args[0]) {
                    (GuardVal::Entry(name), 1) => stack.push(GuardVal::Str(name)),
                    _ => stack.push(GuardVal::Unknown),
                }
            }
            O::Call => {
                let Some(std_fn) = exact_plan::Stdlib::from_wire(ins.args[0] as u8) else {
                    return GuardVal::Unknown;
                };
                let arity = std_fn.arity();
                if stack.len() < arity {
                    return GuardVal::Unknown;
                }
                let at = stack.len() - arity;
                let res = if std_fn == exact_plan::Stdlib::Top
                    && arity == 1
                    && stack[at] == GuardVal::Router
                {
                    GuardVal::Entry(top_name)
                } else {
                    GuardVal::Unknown
                };
                stack.truncate(at);
                stack.push(res);
            }
            O::Eq | O::Ne => {
                let (Some(b), Some(a)) = (stack.pop(), stack.pop()) else {
                    return GuardVal::Unknown;
                };
                let val = match (a, b) {
                    (GuardVal::Str(x), GuardVal::Str(y)) => {
                        GuardVal::Bool(if ins.op == O::Eq { x == y } else { x != y })
                    }
                    (GuardVal::Bool(x), GuardVal::Bool(y)) => {
                        GuardVal::Bool(if ins.op == O::Eq { x == y } else { x != y })
                    }
                    _ => GuardVal::Unknown,
                };
                stack.push(val);
            }
            O::Not => {
                let Some(v) = stack.pop() else {
                    return GuardVal::Unknown;
                };
                let val = match v {
                    GuardVal::Bool(b) => GuardVal::Bool(!b),
                    GuardVal::LocalBool(idx, neg) => GuardVal::LocalBool(idx, !neg),
                    _ => GuardVal::Unknown,
                };
                stack.push(val);
            }
            O::Pop => {
                if stack.pop().is_none() {
                    return GuardVal::Unknown;
                }
            }
            O::BindLocal => {
                let Some(v) = stack.pop() else {
                    return GuardVal::Unknown;
                };
                locals.push(v);
            }
            O::LoadLocal => {
                let idx = ins.args[0] as usize;
                let Some(&v) = locals.get(idx) else {
                    return GuardVal::Unknown;
                };
                stack.push(match v {
                    GuardVal::Unknown => GuardVal::LocalBool(idx, false),
                    other => other,
                });
            }
            O::DropLocal => {
                if locals.pop().is_none() {
                    return GuardVal::Unknown;
                }
            }
            O::Jump => {
                let Ok(next) = insns.binary_search_by_key(&(ins.args[0] as usize), |i| i.pc) else {
                    return GuardVal::Unknown;
                };
                ip = next;
            }
            O::JumpIfFalse => {
                let Some(v) = stack.pop() else {
                    return GuardVal::Unknown;
                };
                let Ok(target) = insns.binary_search_by_key(&(ins.args[0] as usize), |i| i.pc)
                else {
                    return GuardVal::Unknown;
                };
                match v {
                    GuardVal::Bool(false) => ip = target,
                    GuardVal::Bool(true) => {}
                    other => {
                        let mut taken_locals = locals.clone();
                        let mut fall_locals = locals;
                        if let GuardVal::LocalBool(idx, neg) = other {
                            if let Some(slot) = taken_locals.get_mut(idx) {
                                *slot = GuardVal::Bool(neg);
                            }
                            if let Some(slot) = fall_locals.get_mut(idx) {
                                *slot = GuardVal::Bool(!neg);
                            }
                        }
                        let a = eval_route_guard_step(
                            plan,
                            router,
                            insns,
                            target,
                            reader_arm,
                            top_name,
                            stack_entry,
                            depth,
                            stack.clone(),
                            taken_locals,
                            steps,
                        );
                        let b = eval_route_guard_step(
                            plan,
                            router,
                            insns,
                            ip,
                            reader_arm,
                            top_name,
                            stack_entry,
                            depth,
                            stack,
                            fall_locals,
                            steps,
                        );
                        return if a == b { a } else { GuardVal::Unknown };
                    }
                }
            }
            O::Return => {
                return match stack.pop() {
                    Some(GuardVal::LocalBool(_, _)) | None => GuardVal::Unknown,
                    Some(v) => v,
                };
            }
            O::Number
            | O::None
            | O::Unit
            | O::LoadResource
            | O::LoadParam
            | O::LoadBound
            | O::LoadIndex
            | O::PendingResource
            | O::PendingMutation
            | O::FailedResource
            | O::FailureResource
            | O::FailedMutation
            | O::FailureMutation
            | O::CurrentResource => stack.push(GuardVal::Unknown),
            O::Some | O::Neg | O::Unwrap => {
                if stack.pop().is_none() {
                    return GuardVal::Unknown;
                }
                stack.push(GuardVal::Unknown);
            }
            O::Add
            | O::Sub
            | O::Mul
            | O::Div
            | O::Rem
            | O::Lt
            | O::Le
            | O::Gt
            | O::Ge
            | O::Concat => {
                if stack.len() < 2 {
                    return GuardVal::Unknown;
                }
                stack.truncate(stack.len() - 2);
                stack.push(GuardVal::Unknown);
            }
            _ => return GuardVal::Unknown,
        }
    }
    GuardVal::Unknown
}

//! Route, conditional and keyed arms share the lexical layout used by the view.
use crate::{
    census::Census,
    expr::Scope,
    plan::Plan,
    shapes::{capture, environment},
};
use exact_plan::{ArmsId, RegionKind, RegionsId};

// A sibling push replaces the tab's stack. A visit that reads no tab item
// can keep its descriptor and membership inputs on the same lexical values.
fn unused_tab(plan: &Plan, scope: &Scope, visit: RegionsId) -> bool {
    let Some(tab) = crate::route_scroll::entry_tabs(plan, visit).flatten() else {
        return false;
    };
    if !scope.only_item_frame(tab) || plan.facts.outer_item_reads.borrow().contains(&(tab, visit)) {
        return false;
    }
    // A surrounding declaration can read the tab from its own scope even
    // when the visit only reads the declaration's result.
    let inherited = |owner: Option<ArmsId>| {
        owner.is_some_and(|arm| scope.in_region_scope(plan.arm(arm).region))
    };
    !plan.slots.iter().any(|slot| inherited(slot.owner))
        && !plan.derives.iter().any(|derive| inherited(derive.owner))
}

#[allow(clippy::too_many_arguments, reason = "Grouping adds a one-use type.")]
pub(super) fn emit(
    plan: &Plan,
    census: &mut Census,
    scope: &Scope,
    id: usize,
    kind: RegionKind,
    subject: &str,
    key: impl FnOnce(&Scope) -> Result<String, String>,
    item: &str,
    index: Option<&str>,
    arms: &[(Option<String>, Scope)],
    lazy: Option<crate::list_window::Window>,
) -> Result<String, String> {
    let joined = scope.uses_route_frames(plan);
    let env = environment(plan, scope);
    let params: String = env.iter().map(|name| format!(",{name}")).collect();
    let frame = |value: &str, row_index: &str| {
        if joined {
            let indices = index.map_or_else(String::new, |_| format!(",[{row_index},...indices]"));
            format!(",[{value},...items]{indices}")
        } else {
            params.clone()
        }
    };
    let mut render = |expr: &Option<String>, arm: &Scope, args: &str, unique: bool| {
        let Some(expr) = expr else {
            return "[]".to_owned();
        };
        if !unique && !plan.facts.development && expr == "[]" {
            return "[]".to_owned();
        }
        let names = environment(plan, arm);
        let mut params = vec!["k".to_owned()];
        params.extend(names);
        let name = census
            .view_functions
            .declare(&params.join(","), &format!("return {expr}"));
        format!("{name}(k{args})")
    };
    let route_target = crate::regions::route_target(plan, id);
    // A conditional that selects a route by name is recorded, so the data split moves the
    // arm it calls, and only that, with the route.
    let selects = |census: &mut Census, yes: &str| {
        if !census.data_regions {
            return;
        }
        if let (Some(target), Some((arm, _))) = (route_target.as_ref(), yes.split_once('(')) {
            let test = (subject.to_owned(), arm.to_owned());
            census.route_selectors.insert(test, target.clone());
        }
    };
    let is_route_arm = route_target.is_some();
    let got = match (kind, arms) {
        (RegionKind::When, [(yes, yes_scope)]) => {
            let yes = render(yes, yes_scope, &frame("undefined", "undefined"), is_route_arm);
            selects(census, &yes);
            format!("({subject}?{yes}:[])")
        }
        (RegionKind::When, [(yes, yes_scope), (no, no_scope)]) => {
            let args = frame("undefined", "undefined");
            let yes = render(yes, yes_scope, &args, is_route_arm);
            let no = render(no, no_scope, &args, false);
            selects(census, &yes);
            format!("({subject}?{yes}:{no})")
        }
        (RegionKind::Match, [(some, some_scope), (none, none_scope)]) => {
            let some_args = if joined {
                frame(item, "undefined")
            } else {
                format!("{params},{item}")
            };
            let none_args = frame("undefined", "undefined");
            let some = render(some, some_scope, &some_args, false);
            let none = render(none, none_scope, &none_args, false);
            let select = census.view_functions.declare(
                &format!("k{params},{item}"),
                &format!("return {item}===null?{none}:{some}"),
            );
            format!("{select}(k{params},{subject})")
        }
        (RegionKind::Each, [(arm, _)]) => {
            let item_scope = scope
                .with(Some(item.into()), index.map(str::to_owned), false)
                .in_region(id as u32);
            let key_expr = key(&item_scope)?;
            let parent =
                if joined && scope.instances && unused_tab(plan, scope, RegionsId(id as u32)) {
                    if index.is_some() {
                        ",[[],indices]"
                    } else {
                        ",[],"
                    }
                    .into()
                } else {
                    capture(plan, scope)
                };
            let pattern = index.map_or_else(|| item.into(), |i| format!("[{item},{i}]"));
            let layout = match (joined, env.as_slice()) {
                (true, [_, _]) => ",[a,b]".into(),
                (true, _) => ",a".into(),
                (false, []) => String::new(),
                (false, [one]) => format!(",{one}"),
                (false, many) => format!(",[{}]", many.join(",")),
            };
            let frames = if joined {
                let indices = index.map_or_else(String::new, |i| format!(",indices=[{i},...b]"));
                format!("const items=[{item},...a]{indices};")
            } else {
                String::new()
            };
            let simple_key = if joined && !plan.facts.development {
                let tag = if index.is_some() { "p" } else { "s" };
                if key_expr == "items[0]" {
                    Some((format!("$ek_{tag}_v"), format!("return {item}")))
                } else if let Some(idx) = index.filter(|_| key_expr == "indices[0]") {
                    Some((format!("$ek_{tag}_x"), format!("return {idx}")))
                } else {
                    key_expr
                        .strip_prefix("items[0][")
                        .and_then(|rest| rest.strip_suffix(']'))
                        .filter(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
                        .map(|digits| (format!("$ek_{tag}_f{digits}"), format!("return {item}[{digits}]")))
                }
            } else {
                None
            };
            let key = if let Some((name, body)) = simple_key {
                census.view_functions.declare_shared(&name, &pattern, &body)
            } else {
                census.view_functions.declare(
                    &format!("{pattern},[k{layout}]"),
                    &format!("{frames}return {key_expr}"),
                )
            };
            let compared = plan.facts.compared_rows.borrow();
            let instance = if scope.qualified_keys {
                if compared.contains_key(&id) {
                    // A root item supplies the complete key. Its numeric spelling
                    // and occurrence count need no further JSON escaping.
                    format!(
                        r#"typeof {item}==='number'?'[[{id},"'+key+'"]]':JSON.stringify([[{id},key]])"#
                    )
                } else if plan.facts.tx_split || plan.facts.release_single_session {
                    format!(
                        "(parentKey?parentKey.slice(0,-1)+',':'[')+'[{id},'+JSON.stringify(key)+']]'"
                    )
                } else {
                    format!("JSON.stringify([...JSON.parse(parentKey||'[]'),[{id},key]])")
                }
            } else {
                format!("'r{id}:'+key")
            };
            let arm = arm.as_deref().unwrap_or("[]");
            let row = census.view_functions.declare(
                &format!("{pattern},key,[parentKey{layout}]"),
                &format!("const k={instance};{frames}return {arm}"),
            );
            if let Some(window) = lazy {
                census.list_windows.include_lazy(window);
                return Ok(format!(
                    "windowEach({subject},{key},{row},[k{parent}],'n{}',{id},{})",
                    window.row_root,
                    usize::from(window.item_only_key)
                ));
            }
            let list_expr = if census.data_regions {
                if let Some(gate) = crate::regions::data_split::tab_panel_active_expr(
                    plan,
                    RegionsId(id as u32),
                    scope,
                    joined,
                ) {
                    format!("(({gate})?{subject}:[])")
                } else {
                    subject.to_owned()
                }
            } else {
                subject.to_owned()
            };
            if let Some(slots) = compared.get(&id) {
                let selectors = slots
                    .iter()
                    .map(|s| format!("s{s}"))
                    .collect::<Vec<_>>()
                    .join(",");
                let source = super::range_rows::filter_source(plan, id)
                    .filter(|id| plan.facts.derive_functions.borrow().contains_key(id))
                    .map(|id| {
                        plan.facts.filtered_rows.set(true);
                        format!(",deriveCache.get('{id}|')?.value")
                    })
                    .unwrap_or_default();
                format!(
                    "viewportEach({id},[{selectors}],{list_expr},{key},{row},[k{parent}]{source})"
                )
            } else {
                format!("each({list_expr},{key},{row},[k{parent}])")
            }
        }
        _ => return Err("resource region beyond keyed each and option match".into()),
    };
    Ok(format!("...{got}"))
}

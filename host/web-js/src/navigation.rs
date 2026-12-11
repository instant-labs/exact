//! Which of navigation/routes.js's behaviours a plan can use (LLP 1047.002 D2.1).

use super::answers::{left_out, may_say, property, role_can};
use super::Em;
use exact_kernel::PropId;

/// The constants of navigation/routes.js, each a behaviour of the projection.
pub(crate) const ALL: [&str; 6] = [
    "NAV_ROOTS",
    "TABS",
    "SPLITS",
    "SHEETS",
    "BARS",
    "CLEAR_BARS",
];

/// The constants the plan cannot use, which the compiler writes to
/// `navigation.flag`: all of them without a router or navigation root (`roots`),
/// since nothing is projected; else each one no node can make what it acts on for.
pub(super) fn unused(em: &Em, roots: bool) -> Vec<&'static str> {
    if !roots {
        return ALL.to_vec();
    }
    let plan = em.plan;
    let nav_roots = super::commands::has_prop(plan, PropId::NavigationBack);
    let any = |f: &dyn Fn(u32) -> bool| (0..plan.nodes.len() as u32).any(f);
    // A route's header (routes.js `headerOf`): a node that may be a `header` whose element
    // is a route's child.
    let bars = any(&|n| {
        may_say(plan, n, PropId::SemanticTag, &["header"])
            && em
                .parent_of(n)
                .is_some_and(|p| property(plan, p, PropId::NavigationKey).is_some())
    });
    let used = [
        nav_roots,
        nav_roots && any(&|n| role_can(plan, n, &["tablist"])),
        // A split is asked by `navigationSplit` (LLP 1127 D1); a plan with a list keeps the code,
        // though only an ask runs it on the web.
        nav_roots
            && (super::commands::lists(plan)
                || any(&|n| property(plan, n, PropId::NavigationSplit).is_some())),
        any(&|n| {
            may_say(
                plan,
                n,
                PropId::NavigationPresentation,
                &["modal", "fullscreen", "popover"],
            )
        }),
        bars,
        bars && any(&|n| may_say(plan, n, PropId::NavigationBar, &["transparent"])),
    ];
    left_out(ALL, used)
}

/// Route containers deferred while covered on `render=build` (LLP 1038); empty
/// for plans with no `render=build` routes so client-only apps emit zero overhead.
pub(crate) fn deferred_route_sites(plan: &exact_plan::Plan) -> Vec<exact_plan::NodesId> {
    if plan
        .routes
        .iter()
        .any(|r| r.render == exact_plan::RenderPolicy::Build)
    {
        exact_runner::instance::tabs::route_sites(plan)
    } else {
        Vec::new()
    }
}

/// Emit the argument list for `routes(...)` in `router.js`. Plans with no
/// `external=none` policy keep the compact 5-element tuple form (zero byte overhead).
pub(crate) fn routes_args(plan: &exact_plan::Plan) -> String {
    let rows: Vec<String> = plan
        .routes
        .iter()
        .map(|r| {
            let base = format!(
                "[{},{},{},{},{}",
                serde_json::to_string(plan.str(r.name)).unwrap(),
                serde_json::to_string(plan.str(r.pattern)).unwrap(),
                r.parent.map_or(-1, |p| p.0 as i64),
                r.tab as u8,
                r.notfound as u8
            );
            // EXACT: a route that lists its links (`links=`) carries the values last, after its external policy.
            let mut links = String::new();
            if r.links.len > 0 {
                let values = exact_plan::Value::from_bytes(plan.bytes(r.links)).unwrap();
                links.push(',');
                exact_runner::instance::value_json(&values, &mut links);
            }
            let none = r.external == exact_plan::ExternalPolicy::None;
            match (none, r.external_fallback) {
                (true, Some(fb)) => format!("{base},1,{}{links}]", fb.0),
                (true, None) if !links.is_empty() => format!("{base},1,-1{links}]"),
                (true, None) => format!("{base},1]"),
                (false, _) if !links.is_empty() => format!("{base},0,-1{links}]"),
                (false, _) => format!("{base}]"),
            }
        })
        .collect();
    if plan.routes_external == "none" || plan.routes_external_fallback.is_some() {
        format!(
            "[{}],[{},{}]",
            rows.join(","),
            u8::from(plan.routes_external == "none"),
            plan.routes_external_fallback.map_or(-1, |fb| fb.0 as i64)
        )
    } else {
        format!("[{}]", rows.join(","))
    }
}

impl Em<'_> {
    /// Emit the stack-row marker for a three-column split root or middle site
    /// (LLP 1127 D1), matching `Runner::stack_split_triple` and
    /// `Runner::stack_split_middle`. Emits nothing outside recognized triple splits.
    pub(super) fn mark_split(&mut self, node: u32, el: &str, scope: &crate::code::Scope) {
        let plan = self.plan;
        let node = exact_plan::NodesId(node);
        let (roots, middles) = self.answers.split_middles();
        if let Ok(at) = roots.binary_search_by_key(&node, |x| x.0) {
            if let Some(idx) = scope.each_index(roots[at].1) {
                self.out.push_str(&format!("{el}.$st={idx};"));
                return;
            }
        }
        if let Some(&(each, route, root)) = middles.get(&node) {
            if let Some(idx) = scope.each_index(each) {
                let m = scope.operand(serde_json::to_string(plan.str(route)).unwrap());
                let r = scope.operand(serde_json::to_string(plan.str(root)).unwrap());
                self.out.push_str(&format!("{el}.$sm=[{idx},{m},{r}];"));
            }
        }
    }
}

/// A drag's `url`, `files` or files and names, and its formatted text and
/// pictures: bound even when constant, for `drag.js`'s hooks to admit as the
/// runner does on other hosts (LLP 1094.000 D1, D2, D14, D19).
pub fn admitted_on_the_page(id: u16) -> bool {
    id == PropId::DataTransferUrl as u16
        || id == PropId::DataTransferFiles as u16
        || id == PropId::DataTransferEntries as u16
        || id == PropId::DataTransferMarkup as u16
        || id == PropId::DataTransferPictures as u16
        || id == PropId::DataTransferType as u16
        || id == PropId::DataTransferData as u16
}

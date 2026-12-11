//! A resource row's declaration: the root's `const r_<i>=res(…)`, and a
//! child's, made with each instance that owns it (LLP 1035.005.004 D1).

use super::{each, navigation, pages, type_code, type_json, value_js};
use crate::code::{self, Scope, Uses};
use contract::web_bake::BakedAnswers;
use exact_plan::{Plan, Value};
use std::fmt::Write as _;

/// Declarative freshness policy for refreshing a resource when the page resumes
/// from bfcache, freeze, offline, or a hidden tab (`resources.js` `refreshOnResume`).
/// Wired into emitted `res` initializers once `plan::ResourcesRow` carries a resume column.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum ResumePolicy {
    /// Never refresh automatically on page resume (default for existing plans).
    #[default]
    Never,
    /// Refresh only when restored from browser back/forward cache (`pageshow` persisted).
    Bfcache,
    /// Refresh on any resume edge once the last settled answer is at least `ms` milliseconds old.
    StaleAfter(u32),
}

#[allow(dead_code)]
impl ResumePolicy {
    /// JavaScript literal assigned to `r.resume`, or `None` when omitted (`Never`).
    pub(super) fn to_js(self) -> Option<String> {
        match self {
            Self::Never => None,
            Self::Bfcache => Some("'bfcache'".into()),
            Self::StaleAfter(ms) => Some(format!("{{staleAfter:{ms}}}")),
        }
    }
}

/// The runner's reserved sources the JS runtime answers itself: the page's
/// facts, never the build's (`exactTime` in the entry, by its readers'
/// fields from facts.js; the rest in facts.js). `exactDelivery` answers
/// what the build baked (facts.js).
pub(super) const HOST_FACTS: &[&str] = &[
    "exactViewport",
    "exactTime",
    "exactPage",
    "exactSurface",
    "exactCanvasPerformance",
    "exactTransport",
    "exactMIDI",
    "exactActivities",
    "exactGeometry",
    "exactNativeChain",
    "exactSafeAreaUnsettled",
];

/// Whether any row in `baked` is a store-reading resource with a settled value
/// that emits `$baked`.
pub(super) fn baked_has_reader(plan: &Plan, baked: Option<&BakedAnswers>) -> bool {
    baked.is_some_and(|b| {
        b.rows.iter().any(|(&i, entries)| {
            entries.iter().any(|(_, v)| v.is_some())
                && plan.resources.get(i).is_some_and(|r| {
                    r.reader
                        && plan.resource_each(r).is_none()
                        && !HOST_FACTS.contains(&plan.str(r.source))
                })
        })
    })
}

/// Whether `baked` has at least one emitted resource row.
fn baked_has_emitted(plan: &Plan, baked: Option<&BakedAnswers>) -> bool {
    baked.is_some_and(|b| {
        b.rows.keys().any(|&i| {
            plan.resources
                .get(i)
                .is_some_and(|r| !HOST_FACTS.contains(&plan.str(r.source)))
        })
    })
}

/// Whether `baked` scopes its cached boot answers to a finite set of baked
/// static routes (requiring `$launchOk` in `app.js`).
fn baked_has_launch_scope(plan: &Plan, baked: Option<&BakedAnswers>) -> bool {
    baked_has_emitted(plan, baked) && baked.is_some_and(|b| !b.routes.is_empty())
}

/// Whether a web-baked plan has any baked `else source(…)` row alongside at
/// least one `$baked` lookup (so a boot-time argument miss on either an `else`
/// row or a preceding row defers mounting and re-runs live once Wasm loads).
pub(super) fn baked_has_else(plan: &Plan, baked: Option<&BakedAnswers>) -> bool {
    baked_has_emitted(plan, baked)
        && plan.resources.iter().any(|o| {
            o.placeholder.is_some_and(|p| {
                let i = p.0 as usize;
                !plan.bytes(plan.resources[i].initial).is_empty()
                    || baked.is_some_and(|b| {
                        b.rows
                            .get(&i)
                            .is_some_and(|entries| entries.iter().any(|(_, v)| v.is_some()))
                    })
            })
        })
}

/// JavaScript expression for `export const wait=…;`: whether the page must wait
/// for its Rust data module before booting because a web-baked `else source(…)`
/// row has no compiled value (`web_bake` omits ambiguous, store-writing, and
/// device-input-dependent fallbacks) or opened an unmatched route whose launch
/// was not baked (`()=>!$launchOk()`).
pub(super) fn else_wait_js(plan: &Plan, baked: Option<&BakedAnswers>) -> &'static str {
    let mut has_else = false;
    for o in &plan.resources {
        let Some(ph) = o.placeholder else { continue };
        has_else = true;
        let i = ph.0 as usize;
        let r = &plan.resources[i];
        let in_baked = baked.is_some_and(|b| {
            b.rows
                .get(&i)
                .is_some_and(|entries| entries.iter().any(|(_, v)| v.is_some()))
        });
        if r.initial.len == 0 && !in_baked {
            return "true";
        }
    }
    if has_else && baked_has_launch_scope(plan, baked) {
        "()=>!$launchOk()"
    } else {
        "false"
    }
}

/// Boot-time lookup wrapper emitted into `app.js` only when a web bake produced
/// argument- or launch-scoped answers; plans without one emit nothing. Uses
/// `eq` (matching `Value::to_bytes` on signed zero), disables boot hits during
/// server renders (`!globalThis.__exactRender`) and deferred retries
/// (`!data.skipBaked`), gates cached boot hits on `$launchOk()` when scoped to
/// static routes, and defers mounting when a plan with baked `else` rows sees
/// unseen arguments during an unawaited boot.
pub(super) fn baked_helper(plan: &Plan, baked: Option<&BakedAnswers>, uses: &mut Uses) -> String {
    if !baked_has_emitted(plan, baked) {
        return String::new();
    }
    let launch_scoped = baked_has_launch_scope(plan, baked);
    let prefix = if launch_scoped {
        let routes = &baked.expect("launch-scoped").routes;
        let check = uses.rt("bakedLaunch");
        format!(
            "const $launchOk=()=>{}({},{});\n",
            check,
            serde_json::to_string(routes).unwrap(),
            navigation::routes_args(plan),
        )
    } else {
        String::new()
    };
    let launch_gate = if launch_scoped { "$launchOk()&&" } else { "" };
    let (booting, eq, data) = (uses.rt("booting"), uses.rt("eq"), uses.rt("data"));
    let on_miss = if baked_has_else(plan, baked) {
        let failed = uses.rt("Failed");
        format!(
            "else if({data}.deferBoot)throw Object.assign(new {failed}(`${{n}} missed build-time arguments`),{{deferBoot:!0}});"
        )
    } else {
        String::new()
    };
    if baked_has_reader(plan, baked) {
        let say = uses.rt("say");
        format!(
            "{prefix}const $baked=(f,e,rd,cr,dc)=>(n,s,a,i,ia,t,ph,...x)=>{{let r,bk;const w=()=>{{const v=a();if(!globalThis.__exactRender&&!{data}.skipBaked&&{launch_gate}{booting}()&&!r.baked&&r.stand!==\"page\"&&r.value===void 0&&r.settled===void 0&&!r.ticket&&!r.failed&&!r.slept){{const h=e.find(([k])=>{eq}(k,v));if(h){{if(h.length>1){{if(rd&&dc&&$opened()){{bk=h[1];r.baked=!0;r.unseen=()=>({booting}()&&{say}(`${{n}} shows its placeholder until its source answers: the store holds secrets its build-time answer did not see`));}}else{{r.value=h[1];if(!rd)r.settled=h[0];if(!cr){{r.baked=!0;r.stand=\"build\";}}}}}}}}{on_miss}}}return v;}};if(a.gate)w.gate=a.gate;if(a.context)w.context=a.context;const p=rd&&dc?()=>{{const v=typeof ph===\"function\"?ph():ph;if(v!==void 0)return v;if(!{data}.skipBaked&&bk!==void 0){{r.stand=\"build\";return bk;}}}}:ph;const o=f(n,s,w,i,ia,t,p,...x);r=o.r;return o;}};\n"
        )
    } else {
        format!(
            "{prefix}const $baked=(f,e,rd,cr,dc)=>(n,s,a,i,ia,t,ph,...x)=>{{let r;const w=()=>{{const v=a();if(!globalThis.__exactRender&&!{data}.skipBaked&&{launch_gate}{booting}()&&!r.baked&&r.stand!==\"page\"&&r.value===void 0&&r.settled===void 0&&!r.ticket&&!r.failed&&!r.slept){{const h=e.find(([k])=>{eq}(k,v));if(h){{if(h.length>1){{r.value=h[1];if(!rd)r.settled=h[0];if(!cr){{r.baked=!0;r.stand=\"build\";}}}}}}{on_miss}}}return v;}};if(a.gate)w.gate=a.gate;if(a.context)w.context=a.context;const o=f(n,s,w,i,ia,t,ph,...x);r=o.r;return o;}};\n"
        )
    }
}

/// Row `i`'s declaration in the root, `const r_<i>=…;`: its arguments read
/// `scope`.
pub(super) fn declaration(
    plan: &Plan,
    i: usize,
    scope: &Scope,
    dev_reload: bool,
    baked: Option<&BakedAnswers>,
    uses: &mut Uses,
) -> Result<String, String> {
    let r = &plan.resources[i];
    let args = arguments(plan, i, scope, uses)?;
    if let Some(each) = each::resource(plan, i, &args, scope, uses)? {
        return Ok(each);
    }
    let res = if dev_reload {
        "$devRes".to_string()
    } else {
        uses.rt("res")
    };
    let call = call(plan, i, &args, scope, res, dev_reload, None, baked, uses)?;
    let mut out = format!("const r_{i}={call};");
    // The runner's own resource shows its facts, never a write (overlay.js)
    if exact_plan::RUNNER_OWNED_SOURCES.contains(&plan.str(r.source)) {
        let _ = write!(out, "r_{i}.r.owned=true;");
    }
    Ok(out)
}

/// Row `i`, a child's resource, made on the instance `rows` holds as
/// `rows.r<i>`, its arguments and gate read in the instance's `scope`; `path`
/// is the JavaScript expression of the instance's path (the agent's
/// `instances`, runner/src/instance/owners.rs).
pub(super) fn owned(
    plan: &Plan,
    i: usize,
    rows: &str,
    path: &str,
    scope: &Scope,
    baked: Option<&BakedAnswers>,
    uses: &mut Uses,
) -> Result<String, String> {
    let args = arguments(plan, i, scope, uses)?;
    let res = uses.rt("res");
    let call = call(plan, i, &args, scope, res, false, Some(i), baked, uses)?;
    let own = uses.rt("own");
    Ok(format!("{rows}.r{i}={own}(r_{i},$path=>{call},{path});"))
}

fn arguments(plan: &Plan, i: usize, scope: &Scope, uses: &mut Uses) -> Result<Vec<String>, String> {
    let r = &plan.resources[i];
    let mut args = Vec::new();
    for (k, a) in r.args.iter().enumerate() {
        let f = code::expression(
            plan,
            plan.code(plan.arg(a).expr),
            &code::evaluation(
                scope,
                format!("resource {:?} argument {}", plan.str(r.name), k + 1),
                false,
            ),
            uses,
        )
        .map_err(|e| format!("resource {}: {e}", plan.str(r.name)))?;
        args.push(f);
    }
    Ok(args)
}

/// The `res(…)` call for row `i` with arguments `args`, built by `res`. An
/// instance's (`owned`) takes the bake's answer only when the boot render
/// made it, and the answer the page's instance at its path gave at its
/// arguments (each.js `keptMember`).
#[allow(clippy::too_many_arguments)]
fn call(
    plan: &Plan,
    i: usize,
    args: &[String],
    scope: &Scope,
    res: String,
    dev_reload: bool,
    owned: Option<usize>,
    baked: Option<&BakedAnswers>,
    uses: &mut Uses,
) -> Result<String, String> {
    let r = &plan.resources[i];
    // What it shows while it waits with nothing kept (LLP 1048.003 D6,
    // 1054.000.002): an `else source()` row's value, a declared
    // `else empty(…)`, or the type's zero; an unresolved placeholder row
    // throws its own refusal so a fully baked plan keeps base runtime bytes.
    let is_placeholder = plan
        .resources
        .iter()
        .any(|o| o.placeholder.map(|p| p.0 as usize) == Some(i));
    // Host facts and store readers are asked at launch (LLP 1027 D4).
    let fact = HOST_FACTS.contains(&plan.str(r.source));
    let multi = (!fact)
        .then(|| baked.and_then(|b| b.rows.get(&i)))
        .flatten();
    let initial = plan.bytes(r.initial);
    let mut initial = if multi.is_some() || initial.is_empty() || fact {
        "void 0".to_string()
    } else {
        value_js(&Value::from_bytes(initial).map_err(|e| e.to_string())?)
    };
    let initial_args = plan.bytes(r.initial_args);
    let mut initial_args = if multi.is_some() || initial_args.is_empty() || fact || r.reader {
        "void 0".to_string()
    } else {
        value_js(&Value::from_bytes(initial_args).map_err(|e| e.to_string())?)
    };
    let placeholder = match (r.placeholder, plan.bytes(r.placeholder_value)) {
        (Some(p), _) => format!("()=>r_{}()", p.0),
        (None, b) if !b.is_empty() => value_js(&Value::from_bytes(b).map_err(|e| e.to_string())?),
        _ if is_placeholder && initial == "void 0" => {
            let msg = serde_json::to_string(&format!(
                "{} answers later and has nothing to show; an `else` source must answer now, or use `else empty(…)`",
                plan.str(r.name),
            ))
            .unwrap();
            format!("()=>{{throw new {}({msg})}}", uses.rt("Failed"))
        }
        _ if is_placeholder => "void 0".into(),
        _ => pages::zero(plan, r.ty),
    };
    // Give an instance the bake's answer only while the boot makes it (the
    // runner's settlement.rs `launch`), whether or not its arguments are
    // written, which a store reader's are not
    if owned.is_some() {
        for value in [&mut initial, &mut initial_args] {
            if value != "void 0" {
                *value = format!("({}()?{value}:void 0)", uses.rt("booting"));
            }
        }
    }
    let mut res = each::constructor(r, res);
    if let Some(entries) = multi {
        let pairs = entries
            .iter()
            .map(|(a, v)| match v {
                Some(v) => format!("[{},{}]", value_js(&Value::list(a.clone())), value_js(v)),
                None => format!("[{}]", value_js(&Value::list(a.clone()))),
            })
            .collect::<Vec<_>>()
            .join(",");
        let declared = u8::from(r.placeholder.is_some() || r.placeholder_value.len > 0);
        res = format!(
            "$baked({res},[{pairs}],{},{},{declared})",
            u8::from(r.reader),
            u8::from(is_placeholder)
        );
    }
    // An `else` row's compiled answer is the bake's for every launch,
    // never asked again (each was a worker turn; the runner's
    // `is_placeholder_row`, review B4): it is settled, not a bake.
    let kept = if is_placeholder { ",1" } else { "" };
    let carry = if dev_reload {
        format!(",{}{kept}", type_json(plan, r.ty))
    } else {
        kept.to_string()
    };
    // Its last `context` arguments are its `with` context (LLP 1027.005
    // D6), which identify no upload it asks (uploads.js, LLP 1016.000 D10).
    let args = each::arguments(plan, r, args, scope, uses)?;
    let (name, source) = (
        serde_json::to_string(plan.str(r.name)).unwrap(),
        serde_json::to_string(plan.str(r.source)).unwrap(),
    );
    let ty = serde_json::to_string(&type_code(plan, r.ty)).unwrap();
    // An instance's page answer, found as a list element's is, by its path too
    // (each.js)
    let tail = match owned {
        Some(_) => {
            let kept_member = uses.rt("keptOwned");
            let carried = if is_placeholder { "1" } else { "0" };
            format!(",{carried},{kept_member}({name},{source},{args},{ty},$path)")
        }
        None => carry,
    };
    Ok(format!(
        "{res}({name},{source},{args},{initial},{initial_args},{ty},{placeholder}{tail})"
    ))
}

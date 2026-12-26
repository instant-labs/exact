//! Deadlines use the runner's gate/key transition (LLP 1172.011 E10).
use crate::control_emission::{choose, optional, pick};
use crate::events::Template;
use crate::{expr::Scope, plan::Plan, resource};
use exact_plan::{Opcode, Stdlib};

const HOOKS: [&str; 4] = [
    "/*clock.sample*/()=>performance.now()",
    "/*clock.prepare*/",
    "/*clock.release*/",
    "/*clock.retire*/",
];
/// Before the body of a turn.
const BEGIN: &str = "/*clock.begin*/";
/// How a turn begins that can run one body after another.
pub(crate) const BODIES: &str = "for(let next=body,";
const START: &str = "if(document.prerendering)document.addEventListener('prerenderingchange',startClock,{once:true});else startClock();";

/// `wait=paint` in a timer's row.
const PAINT: u8 = 5;

/// A task's `paint` field: 1 while it still waits for a paint. A test that steps the clock has no paint to wait for.
pub(crate) fn paint_field(wait: u8) -> &'static str {
    choose(wait == PAINT, "globalThis.exactClock?0:1", "0")
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    !plan.timers.is_empty()
}

pub(crate) fn requirement(plan: &Plan, snapshot: bool) -> Option<&'static str> {
    if snapshot && enabled(plan) {
        return Some("a timer in a build-time snapshot");
    }
    plan.timers.iter().find_map(|t| {
        if !matches!(t.wait, 0 | PAINT) {
            Some("a timer with a wait policy")
        } else if t.tolerance_ms != 0 {
            Some("a timer with wake tolerance")
        } else {
            None
        }
    })
}

pub(crate) fn reads(plan: &Plan, body: exact_plan::Code) -> bool {
    plan.any_instruction(vec![body], |op| {
        op.op == Opcode::Call && op.args[0] == Stdlib::PerformanceNow as u64
    })
}

pub(crate) fn action_sample(reads_clock: bool, frame: bool) -> &'static str {
    if reads_clock && frame {
        "const $clockAt=frameNow-$clockOrigin;"
    } else {
        pick(reads_clock, "const $clockAt=c.now()-$clockOrigin;")
    }
}

pub(crate) fn action_clock(plan: &Plan) -> bool {
    *plan.facts.action_clock.get_or_init(|| {
        if !exact_plan::bytecode::instructions(&plan.code_bytes())
            .flatten()
            .any(|op| op.op == Opcode::Call && op.args[0] == Stdlib::PerformanceNow as u64)
        {
            return false;
        }
        plan.view_handlers()
            .map(|h| h.action)
            .chain(plan.mutation_actions())
            .any(|id| reads(plan, plan.action(id).body))
    })
}

pub(crate) fn cold_origin(plan: &Plan, timers: &[usize]) -> String {
    let reads = |timer: &exact_plan::TimersRow| reads(plan, plan.action(timer.action).body);
    optional(
        plan.timers.iter().any(reads) && !timers.iter().any(|&i| reads(&plan.timers[i])),
        || {
            format!(
            "{{function startClock(){{if(r._exactClockOrigin===undefined)r._exactClockOrigin=globalThis.exactClock?.now()??performance.now();}}{START}}}"
        )
        },
    )
}

pub(crate) fn handoff(plan: &Plan, timers: &[usize]) -> String {
    let paints = timers.iter().any(|&i| plan.timers[i].wait == PAINT);
    let at = choose(paints, "(T[i].held?.at??T[i].at)", "T[i].at");
    let indices = serde_json::to_string(timers).unwrap();
    format!(
        "regionState.clock=(A,K,n)=>{{const from=c.now();{indices}.forEach((j,i)=>{{A[j].k=T[i].k===null?null:K[j];A[j].at=n+Math.max(0,{at}-from)}});}};"
    )
}

pub(crate) fn wire(
    plan: &Plan,
    runtime: String,
    writes: bool,
    handoff: bool,
    after_history: bool,
    sights: bool,
) -> Result<String, String> {
    let mut runtime = elapsed_runtime(plan, runtime)?;
    let together = together(plan);
    if sights {
        join_turns(&mut runtime)?;
    }
    if sights || together {
        // A pass over the gates starts the queue of module calls again.
        let calls = crate::app_data::esm::enabled(plan) && runtime.contains("function release(");
        turn_on_each_result(&mut runtime, calls)?;
    }
    if !enabled(plan) {
        return Ok(runtime
            .replace("/*clock.sample*/", "")
            .replace(BEGIN, "")
            .replace(HOOKS[1], "")
            .replace(HOOKS[2], "")
            .replace(HOOKS[3], ""));
    }
    for &anchor in &HOOKS[usize::from(!writes)..] {
        let count = runtime.matches(anchor).count();
        if count != 1 {
            return Err(format!(
                "Timer hook {anchor} occurs {count} times; restore exactly one hook in the emitted runtime"
            ));
        }
    }
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    // Keep every timer visible to dependency and command analysis. Only root
    // rows are installed here. A component factory supplies its own closures.
    let root = plan.root_timers();
    let instances = !plan.component_def_timers.is_empty();
    let mut reads_clock = plan
        .timers
        .iter()
        .skip(root)
        .any(|t| reads(plan, plan.action(t.action).body));
    let frames = plan.timers.iter().any(|t| t.frame);
    let paints = plan.timers.iter().any(|t| t.wait == PAINT);
    for t in plan.timers.iter().take(root) {
        let body = plan.action(t.action).body;
        let timer_clock = reads(plan, body);
        reads_clock |= timer_clock;
        let mut scope = Scope::default();
        scope.functions = true;
        scope.timer_clock = timer_clock;
        rows.push(format!(
            "{{d:{},{}{}{}k:null,at:Infinity,f:({})=>{{{}{}}}}}",
            if t.frame {
                "Infinity".into()
            } else {
                t.interval_ms.to_string()
            },
            if t.frame {
                "frame:true,epoch:0,"
            } else if t.once || t.change {
                ""
            } else {
                "repeat:true,"
            },
            optional(t.wait == PAINT, || format!("paint:{},", paint_field(PAINT))),
            pick(together && !t.frame && alone(plan, &t), "own:true,"),
            crate::window_mode::argument(plan),
            action_sample(timer_clock, t.frame),
            crate::expr::lower(plan, body, &scope)?
        ));
        let gate = resource::expr(plan, t.gate)?;
        keys.push(if t.keyed {
            format!("({gate})?({}):null", resource::expr(plan, t.key)?)
        } else {
            format!("({gate})||null")
        });
    }
    let runtime = if writes {
        runtime.replace(HOOKS[0], "c.now")
    } else {
        runtime
    };
    let keys = crate::derive::pass(plan, &format!("[{}]", keys.join(",")));
    let shared = handoff || together;
    let timing = if shared { "clockKeys()" } else { &keys };
    // Prepare from candidate state. Do not change a live timer until the turn accepts.
    let mut prepare = format!("const timing={timing};");
    let mut release = String::new();
    for i in plan.timers.indices().take(root) {
        let Some(code) = plan.delay_code(i) else {
            continue;
        };
        let previous = if reads_clock {
            format!("(prerenderTiming?prerenderTiming[{i}]:T[{i}].k)")
        } else {
            format!("T[{i}].k")
        };
        let delay = resource::expr(plan, code)?;
        // A departing field can replace the enclosing turn's timing array before release.
        let (declaration, slot) = if plan.facts.route_blur.get() {
            ("", format!("timing.d{i}"))
        } else {
            ("const ", format!("delay{i}"))
        };
        prepare.push_str(&format!(
            "{declaration}{slot}=timing[{i}]!==null&&timing[{i}]!=={previous}?clockDelay({delay}):null;"
        ));
        release.push_str(&format!("if({slot}!==null)T[{i}].d={slot};"));
    }
    let computed = !release.is_empty()
        || plan
            .timers
            .iter()
            .skip(root)
            .any(|t| t.interval_ms == 0 && !t.frame && !t.change);
    if instances {
        release.insert_str(0, "clockApply(clockStaged);clockStaged=null;");
    }
    release.push_str(choose(reads_clock, "armClock(timing);", "tick(timing);"));
    // A field can put back the same router after the browser has already moved.
    if after_history {
        prepare.insert_str(0, "const beforeRoute=routeRevision;");
        release = format!("try{{{release}}}catch(error){{if(beforeRoute===routeRevision)throw error;console.error(error);}}");
    }
    let runtime = runtime
        .replace(BEGIN, "")
        .replace(HOOKS[2], &release)
        .replace(HOOKS[3], retire(frames))
        .replace(HOOKS[1], &prepare);
    let mut helper = String::from(include_str!("clock.js"));
    if instances {
        helper.before("const t=T.reduce", "if(clockRunning)return;")?;
        helper.patch(
            "t.at=Infinity;turn(t.f);",
            "clockRun(t,t=>{t.at=Infinity;turn(t.f);});",
        )?;
        helper.push_str(&format!(
            "const clockFireLimit={};",
            exact_plan_analysis::TIMER_FIRE_LIMIT
        ));
    }
    if plan.timers.iter().any(|t| !t.once && !t.change && !t.frame) {
        helper = interval(&helper)?;
    }
    helper.push_if(computed, include_str!("clock-delay.js"));
    if frames {
        helper.before("t.k=k;", "if(t.frame)t.epoch++;")?;
        helper.before("const t=T.reduce", "syncFrames();")?;
        let mut frame = String::from(include_str!("clock-frame.js"));
        if plan.timers.iter().skip(root).any(|t| t.frame) {
            frame.before("for (const [task, epoch] of due)", "let fired = 0;")?;
            frame.patch("turn(task.f);", "{clockLimit(task,fired++);turn(task.f);}")?;
            // Instances arm and drop their frame rows, so read them from T at each frame.
            frame.patch(
                "const frameTasks = T.filter(task => task.frame);",
                "const frameTasks = {some: f => T.some(t => t.frame && f(t)), filter: f => T.filter(t => t.frame && f(t))};",
            )?;
        }
        helper.push_str(&frame);
    }
    if instances {
        let mut rows = String::from(include_str!("clock-instances.js"));
        let own = || plan.timers.iter().skip(root);
        if own().any(|t| t.keyed) {
            rows.patch("JSON.stringify(k)", "clockKey(k)")?;
            rows.push_str("function clockKey(k){if(typeof k[0]==='number'&&!Number.isFinite(k[0]))throw Error('NonFiniteKey: use a finite number for the key of a task');return JSON.stringify(k);}");
        }
        // The root's change tasks run first. Give the changes of one commit the same time.
        if own().any(|t| t.change) && plan.timers.iter().take(root).any(|t| t.change) {
            rows.patch("const n = c.now();", "const n = clockAt = c.now();")?;
            helper.patch("const n=c.now();", "const n=clockAt??c.now();clockAt=null;")?;
            rows.push_str("let clockAt;");
        }
        helper.push_str(&rows);
    }
    if paints {
        paint_waits(&mut helper, instances)?;
    }
    due_before_a_press(&mut helper, paints)?;
    if together {
        due_together(&mut helper, paints, plan.router.is_some())?;
    }
    let origin = optional(reads_clock, || {
        format!(
            concat!(
                "let $clockOrigin,prerenderTiming;",
                "function startClock(){{if(prerenderTiming&&(hidden||!r.isConnected))return;",
                "$clockOrigin=r._exactClockOrigin??=c.now();",
                "if(prerenderTiming)tick(prerenderTiming);prerenderTiming=undefined;}}",
                "function armClock(timing){{if(document.prerendering)prerenderTiming=timing;else tick(timing);}}",
                "{}",
            ),
            START
        )
    });
    let bridge = optional(shared, || format!("const clockKeys=()=>{keys};"));
    Ok(format!(
        "const T=[{}];{helper}{origin}{bridge}{runtime}",
        rows.join(",")
    ))
}

fn elapsed_runtime(plan: &Plan, mut runtime: String) -> Result<String, String> {
    let action = action_clock(plan);
    const ENTRY: &str = "/*clock.entry*/";
    if action {
        runtime.patch(ENTRY, "$turnElapsed=undefined;")?;
        runtime.push_str(
            "let $turnElapsed;function actionElapsed(){return $turnElapsed??=sessionElapsed();}\n",
        );
    } else {
        runtime = runtime.replace(ENTRY, "");
        if !crate::wall_time::reads(plan).contains("epochAtZero") {
            return Ok(runtime);
        }
    }
    let clock = if plan.facts.development {
        "globalThis.exactClock?.now()??(globalThis.exactSessionCold?0:performance.now())"
    } else {
        "globalThis.exactClock?.now()??performance.now()"
    };
    runtime.push_str(&format!("function sessionElapsed(){{const now={clock};return document.prerendering?0:now-(r._exactClockOrigin??=now);}}if(document.prerendering)document.addEventListener('prerenderingchange',sessionElapsed,{{once:true}});else sessionElapsed();\n"));
    Ok(runtime)
}

/// A task with `wait=paint` runs once the browser has painted what the page showed at its deadline (the next task's
/// deadline counts as now), so an input that waits for that frame goes first and can arm the task again. `paint` is 1
/// until then and 2 after, and `held` keeps the deadline meanwhile. A press does not wait for the paint. A task that is
/// due before it goes first.
fn paint_waits(helper: &mut String, instances: bool) -> Result<(), String> {
    const ARM: &str = "t.held=null;t.paint&&=1;";
    helper.before("t.k=k;", ARM)?;
    helper.patch(
        "t.at=k===null?Infinity:n+t.d;}});",
        "t.at=k===null?Infinity:n+t.d;}});holdDue(n);",
    )?;
    helper.patch(
        "if(s!==z||hidden||!r.isConnected)return;",
        "if(s!==z||hidden||!r.isConnected)return;if(t.paint===1)return tick();",
    )?;
    if instances {
        helper.before("t.k = key;", ARM)?;
        helper.patch("fire(task);", "fire(task);holdDue(through);")?;
    }
    helper.push_str(include_str!("clock-paint.js"));
    Ok(())
}

/// A press first runs what is already due, so it never meets a page that is behind its own state: a next-task deadline
/// counts as due.
fn due_before_a_press(helper: &mut String, paints: bool) -> Result<(), String> {
    const FIRING: &str = "if(c.now()>=t.at){";
    const NEXT: &str = "tick();},Math.min(";
    let from = helper.find(FIRING).ok_or("Restore the clock's firing")?;
    let length = helper[from..]
        .find(NEXT)
        .ok_or("Restore the clock's next tick")?;
    let fire = helper[from..from + length].to_owned();
    helper.replace_range(from..from + length, "fire(t);");
    helper.push_str(&format!("function fire(t){{{fire}}}"));
    helper.push_str(&include_str!("clock-press.js").replace(
        "/*clock.show*/",
        pick(
            paints,
            "if(!hidden&&r.isConnected){holdDue(c.now());T.forEach(showHeld);}",
        ),
    ));
    Ok(())
}

/// Whether a task keeps a turn of its own: a repeating task keeps its place in time.
fn alone(plan: &Plan, t: &exact_plan::TimersRow) -> bool {
    !t.once && !t.change || reads_drawn_page(plan, vec![plan.action(t.action).body])
}

/// Whether `codes` measure the page or look for its elements, which needs it drawn with the results of the turns before.
pub(crate) fn reads_drawn_page(plan: &Plan, codes: Vec<exact_plan::Code>) -> bool {
    plan.any_instruction(codes, |op| {
        op.op == Opcode::Call
            && matches!(
                Stdlib::from_wire(op.args[0] as u8),
                Some(
                    Stdlib::Frame
                        | Stdlib::RangeFrame
                        | Stdlib::Measure
                        | Stdlib::ElementFromPoint
                        | Stdlib::ElementsFromPoint
                        | Stdlib::QuerySelectorAll
                )
            )
    })
}

/// Whether two tasks can be due at once and share a turn. The tasks of a component come and go with its view, and a turn
/// with window modes hands its body the mode, so a page with either gives each task a turn of its own.
fn together(plan: &Plan) -> bool {
    let root = plan.timers.iter().take(plan.root_timers());
    plan.component_def_timers.is_empty()
        && !crate::window_mode::enabled(plan)
        && root.filter(|t| !alone(plan, t)).count() > 1
}

/// Runs the tasks that are due together as one turn, which draws once. Each starts from the settled result of the one
/// before it, as when each has its own turn, and so runs only if its key still stands. A task that moves the page to
/// another address is the last of its turn, because a turn makes one entry in the history. When the turn is refused or
/// waits for a view, the first task runs alone and the others follow.
fn due_together(helper: &mut String, paints: bool, routed: bool) -> Result<(), String> {
    helper.after("function fire(t){", "if(runDue())return;")?;
    let mut due = String::from(include_str!("clock-due.js"));
    due.patch("/*clock.painted*/", pick(paints, "&&t.paint!==1"))?;
    due.patch("/*clock.route*/", pick(routed, ",at=nav"))?;
    due.patch("/*clock.moved*/", pick(routed, "||nav!==at"))?;
    helper.push_str(&due);
    Ok(())
}

/// Lets `joined` take the bodies of the turns that start while it is a list.
pub(crate) fn join_turns(turn: &mut String) -> Result<(), String> {
    turn.after(
        "function turn(body){",
        "if(joined)return joined.push(body),'Deferred';",
    )?;
    turn.insert_str(0, "let joined=null;");
    Ok(())
}

/// Lets a turn's body return another body, which runs in the same turn on the settled result of the first. With
/// `calls` the turn sends the module calls that every pass over the gates asked for.
pub(crate) fn turn_on_each_result(turn: &mut String, calls: bool) -> Result<(), String> {
    turn.patch("body();", "more=next();")?;
    turn.patch(
        BEGIN,
        choose(
            calls,
            "for(let next=body,more,asked=[];;next=more){try{",
            "for(let next=body,more;;next=more){",
        ),
    )?;
    let ended = pick(turn.contains(",ended=new Set()"), "ended=new Set();");
    let settled = pick(turn.contains("$settled();prepared"), "$settled();");
    let calls = pick(
        calls,
        "}finally{$appPending.unshift(...asked);asked=$appPending;}",
    );
    turn.before(
        "/*clock.prepare*/",
        &format!("{calls}if(typeof more!=='function')break;{settled}edits=[];{ended}}}"),
    )
}

pub(crate) fn retire(frames: bool) -> &'static str {
    choose(frames, "c.clear(h);retireFrames();", "c.clear(h);")
}

fn interval(source: &str) -> Result<String, String> {
    crate::active::events::replace_once(
        source,
        "t.at=Infinity;turn(t.f);",
        "const at=t.at,key=t.k;t.at=t.repeat?at+t.d:Infinity;turn(t.f);if(t.repeat&&t.k===key&&t.at===at+t.d&&!globalThis.exactClock)t.at=at+(Math.floor((c.now()-at)/t.d)+1)*t.d;",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_interval_hook_refuses_missing_and_duplicate_firing() {
        let source = include_str!("clock.js");
        let anchor = "t.at=Infinity;turn(t.f);";
        assert!(interval(source).is_ok());
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(interval(&source.replace(anchor, &replacement)).is_err());
        }
    }
    #[test]
    fn seeded_clock_hooks_refuse_missing_and_duplicate_anchors() {
        let plan = contract::compile_path(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .find(|p| p.join("apps/web-fixture/clock/app.contract").is_file())
                .expect("the repository's clock fixture")
                .join("apps/web-fixture/clock/app.contract")
                .as_path(),
        )
        .unwrap();
        let plan = crate::plan::Plan::new(&plan);
        let runtime = include_str!("mutation.js");
        assert!(wire(&plan, runtime.into(), true, false, false, false).is_ok());
        for &anchor in if plan.facts.cold_region.is_some() {
            &HOOKS[1..]
        } else {
            &HOOKS[..]
        } {
            for changed in [
                runtime.replace(anchor, ""),
                runtime.replace(anchor, &anchor.repeat(2)),
            ] {
                let error = wire(&plan, changed, true, false, false, false).unwrap_err();
                assert!(error.contains(anchor), "{error}");
                assert!(error.contains("exactly one"), "{error}");
            }
        }
    }

    const ROOT: &str = "component App\n  state typed = 0\n  state asked = 0\n  action type\n    typed = typed + 1\n  action ask\n    asked = typed\n  task rest when typed != asked key=typed:\n    after(200, ask, wait=paint)\n  view\n    button press=type\n      text `${typed} ${asked}`\n";
    const SHARED: &str = "component App\n  view\n    column\n      Use()\n      Use()\n\ncomponent Use\n  state typed = 0\n  state asked = 0\n  action type\n    typed = typed + 1\n  action ask\n    asked = typed\n  task rest when typed != asked key=typed:\n    after(200, ask, wait=paint)\n  view\n    button press=type\n      text `${typed} ${asked}`\n";

    /// A browser whose clock, frames and messages move by hand.
    const BROWSER: &str = r#"
let now=0,wake,due=Infinity,frames=[],posts=[],ran=[],hidden=false;
globalThis.document={hidden:false};
globalThis.performance={now:()=>now};
globalThis.setTimeout=(f,ms)=>{wake=f;due=now+ms;return 1};globalThis.clearTimeout=()=>{wake=null;due=Infinity};
globalThis.requestAnimationFrame=f=>frames.push(f);
globalThis.MessageChannel=class{constructor(){const port1=this.port1={close(){}};this.port2={postMessage(){posts.push(()=>port1.onmessage())}}}};
const r={isConnected:true,addEventListener:(_,f)=>{r.press=f}};
function time(to){while(wake&&due<=to){now=Math.max(now,due);const f=wake;wake=null;due=Infinity;f();}now=to;}
function paint(){for(const f of frames.splice(0))f();for(const p of posts.splice(0))p();}
function is(got,want){if(JSON.stringify(got)!==JSON.stringify(want))throw Error(JSON.stringify(got)+' is not '+JSON.stringify(want));}
"#;

    /// `ROOT` with a second task, so that the two can share a turn.
    fn pair() -> String {
        const DRAW: &str =
            "  task draw when typed != asked key=typed:\n    after(1, ask, wait=paint)\n  view\n";
        ROOT.replace("  view\n", DRAW)
    }

    /// Runs the clock that `source` gets over two tasks, `rest` 200 ms and `draw` 1 ms after a letter.
    fn run_clock(source: &str, steps: &str) {
        const TASKS: &str = "let typed='';const rest=()=>ran.push('rest '+typed),draw=()=>ran.push('draw '+typed),key=()=>typed?[typed]:null,type=letter=>turn(()=>{typed+=letter});";
        const ROWS: &str = "const T=[{d:200,paint:PAINT,k:null,at:Infinity,f:rest},{d:1,paint:PAINT,k:null,at:Infinity,f:draw}],clockKeys=()=>[typed||null,typed||null];function turn(f){while(typeof f==='function')f=f();tick(clockKeys());return 'Accepted';}";
        const INSTANCES: &str = "const T=[],routeLocals=new Set(['row']);let routeSeen;function turn(f){f();clockTask('row',1,'rest',200,false,false,PAINT,key,null,rest);clockTask('row',2,'draw',1,false,false,PAINT,key,null,draw);clockApply(clockStage());tick([]);}";
        let plan = contract::compile_at_tier(source, contract::ComponentTier::Frames).unwrap();
        let plan = crate::plan::Plan::new(&plan);
        assert_eq!(requirement(&plan, false), None);
        let runtime = include_str!("mutation.js").replace("/*mode.body*/", "body();");
        let wired = wire(&plan, runtime.clone(), true, false, false, false).unwrap();
        let clock = wired.find("const c=globalThis.exactClock").unwrap();
        let clock = &wired[clock..wired.find(&runtime[..60]).unwrap()];
        let clock = clock.split("const clockKeys=").next().unwrap();
        let paints = plan.timers.iter().any(|t| t.wait == PAINT);
        let instances = !plan.component_def_timers.is_empty();
        let rows = choose(instances, INSTANCES, ROWS).replace("PAINT", choose(paints, "1", "0"));
        let out = crate::tests::bun::run(&format!("{BROWSER}{TASKS}{rows}\n{clock}\n{steps}"));
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn a_paint_wait_runs_after_the_frame_and_an_input_before_it_arms_it_again() {
        let plan = contract::compile(ROOT).unwrap();
        let plan = crate::plan::Plan::new(&plan);
        let wired = wire(
            &plan,
            include_str!("mutation.js").into(),
            true,
            false,
            false,
            false,
        )
        .unwrap();
        assert!(
            wired.contains("paint:globalThis.exactClock?0:1,"),
            "{wired}"
        );
        for refused in [
            "every(200, ask, wait=paint)",
            "after(200, ask, wait=paint, max=9)",
        ] {
            let source = ROOT.replace("after(200, ask, wait=paint)", refused);
            assert!(contract::compile(&source).is_err(), "{refused}");
        }
        for source in [ROOT, SHARED, &pair()] {
            run_clock(
                source,
                r#"
type('a');is(ran,[]);time(5);is(ran,[]);paint();is(ran,['draw a']);
time(200);is(ran.length,1);type('b');paint();is(ran,['draw a','draw ab']);
time(399);is(ran.length,2);time(400);is(ran.length,2);paint();is(ran,['draw a','draw ab','rest ab']);
time(1000);is(ran.length,3);
type('c');r.press();is(ran.slice(3),['draw abc']);paint();time(1200);r.press();is(ran.slice(4),['rest abc']);paint();time(2000);is(ran.length,5);
document.hidden=true;type('d');time(2001);is(ran.slice(5),['draw abcd']);time(2200);is(ran.slice(6),['rest abcd']);
document.hidden=false;type('e');time(2201);T.push({at:2200,f:()=>ran.push('beat')});
paint();time(2202);is(ran.slice(7),['beat','draw abcde']);
time(2402);paint();time(3000);is(ran.length,10);
type('f');time(3001);Object.assign(T[0],{at:3001,paint:2});paint();time(3001);time(3002);is(ran.slice(10),['rest abcdef','draw abcdef']);
"#,
            );
        }
    }

    #[test]
    fn a_press_first_runs_what_is_due() {
        for source in [ROOT, SHARED, &pair()] {
            run_clock(
                &source.replace(", wait=paint", ""),
                r#"
type('a');r.press();is(ran,['draw a']);r.press();time(199);is(ran,['draw a']);
now=200;r.press();is(ran,['draw a','rest a']);time(500);is(ran.length,2);
type('b');r.isConnected=false;r.press();is(ran.length,2);r.isConnected=true;r.press();is(ran.slice(2),['draw ab']);
"#,
            );
        }
    }

    #[test]
    fn both_turns_of_a_page_can_run_due_tasks_together() {
        let compiled = contract::compile(&pair()).unwrap();
        let plan = crate::plan::Plan::new(&compiled);
        let turns = [
            (include_str!("mutation.js"), true),
            (include_str!("region-turn.js"), false),
        ];
        for (turn, writes) in turns {
            let turn = turn.replace("/*mode.body*/", "body();");
            let wired = wire(&plan, turn, writes, false, false, false).unwrap();
            assert_eq!(wired.matches(BODIES).count(), 1);
        }
    }

    /// The clock of two or more root tasks over a small turn, which refuses, waits and sends as a page's does.
    fn due_clock(repeats: bool, routed: bool, calls: bool) -> String {
        const TURN: &str = "function turn(body){if(waiting===true){waiting=body;return 'Deferred';}const saved=[slots.slice(),nav,$appPending];edits=[];try{/*clock.begin*/body();for(const [i,v]of edits)slots[i]=v;gates();/*clock.prepare*/const timing=clockKeys();view();draws++;sent.push($appPending);tick(timing);return 'Accepted';}catch{[slots,nav,$appPending]=saved;return 'CommitRefused';}}";
        let mut clock = String::from(include_str!("clock.js"));
        if repeats {
            clock = interval(&clock).unwrap();
        }
        due_before_a_press(&mut clock, false).unwrap();
        due_together(&mut clock, false, routed).unwrap();
        let mut turn = String::from(TURN);
        turn_on_each_result(&mut turn, calls).unwrap();
        format!("{BROWSER}let slots=[],edits=[],nav,waiting,draws=0,sent=[],$appPending=[];const write=(i,v)=>edits.push([i,v]);{clock}{turn}")
    }

    #[test]
    fn tasks_that_are_due_together_run_in_order_and_draw_once() {
        let check = |clock: &str| {
            format!(
                r#"{clock}
const T=[
  {{d:1,f(){{ran.push('first');write(1,slots[0]+'!');if(slots[0]==='move'||slots[0]==='back')write(2,'moved');if(slots[0]==='away')nav='other';}}}},
  {{d:1,f(){{ran.push('second '+slots[1]+slots[2]);write(3,'done');}}}},
  {{d:1,f(){{ran.push('third '+slots[1]);if(slots[0]==='back')write(2,'x');}}}},
];
const clockKeys=()=>[slots[0]||null,slots[2],slots[0]||null],gates=()=>{{}};
const view=()=>{{if(slots[0]==='refuse'&&slots[3])throw Error('refused');}};
function start(word){{slots=['','',null,''];nav='here';now=0;time(0);for(const t of T)Object.assign(t,{{d:1,k:null,at:Infinity}});draws=0;ran=[];turn(()=>{{write(0,word);write(2,'x');}});}}
function after(word,want){{const got=[ran.join(),slots.join(),draws-1,wake??null];if(JSON.stringify(got)!==JSON.stringify(want))throw Error(word+': '+JSON.stringify(got));}}
start('a');time(9);after('a',['first,second a!x,third a!','a,a!,x,done',1,null]);
start('move');time(9);after('move',['first,third move!,second move!moved','move,move!,moved,done',2,null]);
start('back');time(9);after('back',['first,third back!,second back!x','back,back!,x,done',2,null]);
start('away');time(9);after('away',['first,second away!x,third away!','away,away!,x,done',2,null]);
start('refuse');time(9);after('refuse',['first,second refuse!x,third refuse!,first,second refuse!x,third refuse!,second refuse!x,third refuse!','refuse,refuse!,x,',2,null]);
start('wait');waiting=true;time(9);turn(waiting);after('wait',['second x,third ,first','wait,wait!,x,done',2,null]);
start('press');r.press();after('press',['first,second press!x,third press!','press,press!,x,done',1,null]);
start('late');Object.assign(T[1],{{d:5,at:5}});r.press();after('late',['first,third late!','late,late!,x,',1,wake]);
"#
            )
        };
        crate::viewport_list::tests::check_edits(
            &due_clock(false, true, false),
            check,
            &[
                ("a: ", "if(runDue())return;", ""),
                ("a: ", "for(const [i,v]of edits)slots[i]=v;", ""),
                ("move: ", "keys[T.indexOf(due[i])]!==due[i].k", "false"),
                ("back: ", "due[i].k=undefined", "0"),
                ("away: ", "||nav!==at", ""),
                (
                    "refuse: ",
                    "if(result==='CommitRefused')turn(due[0].f);",
                    "",
                ),
                ("refuse: ", "alone?i>0:", ""),
                ("wait: ", "if(alone||", "if("),
            ],
        );
    }

    #[test]
    fn a_repeating_task_keeps_its_place_among_the_tasks_due_with_it() {
        let check = |clock: &str| {
            format!(
                r#"{clock}
let open=true,go=null;
const task=(d,name,f)=>({{d,k:null,at:Infinity,f(){{write(0,slots[0]+name+' ');f?.();}}}});
const T=[task(6,'b'),Object.assign(task(5,'tick',()=>write(1,true)),{{repeat:true,own:true}}),task(7,'c'),task(4,'a')];
const clockKeys=()=>[go,go,slots[1]&&!open?null:go,go],gates=()=>{{}},view=()=>{{}};
function late(){{go=(go??0)+1;slots=['',false];turn(()=>{{}});draws=0;now+=100;const f=wake;wake=null;f();time(now);return slots[0]+draws;}}
const all=late();if(all!=='a tick b c 3')throw Error('order: '+all);
open=false;const closed=late();if(closed!=='a tick b 3')throw Error('closed: '+closed);
"#
            )
        };
        crate::viewport_list::tests::check_edits(
            &due_clock(true, false, false),
            check,
            &[("order: ", "t=>t.own", "t=>false")],
        );
    }

    #[test]
    fn a_turn_of_several_tasks_sends_what_each_of_them_asked_for() {
        let check = |clock: &str| {
            format!(
                r#"{clock}
let go=null,asked=[0,0];
const view=()=>{{}},clockKeys=()=>[go,go];
function gates(){{$appPending=[];slots.forEach((v,i)=>{{if(v!==asked[i]){{asked[i]=v;$appPending.push(i+':'+v);}}}});}}
const T=[{{d:1,k:null,at:Infinity,f:()=>write(0,1)}},{{d:1,k:null,at:Infinity,f:()=>write(1,2)}}];
slots=[0,0];go=1;turn(()=>{{}});sent=[];time(9);
if(JSON.stringify(sent)!=='[["0:1","1:2"]]')throw Error('sent '+JSON.stringify(sent));
"#
            )
        };
        crate::viewport_list::tests::check_edits(
            &due_clock(false, false, true),
            check,
            &[("sent ", "$appPending.unshift(...asked);", "")],
        );
    }

    #[test]
    fn only_root_tasks_that_can_be_due_together_share_a_turn() {
        let app = |tasks: &str| {
            format!("component App\n  state typed = 0\n  state asked = 0\n  action type\n    typed = typed + 1\n  action ask\n    asked = typed\n{tasks}  view\n    button press=type\n      text `${{typed}} ${{asked}}`\n")
        };
        const REST: &str = "  task rest when typed != asked key=typed:\n    after(200, ask)\n";
        const NOTE: &str = "  task note key=typed:\n    change(ask)\n";
        const BEAT: &str = "  task beat mount:\n    every(1000, ask)\n";
        for (source, shares, own) in [
            (app(REST), false, 0),
            (app(&[REST, BEAT].concat()), false, 0),
            (app(&[REST, NOTE, BEAT].concat()), true, 1),
            (SHARED.replace(", wait=paint", ""), false, 0),
        ] {
            let plan = contract::compile_at_tier(&source, contract::ComponentTier::Frames).unwrap();
            let plan = crate::plan::Plan::new(&plan);
            let runtime = include_str!("mutation.js").replace("/*mode.body*/", "body();");
            let wired = wire(&plan, runtime, true, false, false, false).unwrap();
            assert_eq!(wired.contains("function runDue()"), shares, "{source}");
            assert_eq!(wired.contains("more=next();"), shares, "{source}");
            assert_eq!(wired.matches("own:true,").count(), own, "{source}");
            assert!(!wired.contains(BEGIN), "{source}");
        }
    }
}

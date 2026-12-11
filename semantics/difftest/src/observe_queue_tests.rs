use crate::oracle::Oracle;
use crate::{compile, observe, script};

#[test]
fn before_input_counts_a_refused_queued_next_ending_its_send_as_one_firing() {
    // At `t = 1`, `stopClock` stops `clock +1` on a refused queued ask, leaving
    // all remaining `t = 1` tasks due when `tap "noop"` enters `before_input`:
    //   1. `q1` (`arm1` + `saved1` refused `next` ending its send = 2 firings)
    //   2. `before_last` `bump` timers (`count` root + `Batch` owned tasks)
    //   3. `Last` (`arm2` + `saved2` refused `next` ending its send = 2 firings)
    //   4. `Final` (1 `bump` timer = 1 firing)
    // Total firings in `before_input` = `before_last + 5`.
    // When `before_last == TIMER_FIRE_LIMIT - 5` (total 4,096), `before_input`
    // stands at 4,095 after `saved2` (old double-counting stood at 4,097 and
    // hit `TimerFireLimit` before `Final` could run).
    let source = |before_last: usize| {
        let batches = before_last / 64;
        let rem = before_last % 64;
        let mut root_extra = String::new();
        for i in 0..rem {
            root_extra.push_str(&format!("  task r{i} mount\n    after(1, bump)\n"));
        }
        let mut batch_uses = String::new();
        for _ in 0..batches {
            batch_uses.push_str("      Batch(onTick=bump)\n");
        }
        let mut batch_tasks = String::new();
        for i in 0..64 {
            batch_tasks.push_str(&format!("  task b{i} mount\n    after(1, tick)\n"));
        }
        format!(
            r#"component App
  mutation stopQ as shape number queue
  mutation saved1 as shape number queue
  mutation saved2 as shape number queue
  state count = 0
  action stop
    send stopQ = stopSend(1)
    send stopQ = stopSend(0 / 0)
  action arm1
    send saved1 = save1(1)
    send saved1 = save1(0 / 0)
  action arm2
    send saved2 = save2(1)
    send saved2 = save2(0 / 0)
  action bump
    count = count + 1
  action noop
    count = count
  task stopClock mount
    after(1, stop)
  task q1 mount
    after(1, arm1)
{root_extra}  view
    column
{batch_uses}      Last(onArm=arm2)
      Final(onTick=bump)
      button "Noop" press=noop testId="noop"
      text `${{count}} ${{pending(saved1)}} ${{pending(saved2)}}` testId="out"

component Batch
  props
    onTick: action
  action tick
    onTick()
{batch_tasks}  view
    text ""

component Last
  props
    onArm: action
  action go
    onArm()
  task q2 mount
    after(1, go)
  view
    text ""

component Final
  props
    onTick: action
  action tick
    onTick()
  task lastTick mount
    after(1, tick)
  view
    text ""

test "queued-next-limit"
  clock +1
  tap "noop"
"#
        )
    };
    let run_to = |before_last: usize| {
        let src = source(before_last);
        let s = script::scripted(&format!("queued-next-limit-{before_last}"), &src, None)
            .unwrap()
            .remove(0);
        let plan = compile(&s.case).unwrap();
        let events = [
            crate::script::Event::Clock(1.0),
            crate::script::Event::Tap("noop".into()),
        ];
        let (lines, _) = observe::run(plan.clone(), Oracle::for_case(&plan, &s.case), &events);
        lines
    };

    // Total 4,096 firings (including 2 refused `next`s that commit `a refused queued send`).
    let at_limit = run_to(exact_runner::TIMER_FIRE_LIMIT - 5);
    let due_at_limit = crate::chunks(&at_limit)
        .into_iter()
        .find(|c| c.first().map(String::as_str) == Some("== due"))
        .unwrap_or_else(|| panic!("expected `== due` block: {at_limit:#?}"));
    assert!(
        due_at_limit.iter().any(|l| l == "ran queue saved1 refused"),
        "{due_at_limit:?}"
    );
    assert!(
        due_at_limit.iter().any(|l| l == "ran queue saved2 refused"),
        "{due_at_limit:?}"
    );
    assert!(
        due_at_limit.iter().any(|l| l == observe::OMITTED_COMMIT),
        "ending a refused send still emits an omitted commit receipt: {due_at_limit:?}"
    );
    assert!(
        !due_at_limit.iter().any(|l| l.contains("TimerFireLimit")),
        "4,096 total firings must not hit TimerFireLimit: {due_at_limit:?}"
    );
    let after_at_limit = crate::chunks(&at_limit).pop().unwrap();
    assert!(
        after_at_limit.contains(&format!(
            "view \"out\" \"{} false false\"",
            exact_runner::TIMER_FIRE_LIMIT - 4
        )),
        "{after_at_limit:?}"
    );

    // Total 4,097 firings: after 4,096 firings `Final` is still due and hits TimerFireLimit.
    let over_limit = run_to(exact_runner::TIMER_FIRE_LIMIT - 4);
    let due_over_limit = crate::chunks(&over_limit)
        .into_iter()
        .find(|c| c.first().map(String::as_str) == Some("== due"))
        .unwrap_or_else(|| panic!("expected `== due` block: {over_limit:#?}"));
    assert!(
        due_over_limit.iter().any(|l| l.contains("TimerFireLimit")),
        "4,097th due firing must hit TimerFireLimit: {due_over_limit:?}"
    );
}

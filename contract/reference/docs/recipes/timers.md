# Recipe: timers

Declare a `task` in the root or in [a child component](timer-in-a-component.md).
`every(ms, action)` repeats and `after(ms, action)` fires once. Use `when cond` to run
the timer only while a condition holds. This countdown puts the readout and button in
the list's first row.

**Targets** iOS, Android

```contract
routes nav:
  home "/"

fn pad2(n: number) -> string = n < 10 ? `0${n}` : `${n}`
fn mmss(ms: number) -> string = `${floor(ceil(ms / 1000) / 60)}:${pad2(ceil(ms / 1000) % 60)}`

component Tea:
  state minutes = 3
  state endsAt = 0
  state now = 0
  state finished = false
  derive running = endsAt > 0
  derive left = running ? max(0, endsAt - now) : finished ? 0 : minutes * 60000
  task tick when running:
    every(250, step)
  action step:
    now = performanceNow()
    if performanceNow() >= endsAt:
      endsAt = 0
      finished = true
  action toggle:
    now = performanceNow()
    endsAt = running ? 0 : performanceNow() + minutes * 60000
    finished = false
  action choose(m: number):
    minutes = m
    finished = false
  view:
    main navigationKey=`${top(nav).id}` testId="app" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`
          navigationScroll="presets"
          position="absolute"
          inset=0
          display="flex"
          flex-direction="column"
          header display="flex" align-items="center" padding="8px 16px":
            text "Tea" role="heading" aria-level=1
          list id="presets" listStyle="inset-grouped" flex=1 min-height=0:
            section:
              column align-items="center" gap=12 padding=16:
                text mmss(left) font-size="4.5rem" font-variant-numeric="tabular-nums" testId="left"
                text (finished ? "Ready" : running ? "Steeping" : " ") testId="status"
                button press=toggle buttonStyle="bordered-prominent" testId="start-stop":
                  text (running ? "Stop" : "Start")
            section:
              for m in [1, 3, 5, 10] key=m:
                button press=choose(m) disabled=running testId=`min-${m}`:
                  text `${m} min`
                  if minutes == m:
                    image "symbol:checkmark"
```

```contract-test
test "a countdown ends at zero":
  tap "min-1"
  tap "start-stop"
  clock +30000
  expect text "left" == "0:30"
  clock +31000
  expect text "left" == "0:00"
  expect text "status" == "Ready"
```

- A task writes `performanceNow()` into state; a derive does not update as time passes. Compute from the end; counting ticks drifts.
- `key=x` restarts a task when `x` changes. A test's `clock +N` fires the timers it passes.
- `performanceNow()` restarts at launch. Store `time.epochAtZero + performanceNow()` for one that survives a quit ([recipe](timer-that-survives-relaunch.md)).

Deferrable work: `every(5000, tick, wait=scrollend, max=1000)` or `after(800, save, wait=idle)`. `wait=frame` joins the next frame; `wait=update` joins existing frame demand. `after(1, draw, wait=paint)` runs once the browser has painted what the page shows when it is due, so a key is on screen before the work it starts; an input that comes first can start the wait again, and a press runs it at once. To coalesce wakes, `tolerance=500` instead of `wait=`. [Options](../reference.md#timer-options).

## Retry with a changing delay

On a task with `when` or `key=`, `after(expr, action)` reads the delay when the gate opens and when the key changes while the gate is open. A key without a gate arms the task at launch. Changing the delay alone leaves a pending deadline in place. Closing the gate cancels it.

**Targets** Web, iOS, Android

```contract
component Retrying:
  state attempt = 0
  state delayMs = 250
  action reconnect:
    attempt = attempt + 1
    delayMs = min(delayMs * 2, 5000)
  task retry when attempt < 5 key=attempt:
    after(delayMs, reconnect)
  view:
    text attempt.toString()
```

The first attempt runs after 250 ms. The key and delay change together, so the second attempt runs 500 ms later. The fifth attempt closes the gate.

Use a whole number of milliseconds from 1 to 4,294,967,295. The compiler rejects invalid constants. An invalid delay at run time refuses the turn that would arm the task and keeps the previous deadline. The delay cannot read `performanceNow()`. Use literal intervals for `every` and `mount`.

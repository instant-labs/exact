// The runtime's clock (LLP 1005 §6): timers fire on a clock the host moves (`advance`), each at its own time; on
// the wall clock `drive` and `paint` move it, under the agent the driver does.
import { rt as Link } from './rt-link.js';
import { beatAfter, timerOrder } from './beat.js';
import { PAINT, firingSlot } from './timer-observations.js';
import { commit, journal, say, Poisoned, Rev, Sched, Clocked, Writes, Listener, Now, read, deferForReplacement, FocusQueue } from './rt.js';
import { Resources, Mutations, Ticket } from './resources.js';
import { start } from './mount.js';
import { Sh } from './pieces.js';
export const clock = { now: 0, timers: [], agent: false, generation: 1, epoch: 0 };
// Installed by `mut()` so plans without mutations omit continuation scheduling (LLP 1047.002 D1).
export let Mut = null;
export const useMutations = m => { Mut = m; Link.mutationHeld = m.mutationHeld; };
let TimerWait = null;
export const useTimerWait = control => Link.timerWait = TimerWait = control;
let Timing = false,
  Instant = null;
// Work armed by a timer or a replayed input keeps that turn's deadline.
export const armedAt = () => Instant ?? Sh?.replayCutoff ?? clock.now;
// A commit takes its time first (`time`); its clock readers see it once the body has run (`tick`): the body reads the
// pre-state.
export function time() {
  if (!clock.agent && !Timing && start !== null) clock.now = Math.max(clock.now, performance.now() - start);
}
// A release build never enters agent mode (LLP 1069.007 D2): its build writes this false, as the wasm host's files
// are gated.
const AGENT_ADMITTED = true;
const AGENT_EPOCH = 1767225600000;
function agentLaunchURL() {
  // Asked first, so a release build's seed and epoch read no launch URL.
  if (!AGENT_ADMITTED) return null;
  try {
    const href = globalThis.performance?.getEntriesByType?.('navigation')[0]?.name ?? globalThis.location?.href;
    if (!href) return null;
    const url = new URL(href);
    return AGENT_ADMITTED && ['', '1'].includes(url.searchParams.get('agent')) ? url : null;
  } catch {
    return null;
  }
}
/** Whether the agent drives this page (or a render does): the clock is then the driver's. The admission is asked
 * here too, so a release build's is a constant and its entry keeps no `agentLaunchURL`. */
export const agentMode = () => !!globalThis.__exactRender || (AGENT_ADMITTED && !!agentLaunchURL());
/** Whether the agent launched this page for a cold tool call (LLP 1133.023 D7a). */
export const agentColdCall = () => !globalThis.__exactRender && AGENT_ADMITTED && agentLaunchURL()?.searchParams.get('coldCall') === '1';
/** The launch seed under a loopback agent drive, or -1 (LLP 1069.005 D2b). */
export function agentSeed() {
  if (globalThis.__exactRender) return -1;
  const url = agentLaunchURL();
  if (!url || !['localhost', '127.0.0.1', '[::1]'].includes(url.hostname)) return -1;
  const seed = Number(url.searchParams.get('seed') ?? 1);
  return Number.isSafeInteger(seed) && seed >= 0 && seed < 2 ** 32 ? seed : 1;
}
/** Launch wall-clock Unix epoch at `clock.now == 0` (LLP 1195.000 D2). */
export function launchEpoch() {
  if (globalThis.__exactRender) return 0;
  if (globalThis.exact?.epochAtZero != null) return globalThis.exact.epochAtZero;
  const url = agentLaunchURL();
  if (url) {
    const raw = url.searchParams.get('epoch'),
      n = raw == null ? AGENT_EPOCH : Number(raw);
    return Number.isSafeInteger(n) && n >= 0 ? n : AGENT_EPOCH;
  }
  return Math.floor(Date.now() - clock.now);
}
let Order = 0;
export const order = () => Order++,
  // every task, for the agent's `state.tasks`
  Tasks = [];
/** A timer: `every(ms, action, once)`, due from mount; `i` its declaration order. */
export function every(ms, action, once, name, wait = 0, max = 0, tolerance = 0, index = order()) {
  clock.timers.push({ due: clock.now + ms, ms, action, once, name, wait, max, tolerance, i: index, cause: Origin.cause() });
  Tasks.push(clock.timers.at(-1));
  if (!clock.agent) drive();
}
// A frame task (LLP 1073): once per presented frame, never caught up; on the
// agent's seekable clock, a virtual frame every 1000/60 ms after it last fired.
// The kth virtual frame after `base`, the product first, as the runner's
// `virtual_frame`: sixty frames are exactly a second.
const vf = (base, k) => base + (k * 1000) / 60;
/** `every(frame, action)`. */
export function frames(action, name, index = order()) {
  clock.timers.push({ due: vf(clock.now, 1), base: clock.now, k: 1, frame: true, action, name, i: index, cause: Origin.cause() });
  Tasks.push(clock.timers.at(-1));
  if (!clock.agent) paint();
}
/** At one deadline, thens precede queued sends, each in declaration order (LLP 1092 D3). */
export function mutationDue() {
  let selected, due = Infinity, queued = false;
  for (const m of Mutations) {
    const thenAt = Mut?.heldDeadline(m) ?? m.due ?? Infinity,
      nextAt = m.next ?? Infinity,
      isThen = thenAt <= nextAt,
      at = isThen ? thenAt : nextAt;
    if (at < due || (at === due && isThen && queued)) {
      selected = m;
      due = at;
      queued = !isThen;
    }
  }
  return [selected, due, queued];
}
export const timerExecution = (t, wall) =>
  t.change || t.presentation ? Math.max(t.due, clock.now) : TimerWait?.execution(t, wall) ?? t.due;
export const FIRE_LIMIT = 4096;
let Firings = null, FireRefusal = null;
export const advancing = () => Firings !== null;
let drainAdvanceFocus = null, suspendCommands = null;
export const useAdvanceFocus = (drain, suspend) => { drainAdvanceFocus = drain; suspendCommands = suspend; };
/** Return null when the focus drain owns the rest of the batch and its completion. */
export function runCommands(commands, run, finish) {
  let next = 0;
  const resume = () => {
    try {
      while (next < commands.length && !Poisoned) {
        run(...commands[next++]);
        drainAdvanceFocus?.();
        if (suspendCommands?.(resume, finish)) return null;
      }
    } catch (error) {
      finish(false);
      throw error;
    }
    return finish(!Poisoned);
  };
  return resume();
}
/** Move the clock to `to`, firing each due timer and armed `then` at its own time, in order; a seek fires frame tasks'
 * virtual frames too, the wall clock's (`wall`) none. `stop()`, asked after each, ends it there (the agent's: one that
 * sent a request): true. A change receipt boundary also yields true; resume toward the same `to`. A refusal or 4096
 * commits stops there; a non-finite `to` (NonFiniteClock) leaves the clock where it was: its journal line, as the
 * runner's error. Under the agent the journal gets the runner's line for an advance that fired. `timers` false runs
 * only armed `then`s and change actions, at `to` = now, as an agent's input ends (Runner::land_then; trivia F3). */
export function advance(to, wall, stop, timers = true) {
  if (deferForReplacement(() => advance(to, wall, stop, timers))) return true;
  if (!Number.isFinite(to)) return (say(`refused advance: NonFiniteClock (${to})`), journal.at(-1));
  if (Poisoned) return (say('refused advance: Poisoned'), journal.at(-1));
  // A DOM event raised by an admitted firing cannot run its continuations ahead of its peers (LLP 1147 D4).
  if (TimerWait?.admitting()) return false;
  if (!Mut && !TimerWait && !drainAdvanceFocus) return advanceDue(to, wall, stop, timers);
  const nested = Firings !== null;
  Firings ??= 0;
  try {
    const result = advanceDue(to, wall, stop, timers);
    if (!nested) drainAdvanceFocus?.();
    return FireRefusal ?? result;
  } finally {
    if (!nested) {
      drainAdvanceFocus?.(true);
      Firings = FireRefusal = null;
    }
  }
}
function advanceDue(to, wall, stop, timers) {
  to = TimerWait?.cutoff(to, wall) ?? to;
  // A declared list's due entries fire at the cutoff, before authored timers (Runner::listed_due).
  if (to >= clock.now) clock.listedDue?.(to);
  let fired = 0,
    stopped = false,
    held = false;
  for (;;) {
    if (FireRefusal) return FireRefusal;
    let next = null;
    const execution = t => timerExecution(t, wall),
      priority = t => (t.presentation ? 3 : t.hatch || t.data || t.streamFixture || t.fetchHold ? 2 : t.wait === 4 ? 1 : 0);
    // Run authored tasks before hatch and data callbacks due at the same time
    for (const t of clock.timers)
      if (
        (!clock.stopped || t.presentation) &&
        (timers || t.change || t.presentation) &&
        (!t.change || t.ready) &&
        execution(t) <= to &&
        // On the wall clock a frame task runs in its frame, and a paint wait only in the task after a frame
        // (timer-waits.js `requestPaint`), past its bound too: never in an event's catch-up, the frame loop or `drive`.
        !(wall && (t.frame || t.wait === PAINT)) &&
        (!next ||
          execution(t) < execution(next) ||
          (execution(t) === execution(next) &&
            (priority(t) < priority(next) || (priority(t) === priority(next) &&
              (t.due < next.due || (t.due === next.due && timerOrder(t, next) < 0))))))
      )
        next = t;
    let head = null,
      then = null;
    const [mutation, mutationAt, queued] = mutationDue();
    if (mutationAt <= to && (!next || mutationAt <= execution(next))) {
      if (Mut && !queued && Mut.isHeld(mutation)) {
        held = true;
        break;
      }
      if (queued) head = mutation;
      else then = mutation;
    }
    if (!next && !then && !head) break;
    if (next?.change && !then && !head && fired) return true;
    if ((Firings ?? fired) === FIRE_LIMIT) {
      say(`refused advance: ${FIRE_LIMIT} commits in one advance (TIMER_FIRE_LIMIT)`);
      const refusal = journal.at(-1);
      if (Firings !== null) FireRefusal = refusal;
      return refusal;
    }
    // Reserve the firing before its commit can dispatch a nested DOM input.
    if (head || then || (!next.hatch && !next.data && !next.streamFixture && !next.fetchHold)) {
      if (Firings !== null) Firings++;
      fired++;
    }
    // On the wall clock (the timers RFC, D2, D3) a repeat that missed beats fires once, its firing consumed first; each
    // callback observes the clock as it runs and as it ends, and what it arms takes its place; a repeat's next beat is
    // the first of its phase after the end, unless its callback dropped it, or re-armed it (a gate's step) from there.
    const at = head ? head.next : then ? then.due : next.due,
      repeat = (wall || next?.wait) && !head && !then && !next.once && !next.frame && !next.hatch,
      gen = next?.gen;
    if (head) clock.now = Math.max(clock.now, head.next);
    else if (then) {
      clock.now = Math.max(clock.now, then.due);
      then.due = Infinity;
    } else {
      clock.now = wall ? Math.max(clock.now, execution(next)) : execution(next);
      if (next.once) clock.timers.splice(clock.timers.indexOf(next), 1);
      else if (!next.hatch)
        next.due = next.frame
          ? vf(next.base, ++next.k)
          : repeat
            ? beatAfter(at, next.ms, Math.max(clock.now, wall ? to : clock.now))
            : next.due + next.ms;
    }
    if (!head && !then && !next.hatch && !next.data && !next.streamFixture && !next.fetchHold && !next.presentation) {
      const counts = (clock.timerFirings ??= Array(8).fill(0));
      counts[next.frame ? 6 : wall && next.wait ? 5 : firingSlot(next.wait ?? 0)]++;
    }
    const due = next?.due, instant = Instant,
      sample = () => {
        if (wall) clock.now = Math.max(clock.now, performance.now() - start);
      };
    sample();
    Instant = wall ? (next?.wait || next?.change ? clock.now : at) : null;
    let ok;
    try {
      ok = head
        ? fire(() => Sched.next(head))
        : then
          ? Mut
            ? Mut.fireThen(then, wall, at, fire)
            : fire(() => Origin.as(then.thenCause ?? Origin.none(), () => commit(then.then, `${then.name} then`)))
          : fire(next.cause ? () => Origin.as(next.cause, next.action) : next.action);
    } finally {
      Instant = instant;
    }
    sample();
    if (repeat && clock.timers.includes(next))
      next.due =
        next.gen === gen && next.due === due
          ? beatAfter(at, next.ms, Math.max(clock.now, wall ? to : clock.now))
          : clock.now + next.ms;
    if (ok !== true && typeof ok !== 'string') ok = journal.at(-1);
    drainAdvanceFocus?.();
    if (FireRefusal) return FireRefusal;
    if (ok !== true) return ok;
    if (!head && !then && next.change) return true;
    if (stop?.()) {
      stopped = true;
      break;
    }
  }
  if (!stopped && !held) clock.now = Math.max(clock.now, to);
  for (const f of Clocked) f();
  if (FireRefusal) return FireRefusal;
  // Under the agent only: this journal is not a ring, and a page's own clock would add a line a tick.
  if (fired && clock.agent) say(`advance → ${fired} timer${fired === 1 ? '' : 's'} fired, epoch ${clock.epoch}`);
  // The driver waits for in-flight work after a firing. A retry that cannot move must end the jump.
  if (Mut && held && stop) return fired > 0 || Mut.refuseHeld();
  return stopped;
}
export function fire(f) {
  for (const c of Clocked) c();
  Timing = true;
  try {
    return f();
  } finally {
    Timing = false;
  }
}
/** Hold `clock.now` steady across one browser observation batch (such as an IntersectionObserver
 * callback whose entries share a frame) so simultaneous sightings do not drift by commit CPU time. */
export function batchTime(f) {
  if (clock.agent || Timing) return f();
  time();
  Timing = true;
  try {
    return f();
  } finally {
    Timing = false;
  }
}
let driving = 0,
  painting = 0,
  landing = false;
/** Whether a `change()` a commit made due has yet to run: a list's events wait for it (list-visible.js). */
export const changeDue = () => !clock.stopped && clock.timers.some(t => t.change && t.ready);
export function drive() {
  const wait = TimerWait;
  if (wait?.admitting()) return;
  clearTimeout(driving);
  if (clock.agent || Poisoned) return;
  if (changeDue()) return landChanges();
  const [mutation, at, queued] = mutationDue();
  const canWake = Mut && !queued && Mut.isHeld(mutation)
    ? Mut.timerBeforeHeld(at, Math.max(clock.now, performance.now() - start)) : null;
  let next = canWake ? Infinity : at;
  const pending = wait?.pendingCutoff() ?? Infinity;
  if (!clock.stopped && (!canWake || pending < at)) next = Math.min(next, pending);
  // no timer while a wake runs unseen (wakes.js)
  for (const t of clock.stopped ? clock.timers.filter(t => t.presentation) : clock.timers)
    if (!t.frame && (!t.change || t.ready)) {
      const wake = wait?.wake(t) ?? t.due + (t.tolerance ?? 0);
      if (!canWake || canWake(t, wake)) next = Math.min(next, wake);
    }
  if (!isFinite(next)) return;
  const token = wait?.generation() ?? 0;
  driving = setTimeout(
    () => {
      if (clock.agent || token !== (TimerWait?.generation() ?? 0)) return;
      const cutoff = Math.max(clock.now, performance.now() - start), curWait = TimerWait;
      if (curWait && !clock.stopped) curWait.check(false, cutoff, false);
      else { advance(cutoff, true); drive(); }
    },
    Math.min(2147483647, Math.max(0, next - (performance.now() - start))),
  );
}
// A `change()` a commit made due runs in a microtask after that commit, before the browser renders it, so the frame
// that shows the commit shows what the change did, as `useLayoutEffect` runs before paint (LLP 1092 D14). The work due
// before it runs first, in order, as on a timer's turn; the next change runs in the microtask its commit's scan queues.
function landChanges() {
  // A call while one is queued loses nothing: it runs all the work due by its time
  if (landing) return;
  landing = true;
  const token = TimerWait?.generation() ?? 0;
  queueMicrotask(() => {
    landing = false;
    if (clock.agent || Poisoned || token !== (TimerWait?.generation() ?? 0)) return;
    const cutoff = Math.max(clock.now, performance.now() - start), wait = TimerWait;
    if (wait && !clock.stopped) wait.check(false, cutoff, false);
    else { advance(cutoff, true); drive(); }
  });
}
// Presented frames: before each paint, timers due by the frame's time, then
// every frame task once at it (Runner::frame).
export function paint() {
  if (painting || typeof requestAnimationFrame !== 'function') return;
  const token = TimerWait?.generation() ?? 0;
  painting = requestAnimationFrame(function frame(ts) {
    if (Poisoned || token !== (TimerWait?.generation() ?? 0)) return;
    painting = 0;
    if (clock.agent || !clock.timers.some(t => t.frame)) return;
    painting = requestAnimationFrame(frame);
    const cutoff = Math.max(clock.now, ts - start), wait = TimerWait,
      earlierTurn = !clock.stopped && wait?.pendingCutoff() < cutoff;
    if (wait && !clock.stopped) wait.check(true, cutoff, false);
    else advance(cutoff, true);
    if (earlierTurn || Mut?.mutationHeld(cutoff) || wait?.pendingCutoff() <= cutoff) return drive();
    if (wait?.admitting()) return;
    const at = clock.now,
      rev = Rev,
      ticket = Ticket;
    NowRead = false;
    // A frame task's commit may arm or drop one (a gate, LLP 1092 D10): each armed at the frame's start fires once.
    for (const t of clock.timers.filter(t => t.frame).sort((a, b) => !!a.hatch - !!b.hatch || timerOrder(a, b)))
      if (clock.timers.includes(t)) {
        t.base = at;
        t.k = 1;
        t.due = vf(at, 1);
        (clock.timerFirings ??= Array(8).fill(0))[6]++;
        fire(t.cause ? () => Origin.as(t.cause, t.action) : t.action);
      }
    // Frames whose tasks changed nothing and read no clock would change
    // nothing again until state does: the loop parks until a commit writes
    // (skipping a frame that would commit nothing is unobservable).
    if (Rev === rev && Ticket === ticket && !NowRead && !clock.timers.some(t => t.hatch && t.frame)) {
      cancelAnimationFrame(painting);
      painting = 0;
      Parked = Rev;
    }
    drive();
  });
}
let NowRead = false,
  Parked = -1;
/** After a commit that wrote: a parked frame loop runs again. */
export function unpark() {
  if (Parked >= 0 && Rev !== Parked) {
    Parked = -1;
    paint();
  }
}
/** The timers stop until the next `drive` or `paint` (rt-link.js `pauseTimers`). */
export function pauseTimers() {
  clearTimeout(driving);
  globalThis.cancelAnimationFrame?.(painting);
  driving = painting = 0;
}
/** Drain work due by `to` before an input arrives (Runner::run_held): continues past change receipt boundaries and
 * recoverable refusals, stopping on completion, poison, non-finite clock, or the 4096-step timer fire limit.
 * Returns whether the drain stopped at the fire limit. */
export function advanceBeforeInput(to, wall) {
  if (deferForReplacement(() => advanceBeforeInput(to, wall))) return false;
  if (!Number.isFinite(to) || Poisoned) return false;
  // Keep queued focus/change events out of `FocusQueue` while due continuations commit ahead of the next event.
  const saved = FocusQueue.length ? FocusQueue.splice(0) : null;
  try {
    const wait = TimerWait, pending = wait?.pendingCutoff();
    if (Firings === null && wall && pending <= to && !Mut?.mutationHeld(pending)) wait.check();
    for (let steps = 0; steps < FIRE_LIMIT; steps++) {
      const result = advance(to, wall);
      if (result === false || Poisoned) return false;
      if (result === true) continue;
      if (typeof result === 'string' && result.includes('(TIMER_FIRE_LIMIT)')) return true;
    }
    return true;
  } finally {
    if (saved && !Poisoned) FocusQueue.unshift(...saved);
  }
}
// Read untracked (an action's body, a handler's curried argument evaluated as the event arrives) it is the clock now:
// the commit's time, or outside one the time the runner would evaluate the arguments at. A derive, resource or the
// tree reads it tracked, as of the last commit: an advance that fired nothing committed no new time.
export const x_performanceNow = () => {
  NowRead = true;
  if (Listener) return read(Now);
  if (!Writes) time();
  return clock.now;
};
// Provenance on the JS target (LLP 1133.002 D12, LLP 1133.023 D7a, LLP 1133.035 D16; runner/src/runner/provenance.rs):
// a single immutable cause value carrying folded origin, invocation/owner, full cause bitset, D4a call flag,
// background-action flag, data-code flag and user-input flag, restored by one helper (`Origin.as`).
const PROVENANCE = true, TOOL_PROVENANCE = true;
const ORIGIN_RANK = { device: 0, wake: 1, tool: 2, action: 3, app: 4 };
const ORIGIN_BIT = { device: 1, wake: 2, tool: 4, action: 8, app: 16 };
const mkCause = (origin, id = 0, call = false, extra = null) =>
  Object.freeze({
    origin,
    id,
    owner: id,
    causes: ORIGIN_BIT[origin] ?? 1,
    call,
    backgroundAction: false,
    data: false,
    input: false,
    none: false,
    ...extra,
  });
const PERSON = mkCause('app', 0, false);
const PERSON_INPUT = mkCause('app', 0, false, { input: true });
const DEVICE = mkCause('device', 0, false);
const NO_CAUSE = mkCause('device', 0, false, { none: true });
const MODEL_TOOL = mkCause('tool', 0, false);
const defaultNow = () => (Origin.current ?? PERSON).origin;
const isLive = id => !!id && (!!Origin.callLive?.(id) || !!Origin.wakeLive?.(id));
const showsWindow = (name, args) =>
  name === 'focus' || name === 'reload'
    ? !args?.length || args[0] == null
    : name === 'panel' || name === 'relaunch' || name === 'openDevTools';
const hiddenShowReason = c => (Origin.has(c, 'tool') ? 'tool call' : c.backgroundAction ? 'background action' : null);
const MINIMAL_ORIGIN = {
  current: null,
  input: false,
  now: () => 'app',
  person: (input = false) => (input ? PERSON_INPUT : PERSON),
  boot: () => PERSON,
  device: () => DEVICE,
  none: () => NO_CAUSE,
  from: x => (x && typeof x === 'object' ? x : PERSON),
  has: () => false,
  only: (c, word) => word === 'app',
  unowned: c => c,
  ownedBy: c => c,
  withoutInvocation: c => c,
  noInput: c => c,
  withInput: c => c,
  inputStarted: c => !!c?.input,
  persons: () => true,
  join: (a, b) => a ?? b,
  pageShown: () => globalThis.document?.visibilityState !== 'hidden',
  cause: () => PERSON,
  as: (cause, f) => f(),
  shownCause: () => PERSON,
  asShown: (shown, f) => f(),
  asNone: f => f(),
  run: (origin, f) => f(),
};
export const Origin = PROVENANCE ? {
  least: (a, b) => ((ORIGIN_RANK[b] ?? 0) < (ORIGIN_RANK[a] ?? 0) ? b : a),
  current: null,
  input: false,
  ...(TOOL_PROVENANCE ? {
    dispatchingHidden: false,
    toolCauses: new Set(),
    wakeCause: id => mkCause('wake', id, false),
    backgroundAction: id => mkCause('action', id, false, { backgroundAction: true }),
    callCause: (id, press = false, foreground = true) =>
      mkCause(press ? 'action' : 'tool', id, true, press && !foreground ? { backgroundAction: true } : null),
    modelTool: () => MODEL_TOOL,
    withoutInvocation: c => (c.id || c.owner ? Object.freeze({ ...c, id: 0, owner: 0 }) : c),
    inputStarted: c => !!c?.input && Origin.only(c, 'app'),
    refused(name, from, args) {
      const c = Origin.from(from);
      if ((!Origin.pageShown() || Origin.dispatchingHidden) && showsWindow(name, args)) {
        const reason = hiddenShowReason(c);
        if (reason) {
          if (c.call) Origin.callSkipped?.(name, c);
          say(`${name}: refused: hidden page (${reason})`);
          return true;
        }
      }
      if (c.call && Origin.callRefuses?.(name, c)) return true;
      if ((Origin.has(c, 'wake') || Origin.has(c, 'action')) && Origin.wakeRefuses?.(name, c, args)) return true;
      return false;
    },
  } : {}),
  now: defaultNow,
  person: (input = false) => (input ? PERSON_INPUT : PERSON),
  boot: () => PERSON,
  device: () => DEVICE,
  none: () => NO_CAUSE,
  ofOrigin(origin, id = 0, input = false) {
    if (origin === 'app') return id ? mkCause('app', id, false, { input }) : input ? PERSON_INPUT : PERSON;
    if (TOOL_PROVENANCE) {
      if (origin === 'action') return mkCause('action', id, false, { backgroundAction: true });
      if (origin === 'tool') return mkCause('tool', id, true);
      if (origin === 'wake') return mkCause('wake', id, false);
    }
    return mkCause('device', id, false);
  },
  from: x => (x && typeof x === 'object' && 'causes' in x ? x : Origin.ofOrigin(x ?? 'device')),
  has: (c, word) => ((c?.causes ?? 0) & (ORIGIN_BIT[word] ?? 0)) !== 0,
  only: (c, word) => c?.causes === (ORIGIN_BIT[word] ?? 0),
  unowned: c => (c.owner ? Object.freeze({ ...c, owner: 0 }) : c),
  ownedBy: (c, owner) => (c.owner === owner ? c : Object.freeze({ ...c, owner })),
  noInput: c => (c.input ? Object.freeze({ ...c, input: false }) : c),
  withInput: (c, on) =>
    on && Origin.only(c, 'app') ? (c.input ? c : Object.freeze({ ...c, input: true })) : Origin.noInput(c),
  persons: c => c.origin === 'app' || (TOOL_PROVENANCE && c.origin === 'action' && isLive(c.id)),
  join(a, b) {
    if (!a) return b;
    if (!b) return a;
    if (a === b) return a;
    const grants = c => c.origin === 'app' || (TOOL_PROVENANCE && c.origin === 'action');
    const ra = ORIGIN_RANK[a.origin] ?? 0, rb = ORIGIN_RANK[b.origin] ?? 0;
    const pa = !grants(a) || Origin.persons(a), pb = !grants(b) || Origin.persons(b);
    const least = rb < ra || (rb === ra && !pb && pa) ? b : a;
    return Object.freeze({
      origin: least.origin,
      id: least.id,
      owner: a.owner === b.owner ? a.owner : 0,
      causes: a.causes | b.causes,
      call: a.call || b.call,
      backgroundAction: a.backgroundAction || b.backgroundAction,
      data: a.data || b.data,
      input: a.input && b.input,
      none: false,
    });
  },
  pageShown: () => {
    const state = clock.agent
      ? (globalThis.exact?.page?.read?.()['visibility-state'] ?? (agentColdCall() ? 'hidden' : globalThis.document?.visibilityState))
      : globalThis.document?.visibilityState;
    return state !== 'hidden';
  },
  cause() {
    if (Origin.now !== defaultNow) return Origin.ofOrigin(Origin.now(), Invocation.id, Origin.input);
    if (Origin.current) return Origin.current;
    return Origin.input ? PERSON_INPUT : PERSON;
  },
  as(cause, f) {
    const c = cause ? Origin.from(cause) : null;
    const prev = Origin.current, prevId = Invocation.id, prevInput = Origin.input;
    Origin.current = c;
    Invocation.id = c?.owner ?? 0;
    Origin.input = !!c?.input;
    try {
      return f();
    } finally {
      Origin.current = prev;
      Invocation.id = prevId;
      Origin.input = prevInput;
    }
  },
  shownCause: shown => shown ? PERSON : (Origin.current ?? NO_CAUSE),
  asShown: (shown, f) => Origin.as(Origin.shownCause(shown), f),
  asNone: f => Origin.as(NO_CAUSE, f),
  run(origin, f, input = false) {
    const base = Origin.from(origin);
    return Origin.as(input ? Origin.withInput(base, true) : base, f);
  },
  // Data code's cause (runner `data_cause`): folds the running commit (if any), every still-held pending ticket
  // (including open streams and parallel mutations), and every awaiting module tool handler; none -> device.
  dataCause(extra = null) {
    let folded = null;
    const fold = c => {
      if (c) folded = folded ? Origin.join(folded, c) : c;
    };
    if (Origin.now !== defaultNow) fold(Origin.ofOrigin(Origin.now(), Invocation.id, Origin.input));
    else if (Origin.current && !Origin.current.none) fold(Origin.current);
    if (extra) fold(Origin.from(extra));
    for (const r of Resources) {
      const t = !r.gone && r.ticket;
      if (t?.cause && (!t.held || t.held())) fold(t.cause);
    }
    for (const m of Mutations) {
      if (m.gone) continue;
      const list = m.parallel ? m.tickets : m.ticket ? [m.ticket] : [];
      for (const t of list) if (t?.cause && (!t.held || t.held())) fold(t.cause);
    }
    if (TOOL_PROVENANCE) for (const entry of Origin.toolCauses) if (entry.cause) fold(entry.cause);
    const base = folded ?? NO_CAUSE;
    return Object.freeze({ ...base, owner: 0, data: true, none: false });
  },
} : MINIMAL_ORIGIN;
/** A call's id follows its requests, replies, queued sends and `then`s (LLP 1133.023 D7); a person's commit has 0.
 * `letGo` is calls.js's once the app has tools: until then every commit is a person's. `pending` is what a
 * call waits for besides its requests, each with the call's `id`: a supersession a replacing commit has not published,
 * and a tree update of its own that a view transition defers (shared.js). */
export const Invocation = TOOL_PROVENANCE ? {
  id: 0,
  pending: new Set(),
  run(id, f) {
    const prev = Origin.current, prevId = Invocation.id, nextId = id ?? 0;
    Invocation.id = nextId;
    if (Origin.current && Origin.current.owner !== nextId) {
      Origin.current =
        nextId && Origin.current.id === 0 && Origin.current.origin === 'tool'
          ? Origin.callCause(nextId)
          : Origin.ownedBy(Origin.current, nextId);
    }
    try {
      return f();
    } finally {
      Origin.current = prev;
      Invocation.id = prevId;
    }
  },
  letGo() {},
} : { id: 0, pending: new Set(), run: (id, f) => f(), letGo() {} };
// Put on the link here, once both exist: rt.js imports clock.js before resources.js.
Object.assign(Link, { Origin, Invocation });

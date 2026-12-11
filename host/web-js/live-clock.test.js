// The JS target's timers on the page's clock (the timers RFC, D2, D3): a repeat that missed beats fires once,
// observing when it runs, and its next beat is the first of its phase after its callback ends; on the agent's
// seekable clock every beat fires at its own time. Run alone, `bun test ./host/web-js/live-clock.test.js`:
// reorder.test.js mocks rt.js for its process.
import { test, expect, mock, beforeEach, afterAll } from "bun:test";

// The build copies navigation.js and prompt-glue.js in from host/web and writes names.js.
const nav = await import("../web/navigation.js");
mock.module("./navigation.js", () => nav);
mock.module("./prompt-glue.js", () => ({}));
mock.module("./alert-message.js", () => ({}));
mock.module("./menu-rows.js", () => ({}));
mock.module("./names.js", () => ({ sourceTypes: {} }));
const { clock, every, advance, armedAt, commit, Refusal, Mutations } = await import("./rt.js");
const { beatAfter } = await import("./beat.js");

// The page's clock, the test's own while it runs
let wall = 0;
const pageNow = globalThis.performance.now;
globalThis.performance.now = () => wall;
afterAll(() => { globalThis.performance.now = pageNow; });

/** A repeat every `ms` from now, whose callback records what it observed and may take `spend` ms. */
function ticker(ms, spend = 0) {
  const seen = [];
  clock.agent = true; // no page timer behind the test's back
  every(ms, () => { seen.push([clock.now, armedAt()]); wall += spend; return true; }, false, "ticker");
  clock.agent = false;
  return { seen, timer: clock.timers.at(-1) };
}

beforeEach(() => { clock.now = 0; clock.timers.length = 0; wall = 0; });

test("a refused commit and an invalid advance keep the live timer", () => {
  const { seen, timer } = ticker(1000);
  expect(commit(() => { throw new Refusal("invalid input"); })).toBe(false);
  advance(NaN, true);
  expect(clock.timers).toContain(timer);
  expect(timer.due).toBe(1000);
  wall = 1000;
  advance(1000, true);
  expect(seen).toEqual([[1000, 1000]]);
  expect(timer.due).toBe(2000);
});

test("missed beats fire once, observing when they run, and keep their phase", () => {
  const { seen, timer } = ticker(1000);
  wall = 3500;
  advance(3500, true);
  expect(seen).toEqual([[3500, 1000]]);
  expect(timer.due).toBe(4000);
});

test("a repeat is rescheduled after its callback ends", () => {
  const { seen, timer } = ticker(1000, 3500);
  wall = 1000;
  advance(1000, true);
  expect(seen.length).toBe(1);
  expect(clock.now).toBe(4500);
  expect(timer.due).toBe(5000);
});

test("the agent's clock fires every beat at its own time", () => {
  const { seen } = ticker(1000);
  advance(3500, false);
  expect(seen.map(([at]) => at)).toEqual([1000, 2000, 3000]);
});

test("the next beat is strictly after the time, whatever the rounding", () => {
  expect(beatAfter(74.19, 3, 884.1899999999999)).toBe(884.19);
  expect(beatAfter(1000, 1000, 5000)).toBe(6000);
  expect(beatAfter(1000, 1000, 10)).toBe(2000);
});

test("a hatch's afters keep their place behind the timers due first", async () => {
  globalThis.exact ??= {};
  const { containers } = await import("./hatches.js");
  containers().catch(() => {}); // publishes the hatch clock; the page module is not this test's
  const order = [];
  clock.agent = true; // no page timer behind the test's back
  every(2000, () => { order.push("timer"); return true; }, false, "ticker");
  globalThis.exact.hatches.after(1500, () => order.push("after 1500"));
  globalThis.exact.hatches.after(5000, () => order.push("after 5000"));
  clock.agent = false;
  // The page was busy: its clock reads 6500 by the time the advance to 3500 runs.
  wall = 6500;
  advance(3500, true);
  expect(order).toEqual(["after 1500", "timer"]);
});

test('waiting repeats seek once per virtual frame and keep their nominal phase', async () => {
  const { timerWaits } = await import('./timer-waits.js');
  clock.agent = true;
  timerWaits();
  const seen = [];
  every(1, () => { seen.push(clock.now); return true; }, false, 'waiting', 1);
  advance(100, false);
  expect(seen).toEqual([1000 / 60, 2000 / 60, 50, 4000 / 60, 5000 / 60, 100]);
  expect(clock.timers[0].due).toBe(101);
});


test('the first seek after takeover runs outstanding firings at the sampled floor', async () => {
  const { timerWaits } = await import('./timer-waits.js'); timerWaits();
  clock.agent = false; clock.agent = true;
  const seen = [];
  every(49, () => { seen.push(clock.now); return true; }, true, 'frame', 1);
  every(51, () => { seen.push(clock.now); return true; }, true, 'precise');
  clock.agent = false; wall = 100; clock.agent = true;
  advance(0, false);
  expect(seen).toEqual([100, 100]);
  advance(0, false); expect(seen.length).toBe(2);
});

function withAdmissionHost(run) {
  const names = ['document', 'window', 'requestAnimationFrame', 'cancelAnimationFrame', 'requestIdleCallback', 'setTimeout', 'clearTimeout'];
  const originals = names.map(name => Object.getOwnPropertyDescriptor(globalThis, name));
  let idle, serial = 0;
  const timeouts = new Map();
  Object.assign(globalThis, {
    document: { hidden: false, timeline: {}, documentElement: { append() {} },
      createElement() { return { style: {}, setAttribute() {} }; },
      addEventListener() {}, getAnimations() { return []; } },
    window: { onscrollend: null },
    requestAnimationFrame() { return 1; }, cancelAnimationFrame() {},
    requestIdleCallback(callback) { idle = callback; return 1; },
    setTimeout(callback, delay) { timeouts.set(++serial, { callback, at: wall + delay }); return serial; },
    clearTimeout(id) { timeouts.delete(id); },
  });
  const wake = at => {
    const [id, timer] = [...timeouts.entries()].sort(([, a], [, b]) => a.at - b.at)[0] ?? [];
    expect(timer?.at).toBe(at);
    timeouts.delete(id);
    wall = at;
    timer.callback();
  };
  try { run(() => { const callback = idle; idle = null; expect(callback).toBeDefined(); callback(); }, wake); }
  finally {
    Mutations.length = 0;
    for (let i = 0; i < names.length; i++) {
      if (originals[i]) { Object.defineProperty(globalThis, names[i], originals[i]); }
      else { delete globalThis[names[i]]; }
    }
  }
}

test('an admitted idle task schedules the continuation and the gate it opens', async () => {
  const { rt } = await import('./rt-link.js');
  const { timerWaits } = await import('./timer-waits.js');
  const { act, data, M, mut, sig, W, drive } = await import('./rt.js');
  const { gated } = await import('./schedule.js');
  const answer = data.answer;
  try {
    withAdmissionHost((idle, wake) => {
      delete rt.timerWait; timerWaits(); clock.agent = true;
      const open = sig(false, 'b'), fired = [];
      const saved = mut('saved', sig(null, '?n'), [], 'n', 0, 1);
      saved.then = act(n => { fired.push(n); }, ['n']);
      data.answer = () => ({ v: 7 });
      gated(200, act(() => { fired.push('gate'); }), true, false, open, null, 'gate');
      every(800, act(() => { W(open, true); M(saved, 'saved', []); }), true, 'idle', 4);
      clock.agent = false;
      drive();
      wake(800);
      idle();
      expect(fired).toEqual([]);
      wake(800);
      expect(fired).toEqual([7]);
      wake(1000);
      expect(fired).toEqual([7, 'gate']);
    });
  } finally { data.answer = answer; }
});

test('admission cancels a held instance when an earlier action changes its key', async () => {
  const { rt } = await import('./rt-link.js');
  const { timerWaits } = await import('./timer-waits.js');
  const { gated } = await import('./schedule.js');
  const { sig, W } = await import('./rt.js');
  withAdmissionHost(() => {
    delete rt.timerWait; timerWaits(); clock.agent = true;
    // The key reads a slot, as a compiled key does: a gate step reads it again only after a commit writes it.
    const key = sig(0, 'n');
    const fired = [];
    gated(10, () => commit(() => { fired.push('first'); W(key, key() + 1); }), true, false, () => true, null, 'first', 3);
    gated(10, () => commit(() => fired.push('second')), true, false, () => true, key, 'second', 3);
    clock.agent = false; wall = 10;
    rt.timerWait.check();
    expect(fired).toEqual(['first']);
    wall = 20; rt.timerWait.check();
    expect(fired).toEqual(['first', 'second']);
  });
});

// A gate and key read their state again only after a commit changes it (#3718): a commit that writes something else
// reads none of a long list a gate searches. A refused commit's rollback is such a change.
test('a gate step reads a gate and key again only after a commit changes what they read', async () => {
  const { sig, act, W, journal } = await import('./rt.js');
  const { gated } = await import('./schedule.js');
  clock.agent = true;
  try {
    const list = sig(['a'], '[s'), k = sig(0, 'n'), other = sig(0, 'n'), tick = act(() => {});
    let gates = 0, keys = 0;
    gated(1000, tick, 1, 0, () => (gates++, list().includes('x')), () => (keys++, k() === 5 ? NaN : k()), 'g');
    const timer = () => clock.timers.find(t => t.name === 'g');
    expect([gates, keys, timer()]).toEqual([1, 0, undefined]);
    act(() => W(other, 1))();
    expect([gates, keys]).toEqual([1, 0]);
    act(() => W(list, ['a', 'x']))();
    const due = timer().due;
    expect([gates, keys]).toEqual([2, 1]);
    act(() => W(other, 2))();
    expect([gates, keys, timer().due]).toEqual([2, 1, due]);
    act(() => W(k, 5))();
    expect(journal.at(-1)).toContain('TaskKey { task: "g" }');
    expect([gates, keys, k(), timer().due]).toEqual([2, 2, 0, due]);
    clock.now = 400;
    act(() => W(other, 3))();
    expect([gates, keys, timer().due]).toEqual([2, 3, due]);
    act(() => W(k, 1))();
    expect([gates, keys, timer().due]).toEqual([2, 4, 1400]);
  } finally { clock.agent = false; }
});

test('an ordinary refusal ends the turn, and the next finishes due work before admitting waits', async () => {
  const { rt } = await import('./rt-link.js');
  const { timerWaits } = await import('./timer-waits.js');
  withAdmissionHost(() => {
    delete rt.timerWait; timerWaits();
    for (const cancel of [false, true]) {
      clock.agent = true; clock.now = 0; clock.timers.length = 0; wall = 0;
      const fired = [];
      every(10, () => { wall = 20; return commit(() => { throw new Refusal('test refusal'); }); }, true, 'refused');
      let waiting;
      every(10, () => {
        fired.push('ordinary');
        if (cancel) { clock.timers.splice(clock.timers.indexOf(waiting), 1); }
        return true;
      }, true, 'ordinary');
      every(10, () => { fired.push('waiting'); return true; }, true, 'waiting', 3);
      waiting = clock.timers.at(-1);
      every(11, () => { fired.push('later'); return true; }, true, 'later');
      clock.agent = false; wall = 10;
      rt.timerWait.check();
      // The refusal ends the turn: nothing after it fires in it, and `drive` schedules the rest.
      expect(fired).toEqual([]);
      // The next turn, at the clock the refused callback left (20), finishes ordinary due work before admitting the wait.
      rt.timerWait.check();
      expect(fired).toEqual(cancel ? ['ordinary', 'later'] : ['ordinary', 'later', 'waiting']);
    }
  });
});

test('idle keeps the frame horizon clear of both then and queue deadlines', async () => {
  const { rt } = await import('./rt-link.js');
  const { timerWaits } = await import('./timer-waits.js');
  withAdmissionHost(idle => {
    delete rt.timerWait; timerWaits();
    for (const field of ['due', 'next']) {
      clock.agent = true; clock.now = 0; clock.timers.length = 0; wall = 0;
      const fired = [];
      every(10, () => { fired.push('idle'); return true; }, true, 'idle', 4);
      const mutation = { due: Infinity, next: Infinity, [field]: 15 };
      Mutations.push(mutation);
      clock.agent = false; wall = 10;
      rt.timerWait.check(); idle();
      expect(fired).toEqual([]);
      rt.timerWait.check();
      mutation[field] = 10; idle();
      expect(fired).toEqual([]);
      mutation[field] = 10 + 1000 / 60;
      rt.timerWait.check(); idle();
      expect(fired).toEqual([]);
      mutation[field] = 27;
      rt.timerWait.check(); idle();
      expect(fired).toEqual(['idle']);
      Mutations.length = 0;
    }
  });
});

test('answer timers follow authored tasks at a tie and do not count as task firings', async () => {
  const { rt } = await import('./rt-link.js');
  const { timerWaits } = await import('./timer-waits.js');
  withAdmissionHost(idle => {
    delete rt.timerWait; timerWaits();
    for (const live of [false, true]) {
      clock.agent = true; clock.now = 0; clock.timers.length = 0; wall = 0;
      clock.timerFirings = Array(7).fill(0);
      const fired = [];
      clock.timers.push({ due: 10, once: true, data: true, action() { fired.push('answer'); return true; } });
      every(10, () => { fired.push('ordinary'); return true; }, true, 'ordinary');
      every(10, () => { fired.push('idle'); return true; }, true, 'idle', 4);
      clock.agent = !live; wall = 10;
      if (live) { rt.timerWait.check(); idle(); }
      else { advance(10, false); }
      expect(fired).toEqual(live ? ['ordinary', 'answer', 'idle'] : ['ordinary', 'idle', 'answer']);
      expect(clock.timerFirings).toEqual([1, 0, 0, 0, 1, 0, 0]);
    }
  });
});

test('drive schedules past-due waited timers after reschedule races and hidden wake completion', async () => {
  const { rt } = await import('./rt-link.js');
  const { drive } = await import('./rt.js');
  const { timerWaits } = await import('./timer-waits.js');
  const names = ['document', 'window', 'requestAnimationFrame', 'cancelAnimationFrame', 'requestIdleCallback', 'setTimeout', 'clearTimeout'];
  const originals = names.map(name => Object.getOwnPropertyDescriptor(globalThis, name));
  let serial = 0;
  const timeouts = new Map(), frames = new Map();
  Object.assign(globalThis, {
    document: { hidden: false, timeline: {}, documentElement: { append() {} },
      createElement() { return { style: {}, setAttribute() {} }; },
      addEventListener() {}, getAnimations() { return []; } },
    window: { onscrollend: null },
    requestAnimationFrame(fn) { frames.set(++serial, fn); return serial; }, cancelAnimationFrame(id) { frames.delete(id); },
    requestIdleCallback() { return ++serial; },
    setTimeout(fn, ms) { timeouts.set(++serial, { fn, ms }); return serial; }, clearTimeout(id) { timeouts.delete(id); },
  });
  const drainTimeout = () => {
    const [id, task] = [...timeouts.entries()][0];
    timeouts.delete(id);
    task.fn();
  };
  try {
    delete rt.timerWait; timerWaits();
    // Path 1: reschedule race when clock.now >= t.due before driving's timeout fires.
    const fired = [];
    every(100, () => { fired.push('scrollend'); return true; }, true, 'scrollend', 3);
    every(100, () => { fired.push('frame'); return true; }, true, 'frame', 1);
    expect(timeouts.size).toBe(1);
    wall = 120; clock.now = 120;
    drive();
    expect(timeouts.size).toBe(1);
    expect([...timeouts.values()][0].ms).toBe(0);
    drainTimeout();
    expect(fired).toEqual(['scrollend']);
    expect(frames.size).toBe(1);
    // Once frame is held, drive schedules its starvation cap (200 - 120 = 80ms), not a 0ms loop.
    expect([...timeouts.values()][0].ms).toBe(80);
    [...frames.values()][0]();
    frames.clear();
    expect(fired).toEqual(['scrollend', 'frame']);

    // Path 2: hidden wake stops timers past t.due, then resumes with drive().
    clock.now = 0; clock.timers.length = 0; wall = 0; timeouts.clear(); frames.clear();
    const afterWake = [];
    every(100, () => { afterWake.push('scrollend'); return true; }, true, 'scrollend', 3);
    clock.stopped = true;
    wall = 100;
    drainTimeout();
    expect(afterWake).toEqual([]);
    expect(timeouts.size).toBe(0);
    wall = 200;
    clock.stopped = false;
    drive();
    expect(timeouts.size).toBe(1);
    expect([...timeouts.values()][0].ms).toBe(0);
    drainTimeout();
    expect(afterWake).toEqual(['scrollend']);
  } finally {
    clock.stopped = false;
    clock.timers.length = 0;
    for (let i = 0; i < names.length; i++) {
      if (originals[i]) { Object.defineProperty(globalThis, names[i], originals[i]); }
      else { delete globalThis[names[i]]; }
    }
  }
});

test('advance returns the queued-send refusal line even when recommit logs a later line', async () => {
  const { sig, data, journal, say, effect, end } = await import('./rt.js');
  const { mut, M } = await import('./resources.js');
  const { queues } = await import('./schedule.js');
  const prevAnswer = data.answer;
  clock.agent = true;
  clock.now = 0;
  clock.timers.length = 0;
  Mutations.length = 0;
  const savedJournal = journal.splice(0, journal.length);
  let resolveFirst;
  try {
    data.answer = (source, args) => {
      if (source === 'sendOp') {
        if (args[0] === 1) return { promise: new Promise(r => { resolveFirst = r; }) };
        throw new Refusal('bad queued arg');
      }
      return { v: null };
    };
    const m = mut('save', sig(null), [], null, 1, false);
    queues([[]]);
    // Log a later journal line when the refused queued send's recommit turns pending off.
    const stop = effect(() => {
      if (!m.pend()) say('after recommit settled');
    });
    try {
      commit(() => {
        M(m, 'sendOp', [1]);
        M(m, 'sendOp', [2]);
      });
      // Resolve first send so the queued second send becomes due (`m.next = clock.now`).
      resolveFirst('ok');
      await Promise.resolve();
      await Promise.resolve();
      const result = advance(0, false);
      expect(typeof result).toBe('string');
      expect(result).toContain('save queued send refused: bad queued arg');
      expect(journal.at(-1)).toContain('after recommit settled');
    } finally {
      end(stop);
    }
  } finally {
    data.answer = prevAnswer;
    Mutations.length = 0;
    clock.timers.length = 0;
    clock.agent = false;
    journal.splice(0, journal.length, ...savedJournal);
  }
});

test('a change microtask queued before timerWaits installs still drains and schedules timers', async () => {
  const { drive, useTimerWait, timerWaits } = await import('./rt.js');
  const { rt } = await import('./rt-link.js');
  const prevWait = rt.timerWait;
  const names = ['document', 'window', 'requestAnimationFrame', 'cancelAnimationFrame', 'requestIdleCallback', 'setTimeout', 'clearTimeout'];
  const originals = names.map(name => Object.getOwnPropertyDescriptor(globalThis, name));
  const timeouts = new Map();
  let serial = 0, changeRan = 0;
  Object.assign(globalThis, {
    document: { hidden: false, timeline: {}, documentElement: { append() {}, prepend() {} },
      createElement() { return { style: {}, setAttribute() {} }; },
      addEventListener() {}, getAnimations() { return []; } },
    window: { onscrollend: null },
    requestAnimationFrame() { return ++serial; }, cancelAnimationFrame() {},
    requestIdleCallback() { return ++serial; },
    setTimeout(callback, delay) { timeouts.set(++serial, { callback, at: wall + delay }); return serial; },
    clearTimeout(id) { timeouts.delete(id); },
  });
  try {
    delete rt.timerWait;
    useTimerWait(null);
    clock.timers.push(
      { due: 0, ms: 0, once: true, change: true, ready: true, i: 0, action: () => { changeRan++; return true; } },
      { due: 1, ms: 1, once: true, change: false, ready: true, i: 1, action: () => { changeRan += 10; return true; } },
    );
    // Queue landChanges() before timerWaits() installs (as a child-owned change task does during mount).
    drive();
    timerWaits();
    await Promise.resolve();
    await Promise.resolve();
    expect(changeRan).toBe(1);
    const next = [...timeouts.values()].sort((a, b) => a.at - b.at)[0];
    expect(next?.at).toBe(1);
    wall = 1;
    next.callback();
    expect(changeRan).toBe(11);
  } finally {
    clock.timers.length = 0;
    if (prevWait) { rt.timerWait = prevWait; useTimerWait(prevWait); }
    else { delete rt.timerWait; useTimerWait(null); }
    for (let i = 0; i < names.length; i++) {
      if (originals[i]) Object.defineProperty(globalThis, names[i], originals[i]);
      else delete globalThis[names[i]];
    }
  }
});

test('batchTime holds clock.now steady across simultaneous observations and resumes afterward', async () => {
  const { batchTime, time } = await import('./clock.js');
  const { mount } = await import('./mount.js');
  const { createDocument } = await import('./dom.js');
  const prevDoc = globalThis.document;
  globalThis.document = createDocument();
  try {
    wall = 0;
    mount(() => {});
    wall = 100;
    time();
    const seen = [];
    batchTime(() => {
      seen.push(clock.now);
      wall = 105;
      time();
      seen.push(clock.now);
    });
    expect(seen).toEqual([100, 100]);
    wall = 110;
    time();
    expect(clock.now).toBe(110);
  } finally {
    globalThis.document = prevDoc;
  }
});

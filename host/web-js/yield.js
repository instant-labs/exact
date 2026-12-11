// Cooperative main-thread yielding and slice scheduling shared across runtime modules.
// Uses a single reusable MessageChannel port pair when scheduler.yield() is unavailable,
// avoiding per-slice channel allocation and timer clamping.

let channel = null, queue = null, scheduled = false;

function ensureChannel() {
  if (channel) return channel;
  channel = new MessageChannel();
  channel.port1.unref?.();
  channel.port2.unref?.();
  channel.port1.onmessage = () => {
    scheduled = false;
    const next = queue.shift();
    if (queue.length) {
      scheduled = true;
      channel.port2.postMessage(0);
    } else {
      channel.port1.unref?.();
    }
    next?.();
  };
  return channel;
}

function postChannel(fn) {
  const ch = ensureChannel();
  (queue ??= []).push(fn);
  if (!scheduled) {
    scheduled = true;
    ch.port1.ref?.();
    ch.port2.postMessage(0);
  }
}

const isNative = fn => {
  try {
    return /\[native code\]/.test(Function.prototype.toString.call(fn));
  } catch {
    return false;
  }
};

/** Yield to the browser main thread so pending input and paint can run. */
export function yieldToMain() {
  const s = globalThis.scheduler;
  if (typeof s?.yield === 'function') return s.yield();
  if (typeof MessageChannel === 'function') return new Promise(resolve => postChannel(resolve));
  if (typeof globalThis.setTimeout === 'function') return new Promise(resolve => globalThis.setTimeout(resolve, 0));
  return Promise.resolve();
}

/** Schedule a continuation slice. Preserves non-native test stubs on scheduler.postTask,
 * prefers scheduler.yield() when scheduler.postTask is native, else falls back to the
 * reusable MessageChannel and setTimeout(fn, 0). Always returns a truthy handle. */
export function scheduleSlice(fn) {
  const s = globalThis.scheduler;
  if (typeof s?.postTask === 'function') {
    if (typeof s.yield === 'function' && isNative(s.postTask)) return s.yield().then(fn);
    return s.postTask(fn, { priority: 'user-visible' }) ?? true;
  }
  if (typeof s?.yield === 'function') return s.yield().then(fn);
  if (typeof MessageChannel === 'function') {
    postChannel(fn);
    return true;
  }
  return globalThis.setTimeout(fn, 0);
}

/** Post a macrotask in a fresh task queue (not a high-priority continuation).
 * Used by `ahead()` so `mount()` always runs in a distinct task after pre-boot reads. */
export function postTask(fn) {
  const s = globalThis.scheduler;
  if (typeof s?.postTask === 'function') return s.postTask(fn, { priority: 'user-visible' }) ?? true;
  if (typeof MessageChannel === 'function') {
    postChannel(fn);
    return true;
  }
  return globalThis.setTimeout(fn, 0);
}

/** Whether discrete (or continuous, when requested) user input is waiting on the main thread. */
export function inputPending(continuous = false) {
  return !!globalThis.navigator?.scheduling?.isInputPending?.({ includeContinuous: !!continuous });
}

export const runAhead = (work, waits, agentMode, say) =>
  typeof document !== 'object' || agentMode()
    ? null
    : Promise.all(waits).then(() => new Promise(next => {
        for (const f of work) {
          try { f(); } catch (e) { say(`ahead of the first render: ${e?.message ?? e}`); }
        }
        postTask(next);
      }));

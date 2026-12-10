// Central web commit phase owner: enforces a single ordered read/write/measure/observe
// pipeline for commits and lazy adoption slices, skipping layout work when a commit
// wrote no DOM.

export const PHASE_IDLE = -1;
export const PHASE_PRE_READ = 0;
export const PHASE_WRITE = 1;
export const PHASE_POST_LAYOUT_WRITE = 2;
export const PHASE_POST_MEASURE = 3;
export const PHASE_FOCUS_AND_COMMANDS = 4;
export const PHASE_OBSERVE = 5;

let currentPhase = PHASE_IDLE;
let activeFrame = null;

const phaseHandlers = [new Set(), new Set(), new Set(), new Set(), new Set(), new Set()];
const inputToEffectObservers = new Set();

export function getPhase() {
  return currentPhase;
}

export function isDomDirty() {
  return activeFrame ? activeFrame.domDirty : false;
}

/** Register a persistent callback for a commit phase. Returns an unregister function. */
export function registerPhase(phase, fn) {
  const bucket = phaseHandlers[phase];
  if (!bucket || typeof fn !== 'function') return () => {};
  bucket.add(fn);
  return () => { bucket.delete(fn); };
}

/** Queue a DOM write to run in the active commit's post-layout write phase, or run immediately if outside. */
export function enqueuePostLayoutWrite(fn) {
  if (typeof fn !== 'function') return;
  if (activeFrame && currentPhase >= PHASE_PRE_READ && currentPhase <= PHASE_POST_LAYOUT_WRITE) {
    activeFrame.postLayoutWrites.push(fn);
    activeFrame.domDirty = true;
    return;
  }
  fn();
}

/** Queue a layout read/measure to run in the active commit's post-measure phase, or run immediately if outside. */
export function enqueuePostMeasure(fn) {
  if (typeof fn !== 'function') return;
  if (activeFrame && currentPhase >= PHASE_PRE_READ && currentPhase <= PHASE_POST_MEASURE) {
    activeFrame.postMeasures.push(fn);
    activeFrame.domDirty = true;
    return;
  }
  fn();
}

/** Subscribe to post-paint input-to-effect latency measurements. Returns an unregister function. */
export function onInputToEffect(fn) {
  if (typeof fn !== 'function') return () => {};
  inputToEffectObservers.add(fn);
  return () => { inputToEffectObservers.delete(fn); };
}

/** Measure input-to-effect latency after the commit paints and notify observers. */
export function recordInputToEffect(inputAt) {
  if (typeof inputAt !== 'number' || !Number.isFinite(inputAt) || globalThis.__exactRender) return;
  const finish = () => {
    const now = typeof performance !== 'undefined' ? performance.now() : Date.now();
    const duration = Math.max(0, now - inputAt);
    (globalThis.exact ??= {}).lastInputToEffect = duration;
    for (const observer of inputToEffectObservers) observer(duration, inputAt);
  };
  if (typeof requestAnimationFrame === 'function') {
    requestAnimationFrame(() => setTimeout(finish, 0));
  } else {
    queueMicrotask(finish);
  }
}

function drainQueue(queue, ctx) {
  for (let i = 0; i < queue.length; i++) queue[i](ctx);
  queue.length = 0;
}

/** Execute a single phase, running `fn` and any registered handlers for `phase`. */
export function runPhase(phase, fn, ctx) {
  const prevPhase = currentPhase;
  currentPhase = phase;
  try {
    const result = fn?.(ctx);
    const bucket = phaseHandlers[phase];
    if (bucket.size) for (const handler of bucket) handler(ctx);
    return result;
  } finally {
    currentPhase = prevPhase;
  }
}

/** Run the 6-phase commit pipeline. Skips `PHASE_POST_LAYOUT_WRITE` and `PHASE_POST_MEASURE`
 * when the commit wrote no DOM (`!ctx.domDirty` and no queued layout work). */
export function runCommitPhases({
  domDirty = false,
  inputAt = null,
  preRead,
  write,
  postLayoutWrite,
  postMeasure,
  afterSettle,
  focusAndCommands,
  observe,
}) {
  const frame = {
    domDirty: Boolean(domDirty),
    ranLayout: false,
    inputAt,
    postLayoutWrites: [],
    postMeasures: [],
  };
  const prevFrame = activeFrame;
  activeFrame = frame;
  try {
    runPhase(PHASE_PRE_READ, preRead, frame);
    const writeResult = runPhase(PHASE_WRITE, write, frame);
    if (writeResult === false) return false;
    const needsLayout = frame.domDirty || frame.postLayoutWrites.length > 0 || frame.postMeasures.length > 0;
    frame.ranLayout = needsLayout;
    if (needsLayout) {
      runPhase(PHASE_POST_LAYOUT_WRITE, ctx => {
        postLayoutWrite?.(ctx);
        drainQueue(ctx.postLayoutWrites, ctx);
      }, frame);
      runPhase(PHASE_POST_MEASURE, ctx => {
        postMeasure?.(ctx);
        drainQueue(ctx.postMeasures, ctx);
      }, frame);
    }
    if (afterSettle?.(frame) === false) return false;
    const cmdResult = runPhase(PHASE_FOCUS_AND_COMMANDS, focusAndCommands, frame);
    runPhase(PHASE_OBSERVE, ctx => {
      observe?.(ctx);
      if (ctx.inputAt != null) recordInputToEffect(ctx.inputAt);
    }, frame);
    return cmdResult;
  } finally {
    activeFrame = prevFrame;
  }
}

/** Run the phase pipeline for an incremental lazy-adoption slice. */
export function runSlice({
  domDirty = true,
  write,
  postLayoutWrite,
  postMeasure,
  observe,
}) {
  const frame = {
    domDirty: Boolean(domDirty),
    ranLayout: false,
    inputAt: null,
    postLayoutWrites: [],
    postMeasures: [],
  };
  const prevFrame = activeFrame;
  activeFrame = frame;
  try {
    if (write) runPhase(PHASE_WRITE, write, frame);
    const needsLayout = frame.domDirty || frame.postLayoutWrites.length > 0 || frame.postMeasures.length > 0;
    frame.ranLayout = needsLayout;
    if (needsLayout) {
      runPhase(PHASE_POST_LAYOUT_WRITE, ctx => {
        postLayoutWrite?.(ctx);
        drainQueue(ctx.postLayoutWrites, ctx);
      }, frame);
      runPhase(PHASE_POST_MEASURE, ctx => {
        postMeasure?.(ctx);
        drainQueue(ctx.postMeasures, ctx);
      }, frame);
    }
    runPhase(PHASE_OBSERVE, observe, frame);
  } finally {
    activeFrame = prevFrame;
  }
}

export const commitPhase = {
  PHASE_IDLE,
  PHASE_PRE_READ,
  PHASE_WRITE,
  PHASE_POST_LAYOUT_WRITE,
  PHASE_POST_MEASURE,
  PHASE_FOCUS_AND_COMMANDS,
  PHASE_OBSERVE,
  getPhase,
  isDomDirty,
  registerPhase,
  enqueuePostLayoutWrite,
  enqueuePostMeasure,
  onInputToEffect,
  recordInputToEffect,
  runPhase,
  runCommitPhases,
  runSlice,
};

globalThis.__exactCommitPhase = commitPhase;

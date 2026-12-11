// Opt-in runtime diagnostic tracing (--profile / EXACT_TRACE=1).
// Emits Chrome DevTools Extensibility API track entries and markers with a
// Safari-safe User Timing fallback, and buffers spans/marks on
// `globalThis.__exactTrace` for programmatic budget oracles.
// Default production builds leave this module unimported and define
// `globalThis.__exactProfile` as `false` so every hook eliminates to 0 bytes.

const TRACK_GROUP = 'Exact Runtime';
const DEFAULT_TRACK = 'Runtime';

const spans = [];
const marks = [];

function normalizeProperties(properties) {
  if (!properties) return undefined;
  if (Array.isArray(properties)) {
    return properties.map(([k, v]) => [String(k), String(v)]);
  }
  const entries = Object.entries(properties);
  return entries.length ? entries.map(([k, v]) => [String(k), String(v)]) : undefined;
}

function nowMs(perf) {
  return typeof perf?.now === 'function' ? perf.now() : Date.now();
}

function emitMeasure(perf, name, start, end, track, color, properties) {
  if (typeof perf?.measure !== 'function') return;
  const devtools = {
    dataType: 'track-entry',
    track,
    trackGroup: TRACK_GROUP,
    ...(color ? { color } : {}),
    ...(properties ? { properties } : {}),
  };
  try {
    perf.measure(name, { start, end, detail: { devtools } });
  } catch {
    // Safari and older User Timing implementations reject `detail` or structured options.
    try {
      perf.measure(name, { start, end });
    } catch {
      // Ignore environments without User Timing support.
    }
  }
}

function emitMark(perf, name, time, color, properties) {
  if (typeof perf?.mark !== 'function') return;
  const devtools = {
    dataType: 'marker',
    ...(color ? { color } : {}),
    ...(properties ? { properties } : {}),
  };
  try {
    perf.mark(name, { startTime: time, detail: { devtools } });
  } catch {
    try {
      perf.mark(name);
    } catch {
      // Ignore environments without User Timing support.
    }
  }
}

/**
 * Record a completed span `[start, end]` in milliseconds, emitting a DevTools
 * track entry (with Safari fallback) and appending to `globalThis.__exactTrace.spans`.
 */
export function recordSpan(name, start, end, opts = {}) {
  const perf = opts.performance ?? globalThis.performance;
  const track = opts.track ?? DEFAULT_TRACK;
  const color = opts.color ?? undefined;
  const properties = normalizeProperties(opts.properties);
  const safeStart = Number.isFinite(start) ? start : 0;
  const safeEnd = Number.isFinite(end) ? Math.max(safeStart, end) : safeStart;
  const entry = {
    name,
    start: safeStart,
    end: safeEnd,
    duration: safeEnd - safeStart,
    track,
    ...(color ? { color } : {}),
    ...(properties ? { properties } : {}),
  };
  spans.push(entry);
  emitMeasure(perf, name, safeStart, safeEnd, track, color, properties);
  return entry;
}

/**
 * Measure a synchronous callback or record explicit timestamps.
 * - `measureSpan(name, fn, opts)` times `fn()` and returns its result (recording even if `fn` throws).
 * - `measureSpan(name, start, end, opts)` records an explicit `[start, end]` span and returns it.
 */
export function measureSpan(name, fnOrStart, endOrOpts, maybeOpts) {
  if (typeof fnOrStart === 'function') {
    const opts = endOrOpts ?? {};
    const perf = opts.performance ?? globalThis.performance;
    const start = nowMs(perf);
    try {
      return fnOrStart();
    } finally {
      recordSpan(name, start, nowMs(perf), opts);
    }
  }
  return recordSpan(name, fnOrStart, endOrOpts, maybeOpts ?? {});
}

/**
 * Record a point-in-time marker, emitting a DevTools marker (with Safari fallback)
 * and appending to `globalThis.__exactTrace.marks`.
 */
export function markPoint(name, properties = undefined, color = undefined, opts = {}) {
  const perf = opts.performance ?? globalThis.performance;
  const time = Number.isFinite(opts.time) ? opts.time : nowMs(perf);
  const normalized = normalizeProperties(properties);
  const entry = {
    name,
    time,
    ...(color ? { color } : {}),
    ...(normalized ? { properties: normalized } : {}),
  };
  marks.push(entry);
  emitMark(perf, name, time, color, normalized);
  return entry;
}

/** Return buffered spans and marks as fresh arrays and clear the live buffers. */
export function flushTrace() {
  return {
    spans: spans.splice(0, spans.length),
    marks: marks.splice(0, marks.length),
  };
}

/**
 * Install `globalThis.__exactTrace` (programmatic oracle) and
 * `globalThis.__exactTraceHooks` (runtime bridge called behind `if (globalThis.__exactProfile)`).
 */
export function installTrace() {
  const trace = {
    spans,
    marks,
    flush: flushTrace,
  };
  const hooks = {
    span: recordSpan,
    measure: measureSpan,
    mark: markPoint,
  };
  globalThis.__exactTrace = trace;
  globalThis.__exactTraceHooks = hooks;
  return { trace, hooks };
}

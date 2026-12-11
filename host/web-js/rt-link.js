// The runtime's own clock, timers, commits and journal, for a chunk loaded lazily (motion's drags, a TypeScript
// stream) to use without importing rt.js: a chunk that imports the module that loads it is shared code a single-file
// bundle can't make (the paint harness's, fa737ea8ca), and dynamic-chunks.test.js guards it. rt.js fills it at load;
// ts-link.js, rust-link.js, image-link.js and symbols-link.js add what only their own modules read. A module reads a
// name where it uses it, not as it loads: a bundler may give it a chunk that runs before the one that fills the link
// (rt-link.test.js, which says why symbols.js may).
export const rt = {};
export const revealRefusals = [];
export function refuseReveal(list, why) {
  rt.journal.push(`scrollIntoView ${list} refused: ${why}`);
  const status = `refused: ${why}`;
  revealRefusals.push({ list, status });
  if (revealRefusals.length > 8) revealRefusals.shift();
  return status;
}
export let Probing = 0;
export function probe(f) {
  if (globalThis.__exactProduction) return f();
  Probing++;
  try {
    return f();
  } finally {
    Probing--;
  }
}
/** Development-only LLP 1142 D4 console alerts with speculative adoption staging. */
export function createAlerts(say, journal) {
  const STAGE_BOUND = 4096, stagedResources = new Set();
  let stage = null;
  const print = (line, err) => (err !== undefined ? console.error(`exact: ${line}`, err) : console.error(`exact: ${line}`));
  const emit = (line, err, seq = journal.start + journal.length - 1) => {
    if (stage) {
      if (stage.items.length < STAGE_BOUND) stage.items.push([line, err, seq]);
      else {
        stage.dropped++;
        if (stage.firstDropped == null || seq < stage.firstDropped) stage.firstDropped = seq;
        if (stage.lastDropped == null || seq > stage.lastDropped) stage.lastDropped = seq;
      }
      return;
    }
    print(line, err);
  };
  return {
    print,
    staging: () => !!stage,
    unstage(f) {
      const prev = stage;
      stage = null;
      try { return f(); } finally { stage = prev; }
    },
    alert(line, err) {
      say(line);
      emit(line, err);
    },
    resource(r, line, args) {
      say(line);
      if (stage) {
        r.pendingAlert = [line, args];
        stagedResources.add(r);
      } else {
        r.pendingAlert = null;
        stagedResources.delete(r);
        print(line);
      }
    },
    console: line => emit(line),
    stage() {
      const prev = stage;
      const frame = (stage = { items: [], dropped: 0, firstDropped: null, lastDropped: null });
      let active = true;
      return keep => {
        if (!active) return;
        active = false;
        stage = prev;
        if (keep) {
          for (const [line, err, seq] of frame.items) emit(line, err, seq);
          if (frame.dropped) {
            if (prev) {
              prev.dropped += frame.dropped;
              if (prev.firstDropped == null || frame.firstDropped < prev.firstDropped) prev.firstDropped = frame.firstDropped;
              if (prev.lastDropped == null || frame.lastDropped > prev.lastDropped) prev.lastDropped = frame.lastDropped;
            } else {
              const tail = frame.firstDropped >= journal.start ? '; see journal'
                : frame.lastDropped >= journal.start ? '; journal holds only the latest 4096 entries' : '';
              console.error(`exact: ${frame.dropped} more alert${frame.dropped === 1 ? '' : 's'} omitted during adoption${tail}`);
            }
          }
        }
        if (!prev && stagedResources.size) {
          for (const r of stagedResources) {
            const pending = r.pendingAlert;
            r.pendingAlert = null;
            if (pending && !r.gone && r.failed === pending[1]) print(pending[0]);
          }
          stagedResources.clear();
        }
      };
    },
  };
}

const reportWatches = new WeakMap();
export const Reporting = {
  now: null,
  watched: new Set(),
  own: new Set(),
  ownScroll: new Set(),
  trackingScroll: false,
  watch(e) {
    if (!e) return;
    const n = (reportWatches.get(e) ?? 0) + 1;
    reportWatches.set(e, n);
    if (n === 1) this.watched.add(e);
  },
  unwatch(e) {
    if (!e) return;
    const n = (reportWatches.get(e) ?? 0) - 1;
    if (n <= 0) { reportWatches.delete(e); this.watched.delete(e); }
    else reportWatches.set(e, n);
  },
};
export function markOwnScroll(e) {
  if (!Reporting.trackingScroll || !e) return;
  Reporting.ownScroll.add(e);
  if (Reporting.watched.has(e)) Reporting.own.add(e);
  if (e === globalThis.document?.scrollingElement) {
    Reporting.ownScroll.add(globalThis);
    Reporting.ownScroll.add(globalThis.document);
  }
}

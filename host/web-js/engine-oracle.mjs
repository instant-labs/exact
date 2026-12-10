#!/usr/bin/env bun
// Real-engine CDP oracle for docs/web-engine-contract.md, with planted-defect self-test
// (modeled on host/android/reference/oracle.mjs).
//
// Runs real Chromium via CDP (`scripts/agent-launch.mjs` `cdpBrowser` + `Tracing.start`/`Tracing.end`,
// `Performance.getMetrics`, `Runtime.evaluate`) plus an optional V8 `--trace-deopt`/`--trace-maps`
// probe on hot-path code, empirically verifying:
//   1. Zero forced synchronous layouts (`Layout`/`UpdateLayoutTree` during JS with stackTrace).
//   2. Bounded `UpdateLayoutTree`, `v8.compile`, and Long Animation Frame (LoAF) durations.
//   3. Zero `unload` listeners / BFCache blockers.
//   4. Zero object-shape mutations (`delete`) or unexpected V8 map deopts on hot-path state/rows.
//
// Usage: bun host/web-js/engine-oracle.mjs [--json]
// Exits 1 if the clean baseline fails or if any planted defect escapes detection.
import { spawnSync } from 'node:child_process';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { cdpBrowser } from '../../scripts/agent-launch.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';

const ROOT = resolve(import.meta.dir, '../..');

export const DEFAULT_THRESHOLDS = {
  maxForcedLayouts: 0,
  maxUpdateLayoutTreeMs: 100,
  maxV8CompileMs: 150,
  maxLoafMs: 100,
  maxUnloadBlockers: 0,
  maxShapeMutations: 0,
  maxV8MapDeopts: 0,
};

export const SELF_TEST_SCENARIOS = [
  { id: 'baseline', kind: 'self', expect: 'pass', defect: null, expectedCheck: null },
  { id: 'defect-forced-layout', kind: 'defect', expect: 'fail', defect: 'forced-layout', expectedCheck: 'forcedLayouts' },
  { id: 'defect-delete-shape', kind: 'defect', expect: 'fail', defect: 'delete-shape', expectedCheck: 'shapeMutations' },
  { id: 'defect-unload-bfcache', kind: 'defect', expect: 'fail', defect: 'unload-bfcache', expectedCheck: 'unloadBlockers' },
];

/** Analyze Chromium CDP trace events for forced synchronous layouts, UpdateLayoutTree, and v8.compile. */
export function analyzeTraceEvents(events) {
  const scriptSpans = [];
  let forcedLayouts = 0;
  let updateLayoutTreeCount = 0;
  let updateLayoutTreeTotalMs = 0;
  let updateLayoutTreeMaxMs = 0;
  let v8CompileCount = 0;
  let v8CompileTotalMs = 0;
  let v8CompileMaxMs = 0;

  for (const ev of events) {
    if (!ev || typeof ev.name !== 'string') continue;
    const durMs = typeof ev.dur === 'number' ? ev.dur / 1000 : 0;
    if (
      (ev.name === 'EvaluateScript' || ev.name === 'FunctionCall' || ev.name === 'v8.callFunction' || ev.name === 'v8.run') &&
      ev.ph === 'X' &&
      typeof ev.ts === 'number' &&
      typeof ev.dur === 'number'
    ) {
      scriptSpans.push({ pid: ev.pid, tid: ev.tid, start: ev.ts, end: ev.ts + ev.dur });
    }
    if (ev.name === 'UpdateLayoutTree') {
      updateLayoutTreeCount++;
      updateLayoutTreeTotalMs += durMs;
      if (durMs > updateLayoutTreeMaxMs) updateLayoutTreeMaxMs = durMs;
    }
    if (ev.name === 'v8.compile' || ev.name === 'v8.compileModule' || ev.name === 'V8.CompileScript') {
      v8CompileCount++;
      v8CompileTotalMs += durMs;
      if (durMs > v8CompileMaxMs) v8CompileMaxMs = durMs;
    }
  }

  for (const ev of events) {
    if (!ev || (ev.name !== 'Layout' && ev.name !== 'UpdateLayoutTree')) continue;
    const stack = ev.args?.beginData?.stackTrace ?? ev.args?.data?.stackTrace;
    const hasStack = Array.isArray(stack) && stack.length > 0;
    const nestedInScript =
      ev.name === 'Layout' &&
      typeof ev.ts === 'number' &&
      scriptSpans.some(s => s.pid === ev.pid && s.tid === ev.tid && ev.ts >= s.start && ev.ts <= s.end);
    if (hasStack || nestedInScript) {
      forcedLayouts++;
    }
  }

  return {
    totalEvents: events.length,
    forcedLayouts,
    updateLayoutTreeCount,
    updateLayoutTreeTotalMs: Number(updateLayoutTreeTotalMs.toFixed(3)),
    updateLayoutTreeMaxMs: Number(updateLayoutTreeMaxMs.toFixed(3)),
    v8CompileCount,
    v8CompileTotalMs: Number(v8CompileTotalMs.toFixed(3)),
    v8CompileMaxMs: Number(v8CompileMaxMs.toFixed(3)),
  };
}

/**
 * Optional V8 `--trace-deopt` / `--trace-maps` subprocess probe on hot-path state/row update code.
 * Uses `node` when installed; gracefully reports `available: false` when absent.
 */
export function runV8HotPathProbe({ defect = null } = {}) {
  const probeScript = `
    function makeRow(id, label, count) {
      return { id, label, count };
    }
    function updateRow(row, delta) {
      row.count = row.count + delta;
      return row.count + row.label.length;
    }
    const rows = Array.from({ length: 64 }, (_, i) => makeRow(i, 'row-' + i, i));
    let sum = 0;
    for (let iter = 0; iter < 5000; iter++) {
      const r = rows[iter & 63];
      ${defect === 'delete-shape' ? "if (iter === 2500) { delete r.label; r.label = 'mutated'; r.extra = iter; }" : ''}
      sum += updateRow(r, 1);
    }
    if (!Number.isFinite(sum)) process.exit(2);
  `;
  const r = spawnSync('node', ['--trace-deopt', '-e', probeScript], {
    encoding: 'utf8',
    timeout: 15_000,
  });
  if (r.error && r.error.code === 'ENOENT') {
    return { available: false, mapDeopts: 0, dictionaryTransitions: 0 };
  }
  const combined = `${r.stdout ?? ''}\n${r.stderr ?? ''}`;
  const mapDeopts = (combined.match(/deoptimizing \(DEOPT eager\):[\s\S]{0,160}(?:wrong map|Insufficient type feedback|not a Smi|dictionary)/gi) ?? []).length;
  const dictionaryTransitions = (combined.match(/wrong map|dictionary|SlowProperties/gi) ?? []).length;
  return { available: true, exitCode: r.status, mapDeopts, dictionaryTransitions };
}

/** Evaluate measured engine metrics against `thresholds`, returning failed check names. */
export function evaluateEngineMetrics(metrics, thresholds = DEFAULT_THRESHOLDS) {
  const failedChecks = [];
  if (metrics.forcedLayouts > thresholds.maxForcedLayouts) failedChecks.push('forcedLayouts');
  if (metrics.updateLayoutTreeMaxMs > thresholds.maxUpdateLayoutTreeMs) failedChecks.push('updateLayoutTreeMaxMs');
  if (metrics.v8CompileMaxMs > thresholds.maxV8CompileMs) failedChecks.push('v8CompileMaxMs');
  if (metrics.maxLoafMs > thresholds.maxLoafMs) failedChecks.push('maxLoafMs');
  if (metrics.unloadBlockers > thresholds.maxUnloadBlockers) failedChecks.push('unloadBlockers');
  if (metrics.shapeMutations > thresholds.maxShapeMutations) failedChecks.push('shapeMutations');
  if (metrics.v8Probe?.available && metrics.v8Probe.mapDeopts > thresholds.maxV8MapDeopts) {
    failedChecks.push('v8MapDeopts');
  }
  return { passed: failedChecks.length === 0, failedChecks };
}

function fixtureHtml() {
  return `<!doctype html>
<html>
<head>
  <meta charset="utf-8">
  <title>Exact Engine Oracle Fixture</title>
  <style>
    body { margin: 0; font: 14px/1.4 sans-serif; }
    .row { display: block; height: 24px; width: 200px; box-sizing: border-box; }
  </style>
</head>
<body>
  <div id="exact-root"></div>
  <script type="module">
    import * as rt from '/host/web-js/rt.js';
    import { PHASE_PRE_READ, registerPhase } from '/host/web-js/commit-phase.js';

    const root = document.getElementById('exact-root');
    const count = rt.sig(0);
    const rowsData = Array.from({ length: 40 }, (_, i) => ({ id: i, label: 'item-' + i, value: i }));
    const initialShapes = rowsData.map(r => Object.keys(r).join(','));
    const items = rt.sig(rowsData);

    const rowEls = [];
    rt.mount(p => {
      const box = rt.h(p, 'div', 0, { 'data-testid': 'container' });
      const label = rt.h(box, 'div', 0, { 'data-testid': 'counter' });
      rt.P(label, 'text', () => 'count=' + count());
      for (let i = 0; i < rowsData.length; i++) {
        const el = rt.h(box, 'div', 0, { class: 'row', 'data-row': String(i) });
        rt.P(el, 'text', () => {
          count();
          return (rowsData[i].label ?? 'deleted') + ':' + rowsData[i].value;
        });
        rowEls.push(el);
      }
    });

    const loafDurations = [];
    try {
      if (typeof PerformanceObserver === 'function' && PerformanceObserver.supportedEntryTypes?.includes('long-animation-frame')) {
        new PerformanceObserver(list => {
          for (const entry of list.getEntries()) loafDurations.push(entry.duration);
        }).observe({ type: 'long-animation-frame', buffered: true });
      }
    } catch {}

    function countShapeMutations() {
      let mutations = 0;
      for (let i = 0; i < rowsData.length; i++) {
        if (Object.keys(rowsData[i]).join(',') !== initialShapes[i]) mutations++;
      }
      return mutations;
    }

    window.__oracleRun = async function runWorkload(defect) {
      if (defect === 'unload-bfcache') {
        window.addEventListener('unload', () => {});
      }

      let measuredHeights = 0;
      // Wait for an initial clean frame so initial mount layout is settled before measuring commits.
      await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
      const t0 = performance.now();

      for (let step = 0; step < 8; step++) {
        let stopPreRead = null;
        if (defect !== 'forced-layout') {
          // Clean path: read layout strictly in PHASE_PRE_READ before DOM writes (zero forced reflow).
          stopPreRead = registerPhase(PHASE_PRE_READ, () => {
            for (let i = 0; i < rowEls.length; i++) measuredHeights += rowEls[i].clientHeight;
          });
        }
        try {
          rt.commit(() => {
            for (let i = 0; i < rowEls.length; i++) {
              rowsData[i].value = rowsData[i].value + 1;
              if (defect === 'delete-shape' && step === 2 && i === 0) {
                delete rowsData[i].label;
                rowsData[i].mutated = true;
              }
              if (defect === 'forced-layout') {
                // Planted defect: interleave layout read between DOM writes!
                rowEls[i].style.width = (200 + ((step + i) % 50)) + 'px';
                measuredHeights += rowEls[i].offsetHeight;
              }
            }
            // State write only: DOM text updates execute cleanly inside PHASE_WRITE after PHASE_PRE_READ.
            rt.W(count, count() + 1);
          });
        } finally {
          stopPreRead?.();
        }
        if (defect !== 'forced-layout') {
          // Let the browser run its natural frame layout between commits.
          await new Promise(r => requestAnimationFrame(r));
        }
      }

      await new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r)));
      const workloadMs = performance.now() - t0;
      return {
        measuredHeights,
        workloadMs: Number(workloadMs.toFixed(3)),
        maxLoafMs: loafDurations.length ? Number(Math.max(...loafDurations).toFixed(3)) : 0,
        unloadBlockers: (window.__exactOracleUnloadCount ?? 0) + (typeof window.onunload === 'function' ? 1 : 0),
        shapeMutations: countShapeMutations(),
      };
    };
    window.__oracleReady = true;
  </script>
</body>
</html>`;
}

function startFixtureServer() {
  return Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/favicon.ico') return new Response(null, { status: 204 });
      if (path === '/') return new Response(fixtureHtml(), { headers: { 'content-type': 'text/html; charset=utf-8' } });
      if (path.endsWith('/names.js')) {
        return new Response('export default [[], [], []]; export const types = [[], [], []]; export const sourceTypes = {};', {
          headers: { 'content-type': 'text/javascript' },
        });
      }
      const local = path.startsWith('/host/') ? resolve(ROOT, '.' + path) : resolve(ROOT, 'host', path.slice(1));
      const file = existsSync(local) ? local : resolve(ROOT, 'host/web-js', path.split('/').pop());
      const actual = existsSync(file) ? file : resolve(ROOT, 'host/web', path.split('/').pop());
      return new Response(hostFixtureFile(actual), {
        headers: { 'content-type': path.endsWith('.css') ? 'text/css' : 'text/javascript' },
      });
    },
  });
}

async function runScenarioInChromium({ cdp, browser, url, defect, thresholds }) {
  const { targetId, sessionId } = await browser.page('about:blank');
  const send = (method, params = {}) => cdp.send(method, params, sessionId);
  try {
    await send('Page.enable');
    await send('Runtime.enable');
    await send('Performance.enable');
    // Instrument unload registrations before any page script executes.
    await send('Page.addScriptToEvaluateOnNewDocument', {
      source: `(() => {
        window.__exactOracleUnloadCount = 0;
        const origAdd = EventTarget.prototype.addEventListener;
        EventTarget.prototype.addEventListener = function(type, listener, opts) {
          if (type === 'unload') window.__exactOracleUnloadCount++;
          return origAdd.call(this, type, listener, opts);
        };
      })();`,
    });

    const loaded = new Promise(ok => {
      const listener = msg => {
        if (msg.sessionId === sessionId && msg.method === 'Page.loadEventFired') {
          cdp.listeners.splice(cdp.listeners.indexOf(listener), 1);
          ok();
        }
      };
      cdp.listeners.push(listener);
    });
    await send('Page.navigate', { url });
    await loaded;

    // Wait for ES module fixture setup.
    for (let i = 0; i < 100; i++) {
      const { result } = await send('Runtime.evaluate', { expression: 'Boolean(window.__oracleReady)', returnByValue: true });
      if (result?.value) break;
      await new Promise(r => setTimeout(r, 20));
    }

    // Collect browser-level CDP trace events around the interactive workload.
    const traceEvents = [];
    let traceDone;
    const tracingComplete = new Promise(ok => { traceDone = ok; });
    const traceListener = msg => {
      if (msg.method === 'Tracing.dataCollected' && Array.isArray(msg.params?.value)) {
        traceEvents.push(...msg.params.value);
      } else if (msg.method === 'Tracing.tracingComplete') {
        traceDone();
      }
    };
    cdp.listeners.push(traceListener);
    try {
      await cdp.send('Tracing.start', {
        categories: 'devtools.timeline,disabled-by-default-devtools.timeline,v8,v8.execute',
        transferMode: 'ReportEvents',
      });
      const beforePerf = await send('Performance.getMetrics');
      const { result, exceptionDetails } = await send('Runtime.evaluate', {
        expression: `window.__oracleRun(${JSON.stringify(defect)})`,
        awaitPromise: true,
        returnByValue: true,
      });
      if (exceptionDetails) {
        throw new Error(`workload threw: ${exceptionDetails.exception?.description ?? exceptionDetails.text ?? JSON.stringify(exceptionDetails)}`);
      }
      const afterPerf = await send('Performance.getMetrics');
      await cdp.send('Tracing.end');
      await tracingComplete;

      const metricDelta = name => {
        const a = afterPerf.metrics.find(m => m.name === name)?.value ?? 0;
        const b = beforePerf.metrics.find(m => m.name === name)?.value ?? 0;
        return Number((a - b).toFixed(4));
      };
      const traceSummary = analyzeTraceEvents(traceEvents);
      const v8Probe = runV8HotPathProbe({ defect });
      const metrics = {
        ...traceSummary,
        ...result.value,
        cdpLayoutCountDelta: metricDelta('LayoutCount'),
        cdpRecalcStyleCountDelta: metricDelta('RecalcStyleCount'),
        cdpLayoutDurationMs: Number((metricDelta('LayoutDuration') * 1000).toFixed(3)),
        cdpScriptDurationMs: Number((metricDelta('ScriptDuration') * 1000).toFixed(3)),
        v8Probe,
      };
      const evaluation = evaluateEngineMetrics(metrics, thresholds);
      return { metrics, ...evaluation };
    } finally {
      const idx = cdp.listeners.indexOf(traceListener);
      if (idx >= 0) cdp.listeners.splice(idx, 1);
    }
  } finally {
    await cdp.send('Target.closeTarget', { targetId }).catch(() => {});
  }
}

/**
 * Run the clean baseline and all planted-defect scenarios in real Chromium via CDP.
 * Returns `{ passed, detection, missed, thresholds }`.
 */
export async function runEngineOracleSelfTest({
  scenarios = SELF_TEST_SCENARIOS,
  thresholds = DEFAULT_THRESHOLDS,
} = {}) {
  const server = startFixtureServer();
  let browser;
  try {
    browser = await cdpBrowser();
    const detection = [];
    for (const sc of scenarios) {
      const run = await runScenarioInChromium({
        cdp: browser.cdp,
        browser,
        url: server.url.href,
        defect: sc.defect,
        thresholds,
      });
      const caught = !run.passed;
      const matchedCheck = sc.expectedCheck ? run.failedChecks.includes(sc.expectedCheck) : true;
      const ok = sc.expect === 'pass' ? !caught : (caught && matchedCheck);
      detection.push({
        id: sc.id,
        kind: sc.kind,
        expect: sc.expect,
        expectedCheck: sc.expectedCheck,
        caught,
        ok,
        failedChecks: run.failedChecks,
        metrics: run.metrics,
      });
    }
    const missed = detection.filter(d => !d.ok);
    return { passed: missed.length === 0, detection, missed, thresholds };
  } finally {
    await browser?.close();
    server.stop(true);
  }
}

if (import.meta.main) {
  const args = process.argv.slice(2);
  if (args.includes('--help')) {
    console.log('Usage: bun host/web-js/engine-oracle.mjs [--json]\nRuns the real-Chromium CDP engine oracle and planted-defect self-test. Exits 1 if the baseline fails or any planted defect escapes.');
  } else {
    const report = await runEngineOracleSelfTest();
    if (args.includes('--json')) {
      console.log(JSON.stringify(report, null, 2));
    } else {
      console.log(`engine-oracle detection: ${report.detection.length - report.missed.length} of ${report.detection.length} as expected`);
      for (const d of report.detection) {
        const status = d.ok ? 'OK' : 'UNEXPECTED';
        console.log(`  [${status}] ${d.id} (expect=${d.expect}, caught=${d.caught}, failedChecks=${d.failedChecks.join(',') || 'none'}, forcedLayouts=${d.metrics.forcedLayouts}, shapeMutations=${d.metrics.shapeMutations}, unloadBlockers=${d.metrics.unloadBlockers}, layoutTreeMaxMs=${d.metrics.updateLayoutTreeMaxMs})`);
      }
    }
    process.exit(report.passed ? 0 : 1);
  }
}

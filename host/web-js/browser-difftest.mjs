// Real-browser bridge for Contract `property` (`always`, `never refuses`, `expect`)
// assertions: runs the same assertions against BOTH served-and-adopted pages
// (`page-checkpoint.js` + lazy adoption with `flushOverlapping`) and fresh renders
// in real Chromium (and WebKit when installed) via `scripts/agent-launch.mjs`.
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';

const ROOT = resolve(import.meta.dir, '../..');

function parseLiteral(raw) {
  const text = raw.trim();
  if (text === 'true') return { kind: 'bool', value: true };
  if (text === 'false') return { kind: 'bool', value: false };
  if (text === 'none' || text === 'null') return { kind: 'none', value: null };
  if (text === 'some') return { kind: 'some', value: null };
  if (text === '[]') return { kind: 'emptyList', value: [] };
  if (/^"([^"\\]|\\.)*"$/.test(text)) return { kind: 'string', value: JSON.parse(text) };
  if (/^-?\d+(?:\.\d+)?$/.test(text)) return { kind: 'number', value: Number(text) };
  return { kind: 'json', value: JSON.parse(text) };
}

function parseConditionLine(line) {
  const trimmed = line.trim();
  let m;
  if ((m = /^only\s+writes\s+(.+)$/.exec(trimmed))) {
    const names = m[1].split(',').map(s => s.trim()).filter(Boolean);
    return { form: 'onlyWrites', names, raw: trimmed };
  }
  if ((m = /^([A-Za-z_][\w.]*)\s+is\s+whole$/.exec(trimmed))) {
    return { form: 'hold', name: m[1], test: { op: 'whole' }, raw: trimmed };
  }
  if ((m = /^([A-Za-z_][\w.]*)\s+stays\s+(.+)$/.exec(trimmed))) {
    return { form: 'hold', name: m[1], test: { op: 'stays', literal: parseLiteral(m[2]) }, raw: trimmed };
  }
  if ((m = /^([A-Za-z_][\w.]*)\s+in\s+\[(.+)\]$/.exec(trimmed))) {
    const items = m[2].split(',').map(parseLiteral);
    return { form: 'hold', name: m[1], test: { op: 'in', items }, raw: trimmed };
  }
  if ((m = /^([A-Za-z_][\w.]*)\s*==\s*!old\(\1\)$/.exec(trimmed))) {
    return { form: 'hold', name: m[1], test: { op: 'notOld' }, raw: trimmed };
  }
  if ((m = /^([A-Za-z_][\w.]*)\s*==\s*old\(\1\)\s*([+-])\s*(\d+(?:\.\d+)?)$/.exec(trimmed))) {
    const delta = Number(m[3]) * (m[2] === '-' ? -1 : 1);
    return { form: 'hold', name: m[1], test: { op: 'addOld', delta }, raw: trimmed };
  }
  if ((m = /^([A-Za-z_][\w.]*)\s*==\s*old\(\1\)$/.exec(trimmed))) {
    return { form: 'hold', name: m[1], test: { op: 'old' }, raw: trimmed };
  }
  if ((m = /^([A-Za-z_][\w.]*)\s*(==|!=|>=|<=|>|<)\s*(.+)$/.exec(trimmed))) {
    return { form: 'hold', name: m[1], test: { op: m[2], literal: parseLiteral(m[3]) }, raw: trimmed };
  }
  throw new Error(`unsupported Contract property line: ${trimmed}`);
}

/**
 * Parse Contract `always "<title>"`, `never refuses <actions>`, and `expect <path> == <json>`
 * declarations from a `.contract` source string or standalone property block.
 */
export function parseContractProperties(source) {
  const properties = [];
  const lines = source.split('\n');
  let i = 0;
  while (i < lines.length) {
    const raw = lines[i];
    const trimmed = raw.trim();
    if (!trimmed || trimmed.startsWith('//') || trimmed.startsWith('#')) { i++; continue; }
    let m;
    if ((m = /^always\s+"([^"]+)"\s*$/.exec(trimmed))) {
      const indent = raw.match(/^\s*/)[0].length;
      const body = [];
      i++;
      while (i < lines.length) {
        const sub = lines[i];
        const st = sub.trim();
        if (!st || st.startsWith('//') || st.startsWith('#')) { i++; continue; }
        const subIndent = sub.match(/^\s*/)[0].length;
        if (subIndent <= indent) break;
        body.push(parseConditionLine(st));
        i++;
      }
      properties.push({ kind: 'always', title: m[1], lines: body });
      continue;
    }
    if ((m = /^never\s+refuses\s+(.+)$/.exec(trimmed))) {
      const actions = m[1].split(',').map(s => s.trim()).filter(Boolean);
      properties.push({ kind: 'neverRefuses', title: `never refuses ${actions.join(', ')}`, actions, lines: [] });
      i++;
      continue;
    }
    if ((m = /^expect\s+([A-Za-z_][\w.-]*)\s*(==|!=|>=|<=|>|<)\s*(.+)$/.exec(trimmed))) {
      properties.push({
        kind: 'expect',
        title: trimmed,
        path: m[1],
        op: m[2],
        literal: parseLiteral(m[3]),
        lines: [],
      });
      i++;
      continue;
    }
    i++;
  }
  return properties;
}

function readPath(snapshot, name) {
  if (name.startsWith('slots.')) return readNested(snapshot.slots, name.slice(6));
  if (name.startsWith('derives.')) return readNested(snapshot.derives, name.slice(8));
  if (name.startsWith('dom.')) return readNested(snapshot.dom, name.slice(4));
  if (snapshot.slots && Object.hasOwn(snapshot.slots, name)) return snapshot.slots[name];
  if (snapshot.derives && Object.hasOwn(snapshot.derives, name)) return snapshot.derives[name];
  if (snapshot.dom && Object.hasOwn(snapshot.dom, name)) return snapshot.dom[name];
  return undefined;
}

function readNested(obj, path) {
  let cur = obj;
  for (const seg of path.split('.')) {
    if (cur == null || typeof cur !== 'object' || !(seg in cur)) return undefined;
    cur = cur[seg];
  }
  return cur;
}

function literalMatches(actual, lit) {
  if (lit.kind === 'none') return actual === null || actual === undefined;
  if (lit.kind === 'some') return actual !== null && actual !== undefined;
  if (lit.kind === 'emptyList') return Array.isArray(actual) && actual.length === 0;
  return JSON.stringify(actual) === JSON.stringify(lit.value);
}

function compareOp(actual, op, lit) {
  if (op === '==') return literalMatches(actual, lit);
  if (op === '!=') return !literalMatches(actual, lit);
  if (typeof actual !== 'number' || typeof lit.value !== 'number') return false;
  if (op === '>=') return actual >= lit.value;
  if (op === '<=') return actual <= lit.value;
  if (op === '>') return actual > lit.value;
  if (op === '<') return actual < lit.value;
  return false;
}

function holdsLine(line, prev, cur) {
  if (line.form === 'onlyWrites') {
    if (!prev) return true;
    const keys = new Set([...Object.keys(prev.slots ?? {}), ...Object.keys(cur.slots ?? {})]);
    for (const k of keys) {
      if (JSON.stringify(prev.slots?.[k]) !== JSON.stringify(cur.slots?.[k]) && !line.names.includes(k)) {
        return false;
      }
    }
    return true;
  }
  const actual = readPath(cur, line.name);
  if (actual === undefined && line.test.op !== '==' && line.test.op !== '!=') return false;
  const before = prev ? readPath(prev, line.name) : undefined;
  switch (line.test.op) {
    case 'whole':
      return typeof actual === 'number' && Number.isFinite(actual) && Math.floor(actual) === actual;
    case 'stays':
      return !prev || !literalMatches(before, line.test.literal) || literalMatches(actual, line.test.literal);
    case 'in':
      return line.test.items.some(lit => literalMatches(actual, lit));
    case 'old':
      return !prev || JSON.stringify(actual) === JSON.stringify(before);
    case 'notOld':
      return !prev || (typeof before === 'boolean' && actual === !before);
    case 'addOld':
      return !prev || (typeof before === 'number' && actual === before + line.test.delta);
    default:
      return compareOp(actual, line.test.op, line.test.literal);
  }
}

/**
 * Evaluate parsed Contract properties across a history of settled snapshots
 * (`{ label, slots, derives, dom, ran, outcome }`), matching `semantics/difftest/src/property.rs`.
 */
export function evaluateProperties(properties, history) {
  let checked = 0;
  const failures = [];
  for (const prop of properties) {
    if (prop.kind === 'neverRefuses') {
      for (let si = 0; si < history.length; si++) {
        const step = history[si];
        for (const run of step.ran ?? []) {
          if (!prop.actions.includes(run.name)) continue;
          checked++;
          if (run.outcome === 'refused') {
            failures.push({
              property: prop.title,
              line: `never refuses ${run.name}`,
              step: step.label,
              stepIndex: si,
              observed: `${run.kind ?? 'action'} ${run.name} refused`,
            });
          }
        }
      }
      continue;
    }
    if (prop.kind === 'expect') {
      const last = history[history.length - 1];
      if (!last) continue;
      checked++;
      const actual = readPath(last, prop.path);
      if (!compareOp(actual, prop.op, prop.literal)) {
        failures.push({
          property: prop.title,
          line: prop.title,
          step: last.label,
          stepIndex: history.length - 1,
          observed: `${prop.path} = ${JSON.stringify(actual)}`,
        });
      }
      continue;
    }
    if (prop.kind === 'always') {
      for (let si = 0; si < history.length; si++) {
        const prev = si > 0 ? history[si - 1] : null;
        const cur = history[si];
        for (const line of prop.lines) {
          checked++;
          if (!holdsLine(line, prev, cur)) {
            failures.push({
              property: prop.title,
              line: line.raw,
              step: cur.label,
              stepIndex: si,
              observed: `${line.name ?? 'slots'} = ${JSON.stringify(line.name ? readPath(cur, line.name) : cur.slots)}`,
            });
          }
        }
      }
    }
  }
  return { passed: failures.length === 0, checked, failures };
}

/** Compare adopted and fresh step histories for state + DOM snapshot parity. */
export function diffHistories(adoptedHistory, freshHistory) {
  const diffs = [];
  const len = Math.max(adoptedHistory.length, freshHistory.length);
  for (let i = 0; i < len; i++) {
    const a = adoptedHistory[i], f = freshHistory[i];
    if (!a || !f) { diffs.push(`step ${i}: missing history entry`); continue; }
    if (JSON.stringify(a.slots) !== JSON.stringify(f.slots)) {
      diffs.push(`step ${a.label}: slots differ (adopted=${JSON.stringify(a.slots)}, fresh=${JSON.stringify(f.slots)})`);
    }
    if (JSON.stringify(a.derives) !== JSON.stringify(f.derives)) {
      diffs.push(`step ${a.label}: derives differ (adopted=${JSON.stringify(a.derives)}, fresh=${JSON.stringify(f.derives)})`);
    }
    if (JSON.stringify(a.dom) !== JSON.stringify(f.dom)) {
      diffs.push(`step ${a.label}: dom differs (adopted=${JSON.stringify(a.dom)}, fresh=${JSON.stringify(f.dom)})`);
    }
  }
  return diffs;
}

/** Shared hook for `adoption-oracle.test.mjs` and `conform.mjs` `--check-properties`. */
export function checkAdoptionProperties({ properties, adoptedHistory, freshHistory }) {
  const adoptedReport = evaluateProperties(properties, adoptedHistory);
  const freshReport = evaluateProperties(properties, freshHistory);
  const parityDiffs = diffHistories(adoptedHistory, freshHistory);
  return {
    passed: adoptedReport.passed && freshReport.passed && parityDiffs.length === 0,
    adoptedReport,
    freshReport,
    parityDiffs,
  };
}

function realmDocument(mode) {
  const cp = mode === 'adopt' ? "import '/host/web-js/page-checkpoint.js';\n" : '';
  return `<!doctype html><html><head><title>Difftest</title></head><body><div id="exact-root"><!--root--></div><script type="module">
${cp}import * as rt from '/host/web-js/rt.js';
window.__difftest = { rt };
</script></body></html>`;
}

// Executed inside the browser host page: runs both served-and-adopted and fresh realms.
function installBrowserDifftestRunner({ docs }) {
  function openRealm(mode, rootHtml = '') {
    return new Promise((ok, fail) => {
      const iframe = document.createElement('iframe');
      iframe.style.cssText = 'width:400px;height:300px;border:0;position:fixed;left:0;top:0';
      iframe.addEventListener('load', () => {
        const win = iframe.contentWindow;
        if (!win?.__difftest?.rt) return fail(new Error(`realm ${mode} failed to load rt.js`));
        ok({ iframe, win, doc: win.document, rt: win.__difftest.rt });
      }, { once: true });
      iframe.addEventListener('error', () => fail(new Error(`realm ${mode} iframe error`)), { once: true });
      iframe.srcdoc = docs[mode].replace('<!--root-->', () => rootHtml);
      document.body.appendChild(iframe);
    });
  }

  function snapshotDom(root) {
    const textOf = sel => root.querySelector(sel)?.textContent ?? null;
    const rows = Array.from(root.querySelectorAll('[data-testid^="row-"]'), el => el.textContent);
    return {
      countText: textOf('[data-testid="count"]'),
      bannerText: textOf('[data-testid="banner"]'),
      rowCount: rows.length,
      rows,
      html: root.innerHTML.replace(/<!--[\s\S]*?-->/g, ''),
    };
  }

  function buildApp(rt, parent, initial, { defer }) {
    const count = rt.sig(initial.count);
    const active = rt.sig(initial.active);
    const items = rt.sig([...initial.items]);
    count.bit = 0;
    active.bit = 1;
    items.bit = 2;
    const doubled = rt.memo(() => count() * 2);

    const inc = () => rt.commit(() => rt.W(count, count() + 1));
    const toggle = () => rt.commit(() => rt.W(active, !active()));
    const pushItem = label => rt.commit(() => rt.W(items, [...items(), label]));
    const clearItems = () => rt.commit(() => rt.W(items, []));

    const wrap = rt.h(parent, 'div', 0, { 'data-testid': 'app' });
    const countEl = rt.h(wrap, 'span', 0, { 'data-testid': 'count' });
    rt.P(countEl, 'text', () => String(count()));

    const btnInc = rt.h(wrap, 'button', 0, { 'data-testid': 'inc', 'data-exact-on': 'press' }, 'inc');
    rt.on(btnInc, 'press', inc, rt.onPress);
    const btnToggle = rt.h(wrap, 'button', 0, { 'data-testid': 'toggle', 'data-exact-on': 'press' }, 'toggle');
    rt.on(btnToggle, 'press', toggle, rt.onPress);

    // Region guarded by `active` (bit 1) so updating `count` (bit 0) stays disjoint when lazy.
    rt.when(
      wrap,
      active,
      p => {
        const banner = rt.h(p, 'div', 0, { 'data-testid': 'banner' });
        rt.P(banner, 'text', () => `active:${active() ? 'on' : 'off'}`);
      },
      p => {
        const banner = rt.h(p, 'div', 0, { 'data-testid': 'banner' });
        rt.P(banner, 'text', () => 'inactive');
      },
      0,
      null,
      rt.bitMask(1),
    );

    const listWrap = rt.h(wrap, 'div', 0, { 'data-testid': 'list' });
    rt.each(
      listWrap,
      items,
      (x, idx) => `${idx}:${x}`,
      (p, item, idx) => {
        const row = rt.h(p, 'div', 0, { 'data-testid': `row-${idx()}` });
        rt.P(row, 'text', () => `${idx()}:${item()}`);
      },
      true,
    );

    return {
      slots: () => ({ count: count(), active: active(), itemCount: items().length }),
      derives: () => ({ doubled: doubled() }),
      actions: { inc, toggle, pushItem, clearItems },
      defer,
    };
  }

  async function drain(win) {
    for (let i = 0; i < 16; i++) {
      await new Promise(r => setTimeout(r, 0));
      if (!win.__difftest.rt.pending?.()) break;
    }
  }

  async function runScenario({ initial, steps }) {
    // 1. Render served HTML in an isolated SSR iframe.
    const serve = await openRealm('serve');
    serve.win.__exactRender = true;
    const serveRoot = serve.doc.getElementById('exact-root');
    serve.rt.mount(p => { buildApp(serve.rt, p, initial, { defer: false }); });
    const servedHtml = serveRoot.innerHTML;
    serve.iframe.remove();

    // 2. Open BOTH served-and-adopted and fresh-render realms in real browser iframes.
    const adopted = await openRealm('adopt', servedHtml);
    const fresh = await openRealm('fresh');
    try {
      const slices = [];
      let nowMs = 1000, stepMs = 100;
      const origNow = Object.getOwnPropertyDescriptor(adopted.win.performance, 'now');
      adopted.win.performance.now = () => (nowMs += stepMs);
      Object.defineProperty(adopted.win, 'scheduler', {
        value: { postTask(f) { return new Promise(resolve => slices.push(() => resolve(f()))); } },
        configurable: true,
      });
      adopted.rt.checkpoint().kept = new Map();

      let adoptApp, freshApp;
      adopted.rt.mount(p => { adoptApp = buildApp(adopted.rt, p, initial, { defer: true }); });
      stepMs = 1;
      fresh.rt.mount(p => { freshApp = buildApp(fresh.rt, p, initial, { defer: false }); });

      const drainSlices = async () => {
        for (let ran = 0; slices.length && ran < 200; ran++) slices.shift()();
        await drain(adopted.win);
      };

      const snap = (label, realm, app, ran = []) => ({
        label,
        slots: app.slots(),
        derives: app.derives(),
        dom: snapshotDom(realm.doc.getElementById('exact-root')),
        ran,
        outcome: 'ok',
      });

      const adoptedHistory = [snap('boot', adopted, adoptApp)];
      const freshHistory = [snap('boot', fresh, freshApp)];

      for (const step of steps) {
        let ran = [];
        if (step.op === 'click') {
          adopted.doc.querySelector(`[data-testid="${step.target}"]`)?.click();
          fresh.doc.querySelector(`[data-testid="${step.target}"]`)?.click();
          ran = [{ kind: 'handler', name: step.target, outcome: 'ok' }];
        } else if (step.op === 'action') {
          const arg = step.arg;
          adoptApp.actions[step.name](arg);
          freshApp.actions[step.name](arg);
          ran = [{ kind: 'action', name: step.name, outcome: 'ok' }];
        } else if (step.op === 'drain') {
          await drainSlices();
        }
        adoptedHistory.push(snap(step.label ?? `${step.op}:${step.target ?? step.name ?? ''}`, adopted, adoptApp, ran));
        freshHistory.push(snap(step.label ?? `${step.op}:${step.target ?? step.name ?? ''}`, fresh, freshApp, ran));
      }

      await drainSlices();
      if (origNow) Object.defineProperty(adopted.win.performance, 'now', origNow);
      adoptedHistory.push(snap('settled', adopted, adoptApp));
      freshHistory.push(snap('settled', fresh, freshApp));

      return { adoptedHistory, freshHistory };
    } finally {
      adopted.iframe.remove();
      fresh.iframe.remove();
    }
  }

  globalThis.__runBrowserDifftest = runScenario;
}

/**
 * Run Contract `always` / `never refuses` / `expect` assertions against BOTH
 * a served-and-adopted page and a fresh render in a real browser engine (`chromium` or `webkit`).
 */
export async function runBrowserDifftest({
  engine = 'chromium',
  propertySource,
  initial = { count: 0, active: true, items: ['alpha', 'beta'] },
  steps = [
    { op: 'click', target: 'inc', label: 'click inc while lazy' },
    { op: 'click', target: 'toggle', label: 'click toggle overlapping when-arm' },
    { op: 'action', name: 'pushItem', arg: 'gamma', label: 'push gamma' },
    { op: 'click', target: 'inc', label: 'click inc after flush' },
    { op: 'drain', label: 'drain background slices' },
  ],
} = {}) {
  const properties = parseContractProperties(propertySource);
  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/favicon.ico') return new Response(null, { status: 204 });
      if (path === '/') return new Response('<!doctype html><html><body></body></html>', { headers: { 'content-type': 'text/html' } });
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
  let browser;
  try {
    browser = await suiteBrowser(engine);
    const page = await browser.newPage();
    await page.goto(server.url.href);
    const docs = Object.fromEntries(['serve', 'fresh', 'adopt'].map(m => [m, realmDocument(m)]));
    await page.evaluate(installBrowserDifftestRunner, { docs });
    const { adoptedHistory, freshHistory } = await page.evaluate(
      s => globalThis.__runBrowserDifftest(s),
      { initial, steps },
    );
    const checked = checkAdoptionProperties({ properties, adoptedHistory, freshHistory });
    return { engine, ...checked, adoptedHistory, freshHistory };
  } finally {
    await browser?.close();
    server.stop(true);
  }
}

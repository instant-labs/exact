import { test, expect, afterEach } from 'bun:test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { copyTree } from './glue.mjs';

// The page module's `dispatched` hatch (native-glue.js): for each event dispatch that runs an action, the runtime tells
// it the first action's name (the emitter's `a_<i>.n`), the event's time and when the commit began and ended. The
// runtime as the build stages it (touch-hover.test.mjs). `bun test ./host/web-js/dispatched.test.mjs`.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');
const { on, act } = await import(join(staged, 'web-js', 'rt.js'));

// An element's `press` handler, bound as the generated module binds one, and a way to raise its event.
const bound = (handler) => {
  const listeners = {};
  on({ isConnected: true, addEventListener: (type, g) => (listeners[type] = g) }, 'press', handler);
  return (event) => listeners.press(event);
};
const named = (name, fn = () => {}) => Object.assign(act(fn), { n: name });

afterEach(() => {
  delete globalThis.exact;
});

test('a dispatch that runs actions tells the page module its first action, its input and its commit', () => {
  const heard = [];
  globalThis.exact = { dispatched: (run) => heard.push(run) };
  const search = named('search'), clear = named('clear');
  const press = bound(() => {
    search();
    clear();
  });
  const before = performance.now();
  press({ type: 'press', timeStamp: 12.5 });
  expect(heard).toHaveLength(1);
  const [run] = heard;
  expect(run.name).toBe('search');
  expect(run.input).toBe(12.5);
  expect(run.start).toBeGreaterThanOrEqual(before);
  expect(run.end).toBeGreaterThanOrEqual(run.start);
});

test('a dispatch that runs no action, or a page module with no hatch, hears nothing', () => {
  const heard = [];
  globalThis.exact = { dispatched: (run) => heard.push(run) };
  bound(() => {})({ type: 'press', timeStamp: 1 });
  expect(heard).toEqual([]);
  // No hatch: the action still commits, and nothing is timed.
  globalThis.exact = {};
  let ran = 0;
  const count = named('count', () => ran++);
  bound(() => count())({ type: 'press', timeStamp: 2 });
  expect(ran).toBe(1);
});

test('an action run outside a dispatch, and a hatch that throws, leave the dispatch as it was', () => {
  const heard = [];
  globalThis.exact = { dispatched: (run) => heard.push(run) };
  named('alone')();
  expect(heard).toEqual([]);
  const errors = [];
  const report = globalThis.reportError;
  globalThis.reportError = (e) => errors.push(e.message);
  try {
    globalThis.exact = { dispatched: () => { throw new Error('the hatch failed'); } };
    let ran = 0;
    const count = named('count', () => ran++);
    bound(() => count())({ type: 'press', timeStamp: 3 });
    expect([ran, errors]).toEqual([1, ['the hatch failed']]);
  } finally {
    globalThis.reportError = report;
  }
});

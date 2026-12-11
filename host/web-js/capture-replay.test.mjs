import { expect, test } from 'bun:test';
import { lstatSync, mkdtempSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';

// The capture script (capture.js), inlined in each prerendered document's head, keeps the reader's first acts on a page
// that waits for them, in order, and starts the runtime, which replays them once it has adopted the page (mount.js
// `mount`): `bun test ./host/web-js/capture-replay.test.mjs`.
const source = readFileSync(new URL('./capture.js', import.meta.url), 'utf8');
/** A focus event's class, which the script tells a focus move by. */
class FocusEvent {}

/** An element whose handlers are `on` (its `data-exact-on`), under `parent`: `matches` and `closest` answer the
 * selectors the capture script asks, a list of `[data-exact-on~=kind]`, or `[data-exact-on]`. */
const node = (on = '', parent = null, fields = {}) => {
  const n = { on: on.split(' ').filter(Boolean), parentNode: parent, localName: 'div', getAttribute: () => null, addEventListener() {}, removeEventListener() {}, ...fields };
  n.matches = (selector) => selector.split(',').some((s) => {
    const kind = /^\[data-exact-on(?:~=(\w+))?\]$/.exec(s.trim());
    return !!kind && (kind[1] ? n.on.includes(kind[1]) : n.on.length > 0);
  });
  n.closest = (selector) => {
    for (let m = n; m; m = m.parentNode) if (m.matches(selector)) return m;
    return null;
  };
  return n;
};

/** Runs the capture script on an `interaction` page whose root view is `root`, with a page module where `native` says,
 * and returns a way to raise an event on the window as the browser does (each capture listener of its type, in the
 * order added), what it imports, the page module, and its queue. */
const waiting = (root = node(), { native = false, activate = 'interaction', href = 'https://site.test/', src } = {}) => {
  const loaded = { imports: [], fetches: [] }, listeners = {}, idle = [], frames = [];
  // The page module (`meta[name=exact-native]`), where the page has one.
  const module = {}, meta = { content: './modules/index.js' };
  // At its own path (`data-path`): a page served at another path starts at once.
  const checkpoint = { dataset: { activate, src, entry: './app.js', path: '/' } };
  // A browser with the Navigation API, so the script follows the address by its events and wraps no history method.
  const window = { exact: undefined, requestIdleCallback: (f) => { idle.push(f); }, navigation: { currentEntry: {}, addEventListener() {} } };
  const document = {
    baseURI: 'https://site.test/', readyState: 'complete', body: node(), documentElement: node(),
    // A development build's head admits the agent (`meta[name=exact-agent]`), which `?agent=` then asks for.
    head: { querySelector: (s) => (s === 'meta[name=exact-agent]' ? {} : s === 'meta[name=exact-native]' && native ? meta : null) },
    querySelector: (s) => (s.includes('vnd.exact.checkpoint') ? checkpoint : null), querySelectorAll: () => [],
    getElementById: (id) => (id === 'exact-root' ? { firstElementChild: root } : null), addEventListener() {}, removeEventListener() {},
  };
  const globals = {
    document,
    self: window,
    location: new URL(href),
    addEventListener: (type, f) => { (listeners[type] ??= []).push(f); },
    removeEventListener: (type, f) => { listeners[type] = (listeners[type] ?? []).filter((g) => g !== f); },
    matchMedia: () => ({ matches: false, addEventListener() {} }),
    PerformanceObserver: undefined,
    // With no paint entries, the page module waits a frame after the start (`m`), which `settle` runs.
    requestAnimationFrame: (f) => { frames.push(f); },
    IntersectionObserver: class {},
    // The classes the script checks an event's or a node's kind by, and whose focus methods it wraps until the first act.
    FocusEvent, HTMLElement: class {}, SVGElement: class {}, HTMLInputElement: class {}, HTMLTextAreaElement: class {}, HTMLAnchorElement: class {},
    fetch: (url) => { loaded.fetches.push(String(url)); return new Promise(() => {}); },
    // A page whose base is its own URL: a relative entry resolves the same against either.
    __import: (url) => {
      loaded.imports.push(String(new URL(url, document.baseURI)));
      return String(url).endsWith('/modules/index.js') ? Promise.resolve(module) : new Promise(() => {});
    },
  };
  new Function(...Object.keys(globals), source.replaceAll('import(', '__import('))(...Object.values(globals));
  const raise = (e) => {
    if (/^(focus|blur)/.test(e.type)) Object.setPrototypeOf(e, FocusEvent.prototype);
    e.composedPath ??= () => [e.target];
    for (const f of listeners[e.type] ?? []) f(e);
    return e;
  };
  // What waited for a frame, then for idle time, then the promise callbacks it started.
  const settle = async () => {
    for (const f of frames.splice(0)) f();
    for (const f of idle.splice(0)) f();
    for (let i = 0; i < 4; i++) await Promise.resolve();
  };
  return { raise, loaded, settle, module, queue: window.exact.q, document, taps: () => window.exact.taps(), exact: window.exact };
};
const APP = ['https://site.test/app.js'];

test('exact.start loads the entry and the answers once, however often it is called and whoever starts first', async () => {
  // A page that waits for the reader starts when asked.
  const page = waiting(node(), { src: 'answers.json' });
  expect(page.loaded.imports).toEqual([]);
  const ready = page.exact.start();
  expect(ready).toBe(page.exact.ready);
  expect(page.exact.start()).toBe(ready);
  // The answers' URL is the checkpoint's as written, which `fetch` resolves against the document base.
  expect(page.loaded).toEqual({ imports: APP, fetches: ['answers.json'] });
  // Asked before an idle page's own start, which then finds the runtime started and loads nothing again.
  const idle = waiting(node(), { activate: 'idle', src: 'answers.json' });
  idle.exact.start();
  await idle.settle();
  expect(idle.loaded).toEqual({ imports: APP, fetches: ['answers.json'] });
  // Asked after an eager page's own start, which finds the runtime started and loads nothing again.
  const eager = waiting(node(), { activate: 'eager', src: 'answers.json' });
  expect(eager.exact.start()).toBe(eager.exact.ready);
  expect(eager.loaded).toEqual({ imports: APP, fetches: ['answers.json'] });
});

// Each handler the runtime replays a copy of the event for, and the DOM event that reaches it first.
const kinds = [
  ['key', { type: 'keydown', key: 'Escape' }],
  ['keycapture', { type: 'keydown', key: 'ArrowDown' }],
  ['keyup', { type: 'keyup', key: 'Shift' }],
  ['submit', { type: 'keydown', key: 'Enter', isComposing: false }],
  ['pointerdown', { type: 'pointerdown', pointerId: 1, pointerType: 'touch', isPrimary: true, buttons: 1 }],
  // An up's handler holds the pointer from its down (pointer.js), so the down is what reaches it first.
  ['pointerup', { type: 'pointerdown', pointerId: 1, pointerType: 'mouse', isPrimary: true, buttons: 1 }],
  ['pointermove', { type: 'pointermove', pointerId: 1, pointerType: 'mouse', buttons: 0 }],
  // A popover its invoker opened, then light dismiss closed, before boot: its handler hears the close.
  ['toggle', { type: 'toggle', oldState: 'open', newState: 'closed' }],
];
for (const [kind, init] of kinds) test(`a ${init.type} below a ${kind} handler is kept whole and starts the runtime`, () => {
  const { raise, loaded, queue } = waiting();
  const target = node('', node(kind));
  expect(loaded.imports).toEqual([]);
  const event = raise({ ...init, target });
  expect(loaded.imports).toEqual(APP);
  expect(queue).toEqual([{ type: init.type, target, site: null, e: event }]);
});

// The capture script keeps the focus's last arrival itself, and replays it while the focus is still there
// (page-checkpoint.js `arrive`), so a focus move below a handler that hears it starts the runtime and is not kept whole.
for (const kind of ['focus', 'blur', 'focusin', 'focusout']) test(`a ${kind} below a ${kind} handler starts the runtime and is not kept whole`, () => {
  const { raise, loaded, queue } = waiting();
  raise({ type: kind, target: node('', node(kind)) });
  expect(loaded.imports).toEqual(APP);
  expect(queue).toEqual([]);
});

// The browser has already moved the focus for a Tab, and the caret or the choice for an arrow, Home, End or Page key in
// a native control. A replayed copy must not do it again: WebKit runs a synthetic keydown's default action, so a Tab
// replayed at boot moved a keyboard reader's focus one stop past where they left it. Such a key still starts the
// runtime where a handler hears it.
for (const [what, init, fields] of [
  ['a Tab', { key: 'Tab' }, { localName: 'input', type: 'text' }],
  ['a Shift+Tab', { key: 'Tab', shiftKey: true }, { localName: 'a' }],
  ['an arrow in a field', { key: 'ArrowLeft' }, { localName: 'input', type: 'text' }],
  ['an arrow in a select', { key: 'ArrowDown' }, { localName: 'select' }],
  ['a Home in editable text', { key: 'Home' }, { isContentEditable: true }],
  ['a Page Down in a text area', { key: 'PageDown' }, { localName: 'textarea' }],
]) test(`${what}, which the browser acted on, starts the runtime and is not kept for replay`, () => {
  const { raise, loaded, queue } = waiting();
  const target = node('', node('key keycapture keyup submit'), fields);
  raise({ type: 'keydown', ...init, target });
  raise({ type: 'keyup', ...init, target });
  expect(loaded.imports).toEqual(APP);
  expect(queue).toEqual([]);
});

test("a mouse entering a hover handler's node starts the runtime once and queues the hover for replay", () => {
  const { raise, loaded, queue } = waiting();
  const trigger = node('hover');
  raise({ type: 'pointerover', pointerType: 'mouse', target: node('', trigger) });
  raise({ type: 'pointerover', pointerType: 'mouse', target: trigger });
  expect(loaded.imports).toEqual(APP);
  expect(queue).toEqual([{ type: 'hover', target: trigger, site: null }]);
});

test('first acts of every kind start the runtime once and are queued in the order they came', () => {
  const { raise, loaded, queue } = waiting();
  const field = node('input submit focus blur', null, { type: 'search' });
  const globe = node('pointerdown pointermove pointerup press hover');
  const elsewhere = node();
  raise({ type: 'pointerover', pointerType: 'mouse', target: globe });
  raise({ type: 'focus', target: field });
  raise({ type: 'keydown', key: 'a', target: field });
  raise({ type: 'input', target: field });
  raise({ type: 'keydown', key: 'Enter', isComposing: false, target: field });
  raise({ type: 'blur', target: field });
  raise({ type: 'pointerdown', pointerId: 7, isPrimary: true, buttons: 1, target: globe });
  // A held pointer's moves and its up are kept wherever they land: the replayed down holds them (pointer.js).
  raise({ type: 'pointermove', pointerId: 7, buttons: 1, target: elsewhere });
  raise({ type: 'pointerup', pointerId: 7, buttons: 0, target: elsewhere });
  raise({ type: 'click', button: 0, target: globe });
  expect(loaded.imports).toEqual(APP);
  expect(queue.map((t) => [t.type, t.target])).toEqual([
    ['hover', globe], ['keydown', field], ['input', field], ['keydown', field],
    ['pointerdown', globe], ['pointermove', elsewhere], ['pointerup', elsewhere], ['click', globe],
  ]);
});

test("a key with nothing focused, at the body, is the root view's when it hears keys", () => {
  const { raise, loaded, queue, document } = waiting(node('key'));
  const event = raise({ type: 'keydown', key: 'Escape', target: document.body });
  expect(loaded.imports).toEqual(APP);
  expect(queue).toEqual([{ type: 'keydown', target: document.body, site: null, e: event }]);
});

test('an act no handler on its path hears starts nothing and is not kept', () => {
  const { raise, loaded, queue, document } = waiting(node('press'));
  const pressable = node('press');
  raise({ type: 'pointerover', pointerType: 'touch', target: node('hover') });
  raise({ type: 'pointerover', pointerType: 'mouse', target: node() });
  raise({ type: 'keydown', key: 'Escape', target: document.body });
  raise({ type: 'keydown', key: 'x', target: pressable });
  raise({ type: 'focus', target: node('blur') });
  raise({ type: 'pointerdown', pointerId: 1, isPrimary: true, target: pressable });
  raise({ type: 'pointermove', pointerId: 1, buttons: 0, target: node('pointerdown') });
  // An up with no down kept before it ends no held pointer.
  raise({ type: 'pointerup', pointerId: 1, target: node('pointerup') });
  expect(loaded.imports).toEqual([]);
  expect(queue).toEqual([]);
});

test("a pointer's moves are not kept once it is up, and nothing is kept once the runtime has taken the queue", () => {
  const { raise, queue, taps } = waiting();
  const pad = node('pointerdown');
  raise({ type: 'pointerdown', pointerId: 2, isPrimary: true, target: pad });
  raise({ type: 'pointercancel', pointerId: 2, target: node() });
  raise({ type: 'pointermove', pointerId: 2, buttons: 0, target: node() });
  expect(queue.map((t) => t.type)).toEqual(['pointerdown', 'pointercancel']);
  expect(taps().map((t) => t.type)).toEqual(['pointerdown', 'pointercancel']);
  raise({ type: 'pointerdown', pointerId: 3, isPrimary: true, target: pad });
  raise({ type: 'keydown', key: 'Escape', target: node('key') });
  expect(queue).toHaveLength(0);
});

test('opening a menu popover starts the runtime and keeps nothing for replay', () => {
  const { raise, loaded, queue } = waiting();
  const menu = { matches: (s) => s === '[popover][role=menu]', querySelector: () => null };
  raise({ type: 'beforetoggle', oldState: 'closed', newState: 'open', target: menu });
  expect(loaded.imports).toEqual(APP);
  expect(queue).toEqual([]);
});

// A page module hears the reader's act itself where it can (capture.js connects it after the first paint), so the boot
// tells it which event is the copy of an act it heard (page-checkpoint.js `replay`): an act kept once the module is
// connected carries its topics (`native`), a hover and a pointer's as much as a key, a press or an edit,
// and one kept before that, which reaches the module only as its copy, carries none.
test('an act kept while the page module listens carries its topics, and one kept before it connected none', async () => {
  const root = node('key hover focus pointerdown'), field = node('input', root, { localName: 'input', type: 'search' });
  const button = node('press', root, { localName: 'button' });
  const page = waiting(root, { native: true });
  page.raise({ type: 'keydown', key: 'a', target: field });
  await page.settle();
  expect(page.loaded.imports).toEqual([...APP, 'https://site.test/modules/index.js']);
  page.raise({ type: 'keydown', key: 'b', target: field });
  page.raise({ type: 'click', button: 0, target: button });
  page.raise({ type: 'input', target: field });
  page.raise({ type: 'pointerover', pointerType: 'mouse', target: root });
  page.raise({ type: 'pointerdown', pointerId: 1, isPrimary: true, buttons: 1, target: field });
  expect(page.queue.map((t) => [t.type, t.e?.key ?? '', !!t.native])).toEqual([
    ['keydown', 'a', false],
    ['keydown', 'b', true],
    ['click', '', true],
    ['input', '', true],
    ['hover', '', true],
    ['pointerdown', '', true],
  ]);
});

// The page module tells a copy from the reader's act by its context's `replayed(event)`: while the boot dispatches the
// copy (`exact.nativeReplay`), the capture script's listener, ahead of the module's, names that copy's event, whatever
// its type: a key, the `pointerenter` a hover is replayed as, a press, a focus move, a pointer's or a toggle.
test("the page module's replayed() names the copy while it is dispatched, of every kind the boot replays", async () => {
  const page = waiting(node(), { native: true });
  let context;
  page.module.connect = (c) => { context = c; };
  await page.settle();
  const target = node(), act = page.raise({ type: 'keydown', key: 'a', target });
  expect([context.replayed(), context.replayed(act)]).toEqual([false, false]);
  for (const type of ['keydown', 'keyup', 'pointerenter', 'click', 'focus', 'blur', 'focusin', 'focusout', 'pointerdown', 'pointermove', 'pointerup', 'pointercancel', 'toggle']) {
    page.exact.nativeReplay = true;
    const copy = page.raise({ type, target });
    expect([type, context.replayed(), context.replayed(copy), context.replayed(act)]).toEqual([type, true, true, false]);
    page.exact.nativeReplay = false;
    expect([type, context.replayed(), context.replayed(copy)]).toEqual([type, false, false]);
  }
});

/** page-checkpoint.js on the runtime as the build stages it: host/web-js with the web host's modules beside it, each
 * file by its bytes (glue.mjs `copyBytes`), without the tests and the Rust sources. */
async function checkpointModule() {
  const { copyBytes } = await import('./glue.mjs');
  const here = dirname(new URL(import.meta.url).pathname), staged = mkdtempSync(join(tmpdir(), 'rt-'));
  const stage = (from, to) => {
    for (const name of readdirSync(from)) {
      if (!/\.test\.mjs$|^(src|tests)$|\.rs$/.test(name)) copyBytes(join(from, name), join(to, name), lstatSync(join(from, name)));
    }
  };
  stage(join(here, '../web'), join(staged, 'web'));
  stage(join(here, '../web'), join(staged, 'web-js'));
  stage(here, join(staged, 'web-js'));
  writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');
  await import(join(staged, 'web-js', 'rt.js'));
  return import(join(staged, 'web-js', 'page-checkpoint.js'));
}

/** A kept event, as a browser's: its fields, and whether a handler prevented its default. */
class Act {
  constructor(type, init = {}) { Object.assign(this, init, { type, defaultPrevented: false }); }
  preventDefault() { this.defaultPrevented = true; }
}

/** Runs the boot's replay (page-checkpoint.js `early`) of `records` on a page with no row waiting for its slice, whose
 * page module's live connection has `nativeTopics`. */
const replayAll = (early, records, nativeTopics) => {
  const before = [globalThis.exact, globalThis.document, globalThis.PointerEvent];
  globalThis.exact = { taps: () => records, nativeTopics };
  globalThis.document = { activeElement: null, querySelectorAll: () => [], addEventListener() {} };
  globalThis.PointerEvent ??= Act;
  try {
    early({ at: () => undefined, adopt: () => new Map(), done() {} }, { querySelectorAll: () => [], contains: () => true })();
    return globalThis.exact;
  } finally {
    [globalThis.exact, globalThis.document, globalThis.PointerEvent] = before;
  }
};

// The boot dispatches the copy of an act the page module heard (`native`) inside `exact.nativeReplay`, and every other
// copy outside it: one kept before the module connected, and the press a key was kept as, which was no click to it.
test('the replay marks the copy of each act the page module heard while it is dispatched, and no other', async () => {
  const { early } = await checkpointModule();
  const seen = [], mark = (type) => seen.push([type, globalThis.exact.nativeReplay]);
  const target = {
    isConnected: true, matches: (s) => s === ':hover', closest: () => null, getAttribute: () => null,
    dispatchEvent: (event) => (mark(event.type), true), click: () => mark('click'),
  };
  const topics = new Set();
  const records = [
    { type: 'keydown', target, e: new Act('keydown', { key: 'a' }) },
    { type: 'keydown', target, e: new Act('keydown', { key: 'b' }), native: topics },
    { type: 'hover', target, native: topics },
    { type: 'pointerdown', target, e: new Act('pointerdown'), native: topics },
    { type: 'click', target, native: topics },
    { type: 'click', target, event: new Act('keydown', { key: 'Enter' }), native: topics },
    { type: 'click', target },
  ];
  expect(replayAll(early, records, topics).nativeReplay).toBe(false);
  expect(seen).toEqual([
    ['keydown', undefined],
    ['keydown', true],
    ['pointerenter', true],
    ['pointerdown', true],
    ['click', true],
    ['click', false],
    ['click', false],
  ]);
});

// Enter or Space on a non-native pressable inside a key handler is kept twice, as the key and as its press: when the
// key's copy is prevented (a key handler canceled it, or the input piece pressed it already), its press is not replayed.
test('a replayed Enter skips its derived press when its keydown is prevented, and presses once otherwise', async () => {
  const { early } = await checkpointModule();
  for (const native of [undefined, new Set()]) {
    const replay = (onKey) => {
      const el = {
        isConnected: true, presses: 0, matches: () => false, closest: () => null, getAttribute: () => null,
        click() { this.presses += 1; },
        dispatchEvent(ev) { onKey(ev, this); return !ev.defaultPrevented; },
      };
      const key = new Act('keydown', { key: 'Enter' });
      replayAll(early, [{ type: 'keydown', target: el, e: key, native }, { type: 'click', target: el, event: key, native }], native);
      return el.presses;
    };
    expect(replay(() => {})).toBe(1);
    expect(replay((ev) => ev.preventDefault())).toBe(0);
    expect(replay((ev, el) => { ev.preventDefault(); el.click(); })).toBe(1);
  }
});

// A `never` page never loads its entry (the plan's `activate=never`): what the reader does starts nothing and is not
// kept. An agent's drive still starts the runtime, which it drives. The page module is loaded after first paint on
// every page, whatever its activation (`n`).
test('a never page loads no entry and keeps no act, whatever the reader does; an agent still starts it', async () => {
  const page = waiting(node(), { activate: 'never' });
  page.raise({ type: 'click', button: 0, target: node('press') });
  page.raise({ type: 'keydown', key: 'Enter', target: node('', node('key')) });
  page.raise({ type: 'input', target: node('input') });
  expect(page.loaded.imports).toEqual([]);
  expect(page.exact.q).toEqual([]);
  const driven = waiting(node(), { activate: 'never', href: 'https://site.test/?agent=1' });
  expect(driven.loaded.imports).toEqual(APP);
  const read = waiting(node(), { activate: 'never', native: true });
  await read.settle();
  expect(read.loaded.imports).toEqual(['https://site.test/modules/index.js']);
});

// The page module's `dispatched` and `failed` hatches: what the runtime tells them before the module has loaded, at
// idle after first paint, is held and given to it once it loads, in order; a page with no page module holds nothing.
test('the page module hears the dispatches and the failed asks the runtime had before it loaded', async () => {
  const page = waiting(node(), { activate: 'eager', native: true });
  const heard = [];
  page.module.dispatched = (run) => heard.push(['dispatched', run.name]);
  page.module.failed = (failure) => heard.push(['failed', failure.name]);
  page.exact.dispatched({ name: 'typeQuery' });
  page.exact.failed({ name: 'estimate' });
  expect(heard).toEqual([]);
  await page.settle();
  expect(heard).toEqual([['dispatched', 'typeQuery'], ['failed', 'estimate']]);
  page.exact.dispatched({ name: 'press' });
  expect(heard.at(-1)).toEqual(['dispatched', 'press']);
  const plain = waiting(node(), { activate: 'eager' });
  expect([plain.exact.dispatched, plain.exact.failed]).toEqual([undefined, undefined]);
});

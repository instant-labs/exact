import { afterAll, afterEach, expect, test } from 'bun:test';
import { cpSync, mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';

// A deferred body's opening (document.js `lv`): a popover or dialog whose body's module has not arrived is held, and
// opened once it has. The runtime as the build stages it (touch-hover.test.mjs), in a page of fake elements whose
// window, document and elements hear events in the browser's order: the window's capture listeners first, then the
// page's own at the document, then the element's. Each module arrives when the test says.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
cpSync(join(here, '../web'), join(staged, 'web'), { recursive: true, filter: sources });
cpSync(join(here, '../web'), join(staged, 'web-js'), { recursive: true, filter: sources });
cpSync(here, join(staged, 'web-js'), { recursive: true, filter: sources });
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');
const { lv, scope, end } = await import(join(staged, 'web-js', 'rt.js'));
const { shownViews } = await import(join(staged, 'web-js', 'document.js'));
const { popoverCommand } = await import(join(staged, 'web-js', 'navigation', 'popover.js'));
const { renderer } = await import(join(here, 'render.mjs'));

// Bun runs every test file of a run in one process: the fake page's globals go back as they were after this file.
const saved = ['addEventListener', 'removeEventListener', 'document'].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
afterAll(() => {
  for (const [k, d] of saved) d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k];
});
const windowListeners = [];
const byId = new Map();
globalThis.addEventListener = (type, f, capture) => windowListeners.push({ type, f, capture: capture === true || !!capture?.capture });
globalThis.removeEventListener = (type, f) => {
  const at = windowListeners.findIndex((l) => l.type === type && l.f === f);
  if (at >= 0) windowListeners.splice(at, 1);
};
/** The node the runtime last focused. */
let focused = null;
/** A node the runtime makes (`createElement`): its attributes, children and listeners, and `click` to press it. */
const made = (localName) => {
  const n = {
    localName, attrs: {}, children: [], listeners: {}, textContent: '', parent: null,
    setAttribute: (k, v) => { n.attrs[k] = String(v); },
    getAttribute: (k) => n.attrs[k] ?? null,
    append: (c) => { c.parent = n; n.children.push(c); },
    // As a browser does, a removed node that holds the focus, or holds what does, leaves it to the document.
    remove: () => {
      for (let m = focused; m; m = m.parent) if (m === n) focused = null;
      if (n.parent) n.parent.children = n.parent.children.filter((c) => c !== n);
      n.parent = null;
    },
    addEventListener: (type, f) => (n.listeners[type] ??= []).push(f),
    click: () => { for (const f of n.listeners.click ?? []) f({ type: 'click', target: n }); },
    focus: () => { focused = n; },
  };
  return n;
};
globalThis.document = { getElementById: (id) => byId.get(id) ?? null, createElement: made, body: null, get activeElement() { return focused; } };

/** Every `beforetoggle` the page's own listener at the document heard, as `[id, newState]`. */
let heard = [];
afterEach(() => { heard = []; focused = null; });

/** Dispatch `type` at `target`, which is no window: what a browser does with it is the caller's. */
const fire = (target, type, init = {}) => {
  const ev = {
    type, target, defaultPrevented: false, stopped: false, ...init,
    preventDefault() { this.defaultPrevented = true; },
    stopPropagation() { this.stopped = true; },
  };
  for (const l of [...windowListeners]) if (l.type === type && l.capture) l.f(ev);
  if (!ev.stopped && type === 'beforetoggle') heard.push([target.id, ev.newState]);
  if (!ev.stopped) for (const f of [...(target.listeners?.[type] ?? [])]) f(ev);
  return ev;
};
/** An event at the window itself (`online`). */
const fireWindow = (type) => { for (const l of [...windowListeners]) if (l.type === type) l.f({ type, target: globalThis }); };

/** A fake element: a popover (`popover` among its attributes), a dialog, or neither. */
const element = (id, attrs = {}, localName = 'div') => {
  const listeners = {};
  const e = {
    id, localName, attrs, listeners, open: false, firstChild: null, isConnected: true, children: [],
    hasAttribute: (n) => n in attrs,
    getAttribute: (n) => attrs[n] ?? null,
    setAttribute: (n, v) => { attrs[n] = String(v); },
    removeAttribute: (n) => { delete attrs[n]; },
    prepend: (c) => { c.parent = e; e.children.unshift(c); },
    contains: (n) => { for (let m = n; m; m = m.parent) if (m === e) return true; return false; },
    matches: (s) => e.open && (s.includes(':popover-open') && 'popover' in attrs || s.includes('dialog[open]') && localName === 'dialog'),
    addEventListener: (type, f) => (listeners[type] ??= []).push(f),
    removeEventListener: (type, f) => { listeners[type] = (listeners[type] ?? []).filter((g) => g !== f); },
  };
  const opening = (source) => {
    if (e.open) return;
    if (!fire(e, 'beforetoggle', { newState: 'open', oldState: 'closed', source }).defaultPrevented) e.open = true;
  };
  const closing = () => {
    if (!e.open) return;
    fire(e, 'beforetoggle', { newState: 'closed', oldState: 'open' });
    e.open = false;
  };
  if (localName === 'dialog') Object.assign(e, { showModal: () => opening(undefined), close: closing });
  if ('popover' in attrs) Object.assign(e, { showPopover: (o) => opening(o?.source), hidePopover: closing });
  e.$open = opening;
  e.$close = closing;
  byId.set(id, e);
  return e;
};

/** An invoker pressed as a browser presses it: its pointerdown, then what its command or popover target asks. */
const press = (invoker) => {
  fire(invoker, 'pointerdown');
  const { popovertarget, popovertargetaction = 'toggle', commandfor, command } = invoker.attrs;
  const target = byId.get(popovertarget ?? commandfor);
  const action = command ?? `${popovertargetaction}-popover`;
  if (action === 'show-modal' || action === 'show-popover') target.$open(invoker);
  else if (action === 'hide-popover') target.$close();
  else if (target.open) target.$close();
  else target.$open(invoker);
};

/** A body whose module arrives when the test says: what it built, and how often its module was asked for. */
const deferred = (e, when = 'open') => {
  const built = [];
  let arrive, asked = 0;
  const gate = new Promise((resolve) => { arrive = resolve; });
  const owner = scope(() => lv(e, when, (m) => built.push(m.name), 1, () => (asked++, gate)));
  return { built, owner, asked: () => asked, arrive: async () => { arrive({ name: e.id }); await turn(); } };
};
/** Past every microtask queued now: the module's arrival and what waits on it. */
const turn = () => new Promise((done) => setTimeout(done, 0));
const opens = (id) => heard.filter(([at, state]) => at === id && state === 'open').length;

test('a cold deferred popover opens once its module arrives, and the page hears that opening alone', async () => {
  const menu = element('menu', { popover: 'auto' });
  const invoker = element('menu-button', { popovertarget: 'menu' });
  const body = deferred(menu);
  press(invoker);
  expect(menu.open).toBe(false);
  expect(opens('menu')).toBe(0);
  await body.arrive();
  expect(menu.open).toBe(true);
  expect(body.built).toEqual(['menu']);
  expect(opens('menu')).toBe(1);
  end(body.owner);
});

test('a deferred popover whose module has arrived opens at once, heard once', async () => {
  const menu = element('warm', { popover: 'auto' });
  const invoker = element('warm-button', { popovertarget: 'warm' });
  const body = deferred(menu);
  await body.arrive();
  press(invoker);
  expect(menu.open).toBe(true);
  expect(body.built).toEqual(['warm']);
  expect(opens('warm')).toBe(1);
  end(body.owner);
});

test('a cold deferred dialog a show-modal invoker opens shows once its module arrives, and only then', async () => {
  const dialog = element('dialog', {}, 'dialog');
  const invoker = element('dialog-button', { commandfor: 'dialog', command: 'show-modal' });
  const body = deferred(dialog);
  press(invoker);
  // Pressed again while it loads: a show-modal invoker only shows, so its dialog still opens, once.
  press(invoker);
  expect(dialog.open).toBe(false);
  await body.arrive();
  expect(dialog.open).toBe(true);
  expect(body.built).toEqual(['dialog']);
  expect(opens('dialog')).toBe(1);
  end(body.owner);
});

test('a held opening whose body ended opens nothing', async () => {
  const dialog = element('ended', {}, 'dialog');
  const invoker = element('ended-button', { commandfor: 'ended', command: 'show-modal' });
  const body = deferred(dialog);
  press(invoker);
  end(body.owner);
  await body.arrive();
  expect(dialog.open).toBe(false);
  expect(body.built).toEqual([]);
});

// A held opening is dropped by what would have closed its element had it opened at once.
const escape = () => fire(element('page-escape'), 'keydown', { key: 'Escape' });

test('Escape drops a held popover opening, and a later press opens it at once', async () => {
  const menu = element('esc', { popover: 'auto' });
  const invoker = element('esc-button', { popovertarget: 'esc' });
  const body = deferred(menu);
  press(invoker);
  escape();
  await body.arrive();
  expect(menu.open).toBe(false);
  expect(opens('esc')).toBe(0);
  press(invoker);
  expect(menu.open).toBe(true);
  expect(opens('esc')).toBe(1);
  end(body.owner);
});

test('a press outside drops a held popover opening, and a press on its invoker does not', async () => {
  const menu = element('tap', { popover: 'auto' });
  const invoker = element('tap-button', { popovertarget: 'tap' });
  const body = deferred(menu);
  press(invoker);
  fire(invoker, 'pointerdown');
  await body.arrive();
  expect(menu.open).toBe(true);
  const cold = element('tap-cold', { popover: 'auto' });
  const coldInvoker = element('tap-cold-button', { popovertarget: 'tap-cold' });
  const coldBody = deferred(cold);
  press(coldInvoker);
  fire(element('tap-elsewhere'), 'pointerdown');
  await coldBody.arrive();
  expect(cold.open).toBe(false);
  expect(opens('tap-cold')).toBe(0);
  end(body.owner);
  end(coldBody.owner);
});

test("another popover's opening drops a held popover opening", async () => {
  const menu = element('other', { popover: 'auto' });
  const invoker = element('other-button', { popovertarget: 'other' });
  const next = element('other-next', { popover: 'auto' });
  const body = deferred(menu);
  press(invoker);
  next.showPopover();
  await body.arrive();
  expect(menu.open).toBe(false);
  expect(next.open).toBe(true);
  end(body.owner);
});

test('its toggling invoker pressed again drops a held opening; a showing one pressed again keeps it', async () => {
  const menu = element('twice', { popover: 'auto' });
  const invoker = element('twice-button', { popovertarget: 'twice' });
  const body = deferred(menu);
  press(invoker);
  press(invoker);
  await body.arrive();
  expect(menu.open).toBe(false);
  expect(opens('twice')).toBe(0);
  const shown = element('shows', { popover: 'auto' });
  const shows = element('shows-button', { popovertarget: 'shows', popovertargetaction: 'show' });
  const shownBody = deferred(shown);
  press(shows);
  press(shows);
  await shownBody.arrive();
  expect(shown.open).toBe(true);
  expect(opens('shows')).toBe(1);
  end(body.owner);
  end(shownBody.owner);
});

test('a manual popover, which nothing light-dismisses, keeps its held opening through Escape and a press outside', async () => {
  const panel = element('manual', { popover: 'manual' });
  const invoker = element('manual-button', { popovertarget: 'manual' });
  const body = deferred(panel);
  press(invoker);
  escape();
  fire(element('manual-elsewhere'), 'pointerdown');
  await body.arrive();
  expect(panel.open).toBe(true);
  end(body.owner);
});

test("an action's hidePopover or togglePopover drops a held opening it made, and its next showPopover opens it", async () => {
  // A hover tip, which its trigger's action shows against the trigger and hides when the pointer leaves, before its
  // body's module has arrived (popover.js `popoverCommand`, the runtime's showPopover, hidePopover and togglePopover).
  document.contains ??= () => true;
  document.querySelectorAll ??= () => [];
  globalThis.CSS ??= { escape: String };
  const said = [];
  const say = (line) => said.push(line);
  const tip = Object.assign(element('held-tip', { popover: 'manual' }), { closest: () => null });
  Object.assign(element('held-trigger'), { closest: () => null });
  const body = deferred(tip);
  popoverCommand('showPopover', 'held-tip', 'held-trigger', say);
  expect(tip.open).toBe(false);
  popoverCommand('hidePopover', 'held-tip', null, say);
  await body.arrive();
  expect(tip.open).toBe(false);
  expect(opens('held-tip')).toBe(0);
  popoverCommand('showPopover', 'held-tip', 'held-trigger', say);
  expect(tip.open).toBe(true);
  expect(opens('held-tip')).toBe(1);
  const toggled = Object.assign(element('held-toggle', { popover: 'manual' }), { closest: () => null });
  const toggledBody = deferred(toggled);
  popoverCommand('showPopover', 'held-toggle', 'held-trigger', say);
  popoverCommand('togglePopover', 'held-toggle', 'held-trigger', say);
  await toggledBody.arrive();
  expect(toggled.open).toBe(false);
  // A hide with nothing held, and no opening to hide, is the platform's: nothing happens.
  popoverCommand('hidePopover', 'held-toggle', null, say);
  expect(toggled.open).toBe(false);
  expect(said).toEqual([]);
  end(body.owner);
  end(toggledBody.owner);
});

test("Escape drops a dialog's showModal waiting for its body, but not a dialog no close request closes", async () => {
  const dialog = element('modal', {}, 'dialog');
  const body = deferred(dialog);
  expect(dialog.$deferred(() => dialog.showModal())).toBe(false);
  escape();
  await body.arrive();
  expect(dialog.open).toBe(false);
  const fixed = element('fixed', { closedby: 'none' }, 'dialog');
  const fixedBody = deferred(fixed);
  expect(fixed.$deferred(() => fixed.showModal())).toBe(false);
  escape();
  await fixedBody.arrive();
  expect(fixed.open).toBe(true);
  expect(fixedBody.built).toEqual(['fixed']);
  end(body.owner);
  end(fixedBody.owner);
});

// A body drawn at once (`shown`) whose module did not load is fetched again: when the browser is back online, and on a
// backoff. The backoff's timers are the test's to run.
const retries = [];
const realSetTimeout = globalThis.setTimeout;
const shown = (e) => {
  const built = [];
  const tries = [];
  const load = (query) => new Promise((resolve, reject) => { tries.push({ query, resolve, reject }); });
  const owner = scope(() => lv(e, 'shown', (m) => built.push(m.name), 1, load));
  const settle = async (how) => {
    globalThis.setTimeout = (f, ms) => (ms >= 1000 ? retries.push({ f, ms }) : realSetTimeout(f, ms));
    try {
      how(tries.at(-1));
      await turn();
    } finally {
      globalThis.setTimeout = realSetTimeout;
    }
  };
  return {
    built, owner, asked: () => tries.length, queries: () => tries.map((t) => t.query),
    fail: () => settle((t) => t.reject(new Error('the network went away'))),
    arrive: () => settle((t) => t.resolve({ name: e.id })),
  };
};

test("a shown body whose module did not load is built once it loads, fetched again when the browser is back online", async () => {
  const body = shown(element('results'));
  await body.fail();
  expect(body.built).toEqual([]);
  expect(body.asked()).toBe(1);
  fireWindow('online');
  expect(body.asked()).toBe(2);
  await body.arrive();
  expect(body.built).toEqual(['results']);
  end(body.owner);
  retries.length = 0;
});

test('a shown body whose module did not load is fetched again on a backoff that doubles from a second', async () => {
  const body = shown(element('grid'));
  await body.fail();
  expect(retries.map((r) => r.ms)).toEqual([1000]);
  retries.shift().f();
  expect(body.asked()).toBe(2);
  await body.fail();
  expect(retries.map((r) => r.ms)).toEqual([2000]);
  retries.shift().f();
  await body.arrive();
  expect(body.built).toEqual(['grid']);
  end(body.owner);
});

test('a shown body that ended is not fetched again', async () => {
  const body = shown(element('gone'));
  await body.fail();
  end(body.owner);
  fireWindow('online');
  for (const r of retries.splice(0)) r.f();
  expect(body.asked()).toBe(1);
  expect(body.built).toEqual([]);
});

test('a shown body whose module never loads shows its failure and a retry button, which builds it once it loads', async () => {
  const grid = element('failing', { 'data-retry': 'Try again', 'data-retry-note': 'Couldn’t load these results.' });
  const body = shown(grid);
  await body.fail();
  // Through every retry of the backoff.
  while (retries.length) {
    retries.shift().f();
    await body.fail();
  }
  // (The backoff is the page's, which earlier tests here have used: at most six retries.)
  const asked = body.asked();
  expect(asked).toBeGreaterThan(2);
  expect(asked).toBeLessThanOrEqual(7);
  // Each fetch after a failure asks for a URL of its own, which an engine that keeps a failed fetch has not failed.
  expect(body.queries()).toEqual(['', ...Array.from({ length: asked - 1 }, (_, i) => `?retry=${i + 1}`)]);
  expect(grid.attrs['data-exact-unloaded']).toBe('');
  const [state] = grid.children;
  expect(state.attrs['data-exact-unloaded-state']).toBe('');
  const [note, button] = state.children;
  expect([note.localName, note.attrs.role, note.textContent]).toEqual(['p', 'alert', 'Couldn’t load these results.']);
  expect([button.localName, button.type, button.textContent]).toEqual(['button', 'button', 'Try again']);
  expect(body.built).toEqual([]);
  button.click();
  expect(body.queries().at(-1)).toBe(`?retry=${asked}`);
  await body.arrive();
  expect(body.built).toEqual(['failing']);
  expect(grid.children).toEqual([]);
  expect('data-exact-unloaded' in grid.attrs).toBe(false);
  end(body.owner);
  retries.length = 0;
});

test('a shown body with no retry label is marked unloaded and draws nothing', async () => {
  const plain = element('plain');
  const body = shown(plain);
  await body.fail();
  expect(plain.attrs['data-exact-unloaded']).toBe('');
  expect(plain.children).toEqual([]);
  end(body.owner);
  retries.length = 0;
});

// A page a server draws (`__exactRender`) holds each body shown at once, and its head preloads that body's module.
test('a render builds each body shown at once and names its plan node while it is on the page, and no other body', () => {
  const built = [];
  globalThis.__exactRender = true;
  try {
    const page = scope(() => {
      lv({}, 'shown', () => built.push('grid'), 7);
      lv({}, 'open', () => built.push('menu'), 9);
    });
    const row = scope(() => lv({}, 'shown', () => built.push('row'), 8));
    const again = scope(() => lv({}, 'shown', () => built.push('grid again'), 7));
    expect(built).toEqual(['grid', 'row', 'grid again']);
    expect(shownViews()).toEqual([7, 8]);
    end(row);
    expect(shownViews()).toEqual([7]);
    end(page);
    expect(shownViews()).toEqual([7]);
    end(again);
    expect(shownViews()).toEqual([]);
  } finally {
    delete globalThis.__exactRender;
  }
});

test("a page Bun draws preloads, before its root, the module of each body its render named that the build wrote", async () => {
  // A dist whose server bundle answers as build.mjs's `main-server.js` does, its render naming two shown bodies: one
  // whose module the build wrote (`.gen/views.json`), and one it did not. The build also wrote a module no body shows.
  const files = {
    'shell.html': '<!doctype html>\n<html lang="en">\n<meta charset="utf-8">\n<base href="/">\n<title>App</title>\n<meta name="viewport" content="width=device-width, initial-scale=1">\n<link rel="modulepreload" href="./app.js">\n<div id="exact-root"></div>\n<script type="module" data-entry src="./app.js"></script>\n',
    '.gen/views.json': '{"7":"view-e7-abc.js","9":"view-e9-def.js"}',
    // The analyzed sheet required by the renderer: here, no rules.
    '.gen/page-style.json': '[]',
    '.gen/server.js': [
      "globalThis.__start = async () => ({ activate: 'eager', policy: 'request', notfound: false, canSetStatus: false, language: null });",
      "globalThis.__render = async () => ({ root: '<div>grid</div>', hero: '', views: [7, 8], failed: [], time: 0, answers: '{}', pending: [], open: [], readers: [], instances: [], outstanding: false, continuing: false, scrollDocument: false, wake: [] });",
    ].join('\n'),
  };
  const read = (path) => {
    if (path in files) return Buffer.from(files[path]);
    throw Object.assign(new Error(`${path}: no such file`), { code: 'ENOENT' });
  };
  const render = renderer('/dist', { read });
  render.ahead = false;
  const { html } = await render('/');
  expect(html).toContain('<link rel="modulepreload" href="./view-e7-abc.js" fetchpriority="low"><div id="exact-root"><div>grid</div>');
  expect(html).not.toContain('view-e9-def.js');
  expect(html).not.toContain('./undefined');
});

// A deferred body that says what it shows while its module loads (`data-loading`) and after the module failed
// (`data-retry`, `data-retry-note`): its opening is never lost. Each module arrives or fails when the test says.
const slow = (e) => {
  const built = [];
  const tries = [];
  const load = (query) => new Promise((resolve, reject) => { tries.push({ query, resolve, reject }); });
  const owner = scope(() => lv(e, 'open', (m) => built.push(m.name), 1, load));
  const settle = async (how) => {
    globalThis.setTimeout = (f, ms) => (ms >= 1000 ? retries.push({ f, ms }) : realSetTimeout(f, ms));
    try {
      how(tries.at(-1));
      await turn();
    } finally {
      globalThis.setTimeout = realSetTimeout;
    }
  };
  return {
    built, owner, asked: () => tries.length, queries: () => tries.map((t) => t.query),
    fail: () => settle((t) => t.reject(new Error('the network went away'))),
    arrive: () => settle((t) => t.resolve({ name: e.id })),
  };
};
const STATES = { popover: 'auto', 'data-loading': 'Loading…', 'data-retry': 'Try again', 'data-retry-note': 'Something went wrong' };

test('a body that says what it shows while it loads opens at once with that, and shows itself once its module arrives', async () => {
  const menu = element('loading-menu', { ...STATES });
  const invoker = element('loading-menu-button', { popovertarget: 'loading-menu' });
  const body = slow(menu);
  press(invoker);
  expect(menu.open).toBe(true);
  expect(opens('loading-menu')).toBe(1);
  const [box] = menu.children;
  expect(box.attrs['data-exact-loading-state']).toBe('');
  const [status] = box.children;
  // The status is in the page before it says it is loading, so assistive technology hears the change; the element is
  // not busy, under which a screen reader may hold the status back.
  expect([status.localName, status.attrs.role, status.textContent]).toEqual(['p', 'status', '']);
  await turn();
  expect(status.textContent).toBe('Loading…');
  expect('aria-busy' in menu.attrs).toBe(false);
  await body.arrive();
  expect(body.built).toEqual(['loading-menu']);
  expect(menu.children).toEqual([]);
  expect(menu.open).toBe(true);
  end(body.owner);
  retries.length = 0;
});

test('a module that fails shows the failure with its retry, focused, which loads again and shows the body', async () => {
  const menu = element('failing-menu', { ...STATES });
  const invoker = element('failing-menu-button', { popovertarget: 'failing-menu' });
  const body = slow(menu);
  press(invoker);
  await body.fail();
  expect(menu.open).toBe(true);
  expect(menu.attrs['data-exact-unloaded']).toBe('');
  expect(menu.children).toHaveLength(1);
  const [box] = menu.children;
  expect(box.attrs['data-exact-unloaded-state']).toBe('');
  const [note, button] = box.children;
  expect([note.attrs.role, note.textContent]).toEqual(['alert', 'Something went wrong']);
  expect(button.textContent).toBe('Try again');
  expect(focused).toBe(button);
  expect('aria-busy' in menu.attrs).toBe(false);
  button.click();
  expect(body.queries()).toEqual(['', '?retry=1']);
  await body.arrive();
  expect(body.built).toEqual(['failing-menu']);
  expect(menu.children).toEqual([]);
  expect('data-exact-unloaded' in menu.attrs).toBe(false);
  end(body.owner);
  retries.length = 0;
});

test('a second press while it loads closes it, and its body is built once, shown at its next opening', async () => {
  const menu = element('twice-menu', { ...STATES });
  const invoker = element('twice-menu-button', { popovertarget: 'twice-menu' });
  const body = slow(menu);
  press(invoker);
  press(invoker);
  expect(menu.open).toBe(false);
  press(invoker);
  expect(menu.open).toBe(true);
  expect(menu.children.filter((c) => 'data-exact-loading-state' in c.attrs)).toHaveLength(1);
  expect(body.asked()).toBe(1);
  await body.arrive();
  expect(body.built).toEqual(['twice-menu']);
  expect(menu.children).toEqual([]);
  end(body.owner);
  retries.length = 0;
});

test('a held opening with only a retry opens on its failure; one with neither state stays shut, as before', async () => {
  const menu = element('held-menu', { popover: 'auto', 'data-retry': 'Try again' });
  const invoker = element('held-menu-button', { popovertarget: 'held-menu' });
  const body = slow(menu);
  press(invoker);
  expect(menu.open).toBe(false);
  await body.fail();
  expect(menu.open).toBe(true);
  expect(focused?.textContent).toBe('Try again');
  end(body.owner);
  const plain = element('plain-menu', { popover: 'auto' });
  const plainInvoker = element('plain-menu-button', { popovertarget: 'plain-menu' });
  const plainBody = slow(plain);
  press(plainInvoker);
  await plainBody.fail();
  expect([plain.open, plain.children]).toEqual([false, []]);
  end(plainBody.owner);
  retries.length = 0;
});

// Edge cases: an element open before the runtime ran, a failed menu reopened, focus handoff through
// fallback transitions, a loading state with no retry, and a menu's role while it has no items.
test('a popover the reader opened before the runtime ran shows its loading state, its failure, then its body', async () => {
  const menu = element('early-menu', { ...STATES });
  menu.open = true;
  const body = slow(menu);
  const [box] = menu.children;
  expect(box.attrs['data-exact-loading-state']).toBe('');
  await body.fail();
  const [failure] = menu.children;
  expect(failure.attrs['data-exact-unloaded-state']).toBe('');
  const retry = failure.children[1];
  expect(focused).toBe(retry);
  retry.click();
  await body.arrive();
  expect(body.built).toEqual(['early-menu']);
  expect(menu.children).toEqual([]);
  end(body.owner);
  retries.length = 0;
});

test('a failed menu reopened after its retries stopped shows its body once the fetch its press started brings it', async () => {
  const menu = element('reopened-menu', { ...STATES });
  const invoker = element('reopened-menu-button', { popovertarget: 'reopened-menu' });
  // The invoker's pointerdown starts the fetch (`lv`'s intent listener), before its opening.
  invoker.closest = () => invoker;
  const body = slow(menu);
  press(invoker);
  await body.fail();
  press(invoker);
  expect(menu.open).toBe(false);
  // The backoff has stopped: none of its timers fires.
  retries.length = 0;
  focused = invoker;
  press(invoker);
  expect(menu.open).toBe(true);
  expect(body.asked()).toBe(2);
  await turn();
  // Reopened with the focus on its invoker, the failure's retry takes it, as at the first failure.
  expect(focused?.textContent).toBe('Try again');
  await body.arrive();
  expect(body.built).toEqual(['reopened-menu']);
  expect(menu.children).toEqual([]);
  end(body.owner);
  retries.length = 0;
});

test("a failure leaves the focus of a reader who moved on, and a retry that has the focus hands it to the body's first item", async () => {
  const menu = element('focus-menu', { ...STATES });
  const invoker = element('focus-menu-button', { popovertarget: 'focus-menu' });
  const body = slow(menu);
  press(invoker);
  const elsewhere = made('button');
  focused = elsewhere;
  await body.fail();
  expect(focused).toBe(elsewhere);
  const retry = menu.children[0].children[1];
  retry.focus();
  const item = made('a');
  menu.querySelector = () => item;
  retry.click();
  await body.arrive();
  expect(body.built).toEqual(['focus-menu']);
  expect(focused).toBe(item);
  end(body.owner);
  retries.length = 0;
});

test('a loading state with no retry closes its element when its module fails, and shows again at its next opening', async () => {
  const menu = element('only-loading-menu', { popover: 'auto', 'data-loading': 'Loading…' });
  const invoker = element('only-loading-menu-button', { popovertarget: 'only-loading-menu' });
  const body = slow(menu);
  press(invoker);
  expect(menu.open).toBe(true);
  await body.fail();
  expect([menu.open, menu.children]).toEqual([false, []]);
  expect(menu.attrs['data-exact-unloaded']).toBe('');
  press(invoker);
  expect(menu.open).toBe(true);
  expect(menu.children[0].attrs['data-exact-loading-state']).toBe('');
  expect(body.asked()).toBe(2);
  await body.arrive();
  expect(body.built).toEqual(['only-loading-menu']);
  expect(menu.children).toEqual([]);
  end(body.owner);
  retries.length = 0;
});

test("a menu is a group while it shows its loading state or its failure, and a menu again once its items arrive", async () => {
  const menu = element('role-menu', { ...STATES, role: 'menu', 'aria-label': 'More options' });
  const invoker = element('role-menu-button', { popovertarget: 'role-menu' });
  const body = slow(menu);
  press(invoker);
  expect(menu.attrs.role).toBe('group');
  await body.fail();
  expect(menu.attrs.role).toBe('group');
  expect(menu.attrs['aria-label']).toBe('More options');
  menu.children[0].children[1].click();
  await body.arrive();
  expect(menu.attrs.role).toBe('menu');
  end(body.owner);
  retries.length = 0;
});

test('a reader who asked for less data fetches no body at idle, only once its invoker is pressed', async () => {
  const saved = Object.getOwnPropertyDescriptor(globalThis, 'navigator');
  Object.defineProperty(globalThis, 'navigator', { value: { connection: { saveData: true } }, configurable: true });
  try {
    const menu = element('lean-menu', { ...STATES });
    const invoker = element('lean-menu-button', { popovertarget: 'lean-menu' });
    const body = slow(menu);
    await turn();
    await turn();
    expect(body.asked()).toBe(0);
    press(invoker);
    expect(body.asked()).toBe(1);
    await body.arrive();
    expect(body.built).toEqual(['lean-menu']);
    end(body.owner);
  } finally {
    if (saved) Object.defineProperty(globalThis, 'navigator', saved);
    else delete globalThis.navigator;
    retries.length = 0;
  }
});

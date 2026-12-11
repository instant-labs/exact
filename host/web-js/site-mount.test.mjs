import { afterAll, expect, test } from 'bun:test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { applySiteBase, copyTree } from './glue.mjs';

// A mounted build (app.json's `host.web.base`, here `/demo/`) rewrites the runtime's URL boundaries (glue.mjs
// `applySiteBase`): the page's addresses carry the mount, and the app's routes and locations do not. The runtime as the
// build stages it (route-links.test.mjs), with the build's own rewrites applied, so a rewrite whose text the runtime no
// longer has fails here as it stops a mounted build. A link is followed in place by the app's routes with the mount
// taken off, at both of its entries: the router's click listener, and navigation/routes.js through `projectRoots`. A
// Back or Forward's address loses the mount the same way. `bun test ./host/web-js/site-mount.test.mjs`.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');
applySiteBase(join(staged, 'web-js'), here, '/demo/', []);
const rt = await import(join(staged, 'web-js', 'rt.js'));
const { routes, launch, router, x_top, x_depth } = rt;
// A document app's module installs the page scroll's hooks before its router starts (emit.rs, document-scroll.js).
(await import(join(staged, 'web-js', 'document-scroll.js'))).installDocumentScroll();

const saved = ['document', 'location'].map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)]);
afterAll(() => {
  for (const [name, was] of saved) was ? Object.defineProperty(globalThis, name, was) : delete globalThis[name];
});

// `item` lists its links; `doc` does not. The patterns are the app's, with no mount.
const table = [
  ['home', '/', -1, 0, 0],
  ['item', '/items/:id', -1, 0, 0, 0, -1, ['ai', 'com']],
  ['doc', '/docs/:page', -1, 0, 0],
  ['notfound', '', -1, 0, 1],
];

/** The router set up at the mount's root over a page of fake elements (route-links.test.mjs `page`): its click
 * listener, the slot, and what it gave the page's history to ask of a link and to move by (`connect`). */
function page() {
  routes(table);
  let click;
  const root = { contains: () => true, querySelector: () => null, firstElementChild: { dataset: { scrollrestoration: 'manual' } } };
  globalThis.location = { origin: 'https://site.test', href: 'https://site.test/demo/', pathname: '/demo/', search: '' };
  // An empty head, which the runtime keeps a view's head tags in after each commit (document.js `keepTags`).
  globalThis.document = {
    title: '',
    head: { querySelector: () => null, querySelectorAll: () => [], childNodes: [] },
    getElementById: () => root,
    addEventListener: (type, listener) => { if (type === 'click') click = listener; },
    querySelector: () => null,
    querySelectorAll: () => [],
  };
  const connected = {};
  const history = {
    connect(_root, _navigate, _say, _hostBack, hostGo, routeMatches, _wait, canonical) { Object.assign(connected, { hostGo, routeMatches, canonical }); },
    activate() {}, project() {}, apply() {}, holdLink: () => null, personScrolls: 0,
  };
  const slot = rt.sig(launch('/', []));
  router(slot, history);
  const press = (href) => {
    const link = { getAttribute: (name) => (name === 'href' ? href : null), href: new URL(href, location.href).href, dataset: {}, target: '', hasAttribute: () => false, closest: () => null, parentElement: null };
    const event = { target: { closest: () => link }, button: 0, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
    click(event);
    return event.defaultPrevented;
  };
  return { press, connected, top: () => x_top(slot.n.v).slice(1, 3), depth: () => x_depth(slot.n.v), visit: () => x_top(slot.n.v)[0] };
}

test('a click on a mounted link to a listed value moves the router in place, at the app\'s location', () => {
  const { press, top } = page();
  expect(press('/demo/items/ai')).toBe(true);
  expect(top()).toEqual(['item', '/items/ai']);
  expect(press('/demo/items/com?q=name')).toBe(true);
  expect(top()).toEqual(['item', '/items/com?q=name']);
});

test('a click on a mounted link to an unlisted value is left to the browser, and the router stays', () => {
  const { press, top, depth } = page();
  expect(press('/demo/items/statistics#prices')).toBe(false);
  expect(top()).toEqual(['home', '/']);
  expect(depth()).toBe(1);
});

test('a click on a link outside the mount is left to the browser, though its path is a route\'s', () => {
  const { press, top } = page();
  expect(press('/items/ai')).toBe(false);
  expect(press('/docs/anything')).toBe(false);
  expect(top()).toEqual(['home', '/']);
});

test('a click on a mounted link to any value of a route with no list moves the router in place', () => {
  const { press, top } = page();
  expect(press('/demo/docs/anything')).toBe(true);
  expect(top()).toEqual(['doc', '/docs/anything']);
});

test('the page\'s history asks the same rule of a link, with the mount taken off', () => {
  const { connected } = page();
  expect(connected.routeMatches('/demo/items/ai')).toBe(true);
  expect(connected.routeMatches('/demo/docs/anything')).toBe(true);
  expect(connected.routeMatches('/demo/items/statistics')).toBe(false);
  expect(connected.routeMatches('/items/ai')).toBe(false);
  expect(connected.canonical('/demo/items/ai#prices')).toBe('/demo/items/ai');
});

/** A Back or Forward as the page's history delivers it (navigation/history.js `delivery`): to the entry at `url`, which
 * holds `visit` when this page wrote it. */
const traversal = (url, from = null, visit = null) => ({ delivery: 1, from, visit, tab: '', url, beneath: [] });

test('a Back or Forward to a mounted address moves the router to the app\'s location, an unlisted value too', () => {
  const { connected, top } = page();
  connected.hostGo('/demo/items/com', traversal('/demo/items/com'));
  expect(top()).toEqual(['item', '/items/com']);
  connected.hostGo('/demo/items/statistics', traversal('/demo/items/statistics'));
  expect(top()).toEqual(['item', '/items/statistics']);
});

test('a Back to a mounted entry the page wrote returns to its visit, not a new one', () => {
  const { press, connected, top, depth, visit } = page();
  const home = visit();
  expect(press('/demo/items/ai')).toBe(true);
  connected.hostGo('/demo/', traversal('/demo/', visit(), home));
  expect([visit(), ...top(), depth()]).toEqual([home, 'home', '/', 1]);
});

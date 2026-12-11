import { afterAll, expect, test } from 'bun:test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { copyTree } from './glue.mjs';

// A route that lists its links (`links=`) follows in place only a link to a value it lists (router.js `follows`): a
// link to another value under its pattern is the browser's to load, fragment and all, since the server says what is
// there, another app's page or none. A route with no list follows every value, and a launch, the app's own verbs and
// Back take every value the pattern does. The runtime as the build stages it (touch-hover.test.mjs), with the router's
// own click listener in a page of fake elements. `bun test ./host/web-js/route-links.test.mjs`.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');
const rt = await import(join(staged, 'web-js', 'rt.js'));
const { routes, follows, launch, router, x_top, x_go, x_depth } = rt;
// A document app's module installs the page scroll's hooks before its router starts (emit.rs, document-scroll.js).
(await import(join(staged, 'web-js', 'document-scroll.js'))).installDocumentScroll();

const saved = ['document', 'location'].map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)]);
afterAll(() => {
  for (const [name, was] of saved) was ? Object.defineProperty(globalThis, name, was) : delete globalThis[name];
});

// `item` lists its links; `doc` does not; `late` is declared after `item` at the same shape, and never answers.
const table = [
  ['home', '/', -1, 0, 0],
  ['item', '/items/:id', -1, 0, 0, 0, -1, ['ai', 'com', 'a b']],
  ['late', '/items/:other', -1, 0, 0],
  ['doc', '/docs/:page', -1, 0, 0],
  ['none', '/none/:id', -1, 0, 0, 0, -1, []],
  ['notfound', '', -1, 0, 1],
];

test('a link to a listed value is followed in place, with a query or an escaped spelling', () => {
  routes(table);
  expect(follows('/items/ai')).toBe(true);
  expect(follows('/items/com?q=name')).toBe(true);
  expect(follows('/items/a%20b')).toBe(true);
});

test('a link to an unlisted value is not followed: it is the browser\'s, not a later route\'s or the notfound route\'s', () => {
  routes(table);
  expect(follows('/items/statistics')).toBe(false);
  expect(follows('/items/COM')).toBe(false);
  expect(follows('/items/statistics?q=name')).toBe(false);
  expect(follows('/none/ai')).toBe(false);
});

test('a route with no list follows every value, and a path no route declares is never followed', () => {
  routes(table);
  expect(follows('/docs/anything')).toBe(true);
  expect(follows('/')).toBe(true);
  expect(follows('/nowhere')).toBe(false);
});

test('the page shown is followed whatever its value, for a link to a fragment or another query of it', () => {
  routes(table);
  expect(follows('/items/.COM', '/items/.COM')).toBe(true);
  expect(follows('/items/.COM?q=name', '/items/.COM')).toBe(true);
  expect(follows('/items/statistics', '/items/.COM')).toBe(false);
  expect(follows('/items/statistics', '/items/ai')).toBe(false);
});

test('a launch and the app\'s own go take an unlisted value as the pattern does', () => {
  routes(table);
  const launched = launch('/items/.COM', []);
  expect(x_top(launched).slice(1, 3)).toEqual(['item', '/items/.COM']);
  const moved = x_go(launch('/', []), '/items/statistics');
  expect(x_top(moved).slice(1, 3)).toEqual(['item', '/items/statistics']);
});

/** The router set up at `/` over a page of fake elements, as a document app's that keeps its own scroll places, so a
 * move asks the page for no scroll: its click listener, and the slot. */
function page() {
  routes(table);
  let click;
  const root = { contains: () => true, querySelector: () => null, firstElementChild: { dataset: { scrollrestoration: 'manual' } } };
  globalThis.location = { origin: 'https://site.test', href: 'https://site.test/', pathname: '/', search: '' };
  // An empty head, which the runtime keeps a view's head tags in after each commit (document.js `keepTags`).
  globalThis.document = {
    title: '',
    head: { querySelector: () => null, querySelectorAll: () => [], childNodes: [] },
    getElementById: () => root,
    addEventListener: (type, listener) => { if (type === 'click') click = listener; },
    querySelector: () => null,
    querySelectorAll: () => [],
  };
  const history = { connect() {}, activate() {}, project() {}, apply() {}, holdLink: () => null, personScrolls: 0 };
  const slot = rt.sig(launch('/', []));
  router(slot, history);
  const press = (href) => {
    const link = { getAttribute: (name) => (name === 'href' ? href : null), href: new URL(href, location.href).href, dataset: {}, target: '', hasAttribute: () => false, closest: () => null, parentElement: null };
    const event = { target: { closest: () => link }, button: 0, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
    click(event);
    return event.defaultPrevented;
  };
  return { press, top: () => x_top(slot.n.v).slice(1, 3), depth: () => x_depth(slot.n.v) };
}

test('a click on a link to a listed value moves the router in place', () => {
  const { press, top } = page();
  expect(press('/items/ai?q=name')).toBe(true);
  expect(top()).toEqual(['item', '/items/ai?q=name']);
});

test('a click on a link to an unlisted value is left to the browser, and the router stays', () => {
  const { press, top, depth } = page();
  expect(press('/items/statistics#prices')).toBe(false);
  expect(top()).toEqual(['home', '/']);
  expect(depth()).toBe(1);
});

test('a click on a link to any value of a route with no list moves the router in place', () => {
  const { press, top } = page();
  expect(press('/docs/anything')).toBe(true);
  expect(top()).toEqual(['doc', '/docs/anything']);
});

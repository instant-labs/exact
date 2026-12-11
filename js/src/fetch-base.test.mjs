// js/src/fetch.js: the URL a data module's `fetch` hands the host. A render host answers the document base of the page
// it draws (door 12 `render-base`, upstream's `RenderWeb::url`) and no origin whose requests wait for the browser
// (`render-origin` is empty: the host answers the page's own origin itself, host/render `page_url.rs`). So a relative
// fetch resolves against the base as the browser's does, and a request to the page's origin, a bundled asset's among
// them, is sent rather than deferred; the host reads that asset from the app's files (host/render `executor.rs`). A
// host with no base refuses a relative fetch, as upstream.
// The prelude runs here as it runs on a host, with binary.js beside it and a host door that records each request.
import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8');
const [BINARY, FETCH] = [read('./binary.js'), read('./fetch.js')];

/** The prelude's `fetch` on a host that renders a page at `base` (`render` false: a host that renders none), and the
 * requests it sent. */
function realm(base, render) {
  const global = Object.create(globalThis);
  new Function('globalThis', BINARY)(global);
  new Function('globalThis', FETCH)(global);
  const sent = [];
  const host = (op, a, b) => {
    if (op === 1) { sent.push(JSON.parse(b)); return undefined; }
    if (op === 12 && a === 'render-origin') return render ? '' : undefined;
    if (op === 12 && a === 'render-base') return render ? base : undefined;
    return undefined;
  };
  const call = { id: 1, status: 'pending', tickets: [], mutation: false, tool: false };
  const no = () => false;
  global.__exact_fetch({
    nextId: (() => { let n = 0; return () => ++n; })(),
    host, binary: global.__exact_binary, journal() {}, runtimeLine() {}, pending: new Map(),
    work: { inModuleTurn: no, adopted() {}, landed() {} }, background: {}, timers: { left() {} }, abortHooks: null,
    bytesDoor: false, sockets: { socketOwner() {}, listenOwner() {} }, Response, FetchError: global.__exact_binary.FetchError,
    conflict: 'a mutation cannot both send on a socket and fetch', inOverlay: (what) => new Error(what),
    errors: { dispatching: no, quiet: (p) => p, quietReason: (e) => e, owner: () => null },
    current: () => call, inTurn: no, moving: no, initializing: no, afterReport: no, mapping: no, overlaying: no, secretEffect() {},
    storageError: (message, kind) => Object.assign(new Error(message), { kind }),
  });
  return { fetch: global.fetch, sent };
}

/** The URL the host is sent for `input`, or the error the fetch rejected with. The prelude hands a request to the host
 * within the call, and then its promise waits for the reply; one it refuses was never handed over. */
async function sentFor(base, input, init, render = true) {
  const { fetch, sent } = realm(base, render);
  const settled = fetch(input, init);
  if (sent.length) return { url: sent.map((r) => r.url) };
  try { await settled; } catch (refused) { return { refused }; }
  throw new Error('the fetch answered without a request');
}

const PAGE = 'https://site.test/a/b';

test('a rooted path resolves against the page the render host draws, and is sent though it is the page\'s origin', async () => {
  expect(await sentFor(PAGE, '/services/rpc/x')).toEqual({ url: ['https://site.test/services/rpc/x'] });
});

test('a relative path resolves against the page, as the browser resolves it against the document base', async () => {
  expect(await sentFor(PAGE, 'data.json')).toEqual({ url: ['https://site.test/a/data.json'] });
  expect(await sentFor('https://site.test/_exact/app/', 'data.json')).toEqual({ url: ['https://site.test/_exact/app/data.json'] });
});

test('an absolute URL is sent as written, and a scheme-relative one takes the page\'s scheme', async () => {
  expect(await sentFor(PAGE, 'https://site.test/x?q=1')).toEqual({ url: ['https://site.test/x?q=1'] });
  expect(await sentFor(PAGE, 'https://elsewhere.example/x')).toEqual({ url: ['https://elsewhere.example/x'] });
  expect(await sentFor(PAGE, '//elsewhere.example/x')).toEqual({ url: ['https://elsewhere.example/x'] });
});

test('a bundled asset is sent at the page\'s origin, where the host reads it from the app\'s files', async () => {
  expect(await sentFor(PAGE, '/assets/items/a.json')).toEqual({ url: ['https://site.test/assets/items/a.json'] });
});

test('a URL the page cannot resolve is refused, and never sent', async () => {
  const { refused } = await sentFor(PAGE, 'http://[');
  expect(refused?.kind).toBe('Network');
});

test('a render with no base, and a host that renders no page, refuse a relative fetch and send an absolute one', async () => {
  for (const render of [true, false]) {
    for (const path of ['/services/rpc/x', '/assets/items/a.json']) {
      const { refused } = await sentFor(undefined, path, undefined, render);
      expect(refused?.kind).toBe('Refused');
      expect(refused?.message).toContain('no document origin on this host');
    }
    expect(await sentFor(undefined, 'https://site.test/x', undefined, render)).toEqual({ url: ['https://site.test/x'] });
  }
});

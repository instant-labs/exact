import { loadOnce } from './load-once.js';

// Native modules on the web (@ref LLP 1024 D2–D5, D7; LLP 1067 D5): the host
// half of the app's module table. Loaded after first paint for an app with a
// module artifact (`./modules/index.js`, the app's `modules/web/`), whose
// exports are the table's names:
//
//   export const abi = 1;
//   export const roster = { "photo-editor": { snapshot: false } };
//   export function create(tag, element, propsJson, event, reply) → handle
//   export function setProps(handle, propsJson)   // throws: rejected, last kept
//   export function snapshot(handle, token)       // optional; unused here: the
//                                                 // page capture has every element
//   export function destroy(handle)
//
// `event(kind, payload)` takes the kernel's EventKind ordinals — press 0,
// change 1, hover 2, focus 3, blur 4, key 5, submit 6, load 7, message 8 —
// with a string payload for change, key and message and a boolean for hover.
//
// The node is the real custom element: this file defines each roster tag
// once (a reload reuses the definitions), and the module renders into the
// element it is given. Events are copied, checked against the instance's
// nonce, and dispatched after the batch that caused them, never inside it.
const PACKAGE_LIFETIME = true;
const ABI = 1;
// The runner's dispatch codes for EventKind ordinals 0–8 (hover: over 2, off 3).
const DISPATCH = [0, 1, 2, 4, 5, 6, 7, 8, 9];
const NAMES = ['press', 'change', 'hover', 'focus', 'blur', 'key', 'submit', 'load', 'message'];

// The app's module artifact, loaded once for the page: its views' table
// here, and its `later(request)` for `native.later` (pageNative, below).
const artifactUrl = () => new URL('./modules/index.js', document.baseURI).href;
const fetched = () => loadOnce(globalThis.exact, 'nativeArtifact', () => new Promise((resolve, reject) => {
  const attempt = globalThis.exact.nativeAttempt ?? 0;
  globalThis.exact.nativeAttempt = attempt + 1;
  const url = new URL(artifactUrl());
  // Failed module fetches are cached by the browser too: a retry gets a fresh
  // URL. A late answer to an attempt that timed out settles nothing.
  if (attempt) url.searchParams.set('exact-native-retry', attempt);
  const timer = setTimeout(() => reject(new Error(`the module artifact ${url} did not load in 10 s`)), 10000);
  // A dynamic import, not an injected inline script, which a page whose
  // `script-src` is `'self'` refuses (CSP Level 3).
  import(url.href).then(
    table => { clearTimeout(timer); if (typeof table.dispatched === 'function') globalThis.exact.dispatched = table.dispatched; if (typeof table.failed === 'function') globalThis.exact.failed = table.failed; resolve(table); },
    error => { clearTimeout(timer); reject(new Error(`the module artifact ${url} did not load: ${error?.message ?? error}`)); });
}));
// A rendered JavaScript page's capture script may still be loading the artifact (web-js/capture.js `nativeLoad`).
// A load begun then would share its fetch, so one failure would be both's and nothing would ask again. This waits
// for that load instead, as long as for a load of its own, then takes the module it connected or loads from a fresh
// URL: that load failed, or is given up.
const artifact = () => globalThis.exact.nativeArtifact || !globalThis.exact.nativeLoad ? fetched() : new Promise(done => {
  const timer = setTimeout(() => { globalThis.exact.nativeAttempt ||= 1; done(); }, 10000);
  const settled = () => { clearTimeout(timer); done(); };
  globalThis.exact.nativeLoad.then(settled, settled);
}).then(fetched);

// The artifact itself, for the page module's hatches (LLP 1075.003.000).
globalThis.exact.nativeModule = artifact;

// `packages` (the JS target's views.js, LLP 1133.001 D1): the tags a package
// serves, each made by its extension's implementation in the session, never
// by the app's artifact, which such a tag does not load.
globalThis.exact.nativeHost = ({ dispatch, log, packages = null }) => {
  let table = null, failure = null, nonce = 0, loaded = null;
  const loads = {};
  const waiting = new Set();
  const defines = (globalThis.exact.nativeDefines ??= { count: 0 });
  const say = (line) => { log(`native ${line}`); };
  const url = artifactUrl();
  const define = (tag) => { if (!customElements.get(tag)) { customElements.define(tag, class extends HTMLElement {}); defines.count += 1; } };
  const load = () => loadOnce(loads, 'table', () => artifact().then((m) => {
    if (m.abi !== ABI) throw Object.assign(new Error(`module ABI ${m.abi}, host ABI ${ABI}`), { state: 'unavailable' });
    if (!m.roster || typeof m.create !== 'function' || typeof m.setProps !== 'function' || typeof m.destroy !== 'function') {
      throw Object.assign(new Error(`${url} is not a module table (abi, roster, create, setProps, destroy)`), { state: 'unavailable' });
    }
    for (const tag of Object.keys(m.roster)) define(tag);
    table = m;
    say(`loaded ${url}: ${Object.keys(m.roster).join(', ')} (abi ${m.abi})`);
  }), (error) => {
    failure = error;
    say(`unavailable: ${error.message}`);
  }).finally(() => { for (const el of waiting) attachNow(el); waiting.clear(); });

  function fail(st, state, error) {
    st.state = state; st.error = error;
    say(`${st.name} #${st.id}: ${state}: ${error}`);
  }
  // The element's events, checked against its nonce and dispatched after the batch that caused them.
  function events(el, st, mine) {
    const live = () => st.nonce === mine && !st.destroyed;
    return { live, event(kind, payload) {
      const text = payload == null ? null : String(payload);
      if (!live()) { say(`${st.name} #${st.id}: dropped ${NAMES[kind] ?? kind} from nonce ${mine} after destroy`); return; }
      if (!Number.isInteger(kind) || kind < 0 || kind > 8) { say(`${st.name} #${st.id}: refused event kind ${kind}`); return; }
      const code = kind === 2 ? (text === 'true' ? 2 : 3) : DISPATCH[kind];
      // After the batch in flight: a module never re-enters `apply`.
      queueMicrotask(() => {
        if (!live()) { say(`${st.name} #${st.id}: dropped ${NAMES[kind]} from nonce ${mine} after destroy`); return; }
        globalThis.exact.ready.then(() => { if (live()) dispatch(el, code, kind === 1 || kind === 5 || kind === 8 ? (text ?? '') : null); }, () => {});
      });
    } };
  }
  // Props replace the whole aggregate; a refusal keeps the last accepted.
  function observe(el, st, live, set) {
    const update = () => {
      const next = el.getAttribute('data-nativeviewprops') ?? '{}';
      if (next === st.props || !live()) return;
      try { set(next); st.props = next; if (st.state === 'error') { st.state = 'ready'; delete st.error; } }
      catch (error) { fail(st, 'error', `props refused: ${error?.message ?? error}`); }
    };
    st.observer = new MutationObserver(update);
    st.observer.observe(el, { attributes: true, attributeFilter: ['data-nativeviewprops'] });
    if (PACKAGE_LIFETIME && st.package) update(); // Props may have changed while the factory loaded.
  }
  function attachNow(el) {
    const st = el.exactNative;
    if (!st || st.destroyed) return;
    if (failure) return st.missingFactory ? fail(st, 'error', st.missingFactory) : fail(st, failure.state ?? 'unavailable', failure.message);
    // The name is a table key, checked again on plan bytes (D2, D5).
    if (!/^[a-z][a-z0-9_]*(-[a-z][a-z0-9_]*)+$/.test(st.name)) return fail(st, 'error', `refused module name ${JSON.stringify(st.name)}`);
    if (!Object.hasOwn(table.roster, st.name)) return fail(st, 'error', st.missingFactory ?? `the module artifact has no factory for ${st.name}`);
    const mine = ++nonce;
    st.nonce = mine;
    const { live, event } = events(el, st, mine);
    // The browser composites every module element into the page capture, so
    // the web never asks for a snapshot; a reply is accepted and unused.
    const reply = () => {};
    const props = el.getAttribute('data-nativeviewprops') ?? '{}';
    try { st.handle = table.create(st.name, el, props, event, reply); }
    catch (error) { st.nonce = 0; return fail(st, 'error', `create refused: ${error?.message ?? error}`); }
    st.props = props; st.state = 'ready'; delete st.error;
    say(`${st.name} #${st.id}: ready`);
    observe(el, st, live, (next) => table.setProps(st.handle, next));
  }
  // A package's view: its props as an object, its events by name.
  function attachPackage(el) {
    const st = el.exactNative;
    define(st.name);
    const mine = ++nonce;
    st.nonce = mine;
    const { live, event } = events(el, st, mine);
    if (PACKAGE_LIFETIME) st.package = true;
    const handlers = Object.fromEntries(NAMES.map((name, kind) => [name, (payload) => event(kind, payload)]));
    // An event the package declares beyond the nine (LLP 1133.021 §9 item 2)
    // rides the message kind; the plan's handler decodes its arguments.
    handlers.emit = (name, ...args) => event(8, JSON.stringify({ 'exact:event': String(name), args }));
    const props = el.getAttribute('data-nativeviewprops') ?? '{}';
    return Promise.resolve().then(() => packages.make(st.name, { element: el, props: JSON.parse(props), events: handlers, view: st.id })).then((handle) => {
      if (!live()) { handle?.destroy?.(); return; }
      st.handle = handle; st.package = true; st.props = props; st.state = 'ready'; delete st.error;
      say(`${st.name} #${st.id}: ready (a package's view)`);
      observe(el, st, live, (next) => handle.setProps?.(JSON.parse(next)));
    }, (error) => { if (PACKAGE_LIFETIME && !live()) return; st.nonce = 0; fail(st, 'error', `create refused: ${error?.message ?? error}`); });
  }
  return {
    attach(el) {
      if (PACKAGE_LIFETIME && el.exactNative.destroyed) return;
      say(`${el.exactNative.name} #${el.exactNative.id}: loading`);
      if (packages?.serves(el.exactNative.name)) return attachPackage(el);
      if (!loaded || failure) { failure = null; loaded = load(); }
      if (table) attachNow(el); else waiting.add(el);
      return loaded;
    },
    destroy(el) {
      const st = el.exactNative;
      waiting.delete(el);
      if (!st || !st.nonce) return;
      st.nonce = 0; st.observer?.disconnect();
      try { if (st.package) st.handle?.destroy?.(); else table.destroy(st.handle); } catch (error) { say(`${st.name} #${st.id}: destroy threw ${error?.message ?? error}`); }
      say(`${st.name} #${st.id}: destroyed`);
    },
    get loaded() { return loaded ?? Promise.resolve(); },
  };
};

// The same artifact answers `native.later` on the page (LLP 1067 D5), where
// the browser's own capabilities are: an optional export
//
//   export async function later(request) → reply   // JSON in, JSON out
//   export function connect({ changed, agent, now }) // optional: announce a
//                                                   // device topic (LLP 1016.002);
//                                                   // `agent`: substitute device
//                                                   // input (LLP 1067.000 Q7);
//                                                   // `now()`: the page's clock,
//                                                   // the agent's under the agent,
//                                                   // the time since navigation
//                                                   // until a rendered page's
//                                                   // runtime has loaded
//   export function dispatched({ name, input, start, end }) // optional (EXACT):
//                                                   // each event dispatch that ran an
//                                                   // action: the first action's name,
//                                                   // the event's `timeStamp` and when
//                                                   // its commit began and ended, on
//                                                   // the performance clock (events.js
//                                                   // `on`; the capture script or the
//                                                   // artifact's load links it)
//   export function failed({ kind, name, source, code, kept }) // optional
//                                                   // (EXACT): each failed ask the page
//                                                   // shows, a resource's or a
//                                                   // mutation's, never its arguments
//                                                   // (resources.js `failedAsk`)
//
// Connected after first paint, independently of whether anything calls later.
globalThis.exact.pageNative = async (present, { changed, ready, generation, agent = false, now = () => performance.now() }) => {
  if (!present) throw new Error('this app has no module artifact (modules/web/index.js) to answer native.later');
  let module;
  try { module = await artifact(); } catch (error) { globalThis.exact.nativeFlush?.(false); throw error; }
  const topics = new Map();
  let scheduled = null;
  function drain() {
    if (scheduled !== null) clearTimeout(scheduled);
    scheduled = null;
    if (!ready()) return;
    const pending = [...topics]; topics.clear();
    for (const [topic, owner] of pending) if (owner === generation()) changed(topic);
  }
  const announce = (topic) => {
    topics.set(String(topic), generation());
    // Like the native host's wake: enqueue during the producer's turn and
    // drain once on the host's next turn, one commit per distinct topic.
    if (scheduled === null) scheduled = setTimeout(drain, 0);
  };
  // A rendered JavaScript page connects the module before its runtime loads
  // (web-js/capture.js), so `connect` runs once for the page: the session
  // takes that connection, and first the topics announced before it. A module
  // connected here heard no act that the runtime dispatches a copy of
  // (web-js/page-checkpoint.js `early`), so its `replayed()` is false.
  const early = globalThis.exact.nativeTopics;
  if (early) {
    globalThis.exact.nativeChanged = announce;
    for (const topic of early) announce(topic);
    early.clear();
  } else {
    module.connect?.({ agent, now, changed: announce, replayed: () => false });
    globalThis.exact.nativeConnected = true;
    globalThis.exact.nativeFlush?.();
  }
  const decoder = new TextDecoder();
  return {
    drain,
    // A request body (base64 JSON, as the kernel sends it) to the reply's JSON.
    async later(body) {
      if (typeof module.later !== 'function') throw new Error('the module artifact exports no later(request)');
      const request = JSON.parse(decoder.decode(Uint8Array.from(atob(body ?? ''), (c) => c.charCodeAt(0))));
      return JSON.stringify((await module.later(request)) ?? null);
    },
  };
};

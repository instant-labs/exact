// @ref LLP 1153 D5 — the browser's "scroll to the fragment" (HTML: find a potential indicated element, scroll it into
// view, move the sequential focus navigation starting point to it), made by the runtime once a route's data has
// arrived: an Exact page's content comes after load, so the browser's own step finds nothing. The element is looked
// for in the visit's own route, since a route retained beneath may hold the same `id`; it is held at the start while
// the route's pictures load, as a browser holds its fragment in view while its document loads. Both web runtimes load
// this module at a fragment's first scroll: the JS target's router.js, which decides when, and the wasm host's glue.js,
// which runs the runner's `scrollToFragment`. `arm` comes with the router change that asks for a scroll, `scroll` once
// the data has settled, and `cancel` with the app's own `scrollIntoView`, which wins.

import { visitOf } from "./navigation.js";

let armed = null, held = null, navigation;
// Where each history entry (navigation.js's `exact`) left the scrollers it moved: what Back or Forward between two
// fragments of one visit puts back, as the browser restores a traversed entry's scroll position. Weak references
// let removed routes go; one reference per element lets later scroll events update its place in the entry.
const kept = new Map(), references = new WeakMap(), state = () => navigation?.entry ?? globalThis.history?.state, entry = () => state()?.exact;
const reference = el => references.get(el) ?? references.set(el, new WeakRef(el)).get(el);
// A plain-window document app's places (`route`) outlive the document: the document's offsets by the Navigation API's
// entry key, which a reload keeps where navigation.js's indices start again, read from the session at load and written
// there as the page hides, so Back after a reload still puts the page back where its entry left it.
const PLACES = "exact.places", placeKey = () => globalThis.navigation?.currentEntry?.key ?? null;
const places = (() => { try { return new Map(JSON.parse(globalThis.sessionStorage?.getItem(PLACES) ?? "[]")); } catch { return new Map(); } })();
function place(at = document.scrollingElement) {
  const key = placeKey();
  if (key === null || !at) return;
  places.delete(key);
  places.set(key, [at.scrollTop, at.scrollLeft]);
}
globalThis.addEventListener?.("pagehide", () => {
  place();
  try { globalThis.sessionStorage?.setItem(PLACES, JSON.stringify([...places].slice(-100))); } catch {}
});
/** A history push discards the forward entries, including the index it writes (navigation.js). */
export function forget(from) { for (const k of kept.keys()) if (k >= from) kept.delete(k); }
addEventListener("scroll", e => {
  if (held?.restore?.() || navigation?.syncingTarget) return;
  const at = entry(), el = e.target === document ? document.scrollingElement : e.target;
  if (at == null || !(el instanceof Element)) return;
  (kept.get(at) ?? kept.set(at, new Map()).get(at)).set(reference(el), [el.scrollTop, el.scrollLeft]);
  if (el === document.scrollingElement) place(el);
}, { capture: true, passive: true });
// Loaded once a plain-window document app's router starts, the entry shown keeps the place the reader is at, scrolled or not.
if (entry() != null && document.scrollingElement && !kept.has(entry())) {
  kept.set(entry(), new Map([[reference(document.scrollingElement), [document.scrollingElement.scrollTop, document.scrollingElement.scrollLeft]]]));
}

/** The route of `visit`: the element bound to `visit` by `data-exact-visit`, falling back to an unvisited element
 * keyed by it that is not a navigation root. A page with no navigation root is the route of the visit on top, the
 * only one its runtime asks for, as a website's page is the route of its location. */
function route(root, visit) {
  const want = String(visit);
  let fallback = null;
  for (const el of root?.querySelectorAll("[navigationKey]") ?? []) {
    if (el.hasAttribute("navigationBack") || el.hasAttribute("data-exiting")) continue;
    const v = visitOf(el);
    if (v != null) {
      if (String(v) === want) return el;
    } else if (!fallback && el.getAttribute("navigationKey") === want) {
      fallback = el;
    }
  }
  return fallback ?? (root?.querySelector("[navigationBack]") ? null : root);
}
const instant = { block: "start", inline: "nearest", behavior: "instant" };
const snap = (el, top, left) => el && (Math.abs(el.scrollTop - top) > 0.5 || Math.abs(el.scrollLeft - left) > 0.5) && el.scrollTo({ top, left, behavior: "instant" });
/** Whether `r` is a document app's route (`route`), whose scroller is the document when no `scroll document` owns it. */
const isDocument = r => !r.hasAttribute("navigationKey");
const manual = el => (el.$list ? el.$list.manual : el.dataset?.scrollrestoration === "manual");
const manualRoute = r => manual(r) || (isDocument(r) && !!r.firstElementChild && manual(r.firstElementChild));
const scrolls = el => el && (el.scrollTop || el.scrollLeft || el.scrollHeight > el.clientHeight || el.scrollWidth > el.clientWidth);
/** Every element in the route that scrolls or is scrolled. */
const inside = r => [r, ...r.querySelectorAll("*")].filter(scrolls);
/** What a scroll to an element of the route can move: those, the route's ancestors that scroll, and the document's. */
function scrollers(r) {
  const out = [document.scrollingElement];
  for (let el = r.parentElement; el; el = el.parentElement) if (el !== document.scrollingElement && scrolls(el)) out.push(el);
  return [...out, ...inside(r)];
}
function keep(r, at = entry()) {
  if (at != null) kept.set(at, new Map(scrollers(r).map(el => [reference(el), [el.scrollTop, el.scrollLeft]])));
}
/** The fragment of a location: everything after its first `#`. */
const fragmentOf = url => { const at = url?.indexOf("#") ?? -1; return at < 0 ? "" : url.slice(at + 1); };
/** Whether the history entry shown is still `visit` at `fragment` (navigation.js writes `id` and `url`). */
export const shows = (visit, fragment, s = state()) => !s || (s.id === visit && fragmentOf(s.url) === fragment);
/** The fragment percent-decoded, then UTF-8 decoded without BOM or fail (HTML, "find a potential indicated element"). */
const decoded = fragment => {
  try { return decodeURIComponent(fragment.replace(/%(?![0-9a-f]{2})/gi, "%25")); } catch { return null; }
};
const byId = (r, id) => id ? [...r.querySelectorAll("[id]")].find(el => el.id === id && !el.closest("[data-exiting]")) ?? null : null;

/** Bind the history owner so scroll events record each entry's place before the first fragment scroll runs. */
export function bind(person) { navigation = person; }

/** A router change asked for a scroll to its top's fragment (`op`: its `top`, `fragment` and `activation`; `traversal`
 * when the browser's Back or Forward made it, `pushed` when it pushed a history entry of the visit, navigation.js;
 * `since`, the person's scrolls when it was made). A pushed entry keeps where the one it left had the route; a scroll
 * by the person since (`person.personScrolls`, counted by navigation.js from the page's start) cancels it, and the
 * hold of an earlier one ends. */
export function arm(root, op, person) {
  navigation = person;
  const r = route(root, op.top), at = entry();
  if (op.pushed && r && at != null) {
    keep(r, at - 1);
  }
  held?.abort();
  armed = { visit: op.top, fragment: op.fragment, activation: op.activation, traversal: !!op.traversal, since: op.since ?? person.personScrolls, person, place: op.traversal ? placeOf(at) : null };
}
/** The place entry `at` left its scrollers at, taken as a traversal arms: the browser's own restore, and the clamps of a
 * page still arriving, scroll before the traversal's scroll is made, and would be kept as the entry's. A document app's
 * entry that the session's kept map lost to a reload has the document's place from the session's storage. */
function placeOf(at) {
  const own = new Map(kept.get(at)), key = placeKey(), page = document.scrollingElement;
  if (page && key !== null && places.has(key) && !own.has(reference(page))) own.set(reference(page), places.get(key));
  return own;
}
/** The app's own scroll: a fragment's scroll held gives way, and with `pending` (a `scrollIntoView`) one not yet made. */
export function cancel(pending = true) { held?.abort(); if (armed && pending) armed.authored = true; }

/** A retained visit traversed to the very URL already shown: the router need not emit a change. */
export function traverse(root, op, person, log) {
  const fragment = fragmentOf(op.url);
  arm(root, { ...op, fragment, traversal: true, pushed: false, since: person.personScrolls }, person);
  scroll(root, op.top, fragment, log);
}

function holding() {
  held?.abort();
  const h = held = new AbortController();
  h.signal.addEventListener("abort", () => { if (held === h) held = null; }, { once: true });
  return h;
}

/** Hold `target` at the start of its scrollers while `r`'s pictures load, until the person scrolls, it leaves, or the
 * entry shown is no longer `visit` at `fragment`. */
function hold(r, target, visit, fragment, person) {
  const loading = () => [...r.querySelectorAll("img")].some(img => !img.complete);
  held?.abort();
  if (!loading()) return;
  const h = holding(), since = person?.personScrolls, again = () => {
    if (!target.isConnected || person?.personScrolls !== since || !shows(visit, fragment)) return h.abort();
    target.scrollIntoView(instant);
    keep(r);
    if (!loading()) h.abort();
  };
  for (const type of ["load", "error"]) r.addEventListener(type, again, { capture: true, signal: h.signal });
}

/** Scroll `visit`'s route to `fragment` for the router change armed with `activation`: the element with that id, else
 * its decoded id, at the start of every scroller above it and the starting point of the next Tab; `top`, or no such
 * element, the route's top. A traversal puts back where its history entry left the route, or leaves it where it is. */
export function scroll(root, visit, fragment, log, activation) {
  const was = armed && (activation != null ? armed.activation === activation : armed.visit === visit && armed.fragment === fragment) ? armed : null;
  if (was) armed = null;
  // Sync CSS `:target` now that the route's content has mounted (even if scrolling was cancelled or restored).
  (was?.person ?? navigation)?.syncTarget?.();
  if (was?.authored) return log(`fragment #${fragment}: the app's own scrollIntoView took its place`);
  if (was && was.person.personScrolls !== was.since) return log(`fragment #${fragment}: the person scrolled first; the route stays where it is`);
  const r = route(root, visit);
  if (!r) return log(`fragment #${fragment}: no route of visit ${visit} is on the page`);
  if (was?.traversal) {
    if (isDocument(r) && manualRoute(r)) return log(`fragment: the page keeps its own place (scroll-restoration="manual")`);
    const at = entry(), left = was.place ?? placeOf(at), since = was.person?.personScrolls;
    const ownsPage = () => was.person?.places?.owns();
    const live = ref => {
      const el = ref.deref();
      // Skip the page's own place where the JS target's runtime puts it back (document-scroll.js `Places`)
      if (el === document.scrollingElement && ownsPage()) return null;
      return el?.isConnected && (el === document.scrollingElement || r.contains(el) || el.contains(r)) ? el : null;
    };
    if (![...left.keys()].some(live)) { held?.abort(); return; }
    const h = holding();
    const restore = h.restore = () => {
      if (h.signal.aborted) return false;
      if (!r.isConnected || entry() !== at || !shows(visit, fragment) || was.person?.personScrolls !== since) { h.abort(); return false; }
      for (const [ref, [top, x]] of left) snap(live(ref), top, x);
      kept.set(at, new Map(left));
      place();
      return true;
    };
    // Chrome may keep aligning its own fragment until the document finishes loading. Those scrolls must neither
    // replace the saved place nor outlive this activation's cancellation by navigation or authored/user scrolling.
    restore();
    const settled = () => requestAnimationFrame(() => requestAnimationFrame(() => { if (restore() && document.readyState === "complete") h.abort(); }));
    addEventListener("hashchange", restore, { signal: h.signal });
    addEventListener("load", settled, { once: true, signal: h.signal });
    settled();
    return;
  }
  const id = fragment && decoded(fragment), target = fragment ? byId(r, fragment) ?? byId(r, id) : null;
  if (target) {
    target.scrollIntoView({ block: "start", inline: "nearest" });
    if (shows(visit, fragment)) keep(r);
    hold(r, target, visit, fragment, was?.person);
    // The starting point: the target takes the focus, as the next Tab and a screen reader start from it, with no focus
    // ring, as a browser's own scroll to a fragment draws none. A field the person is typing in keeps it.
    if (document.activeElement?.matches?.("input, textarea, select, [contenteditable]")) return;
    if (!target.matches("a[href], button, input, select, textarea, [tabindex], [contenteditable]")) {
      if (target.exactAuthoredTabIndex === undefined) target.exactAuthoredTabIndex = null;
      target.setAttribute("tabindex", "-1");
      target.addEventListener("blur", () => target.removeAttribute("tabindex"), { once: true });
    }
    target.focus({ preventScroll: true, focusVisible: false });
    return;
  }
  if (fragment && id?.toLowerCase() !== "top") log(`fragment #${fragment}: no element in the route of visit ${visit} has that id; the route goes to its top`);
  if (!fragment) return arrive(r);
  for (const el of inside(r)) snap(el, 0, 0);
  r.scrollIntoView(instant);
  keep(r);
}

/** No fragment (D5.1): each scroller in the route starts over, at the offsets its `scrollTop` and `scrollLeft` give
 * (`$scrollTop`, which tree.js and the wasm host's views.js keep), the end of a list that opens there, else its start;
 * one under `scroll-restoration="manual"` stays where it is. A page that scrolls the document starts it over the same
 * way; any other route is brought into view, as for `#top`. A JS target's list says its options on `$list`; every other
 * scroller, the wasm host's list too, as `data-scrollrestoration` and `data-scrollstart`. */
function arrive(r) {
  if (isDocument(r) && manualRoute(r)) return;
  for (const el of inside(r)) {
    if (manual(el)) continue;
    if (el.$list ? el.$list.opensAtEnd : el.dataset?.scrollstart === "end") {
      const cs = globalThis.getComputedStyle?.(el), f = cs?.flexDirection || "";
      const x = el.$list ? el.$list.axis === "x" : f[0] === "r" || (f[0] !== "c" && el.scrollWidth > el.clientWidth && el.scrollHeight <= el.clientHeight);
      // CSS flex-direction values containing "-" are row-reverse and column-reverse.
      const rev = (x && cs?.direction === "rtl") !== f.includes("-");
      const len = x ? el.scrollWidth : el.scrollHeight, max = Math.max(0, len - (x ? el.clientWidth : el.clientHeight));
      if (Math.abs((x ? el.scrollLeft : el.scrollTop) - (rev ? -max : max)) > 0.5) el.scrollTo({ [x ? "left" : "top"]: rev ? -len : len, behavior: "instant" });
    } else snap(el, el.$scrollTop ?? 0, el.$scrollLeft ?? 0);
  }
  const shown = "[data-scrolldocument=\"true\"]:not([data-exact-offpage]), [data-exact-page-scroller]";
  const page = r.matches(shown) ? r : r.querySelector(shown);
  // A plain-window document app's page starts the document over, at its root's `scrollTop=`.
  if (!page && isDocument(r)) snap(document.scrollingElement, r.$scrollTop ?? r.firstElementChild?.$scrollTop ?? 0, r.$scrollLeft ?? r.firstElementChild?.$scrollLeft ?? 0);
  else if (!page) r.scrollIntoView(instant);
  else if (!manual(page)) snap(document.scrollingElement, page.$scrollTop ?? 0, page.$scrollLeft ?? 0);
  keep(r);
}

// The wasm host loads this module by a script tag (glue.js `loadAfterPaint`), which finds it here.
(globalThis.exact ??= {}).fragment = { arm, bind, scroll, cancel, shows, forget, traverse };

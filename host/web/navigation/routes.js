import { childrenOf, getAttr, hasAttr, leaving, live, liveChildren, viewChildren, viewParent } from "./lists.js";
import { placeTabBar, inFlow } from "./tab-bar.js";
import { fold, launched, onFold, launchLocation, launchVisits } from "./environment.js";
import { contentScroller, offerPage, projected } from "./page-scroll.js";
import { agentParameters, editQuery } from "../agent-parameters.js";
import { inertAncestor } from "./layers.js";
import { popoverObservation } from "./popover.js";
import { forgetDetent, inspectorColumn, selectedDetent, sheetsLeft, slideAway, slidesEnd, stackSheets, watchSheetDismiss } from "./sheet-stack.js";
import { applySplitRow, captureSplitRow, clearPendingRow, detailRows, findPushingList, hasRowOwner, isListRow as isSplitListRow, markSplitRows, planSplit, resetSplits, setSplitOracle, updateSplitPlaceholder } from "./split.js";
import { placeEdge } from "./split-motion.js";
import { routePopover } from "./route-popovers.js";
import { drop, own } from "./inputs.js";
import { knowsPopoverOpen } from "./facts.js";
import { placeOf } from "./history-replace.js";
import { linkDestination } from "./urls.js";
import { contains, descendantsWithId, treeWatch, withId } from "./watch.js";
import { pop, queue, settled, commit, delivery, entryShown, entryBeneath, entryFor, settling as isSettling, returning as isReturning, carries, applied, popstate, reset as resetHistory, travel, ran as delivered, syncTarget, isSyncingTarget } from "./history.js";
// @ref LLP 1038 D6/D7/D11 — host projection and the last committed URL.
const AGENT_ADMITTED = true; // false in a release, as the release gate writes it (agent-gate.mjs, LLP 1069.007 D2)
// @ref LLP 1047.002 D2.1 — the behaviours that act only on what a plan makes: a tablist's panels and the sidebar, a
// split's list, a presented route (its frame, its slide down and Escape), a route's app bar, a clear bar. The JS
// target's build writes false each one its plan cannot make (navigation.flag), and the bundler drops its code: what an
// `if` or `&&` on the constant guards, not the body of a loop over `FLAG ? items : []`, which it keeps. The hourly
// conformance check fails a page holding what a left-out behaviour acts on (conform-cut.mjs `LEFT_OUT`).
const NAV_ROOTS = true, TABS = true, SPLITS = true, SHEETS = true, BARS = true, CLEAR_BARS = true;
let last = null, refused = new WeakMap();
// The tabpanels each root last hid or showed (one it stops naming shows again); the keys of the stack it last showed.
let managed = new WeakMap(), shown = new WeakMap();
let root, navigate, log, hostBack, hostGo, routeMatches = () => false, canonicalOf = (location) => location;
let pressedLink = null, heldLink = null, reportedLinkPop = false, duplicateIds = new WeakMap(), pressing = null;
// A drive names test ids, so only a build that admits the agent reports a repeated one (LLP 1069.007 D2).
// Bound inspection by the walks it makes, including when an agent holds time still. Each walks every test id on the
// page, so a root spends none while fewer than two routes under it could repeat one. A repeat starts only where a
// route or a test id arrives, leaves or is rewritten, or a view's exit starts or ends (watch.js), so a projection with
// none, such as a keystroke's, reads nothing.
function inspectTestIds(root, log) {
  let inspection = duplicateIds.get(root);
  if (!inspection) duplicateIds.set(root, inspection = { left: 32, reported: new Set(), at: null, routesAt: null, multi: false });
  if (!NAV_ROOTS || inspection.left === 0) return;
  const watch = treeWatch(root);
  const routesAt = watch.generation("navigationKey", "navigationBack", "data-exiting");
  if (inspection.routesAt !== routesAt) {
    inspection.routesAt = routesAt;
    let liveRoutes = 0;
    for (const el of watch.carrying("navigationKey")) {
      if (!hasAttr(el, "navigationBack") && live(el) && ++liveRoutes >= 2) break;
    }
    inspection.multi = liveRoutes >= 2;
  }
  if (!inspection.multi) return;
  const at = routesAt + watch.generation("data-testid");
  if (inspection.at === at) return;
  inspection.at = at;
  inspection.left--;
  const seen = new Map();
  for (const el of root.querySelectorAll('[data-testid]')) {
    const route = el.closest('[navigationKey]');
    if (!route || route.hasAttribute('navigationBack') || !live(el)) continue;
    const id = el.getAttribute('data-testid');
    if (!id) continue;
    if (seen.has(id) && seen.get(id) !== route && !inspection.reported.has(id)) {
      inspection.reported.add(id);
      log(`navigation: testId ${JSON.stringify(id)} occurs on multiple routes; covered routes remain mounted`);
    }
    seen.set(id, route);
  }
}
function captureLink(event) {
  pressedLink = null;
  const link = event.target.closest?.('a[href]');
  if (!link || !root.contains(link) || event.defaultPrevented || event.button !== 0 ||
      event.metaKey || event.ctrlKey || event.shiftKey || event.altKey ||
      link.hasAttribute('download') || link.target && link.target !== '_self') return;
  const url = linkDestination(link, navigation.entry?.url);
  if (!url || url.origin !== location.origin || !routeMatches(url.pathname + url.search)) return;
  // `url` names the link as clicked; `at` is the router's spelling of it, which a stored visit keeps.
  const press = pressedLink = { event, from: last?.top, url: url.pathname + url.search + url.hash, at: canonicalOf(url.pathname + url.search) };
  setTimeout(() => { if (pressedLink === press) pressedLink = null; }, 0);
}
// A press of a selected route's Back control is a Back (LLP 1038 D7): its click carries the delivery of the visit beneath,
// or the one `pressBack` clicks with, for the press's own action to take (rt.js `act`, wasm/input.js), or, on a link, the
// `navigate` or runner's `go` its click makes (input-glue.js, router.js)
function capturePress(event) {
  if (NAV_ROOTS) for (const nav of pressing ? [] : navigationRoots(root)) {
    const hit = selectIn(stacksOf(nav), selectorOf(nav));
    if (!hit) continue;
    if (backControl(nav, hit.route)?.contains(event.target)) {
      pressing = beneathOf(nav);
    } else if (SPLITS) {
      const leading = hit.routes.find((r, i) => i > 0 && i < hit.index && r.getAttribute("data-exact-split") === "list" && backControl(nav, r)?.contains(event.target));
      if (leading) pressing = deliveryForRoute(hit.routes[hit.routes.indexOf(leading) - 1]);
    }
  }
  if (pressing) event.exactTraversal = pressing;
  pressing = null;
}
/** A delivery targeting an earlier route in the current stack (e.g. root behind a 2-col middle). */
function deliveryForRoute(below) {
  const id = visitOf(below);
  if (id == null) return null;
  const url = visits.get(String(id)) ?? "";
  return delivery(entryFor(id) ?? { id, url, ...placeOf({ ...last, top: id }) });
}
/** A delivery of a Back from `nav`'s selected route: the visit beneath, by its entry where this page wrote it. */
function beneathOf(nav) {
  const under = underlayOf(nav);
  return under?.id != null ? delivery(entryBeneath(under.shown, under.id) ?? { id: under.id, url: under.url ?? "", ...placeOf({ ...last, top: under.id }) }) : null;
}
/** The router visit id recorded on `el` (`data-exact-visit`), or null for an element not bound to a router entry. */
export const visitOf = (el) => {
  const v = el?.getAttribute?.("data-exact-visit");
  return v != null && /^\d+$/.test(v) ? Number(v) : null;
};
/** The route selector recorded on `el` (`navigationKey` and, when router-backed, `data-exact-visit`). */
const selectorOf = (el) => ({ key: el?.getAttribute("navigationKey") ?? null, visit: visitOf(el) });
/** Find the stack and route in `stacks` that `sel` selects, or null when none matches.
 * A router-backed selector (`visit !== null`) matches a route with the same `navigationKey` and `data-exact-visit`,
 * falling back only to unvisited static routes with that key — never a route carrying a different visit.
 * A local selector (`visit === null`) prefers an unvisited route with that key, falling back to any route with it. */
function selectIn(stacks, sel) {
  const { key, visit } = sel;
  if (key === null) return null;
  const locate = (pred) => {
    for (let at = 0; at < stacks.length; at++) {
      const index = stacks[at].findIndex(pred);
      if (index >= 0) return { at, routes: stacks[at], index, route: stacks[at][index] };
    }
    return null;
  };
  if (visit !== null) {
    return locate((r) => r.getAttribute("navigationKey") === key && visitOf(r) === visit)
      ?? locate((r) => r.getAttribute("navigationKey") === key && visitOf(r) === null);
  }
  return locate((r) => r.getAttribute("navigationKey") === key && visitOf(r) === null)
    ?? locate((r) => r.getAttribute("navigationKey") === key);
}
/** The visit `nav`'s selected route shows (`shown`) and the one beneath it (`id`, at `url`), each null where the route
 * is no visit of the router: read from each route's `data-exact-visit` (LLP 1038 D7), with a router-backed route over a
 * static route beneath reading the visit directly beneath `shown` in the router's stack. A sheet the app shows by its
 * own state carries no `data-exact-visit`: no visit, and its dismissal stays the app's. */
export function underlayOf(nav) {
  const hit = nav ? selectIn(stacksOf(nav), selectorOf(nav)) : null;
  const route = hit?.route, below = hit && hit.routes[hit.index - 1];
  if (!below) {
    return null;
  }
  const shown = visitOf(route);
  if (shown == null) {
    return { shown: null, id: null, url: undefined };
  }
  const beneath = last && placeOf({ ...last, top: shown }).beneath?.split(",");
  const id = visitOf(below) ?? (beneath?.length ? Number(beneath.at(-1)) : null);
  return { shown, id, url: id == null ? undefined : visits.get(String(id)) };
}
const routesIn = (node) => viewChildren(node).filter((r) => r.hasAttribute("navigationKey") && !leaving(r));
/** The navigation roots under `root`, in tree order. */
export const navigationRoots = (root) => NAV_ROOTS && root ? treeWatch(root).carrying("navigationBack") : [];
const setInert = (el, on) => {
  if (el.inert !== on) {
    el.inert = on;
  }
};
export const liveById = (id, root = document) => {
  const el = document.getElementById(id);
  if (el && live(el) && root.contains(el)) return el;
  if (el && root.querySelectorAll) {
    const hit = [...root.querySelectorAll("[id]")].find((n) => n.id === id && live(n));
    if (hit) return hit;
  }
  if (typeof id !== "string" || !id || !root.querySelectorAll) return null;
  // SVG elements rewrite their DOM `id` to isolate references and keep the authored name on `data-exact-id` (LLP 1055.000 D3).
  if (typeof CSS !== "undefined" && typeof CSS.escape === "function") {
    for (const n of root.querySelectorAll(`[data-exact-id="${CSS.escape(id)}"]`)) {
      if (live(n)) return n;
    }
    return null;
  }
  return [...root.querySelectorAll("[data-exact-id]")].find((n) => n.getAttribute("data-exact-id") === id && live(n)) ?? null;
};
// a command by id means the live element: one leaving keeps its ids for its own references
const inactive = new WeakSet();
const setRouteInactive = (route, off) => off ? inactive.add(route) : inactive.delete(route);
const setHidden = (el, off) => {
  if (el.style.visibility === "hidden") el.style.visibility = "";
  el.toggleAttribute("data-exact-route-hidden", off);
};
export function routeInactive(source) {
  for (let el = source; el; el = viewParent(el)) {
    if (inactive.has(el)) return true;
  }
  return false;
}
const shownRoutes = new WeakMap();
// @ref LLP 1013.001 D2, D6 — while a route transition plays (shared.js), the route beneath a pushed route stays shown
// and the pushed route inert; the projection keeps both so until the transition ends.
const heldRoutes = new Map(), arrivingRoutes = new Map();
const bump = (m, k, d) => { const n = (m.get(k) ?? 0) + d; n > 0 ? m.set(k, n) : m.delete(k); };
/** Each navigation root under `root` with the routes it last showed in its selected stack, bottom first. */
export const shownStacks = (root) => new Map(navigationRoots(root).map((nav) => [nav, shownRoutes.get(nav) ?? []]));
/** Hold `beneath` shown and `arriving` inert, projected now; what it returns lets them go and projects again. */
export function holdRoutes(beneath, arriving) {
  bump(heldRoutes, beneath, 1); bump(arrivingRoutes, arriving, 1);
  try { navigation.project(root, log); } catch (e) { bump(heldRoutes, beneath, -1); bump(arrivingRoutes, arriving, -1); throw e; }
  let done = false;
  return () => { if (done) return; done = true; bump(heldRoutes, beneath, -1); bump(arrivingRoutes, arriving, -1); navigation.project(root, log); };
}
export const sheetLeaves = (el) => SHEETS && slideAway(el);
// @ref LLP 1115.000 D4.8 — a sheet the look draws (fixed to the window) slides back down as it closes, as it slid up (neutral.css), unless the person asks for less motion. A runtime asks this before it removes a modal route (glue.js's `destroy`; rt.js's `clear`, `each` and presence's `Leave`); a sheet that leaves stays whole until it is off the window, from where it stands, out of input, accessibility and the routes as presence-glue.js's leaving views are (LLP 1063), the focus leaving it as a removed one's would (input-glue.js's `arrive` takes one a blur does not reach). One holding media or a field whose decorations the browser paints closes at once, as its runtime empties those with the commit, and so does one holding an open dialog or popover, or a popover still shown for its exit (dismissal.js), which the top layer would leave frozen on the window; a native view slides, showing what its module left in it. It keeps its ids for what it draws, though a command by id passes over it (`liveById`), and its stack's projection ends it on showing a sheet that was not beneath it, which may share them (compared as elements: a replace keeps its key).
// @ref LLP 1075.003 §3.7 — tabs name their kept panels with aria-controls; each panel holds a route stack.
// Attribute and parent walks also work in the server renderer's DOM, which has no selector engine.
const tabsOf = (nav) => {
  if (!TABS) {
    return [null, []];
  }
  // The root's own elements, in tree order: each whose nearest route or root above it is this root, with no leaving
  // element on the way. The walk enters no route, so a long route's rows cost a projection nothing. It reads through
  // the DOM's prototypes, since a form's controls can shadow the form's own properties (lists.js).
  const owned = [];
  const walk = (parent) => {
    for (const el of childrenOf(parent)) {
      if (leaving(el)) {
        continue;
      }
      owned.push(el);
      if (!hasAttr(el, "navigationKey")) {
        walk(el);
      }
    }
  };
  nav && walk(nav);
  const owns = new Set(owned);
  // Look up each tab's `aria-controls` id across all descendants of `nav` (even inside routes) before checking
  // ownership and `role="tabpanel"`, so an earlier element with the same id inside a route still shadows a later panel
  // (answers.rs). In browsers, `descendantsWithId` reads watch.js's id index without walking route rows; in the server
  // renderer's DOM (no MutationObserver or selector engine), walk children in tree order stopping at the first match.
  const firstWithId = (id) => {
    if (globalThis.MutationObserver?.prototype.takeRecords) {
      return descendantsWithId(nav, id)[0];
    }
    const find = (parent) => {
      for (const el of childrenOf(parent)) {
        if (getAttr(el, "id") === id) return el;
        const hit = find(el);
        if (hit) return hit;
      }
    };
    return nav ? find(nav) : undefined;
  };
  for (const list of owned.filter((el) => getAttr(el, "role") === "tablist")) {
    const panels = viewChildren(list)
      .filter((tab) => getAttr(tab, "role") === "tab" && getAttr(tab, "aria-controls") && owns.has(tab))
      .map((tab) => firstWithId(getAttr(tab, "aria-controls")))
      .filter((panel) => panel && getAttr(panel, "role") === "tabpanel" && owns.has(panel));
    if (panels.length) {
      return [list, panels];
    }
  }
  return [null, []];
};
export const panelsOf = (nav) => tabsOf(nav)[1];
const stacksOf = (nav) => {
  const panels = panelsOf(nav);
  return panels.length ? panels.map(routesIn) : [nav ? routesIn(nav) : []];
};
// @ref LLP 1115.002 D4, LLP 1116.004 D1.2 — WIDE changes presentation; the list/outer-press rule stays shared.
const WIDE_WIDTH = 840, WIDE = `(min-width: ${WIDE_WIDTH}px)`, wide = () => {
  if (!globalThis.matchMedia?.(WIDE).matches) {
    return false;
  }
  const { cols, rects } = fold();
  return cols === 1 || rects.length > 0 && rects.every(([, , width]) => width >= WIDE_WIDTH);
};
// Base wide navigation on the space within each horizontal segment
let visits = new Map(), hasTripleSplit = false;
const afterProject = new Set();
const activationRequired = new WeakSet(), activated = new WeakSet();
// @ref LLP 1123 D7 — a popover route is a presentation, the web's sheet until it presents popovers of its own
const shownAs = (route) => route?.getAttribute("navigationPresentation") === "popover" ? "modal" : route?.getAttribute("navigationPresentation");
const sheet = (route) => ["modal", "fullscreen"].includes(shownAs(route));
// Keep the scrim on its stack's parent so it can fade out after the last sheet leaves.
function setScrim(parent, modal) {
  const value = modal ? "on" : "off", previous = parent.getAttribute("data-exact-scrim");
  if (value !== previous && (modal || previous !== null)) {
    parent.setAttribute("data-exact-scrim", value);
  }
}
// The first vertical scroller on the last in-flow child's chain owns the bottom inset, as in
// kernel/cover.rs (LLP 1116 D2). A form control scrolls its own value.
const bottomScrollers = new WeakMap();
let pendingBottomScrollers, pendingBarRtl, inputReadFrame = 0;
function inTrustedInput() {
  if (typeof requestAnimationFrame !== "function" || globalThis.exact?.clock?.agent || globalThis.document?.visibilityState !== "visible") return false;
  const e = globalThis.event;
  return typeof UIEvent === "function" && e instanceof UIEvent && !(typeof FocusEvent === "function" && e instanceof FocusEvent) && e.isTrusted;
}
function flushInputReads() {
  inputReadFrame = 0;
  if (SHEETS && pendingBottomScrollers?.size) {
    const routes = [...pendingBottomScrollers];
    pendingBottomScrollers.clear();
    for (const route of routes) {
      if (route.isConnected) applySheetScroller(route, true);
    }
  }
  if (BARS && pendingBarRtl?.size) {
    const pairs = [...pendingBarRtl.entries()];
    pendingBarRtl.clear();
    for (const [header, button] of pairs) {
      if (header.isConnected && !button.hidden) {
        button.toggleAttribute("data-rtl", getComputedStyle(header).direction === "rtl");
      }
    }
  }
}
function scheduleInputRead() {
  inputReadFrame ||= requestAnimationFrame(flushInputReads);
}
function bottomScroller(route) {
  let el = route.lastElementChild;
  while (el) {
    const style = getComputedStyle(el);
    if (!inFlow(style)) {
      el = el.previousElementSibling;
      continue;
    }
    if (el.matches("textarea, select")) return null;
    if (style.overflowY === "auto" || style.overflowY === "scroll") return el;
    el = el.lastElementChild;
  }
  return null;
}
function applySheetScroller(route, inSheet) {
  const previous = bottomScrollers.get(route), current = inSheet ? bottomScroller(route) : null;
  if (previous === current || (!previous && !current)) return;
  previous?.removeAttribute("data-exact-bottom-inset");
  if (current) {
    bottomScrollers.set(route, current);
    current.setAttribute("data-exact-bottom-inset", "");
  } else {
    bottomScrollers.delete(route);
  }
  route.toggleAttribute("data-exact-bottom-scroller", !!current);
}
function sheetScroller(route, inSheet) {
  if (inSheet && !bottomScrollers.has(route) && inTrustedInput()) {
    (pendingBottomScrollers ??= new Set()).add(route);
    scheduleInputRead();
    return;
  }
  pendingBottomScrollers?.delete(route);
  applySheetScroller(route, inSheet);
}
/** The frame of `routes[index]`: its own detent, or its sheet's when it was pushed inside one; written only where it
 * changed. `shownIn` is the sheet each route shows in (`sheetAt`), `inUse` the sheets something shown is in,
 * `selected` the stack's shown route. The projection frames a stack's routes in order, and with the last one the
 * stack's sheets are to be compared (`stackSheets`). */
function sheetFrame(routes, index, shownIn, inUse, selected) {
  if (!SHEETS) {
    return;
  }
  const route = routes[index], at = shownIn[index], pushed = at >= 0 && at !== index;
  // A sheet nothing shown is in forgets its detent, so its next presentation chooses it again.
  if (at === index && !inUse.has(index)) {
    forgetDetent(route);
  }
  const chosen = inUse.has(at) ? selectedDetent(routes[at]) : null;
  // A sheet presented from a route in a sheet is stacked, and so is a push inside it; a full-screen route between two
  // sheets ends the stack. The mark is part of the frame (the look cuts a stacked card), so it is here before the
  // stack is read, and keeps what the last reading made it.
  if (!(inUse.has(at) && at > 0 && shownIn[at - 1] >= 0)) {
    route.removeAttribute("data-exact-sheet-stacked");
  } else if (!route.hasAttribute("data-exact-sheet-stacked")) {
    route.setAttribute("data-exact-sheet-stacked", "");
  }
  if (route.hasAttribute("data-exact-in-sheet") !== pushed) {
    route.toggleAttribute("data-exact-in-sheet", pushed);
  }
  route.$sheetCanGrow = chosen?.canGrow;
  if ((route.getAttribute("data-exact-detent") ?? null) !== (chosen?.kind ?? null)) {
    chosen?.kind ? route.setAttribute("data-exact-detent", chosen.kind) : route.removeAttribute("data-exact-detent");
  }
  if (route.style.getPropertyValue("--exact-sheet-detent") !== (chosen?.css ?? "")) {
    route.style.setProperty("--exact-sheet-detent", chosen?.css ?? "");
  }
  // A route the browser shows as a popover has no foot on the window's, though it sits inside a sheet (LLP 1123 D17)
  sheetScroller(route, inUse.has(at) && !route.hasAttribute("data-exact-route-popover"));
  if (index === routes.length - 1) {
    stackSheets(routes, shownIn, inUse, selected);
  }
}
// The route a route shows in as a sheet: itself, or the sheet it was pushed over, since a push inside a sheet stays in
// it at its height, as a UINavigationController's in a presented sheet does; -1 for none (a full-screen route or the
// stack's root ends the search).
const sheetAt = (routes, i) => {
  if (!SHEETS) {
    return -1;
  }
  for (let j = i; j > 0; j--) {
    const p = shownAs(routes[j]);
    if (p === "modal" || p === "fullscreen") {
      return p === "modal" ? j : -1;
    }
  }
  return -1;
};
export const overPage = (route) => {
  if (!SHEETS) {
    return false;
  }
  const p = shownAs(route);
  if (p !== "fullscreen") {
    return p === "modal";
  }
  const { backgroundColor: c = "rgba(1, 2, 3, 0)", backgroundImage: i = "none" } = getComputedStyle(route);
  return c !== "rgba(1, 2, 3, 0)" || i !== "none";
};
// A route that shows the page it covers: a sheet, or a full-screen route whose author wrote its background, which composites over that page as CSS has it (Charlie, 2026-11-10). neutral.css gives a full-screen route a clear colour no author writes, so its computed colour tells whether the author wrote one, `transparent` included; a server render computes none (render.mjs). One that paints nothing hides the page, on the root's ground.
const NO_SPLIT = { width: 0, middle: 0, detail: 0, columns: 1, leadingStart: -1, leadingEnd: -1, list: null, middleList: null, triple: false, hasMiddle: false };
export const isListRow = (list, el) => SPLITS && isSplitListRow(list, el);
export const pushingList = (route, retained) => SPLITS ? findPushingList(route, retained, root, routeMatches) : null;
export const splitOf = (routes, selected = routes.length - 1) => SPLITS ? planSplit(routes, selected, sheet, wide, root, routeMatches, sheetAt) : NO_SPLIT;
const isLeadingColumn = (found, index) => found.width > 0 && index >= found.leadingStart && index <= found.leadingEnd;
/** Routes and panels excluded from input or document fields. Only input keeps visible split leading columns live. */
function unselectedWithin(nav, keepList) {
  const panels = panelsOf(nav), stacks = panels.length ? panels.map(routesIn) : [routesIn(nav)];
  const hit = selectIn(stacks, selectorOf(nav));
  if (!hit) return [];
  const { at, routes, index, route: top } = hit;
  const inspecting = SPLITS && keepList && top?.getAttribute("data-exact-split") === "inspector";
  const keepLeading = SPLITS && keepList && (!sheet(top) || inspecting);
  const leading = (r) => { const c = r.getAttribute("data-exact-split"); return c === "list" || c === "middle"; };
  const detail = inspecting ? routes.findLast((r, i) => i > 0 && i < index && r.getAttribute("data-exact-split") === "detail") : top;
  return [...panels.filter((_, i) => i !== at), ...routes.filter((r) => r !== top && r !== detail && !(keepLeading && leading(r)))];
}
export function unselected(nav) {
  return unselectedWithin(nav, true);
}
export function unselectedForHead(nav) {
  return unselectedWithin(nav, false);
}
export function routeFlags(root) {
  const off = new Set(navigationRoots(root).flatMap((nav) => unselected(nav))), seen = new Map();
  const at = (el) => {
    if (!el || el === root) {
      return 0;
    }
    let v = seen.get(el);
    if (v === undefined) {
      seen.set(el, v = Math.max(off.has(el) ? (el.hasAttribute("data-exact-route-hidden") || el.style.visibility === "hidden") ? 2 : 1 : 0, at(el.parentElement)));
    }
    return v;
  };
  return at;
}
// LLP 1153 D8 — both runtimes' agent `tree` flags an element as the projection left the page, for one read: 1 (`inactive`) under a route or panel `unselected` names, which a split's list beside its detail is not; 2 (`hidden` too) where the projection hid that route, every one but a page a sheet covers
export const routesOf = (nav) => (nav && selectIn(stacksOf(nav), selectorOf(nav))?.routes) ?? [];
/** The selected stack through its top. Inputs can read it before this module has projected the tree. */
export function focusStack(nav) {
  const sel = selectorOf(nav), projected = shownRoutes.get(nav), top = projected?.at(-1);
  if (top && top.getAttribute("navigationKey") === sel.key && visitOf(top) === sel.visit &&
      projected.every((route) => route.isConnected && nav.contains(route) && !leaving(route))) {
    return projected;
  }
  const hit = nav ? selectIn(stacksOf(nav), sel) : null;
  return hit ? hit.routes.slice(0, hit.index + 1) : [];
}
export const selectedRoute = (nav) => (nav && selectIn(stacksOf(nav), selectorOf(nav))?.route) ?? undefined;
export function historyURL(path) {
  // (exported for its test) the document's URL with the route's path, query and fragment: History refuses a URL whose userinfo differs (HTML, "can have its URL rewritten")
  // "/." keeps a leading "//" a path, as the router has it (route/src/location.rs): the URL parser drops the dot segment, where alone it would read "//b" as a host
  const facts = AGENT_ADMITTED ? launched() : null, url = new URL(location.href), route = new URL(path.startsWith("/") ? "/." + path : path, url);
  url.pathname = route.pathname;
  url.search = route.search;
  url.hash = route.hash;
  // Carry exactly the drive's launch parameters: a listed name the launch lacks is the app's, which the launch route
  // leaves out (`launchLocation`) and a reload would read as the drive's
  if (AGENT_ADMITTED && ["", "1"].includes(facts?.get("agent"))) {
    url.search = editQuery(route.search, agentParameters, agentParameters.filter((key) => facts.has(key)).map((key) => [key, facts.get(key)]));
  }
  return url.href;
}
/** Whether `e` scrolls the page by the person: a wheel, a touch's move, a key that scrolls, or a press on a scrollbar. A
* `scroll` event cannot say: the page's own scrolls (a fragment's, scroll anchoring, a clamp) are trusted events too. */
const byPerson = (e, el = e.target) => e.type === "keydown" ? /^(Arrow(Up|Down|Left|Right)|Page(Up|Down)|Home|End| )$/.test(e.key) && !el.closest?.("input, textarea, select, [contenteditable]") : e.type !== "pointerdown" || el instanceof Element && ((b) => e.clientX - b.left >= el.clientLeft + el.clientWidth || e.clientY - b.top >= el.clientTop + el.clientHeight)(el.getBoundingClientRect());
/** A route's Back control, the selected route's unless named (1035.001 D1: the `id` the root's `navigationBack` names; the empty name an unnamed root carries names none, since an empty `id` is no id), pressable or not: the route's own, else one in no route at all (a header the routes share), as iOS resolves it (NavigationBack.control); another route's is that route's. */
export const backControl = (nav, route = selectedRoute(nav), name = nav?.getAttribute("navigationBack") ?? null) => {
  if (!route || !name) {
    return undefined;
  }
  // Among the document's elements with the id (watch.js), not by a query over the route and the document, which reads
  // every row they hold. A route out of the document is queried.
  const doc = nav.ownerDocument, named = withId(doc, name);
  const own = descendantsWithId(route, name, doc, named)[0];
  return own ?? named.find((control) => [null, nav].includes(control.closest("[navigationKey]"))) ?? null;
};
// LLP 1116.000 D4: Back belongs to the header shadow root; bar items proxy the authored controls.
const SVG_NS = "http://www.w3.org/2000/svg";
const BACK_CSS = "button{all:unset;display:inline-flex;align-items:center;gap:6px;flex:none;vertical-align:middle;margin-inline:-6px 6px;padding:4px 8px 4px 4px;border-radius:8px;cursor:pointer;white-space:nowrap;-webkit-user-select:none;user-select:none}button[hidden],span[hidden]{display:none}button:focus-visible{outline:2px solid var(--exact-accent,AccentColor);outline-offset:1px}button:active>*{opacity:var(--exact-back-press,.5)}svg{width:1em;height:1em;fill:none;stroke:currentColor;stroke-width:2;stroke-linecap:round;stroke-linejoin:round}button[data-rtl] svg{scale:-1 1}";
let backSheet = null;
export function mountBackShadow(header) {
  const doc = header.ownerDocument ?? document;
  const shadow = header.attachShadow({ mode: "open" });
  if (typeof CSSStyleSheet === "function" && "adoptedStyleSheets" in shadow) {
    if (!backSheet) {
      backSheet = new CSSStyleSheet();
      backSheet.replaceSync(BACK_CSS);
    }
    shadow.adoptedStyleSheets = [backSheet];
  } else {
    const style = doc.createElement("style");
    style.textContent = BACK_CSS;
    shadow.appendChild(style);
  }
  const button = doc.createElement("button");
  button.setAttribute("part", "back");
  button.setAttribute("type", "button");
  const svg = doc.createElementNS(SVG_NS, "svg");
  svg.setAttribute("viewBox", "4 4 16 16");
  svg.setAttribute("aria-hidden", "true");
  const path = doc.createElementNS(SVG_NS, "path");
  path.setAttribute("d", "M19 12H5m6-6-6 6 6 6");
  svg.appendChild(path);
  const label = doc.createElement("span");
  button.appendChild(svg);
  button.appendChild(label);
  const slot = doc.createElement("slot");
  shadow.appendChild(button);
  shadow.appendChild(slot);
  return button;
}
const headerOf = (route) => liveChildren(route).find((child) => child.localName === "header");
const authored = "[data-exact-said~=\"appearance\"]";
// a header or a node in one whose author wrote `appearance: none` (element.rs)
// @ref LLP 1153 D8 — a route's header holding a `nav` anywhere (a popover's too), or more than one link outside a `popover` or `dialog` in it (a menu's links are its button's, as an app bar's are), is a site's, marked `data-exact-site`: drawn as written (index.html, neutral.css), as one whose author wrote `appearance: none` is, it is no app bar and holds no Back. document_bars.rs `site_header` is the Rust renderer's rule.
const siteHeader = (header, links = 0) => {
  const holds = (el, menu) => [...el.children].some((child) => {
    if (leaving(child)) {
      return false;
    }
    const inMenu = menu || child.matches("[popover], dialog");
    return child.localName === "nav" || !inMenu && child.matches("a[href], [role=link]") && ++links > 1 || holds(child, inMenu);
  });
  return holds(header, false);
}, markSites = (route) => {
  for (const child of liveChildren(route)) {
    if (child.localName === "header") {
      child.toggleAttribute("data-exact-site", siteHeader(child));
    }
  }
}, asWritten = (header) => header.matches(`${authored}, [data-exact-site]`);
// The items of the bar iOS makes of a shown `header`, or null where it makes none: kernel/src/bars.rs `header_bar`
// and `Walk::walk`, ported whole to the elements both runtimes write alike, since the JS target keeps no kernel to ask.
const NON_BOX = /^(a|button|input|select|textarea|option|progress|img|svg|canvas|iframe|video|audio|h[1-6]|template)$|-/;
export function barItems(route, header) {
  if (route.getAttribute("data-navigationbar") === "none" || liveChildren(route)[0] !== header || asWritten(header)) {
    return null;
  }
  const heading = "[data-exact-text][role=heading]", press = "[data-exact-on~=\"press\"]", slot = 'input[type="search"],[role=tablist]',
    hidden = (el) => el.hidden || hasAttr(el, "data-exact-hidden") || el.style?.getPropertyValue?.("display") === "none"
      || !hasAttr(el, "data-exact-bar-back") && (!el.$exactTree || hasAttr(el, "data-exact-media")) && globalThis.getComputedStyle?.(el)?.display === "none",
    unshown = (el) => leaving(el) || el.matches("[popover],dialog") || hidden(el),
    button = (el) => el.localName === "button" || el.localName === "a" && !hasAttr(el.parentElement, "data-exact-text"),
    disabled = (el) => el.matches("button[disabled]") && !hasAttr(el, "role") && root?.getAttribute("aria-busy") !== "true",
    box = (el) => !NON_BOX.test(el.localName) && !el.matches("[data-exact-text],[data-exact-list],[data-exact-progress],[data-scroll=true]")
      && (el.localName !== "span" || !hasAttr(el.parentElement, "data-exact-text")),
    part = (el) => el.matches(`${heading},${slot},${press},[role=status]`) || opens(el) || button(el),
    holds = (el, pred) => [...el.children].some((c) => !unshown(c) && (pred(c) || !c.matches(slot) && holds(c, pred))),
    holdsHeading = (el) => holds(el, (c) => c.matches(heading)),
    empty = (el) => box(el) && [...el.children].every((c) => unshown(c) || empty(c));
  let headings = 0, tap = null, placed = 0, unplaced = false, searches = 0, tablists = 0;
  const items = [], walk = (node, title, kept) => {
    for (const child of node.children) {
      if (unshown(child)) continue;
      const nextKept = kept || child.matches(authored);
      if (child.matches(heading)) {
        headings++;
      } else if (child.matches(slot)) {
        placed++;
        if (!nextKept && (child.localName === "input" ? searches++ : tablists++)) unplaced = true;
      } else if (child.matches(press) || opens(child) || (button(child) && getAttr(child, "href") || disabled(child)) && !holdsHeading(child)) {
        if (!tap && child.matches(press) && holdsHeading(child)) {
          walk(tap = child, true, nextKept);
          continue;
        }
        items.push(child);
      } else if (child.matches("[role=status]") && !holdsHeading(child)) {
        placed++;
      } else if (holds(child, part)) {
        if (!box(child)) unplaced = true;
        walk(child, title || holdsHeading(child), nextKept);
      } else if (!box(child) || !title && !empty(child)) {
        unplaced = true;
      }
    }
  };
  walk(header, false, false);
  return headings === 1 || headings === 0 && !unplaced && (items.length > 0 || placed > 0) ? items : null;
}
// Modal/popover dialog-frame classification (neutral.css): marks a modal/popover route (outside a split inspector)
// whose first child is an unauthored heading+button `header` and at most one non-layer sibling beside it with
// `data-exact-dialog-frame="route"`, or `"box"` on the route and `"inner"` on its first wrapper child when a component
// wraps the dialog. Marked in O(1) per modal route instead of CSS `:has(> :first-child ~ :not(...) ~ :not(...))`, which
// triggers O(N^2) WebKit `:has()` invalidation on large DOM insertions anywhere in the document (#3648).
let dialogInners;
const HEADING_TAGS = /^(?:h[1-6])$/;
const isLayerSibling = (el) => el.localName === "dialog" || hasAttr(el, "popover") || getAttr(el, "data-exact-list-item") === "layer";
function isDialogFrame(frame) {
  const first = frame?.firstElementChild;
  if (!first) return false;
  let header = null;
  if (first.localName === "header") {
    header = first;
  } else if (hasAttr(first, "data-exact-list-item")) {
    for (const c of childrenOf(first)) {
      if (c.localName === "header") { header = c; break; }
    }
  }
  if (!header || hasAttr(header, "data-exact-site")) return false;
  const said = getAttr(header, "data-exact-said");
  if (said && said.split(/\s+/).includes("appearance")) return false;
  let hasHeading = false, hasButton = false;
  for (const c of childrenOf(header)) {
    if (HEADING_TAGS.test(c.localName) || getAttr(c, "role") === "heading") hasHeading = true;
    else if (c.localName === "button") hasButton = true;
    else return false;
  }
  if (!hasHeading || !hasButton) return false;
  let bodies = 0;
  for (let s = first.nextElementSibling; s; s = s.nextElementSibling) {
    if (isLayerSibling(s)) continue;
    if (++bodies > 1) return false;
  }
  return true;
}
export function syncDialogFrame(route) {
  if (!SHEETS) return;
  dialogInners ??= new WeakMap();
  const prevInner = dialogInners.get(route);
  const pres = getAttr(route, "navigationPresentation");
  const eligible = (pres === "modal" && getAttr(route, "data-exact-split") !== "inspector") || pres === "popover";
  const first = route.firstElementChild;
  const box = first ? (hasAttr(first, "data-exact-list-item") ? first.firstElementChild : first) : null;
  let mode = null, inner = null;
  if (eligible) {
    if (isDialogFrame(route)) {
      mode = "route";
    } else if (box && isDialogFrame(box)) {
      mode = "box";
      inner = box;
    }
  }
  const staleInner = prevInner && prevInner !== inner ? prevInner : (box && box !== inner && getAttr(box, "data-exact-dialog-frame") === "inner" ? box : null);
  if (staleInner) {
    if (getAttr(staleInner, "data-exact-dialog-frame") === "inner") staleInner.removeAttribute("data-exact-dialog-frame");
    dialogInners.delete(route);
  }
  if (inner) {
    if (getAttr(inner, "data-exact-dialog-frame") !== "inner") inner.setAttribute("data-exact-dialog-frame", "inner");
    dialogInners.set(route, inner);
  }
  if (mode) {
    if (getAttr(route, "data-exact-dialog-frame") !== mode) route.setAttribute("data-exact-dialog-frame", mode);
  } else if (hasAttr(route, "data-exact-dialog-frame")) {
    route.removeAttribute("data-exact-dialog-frame");
  }
}
/** Mark every route's bar and site header on a page rendered ahead of time (host/web-js/render.mjs), which runs no projection, as document.rs marks them. */
export function markBars(node) {
  for (const child of node.children) {
    if (child.hasAttribute("navigationKey")) {
      markSites(child);
    }
    if (SHEETS && child.hasAttribute("navigationPresentation")) {
      syncDialogFrame(child);
    }
    const header = child.hasAttribute("navigationKey") && !child.hasAttribute("navigationBack") && headerOf(child);
    if (header) {
      header.toggleAttribute("data-exact-bar", !!barItems(child, header));
      if (CLEAR_BARS && child.getAttribute("data-navigationbar") === "transparent" && liveChildren(child)[0] === header && !asWritten(header)) {
        const value = header.style?.getPropertyValue?.("margin-bottom") ? "" : "ssr";
        child.setAttribute("data-exact-bar-route", value);
        header.setAttribute("data-exact-clear", value);
      }
    }
    markBars(child);
  }
}
// Whether a button is a header's item with no press of its own by what it names: a popover it shows or toggles, or a
// dialog it shows modally or closes (kernel/src/bars.rs `fact::COMMANDS`).
function opens(el) {
  if (el.localName !== "button") {
    return false;
  }
  const commanded = document.getElementById(el.getAttribute("commandfor") || "");
  if (commanded) {
    const command = el.getAttribute("command") ?? "";
    return commanded.hasAttribute("popover") && /^(show|toggle)-popover$/i.test(command) || commanded.localName === "dialog" && /^(show-modal|close)$/i.test(command);
  }
  return !!document.getElementById(el.getAttribute("popovertarget") || "")?.hasAttribute("popover") && !/^hide$/i.test(el.getAttribute("popovertargetaction") ?? "");
}
// LLP 1115.000 D4.1: title precedence is authored head, visible route heading, then app name.
const titleOf = (route) => {
  for (const el of headerOf(route)?.getElementsByTagName("*") ?? []) {
    if (el.matches("h1, h2, h3, h4, h5, h6, [role=heading]") && live(el)) return el.textContent.trim();
  }
  return "";
};
let saidTitle = null, appName = null, title = null;
// The first navigation root is found by a selector, which the server renderer's DOM answers too (web-js/dom.js): the
// page's title is settled after every commit, and a walk in script is a millisecond for each 2,500 elements on a phone.
export function routeTitle(root) {
  const nav = NAV_ROOTS ? root?.querySelector("[navigationBack]") : null;
  return nav ? titleOf(selectedRoute(nav)) || null : null;
}
export function pageTitle(said = saidTitle) {
  saidTitle = said;
  appName ??= document.querySelector("meta[property=\"og:site_name\"]")?.content ?? document.title;
  title = said ?? routeTitle(root) ?? appName;
  if (document.title !== title) {
    document.title = title;
  }
}
// What a view's head tags say beside its head's fields (head-tags.js): the page's title as `pageTitle` last set it
// (`document.title` collapses its spaces), the app's name, and the page's address: the top visit's, which the
// browser's own lags while it makes a traversal, and with no router the document's.
export const pageSaid = () => (title ?? pageTitle(), [title, appName, (last?.url ?? location.pathname + location.search).split("#")[0]]);
const barHeights = new WeakMap(), clearBars = new WeakMap(), clearBarScrollers = new WeakMap(), liveClearBars = new Set(), pendingBars = new Set();
let barResized, barFrame = 0;
/** A route that says `navigationBar="transparent"` lays its bar over its top, clear (neutral.css), as iOS gives the bar
 * a clear scroll-edge appearance and insets no content (NavigationBarIOS.swift `transparentBar`): what follows the bar
 * in the route reads the bar's height, which the route holds as `--exact-bar-height` and which holds the top inset
 * the bar pads by, or that inset where it is deeper, and the bar reads the route's own (LLP 1123 D17), so the inset
 * counts once; the bar is `scrolled` while content is under it. A header iOS makes no bar of keeps its place. The
 * heights and the scrollers' places are read from layout in the frame after the commit, every bar's before any height
 * is written. A ResizeObserver says when to read again, never what the height is: it reports no size for an inline
 * header. */
function clearBar(route) {
  if (!CLEAR_BARS) {
    return;
  }
  const header = headerOf(route), clear = !!header && route.getAttribute("data-navigationbar") === "transparent" && liveChildren(route)[0] === header && !asWritten(header);
  for (const el of viewChildren(route)) {
    if (el.hasAttribute("data-exact-clear") && !(clear && el === header)) {
      // A leaving header keeps its clear paint until it is removed
      if (!leaving(el)) {
        el.removeAttribute("data-exact-clear");
      }
      barResized?.unobserve(el);
      clearBars.delete(el);
      liveClearBars.delete(el);
    }
  }
  if (!clear) {
    if (barHeights.has(route) || route.hasAttribute("data-exact-bar-route")) {
      drop(route, "--exact-bar-height");
      route.removeAttribute("data-exact-bar-route");
      barHeights.delete(route);
    }
    clearBarScrollers.delete(route);
    pendingBars.delete(route);
    return;
  }
  if (!clearBars.has(header)) {
    barResized ??= watchClearBars();
    clearBars.set(header, route);
    liveClearBars.add(header);
    if (!header.hasAttribute("data-exact-clear")) {
      header.setAttribute("data-exact-clear", "");
    }
    barResized?.observe(header, { box: "border-box" });
  }
  pendingBars.add(route);
  if (!barFrame) barFrame = requestAnimationFrame(() => {
    barFrame = 0;
    measureBars();
  });
}
const barHeightOf = header => header.getBoundingClientRect?.().height ?? header.offsetHeight;
function measureBars() {
  const routes = [...pendingBars].filter(route => route.isConnected);
  pendingBars.clear();
  const facts = routes.map(route => {
    const header = headerOf(route);
    if (!clearBars.has(header)) return null;
    const scroller = contentScroller(route) ?? document.scrollingElement;
    clearBarScrollers.set(route, scroller);
    return { route, header, height: barHeightOf(header), scrolled: scroller?.scrollTop > 0 };
  });
  for (const fact of facts) {
    if (!fact) continue;
    const { route, header, height, scrolled } = fact;
    // Owned, so a write of the route's whole inline style keeps it (inputs.js)
    barHeights.set(route, height);
    own(route, "--exact-bar-height", `${height}px`);
    if (route.getAttribute("data-exact-bar-route") !== "") route.setAttribute("data-exact-bar-route", "");
    const next = scrolled ? "scrolled" : "";
    if (header.getAttribute("data-exact-clear") !== next) header.setAttribute("data-exact-clear", next);
  }
}
function watchClearBars() {
  document.addEventListener("scroll", (event) => {
    const target = event.target;
    for (const header of liveClearBars) {
      const route = clearBars.get(header);
      if (!header.isConnected || !route) { clearBars.delete(header); liveClearBars.delete(header); continue; }
      let scroller = clearBarScrollers.get(route);
      if (!scroller?.isConnected) {
        scroller = contentScroller(route) ?? document.scrollingElement;
        clearBarScrollers.set(route, scroller);
      }
      if (target !== scroller && target !== document && target !== window) continue;
      const next = (scroller?.scrollTop ?? 0) > 0 ? "scrolled" : "";
      if (header.getAttribute("data-exact-clear") !== next) {
        header.setAttribute("data-exact-clear", next);
      }
    }
  }, { capture: true, passive: true });
  return globalThis.ResizeObserver ? new ResizeObserver((entries) => {
    // A header's first report follows the frame that measured it. A height already written is not measured again:
    // writing one restyles its whole route.
    for (const { target } of entries) {
      const route = clearBars.get(target);
      if (route?.isConnected && barHeights.get(route) !== barHeightOf(target)) {
        pendingBars.add(route);
      }
    }
    measureBars();
  }) : null;
}
/** What a projection reads before it writes any presentation: for each navigation root its stacks and the route each
 * shows, the computed styles the presentation follows (kept as values, since computed styles are live), and `leaving`,
 * the panels and routes it hides, which focus leaves. A root with no route to show has no `key` and is left as it is. */
const coveredBySheet = (f, i) => f.modal && (i >= f.beneath && i < f.presented || f.found.width > 0 && isLeadingColumn(f.found, i));
function readProjections(root, log) {
  const projections = navigationRoots(root).map((nav) => {
    const [list, panels] = tabsOf(nav);
    return { nav, list, panels, stacks: panels.length ? panels.map(routesIn) : [routesIn(nav)], leaving: [] };
  });
  // A mark is its header's while that header holds it and is its route's, above the root of a stack this pass projects;
  // any other (a portal moved the control, a header took its place, the route became the root) goes before any read
  const declares = ({ stacks }, sel) => selectIn(stacks, sel) !== null;
  const roots = new Set(projections.filter((p) => declares(p, selectorOf(p.nav)) || (shown.get(p.nav) ?? []).some((s) => declares(p, s))).flatMap(({ stacks }) => stacks.map((routes) => routes[0])));
  if (BARS) for (const el of treeWatch(root).carrying("data-exact-bar-back")) {
    const header = barOwners.get(el), route = header?.parentElement?.closest("[navigationKey]");
    if (!(header?.contains(el) && route && headerOf(route) === header && !roots.has(route)) && live(el)) {
      el.removeAttribute("data-exact-bar-back");
    }
  }
  if (TABS) for (const { nav, list } of projections) placeTabBar(nav, list, wide());
  // Placing a root's bar restyles the page, so every root is placed before any computed style is read.
  for (const projection of projections) {
    const { nav, panels, stacks } = projection;
    let sel = selectorOf(nav), hit = selectIn(stacks, sel);
    if (!hit) {
      if (refused.get(nav) !== sel.key) {
        refused.set(nav, sel.key);
        log(`navigationKey "${sel.key}" matches no route among the root's children or those of the tabpanels its tablist names; the stack is unchanged`);
      }
      // @ref LLP 1035.001 D1 — left alone, less the routes that left the tree: the deepest of the stack last shown
      // still declared is selected, so a closed sheet or a popped screen never leaves the route beneath it inert.
      sel = (shown.get(nav) ?? []).findLast((s) => selectIn(stacks, s) !== null);
      if (sel === undefined) {
        continue;
      }
      hit = selectIn(stacks, sel);
    } else {
      refused.delete(nav);
    }
    const { at, index: selectedIndex } = hit;
    const facts = stacks.map((routes, stack) => {
      // The selected stack shows the route the root names; another keeps its top laid out.
      const selected = stack === at ? selectedIndex : routes.length - 1;
      // A route pushed inside a sheet is presented as that sheet is: what the sheet covers shows beneath it.
      const host = sheetAt(routes, selected), presented = host >= 0 ? host : selected, over = routes.map(overPage);
      const found = splitOf(routes, selected), inspector = SPLITS && SHEETS && found.width ? inspectorColumn(routes, selected, presented, over, found.detail) : -1;
      const live = found.width && (!sheet(routes[presented]) || inspector >= 0);
      const detailLive = inspector >= 0 ? routes.findLastIndex((r, i) => i > found.leadingEnd && i < inspector && !sheet(r) && sheetAt(routes, i) < 0) : -1;
      const modal = over[presented] && inspector < 0, beneath = routes.findLastIndex((r, i) => i < presented && !over[i]);
      return {
        selected,
        presented,
        found,
        inspector,
        detailLive,
        live,
        modal,
        beneath,
        over,
        headers: BARS ? routes.map((route) => {
          const header = headerOf(route);
          if (!header) return null;
          if (header.$exactTree && !hasAttr(header, "data-exact-media")) {
            return header.hidden || hasAttr(header, "data-exact-hidden") || header.style.display === "none" ? null : {};
          }
          const style = getComputedStyle(header);
          return style.display !== "none" ? { rtl: style.direction === "rtl" } : null;
        }) : []
      };
    });
    const dlg = SHEETS && document.activeElement?.closest?.("dialog:modal");
    const leaving = [
      ...panels.filter((_, index) => index !== at),
      ...stacks.flatMap((routes, stack) => {
        const f = facts[stack];
        return routes.filter((route, index) => index !== f.selected && !(f.live && isLeadingColumn(f.found, index)) && index !== f.detailLive
          && !(dlg && stack === at && route.contains(dlg) && (heldRoutes.has(route) || coveredBySheet(f, index))));
      })
    ];
    Object.assign(projection, { key: sel.key, at, facts, leaving });
  }
  return projections;
}
function appBarBack(nav, routes, index, shown, headerFact, bar) {
  if (!BARS || !bar) return;
  const headerShown = !!headerFact, route = routes[index], { header, pushed, control, inShownHeader } = bar;
  // A header iOS makes no bar of draws Back where its Back control does not show, as the settled marks leave it (iOS draws it either way)
  const items = bar.items !== undefined ? bar.items : headerShown && shown ? barItems(route, header) : null;
  const drawn = pushed && !(inShownHeader && header.contains(control.closest(authored))) && (!inShownHeader || !!items || !control.checkVisibility({ visibilityProperty: true }));
  // a control its author wrote `appearance: none` on, or an item holding it, is their Back, with no bar's beside it (iOS's `authoredBack`)
  if (shown) {
    header.toggleAttribute("data-exact-bar", !!items);
  }
  // a shown bar, whose symbols are the bar's size (neutral.css)
  let button = header.shadowRoot?.querySelector("button[part=\"back\"]");
  if (drawn && !button && !header.shadowRoot && header.attachShadow) {
    // not a shadow root of someone else's
    button = mountBackShadow(header);
    button.addEventListener("click", (event) => {
      event.stopPropagation();
      barBack(viewParent(header));
    });
  }
  // A control the author disabled, or made inert in its route, leaves no Back, as `pressBack` refuses it. The glue's own
  // disabling until the page is interactive (`aria-busy`) and the inert it gives a route a sheet covers are not theirs.
  if (button) {
    button.hidden = !drawn || control?.matches(":disabled") && !nav.closest("[aria-busy=\"true\"]") || contains(route, inertAncestor(control)?.parentElement ?? null);
  }
  if (!button || button.hidden) {
    return void header.removeAttribute("data-exact-back-word");
  }
  if (headerFact?.rtl !== undefined) {
    pendingBarRtl?.delete(header);
    button.toggleAttribute("data-rtl", headerFact.rtl);
  } else if (inTrustedInput()) {
    const dir = header.closest?.("[dir]")?.getAttribute("dir") ?? document.documentElement?.dir ?? "";
    button.toggleAttribute("data-rtl", dir.toLowerCase() === "rtl");
    (pendingBarRtl ??= new Map()).set(header, button);
    scheduleInputRead();
  } else {
    pendingBarRtl?.delete(header);
    button.toggleAttribute("data-rtl", getComputedStyle(header).direction === "rtl");
  }
  const words = control ? control.textContent.trim() : titleOf(routes[index - 1]), english = /^en\b/i.test(document.documentElement.lang || "en");
  const label = control ? words.length <= 14 ? words : english ? "Back" : "" : english ? "Back" : "", name = control ? control.getAttribute("aria-label") || words || "Back" : !english ? words || "Back" : words ? `Back to ${words}` : "Back";
  button.lastChild.hidden = !label;
  header.toggleAttribute("data-exact-back-word", !!label); // a word beside the title, which neutral.css's `:has()` cannot see here
  if (button.lastChild.textContent !== label) {
    button.lastChild.textContent = label;
  }
  if (button.getAttribute("aria-label") !== name) {
    button.setAttribute("aria-label", name);
  }
  if (control?.hasAttribute("aria-keyshortcuts") && !control.checkVisibility({ visibilityProperty: true })) {
    button.setAttribute("aria-keyshortcuts", control.getAttribute("aria-keyshortcuts"));
  } else {
    button.removeAttribute("aria-keyshortcuts");
  }
}
/** The header whose bar marked each control (`data-exact-bar-back`), which `readProjections` checks each mark against. */
const barOwners = new WeakMap();
/** Settle `routes[index]`'s header to its bar's Back mark before the projection writes or measures anything, and return
* what the bar does, or null with no header: whether it draws a Back (`pushed`), and the control's mark, `""` where the
* bar's Back stands for it, `"suppressed"` where it has none. A leaving view keeps what was last written. */
function settleBar(nav, routes, index, found, headerShown) {
  const route = routes[index], header = headerOf(route);
  if (!header) return null;
  // A route above its stack's root can hold its Back control in its bar, unless its shown header is drawn as written, wherever it stands in the route (LLP 1153 D8): its author wrote `appearance: none`, keeping the bar they drew (HeaderRule.swift `keepsAuthoredHeader`), or it is a site's. Whether the bar holds it is the header's: the control in it and one of its items.
  const barred = index > 0 && !sheet(route) && route.getAttribute("data-navigationbar") !== "none" && !(asWritten(header) && headerShown);
  // Any column standing right beside its predecessor draws no Back (LLP 1116.004 D1, LLP 1127 D1): the column beside it is its way back. In 2-column middle+detail mode (`leadingStart = 1`), the middle column keeps Back to reach the hidden root; a deeper detail a row pushed has no bar Back either, keeping its authored control.
  const split = found.width > 0;
  const besidePredecessor = split && index > found.leadingStart && index <= found.leadingEnd + 1;
  const first = barred && besidePredecessor, pushed = barred && !(besidePredecessor || (split && index > found.leadingEnd && SPLITS && hasRowOwner(route)));
  const control = pushed || first ? backControl(nav, route) : null, inShownHeader = headerShown && !!control && header.contains(control) && !header.contains(control.closest("[popover], dialog"));
  const items = inShownHeader ? barItems(route, header) : undefined, held = !!items?.includes(control);
  // The bar's Back stands for a held control where the header has that Back or a shadow root free to hold it
  const drawable = !!header.shadowRoot?.querySelector("button[part=\"back\"]") || !header.shadowRoot && !!header.attachShadow;
  const mark = !held ? null : first ? "suppressed" : pushed && drawable ? "" : null;
  for (const el of header.querySelectorAll("[data-exact-bar-back]")) {
    if ((el !== control || mark === null) && live(el)) {
      el.removeAttribute("data-exact-bar-back");
    }
  }
  if (mark !== null) {
    if (control.getAttribute("data-exact-bar-back") !== mark) control.setAttribute("data-exact-bar-back", mark);
    barOwners.set(control, header);
  }
  return { header, pushed, control, inShownHeader, items };
}
/** The app bar's Back on `route`, pressed: the browser's Back from its route (`popped`), applied at once: the route's control
* pressed, else the root's `navigate` with the location beneath, else the runner's own `back` (LLP 1115 D5), each with the
* stamp of the visit beneath (LLP 1038 D7), or `record`, the browser's Back a sheet dismisses itself for. The history
* follows the commit as it follows any Back the app takes (history.js `commit`). Why the control refused, if it did. */
function appBack(route, record) {
  const nav = NAV_ROOTS ? route?.parentElement?.closest("[navigationBack]") : null;
  if (!nav) {
    return;
  }
  const hit = selectIn(stacksOf(nav), selectorOf(nav));
  if (!hit) {
    return;
  }
  const at = hit.routes.indexOf(route);
  const leadingBack = SPLITS && at > 0 && at < hit.index && route.getAttribute("data-exact-split") === "list";
  // The detail's top beside the inspector's column, whose selected route a pop of that top takes too (the inspector,
  // LLP 1127 §7): a history selection past both, to the route beneath it, unless the selected route's Back control refuses
  const underInspector = SPLITS && at > 0 && at === hit.index - 1 && hit.route.getAttribute("data-exact-split") === "inspector";
  if (route !== hit.route && !leadingBack && !underInspector) {
    return;
  }
  if (leadingBack || underInspector) {
    const below = hit.routes[at - 1];
    record ??= deliveryForRoute(below);
    const control = backControl(nav, leadingBack ? route : hit.route);
    if (leadingBack && control) {
      return pressBack(nav, record, route);
    }
    const refused = underInspector && control ? refusal(control) : undefined;
    if (refused) {
      return refused;
    }
    const belowId = visitOf(below), belowUrl = belowId == null ? undefined : visits.get(String(belowId));
    const location = (record?.url || belowUrl)?.split("#")[0];
    if (location !== undefined && navigate(location, record) === false) {
      hostGo?.(location, record);
    }
    return;
  }
  const under = underlayOf(nav);
  if (!under) {
    return;
  }
  record ??= beneathOf(nav);
  if (backControl(nav) || closedNone(route)) {
    return pressBack(nav, record);
  }
  // A route that is no visit of the router, a sheet the app shows by its own state, closes by its Back control alone
  if (under.shown == null) {
    return;
  }
  // The root's `navigate` with the location beneath, the delivery's where an entry holds it, else the router's, first:
  // its refusal stands. Without the fragment, which would scroll it again (LLP 1153 D5): the stamp returns the visit with
  // its entry's own. Unheard, the runner's own `back`.
  const location = (record?.url || under.url)?.split("#")[0];
  if (location === undefined || navigate(location, record) === false) {
    hostBack?.(under.shown, record);
  }
}
const barBack = (route) => {
  const why = appBack(route);
  if (why) {
    log(`app bar: Back refused: ${why}`);
  }
};
export const closedNone = (route) => sheet(route) && route.getAttribute("closedby") === "none";
/** The innermost shown sheet, with its root, whose Back Escape and a browser's Back one entry down are: one shown, not
 * inert, and an inspector's only while it holds the focus. A route pushed inside a sheet is its Back too, which goes
 * to the route before it in the sheet, as Android's Back does there. */
export function shownSheet() {
  if (NAV_ROOTS && SHEETS) for (const nav of navigationRoots(root).reverse()) {
    const hit = selectIn(stacksOf(nav), selectorOf(nav));
    const route = hit?.route, inSheet = !!hit && sheetAt(hit.routes, hit.index) >= 0;
    if (!(inSheet || sheet(route)) || (route?.getAttribute("data-exact-split") === "inspector" && !contains(route, document.activeElement)) || inertAncestor(route) || route.checkVisibility?.({ visibilityProperty: true }) === false) {
      continue;
    }
    return [nav, route];
  }
  return null;
}
/** A sheet's Back, as Escape asks it, or a browser's Back (`record`) that leaves it: its named control, else, unless
 * `closedby="none"` refuses, the app bar's way, as iOS's swipe down (`goBack`). Why it refused, if it did. */
export const sheetBack = (nav, route, record) => backControl(nav) || closedNone(route) ? pressBack(nav, record ?? beneathOf(nav)) : appBack(route, record);
/** Press the Back control wherever it is, shown or not, as UIKit's Back presses it (NavigationBack.swift `control`),
* unless it is disabled, or inert (the web's choice: iOS's Back reads no inert); else why it was not pressed. `record`:
* the Back's delivery, which the press carries to the control's action (`capturePress`). */
export function pressBack(nav, record, route = selectedRoute(nav)) {
  const control = backControl(nav, route);
  if (!route) {
    return "no route is selected";
  }
  if (closedNone(route)) {
    route.dispatchEvent(new Event("cancel"));
    return `route ${route.getAttribute("navigationKey")} is closedby="none"`;
  }
  if (!control) {
    return `route ${route.getAttribute("navigationKey")} has no id="${nav.getAttribute("navigationBack")}" control`;
  }
  const refused = refusal(control);
  if (refused) {
    if (sheet(route)) {
      route.dispatchEvent(new Event("cancel"));
    }
    return refused;
  }
  pressing = record;
  try { control.click(); } finally { pressing = null; }
}
/** Why a Back control presses nothing, as `pressBack` reads it: it is disabled or inert. */
const refusal = (control) => control.matches(":disabled") || inertAncestor(control) ? `its id="${control.id}" control is disabled or inert` : undefined;
export const navigation = {
  get entry() { return entryShown(); },
  syncTarget() { syncTarget(); },
  get syncingTarget() { return isSyncingTarget(); },
  samePage(url) { return canonicalOf(url) === navigation.entry?.url.split("#")[0]; },
  /** The router's form of a path and query, which an entry's `url` is in. */
  canonical: (location) => canonicalOf(location),
  personScrolls: 0,
  // the person's scrolls (`byPerson`) from the page's start: one after a navigation asked a fragment's scroll cancels it (fragment.js, LLP 1153 D5)
  /** The JS target's places of the page by entry (document-scroll.js `Places`), which this owner tells when the page has
   * left an entry, by a navigation that stands, and when it has come back to one. */
  places: null,
  /** Whether a traversal is under way: the browser's own, until the task that dispatched its `popstate` ends, after
   * which the browser has restored the entry's scroll position, or the echo of one the app made. */
  get settling() {
    return isSettling();
  },
  /** The Back or Forward being dispatched (`popped`), else null: `ua` when the browser animated it (`hasUAVisualTransition`).
  * A commit made then mirrors its router at once, before a view transition may defer its tree update (router.js `traversal`). */
  get traversing() {
    return pop;
  },
  /** Whether the Back or Forward under way lands on its entry: the app answered it with no navigation elsewhere. */
  get returning() {
    return isReturning();
  },
  /** The Back or Forward delivery `id`'s input ran (wasm/commit.js): its history judges it if it waited. */
  ran(id) {
    delivered(id);
  },
  // A view transition or module load may defer a click's tree update until after dispatch.
  holdLink() {
    return heldLink ?? (pressedLink?.event.eventPhase ? pressedLink : null);
  },
  withLink(link, update) {
    const was = heldLink;
    heldLink = link;
    try { return update(); } finally { heldLink = was; }
  },
  setSplitOracle(next) {
    if (SPLITS) setSplitOracle(next);
  },
  /** `dispatch(location, traversal)` is false when no `navigate` handler heard it; `back(id, traversal)` is the runner's own `back` from visit `id`, `goTo(location, traversal)` its own navigation there, `traversal` the Back or Forward delivery when one answers it;
   * `canonical(location)` is the router's form of a path and query (route/src/location.rs `canonical`). */
  connect(hostRoot, dispatch, journal, back = null, goTo = null, matchesRoute = () => false, waitForActivation = false, canonical = (location) => location) {
    root = hostRoot;
    navigate = dispatch;
    log = journal;
    hostBack = back;
    hostGo = goTo;
    routeMatches = matchesRoute;
    canonicalOf = canonical;
    for (const type of [
      "wheel",
      "touchmove",
      "keydown",
      "pointerdown"
    ]) {
      addEventListener(type, (e) => {
        if (byPerson(e)) {
          navigation.personScrolls++;
        }
      }, {
        capture: true,
        passive: true
      });
    }
    if (waitForActivation) {
      activationRequired.add(hostRoot);
      activated.delete(hostRoot);
    } else {
      activationRequired.delete(hostRoot);
      activated.add(hostRoot);
    }
    // Capture before either target's link listener commits. Early replay before connect has no action-row association.
    if (SPLITS) {
      document.addEventListener("click", (event) => captureSplitRow(event, root, last), true);
    }
    document.addEventListener("click", captureLink, true);
    document.addEventListener("click", capturePress, true);
    document.addEventListener("dragstart", (event) => {
      // A node an author made draggable, an SVG element's mark skipped as drag-out.js skips it, drags with what is inside it, unless a press lies between (LLP 1094.000 D6, D8).
      let source = event.target.closest?.('[draggable="true" i]'), press = event.target.closest?.('button, a[href], [data-exact-on~="press"]');
      while (source?.namespaceURI === "http://www.w3.org/2000/svg") source = source.parentElement?.closest('[draggable="true" i]');
      const spared = source && (!press || press === source || press.contains(source));
      if (event.isTrusted !== false && root.contains(event.target) && event.target.matches?.("img[data-symbol-source], :is(button, a[href], [data-exact-on~=\"press\"]) img") && !spared) {
        event.preventDefault();
      }
    });
    // @ref LLP 1115.000 D4.14 — symbols and images inside pressables do not start picture drags.
    if (TABS || SPLITS) {
      globalThis.matchMedia?.(WIDE).addEventListener?.("change", () => navigation.project(root, log));
      if (SPLITS) addEventListener("resize", () => { if (hasTripleSplit || (SHEETS && root?.querySelector('[data-navigationinspector="true"],[navigationInspector="true"]'))) navigation.project(root, log); });
      onFold(() => navigation.project(root, log));
    }
    addEventListener("popstate", (event) => {
      if (last) {
        popstate(event);
      }
    });
    if (SHEETS) {
      if (NAV_ROOTS) watchSheetDismiss(root, {
        selectedRoute, routesOf, sheetAt, sheet, inertAncestor, closedNone, backControl, sheetBack, navigate,
        beneath(below, modal) {
          const modalVisit = visitOf(modal);
          if (modalVisit == null) return null;
          const beneath = last && placeOf({ ...last, top: modalVisit }).beneath?.split(",");
          const id = visitOf(below) ?? (beneath?.length ? Number(beneath.at(-1)) : null);
          if (id == null) return null;
          const entry = entryFor(id);
          const url = entry?.url.split("#")[0] ?? visits.get(String(id));
          if (!url) return null;
          return [url, delivery(entry ?? { id, url, ...placeOf({ ...last, top: id }) })];
        },
      });
    }
  },
  /** Enable projection after a target has adopted its served DOM, then make the first projection. */
  activate(hostRoot = root, journal = log) {
    activated.add(hostRoot);
    navigation.project(hostRoot, journal);
  },
  reset(op = null) {
    refused = new WeakMap();
    hasTripleSplit = false;
    if (SPLITS) resetSplits();
    pressedLink = heldLink = null;
    reportedLinkPop = false;
    duplicateIds = new WeakMap();
    visits = new Map((op?.visits ?? []).map(([id, url]) => [String(id), url]));
    if (op && carries(op)) {
      return;
    }
    last = null;
    resetHistory();
  },
  apply(op) {
    const link = navigation.holdLink();
    pressedLink = null;
    if (!reportedLinkPop && !pop && link && link.from === last?.top &&
        link.at === visits.get(String(op.top)) && op.removed.includes(link.from)) {
      reportedLinkPop = true;
      log(`navigation: link ${JSON.stringify(link.url)} popped the stack to a retained visit`);
    }
    [op.held, visits] = [visits, new Map((op.visits ?? []).map(([id, url]) => [String(id), url]))]; // `held`: those before it
    if (SPLITS) applySplitRow(op);
    last = op;
    applied(op);
  },
  project(root, log) {
    if (activationRequired.has(root) && !activated.has(root)) {
      return;
    }
    if (BARS) {
      for (const route of treeWatch(root).carrying("navigationKey")) {
        markSites(route);
      }
    }
    if (SHEETS) {
      for (const route of treeWatch(root).carrying("navigationPresentation")) {
        syncDialogFrame(route);
      }
      for (const el of treeWatch(root).carrying("data-exact-dialog-frame")) {
        if (!hasAttr(el, "navigationPresentation") && getAttr(el, "data-exact-dialog-frame") !== "inner") {
          syncDialogFrame(el);
        }
      }
    }
    // site headers, under a root with no `navigationBack` too
    if (NAV_ROOTS) {
    let projections = readProjections(root, log);
    // Focus leaves what the projection hides. A blur handler may commit, and that commit projects, so nothing read
    // before a blur is written after it: everything is read again. A focus that its blur does not move stays.
    const tried = new Set(), held = () => projections.some(({ leaving }) => leaving.some((el) => el.contains(document.activeElement)));
    while (held() && !tried.has(document.activeElement)) {
      tried.add(document.activeElement);
      document.activeElement.blur();
      projections = readProjections(root, log);
    }
    // Each projected stack's rows and bars, settled before the pass writes, so what it reads (an anchor, a control) is this pass's
    const bars = new Map();
    let tripleActive = false;
    for (const { nav, stacks, facts } of projections.filter(({ key }) => key !== undefined)) {
      for (const [stack, routes] of stacks.entries()) {
        const { found, headers } = facts[stack];
        if (SPLITS) {
          if (found.triple) tripleActive = true;
          detailRows(routes, found, visits, visitOf, routeMatches);
        }
        if (BARS) for (const index of routes.keys()) {
          bars.set(routes[index], settleBar(nav, routes, index, found, !!headers[index]));
        }
      }
    }
    hasTripleSplit = tripleActive;
    const marked = SPLITS ? new Map() : null; // each box a root route marked in this projection, and that root
    for (const { nav, key, at, list, panels, stacks, facts } of projections) {
      if (TABS) {
        const previous = managed.get(nav) ?? [];
        if (SHEETS && panels.length && !previous.length) {
          setScrim(nav, false);
        }
        // A panel no tab names any more is released, unless it is leaving: that one stays as the last projection showed it
        for (const panel of previous) {
          if (!panels.includes(panel) && live(panel)) {
            SHEETS && setScrim(panel, false);
            setRouteInactive(panel, false);
            setHidden(panel, false);
            setInert(panel, !!panel.authoredInert);
            panel.removeAttribute("data-exact-split-empty");
          }
        }
        managed.set(nav, panels);
      }
      if (key === undefined) {
        shownRoutes.delete(nav);
        offerPage(nav, null);
        // No route is framed, so no stack of sheets is reached: one whose routes have left this root goes here.
        if (SHEETS) {
          for (const [stack, routes] of stacks.entries()) {
            if (!routes.length) {
              setScrim(panels[stack] ?? nav, false);
            }
          }
          sheetsLeft();
        }
        continue;
      }
      // Every tab but the selected one stays mounted, hidden and inert.
      if (TABS) {
        for (const [index, panel] of panels.entries()) {
          const active = index === at;
          setHidden(panel, !active);
          setRouteInactive(panel, !active);
          setInert(panel, !active || !!panel.authoredInert);
        }
      }
      for (const [stack, routes] of stacks.entries()) {
        const { selected, presented, found, live, over, headers, inspector, detailLive } = facts[stack], split = found.width;
        if (stack === at) {
          const before = shownRoutes.get(nav) ?? [], showing = routes.slice(0, selected + 1);
          shownRoutes.set(nav, showing);
          shown.set(nav, showing.map(selectorOf));
          if (SHEETS && sheet(routes[selected]) && inspector < 0 && !before.includes(routes[selected])) {
            slidesEnd(viewParent(routes[selected]));
          }
        }
        // a popover route the browser presents is nonmodal: the page under it stays live, with no scrim
        const popover = SHEETS && stack === at && inspector < 0 && routePopover(nav, routes, presented, selected, { back: (route) => sheetBack(nav, route), project: () => navigation.project(root, log), find: liveById });
        if (SHEETS) {
          setScrim(panels[stack] ?? nav, shownAs(routes[presented]) === "modal" && !popover && inspector < 0);
        }
        if (stack === at && list) {
          setInert(list, sheet(routes[presented]) && !popover && inspector < 0 || !!list.authoredInert);
        }
        // a sheet is modal: the root's tab bar is inert beneath it, as the route it covers is (LLP 1115.000 D4.5)
        // The sheet each route shows in, and the sheets something shown is in.
        const shownIn = routes.map((r, i) => i === inspector ? -1 : sheetAt(routes, i));
        const inUse = SHEETS && new Set(shownIn.filter((s, i) => s >= 0 && (i === selected || live && isLeadingColumn(found, i) || coveredBySheet(facts[stack], i))));
        for (const [index, route] of routes.entries()) {
          const leading = isLeadingColumn(found, index);
          const active = index === selected || live && leading || inspector >= 0 && index === detailLive;
          const covered = coveredBySheet(facts[stack], index);
          // a sheet shows what it sits over: the page (in the strip above a narrow sheet) and any sheets between, which only the top one dims
          setHidden(route, !(active || covered || heldRoutes.has(route)));
          route.toggleAttribute("data-exact-covered", covered && !popover);
          const off = !active && !(popover && covered);
          setRouteInactive(route, !active);
          setInert(route, off || arrivingRoutes.has(route) || !!route.authoredInert);
          if (SPLITS) {
            const column = !split ? null : index === found.leadingStart ? "list" : found.columns === 3 && index === 1 ? "middle" : index === inspector ? "inspector" : index < found.leadingStart || sheet(route) || shownIn[index] >= 0 ? null : "detail";
            if (route.getAttribute("data-exact-split") !== column) {
              column ? route.setAttribute("data-exact-split", column) : route.removeAttribute("data-exact-split");
            }
            route.toggleAttribute("data-exact-split-inspector", column === "detail" && inspector >= 0);
            route.style.setProperty("--exact-split", column ? `${split}px` : "");
            route.style.setProperty("--exact-split-middle", column === "middle" ? `${found.middle}px` : "");
            route.style.setProperty("--exact-split-detail", column === "middle" ? `${found.middle}px` : column ? `${found.detail}px` : "");
            placeEdge(route, column === "list" || column === "middle" ? split : column === "detail" ? found.detail : null, routes[0]);
            route.style.setProperty("--exact-split-inspector", inspector >= 0 && (column === "detail" || column === "inspector") ? "320px" : "");
          }
          SHEETS && syncDialogFrame(route);
          sheetFrame(routes, index, shownIn, inUse, selected);
          appBarBack(nav, routes, index, active || covered, headers[index], bars.get(route));
          if (BARS) {
            const outer = !sheet(route) && shownIn[index] < 0 ? nav.parentElement?.closest("[navigationKey]:not([navigationBack])") : null;
            const outerBar = outer ? headerOf(outer) : null;
            route.toggleAttribute("data-exact-under-bar", !!outerBar && !asWritten(outerBar) && !["none", "transparent"].includes(outer.getAttribute("data-navigationbar") ?? ""));
          }
          clearBar(route);
        }
        // The route the window shows alone, the top or the one a sheet covers, or a split's detail beside its list
        const alone = routes.findLast((r, i) => i <= selected && !sheet(r) && sheetAt(routes, i) < 0) ?? null;
        const aloneBar = CLEAR_BARS && alone && headerOf(alone);
        stack === at && offerPage(nav, split && (alone === null || routes.indexOf(alone) <= found.leadingEnd || inspector >= 0) ? null : alone, split ? found.detail : 0, CLEAR_BARS && clearBars.has(aloneBar) ? (getAttr(aloneBar, "data-exact-clear") === "ssr" ? 2 : 1) : 0, barHeights.get(alone));
        if (!SPLITS) {
          continue;
        }
        const detail = markSplitRows(root, routes, selected, shownIn, found, sheet);
        updateSplitPlaceholder(routes, found, detail, inspector, marked);
      }
    }
    }
    if (SPLITS) clearPendingRow();
    if (AGENT_ADMITTED) inspectTestIds(root, log);
    // The page module's container hatches, when it has them (LLP 1075.003.000 §3.7); the wake lock, which follows what shows (LLP 1125 D11).
    globalThis.exact?.onProject?.(root);
    globalThis.exact?.wakeLockGlue?.projected(root);
    globalThis.exact?.orientationLockGlue?.projected(root);
    projected();
    for (const fn of afterProject) fn(root);
    pageTitle();
  },
  afterProject(fn) {
    afterProject.add(fn);
    return () => afterProject.delete(fn);
  },
  // The agent's methods, which a production bake leaves out with the agent (LLP 1069.007 D2, LLP 1047.002 D4.1).
  ...(AGENT_ADMITTED && {
    // @ref LLP 1116.006 D4 — the agent's `back` from a route: the browser's Back where the entry beneath is the route beneath, else (a reload left none) the app bar's.
    back(hostRoot) {
      const nav = NAV_ROOTS ? hostRoot?.querySelector("[navigationBack]") : null, hit = nav ? selectIn(stacksOf(nav), selectorOf(nav)) : null, route = hit?.route, at = hit?.index ?? -1, way = sheet(route) ? "sheet" : "route", sel = selectorOf(nav), kept = () => { const cur = selectorOf(nav); return cur.key === sel.key && cur.visit === sel.visit ? { refused: "the app kept the route: its Back control is disabled, its closedby is \"none\", or its navigate changed nothing (logs say which)" } : {}; };
      if (at < 1) {
        return { error: "back: nothing to go back from: no dialog is open, and no route is beneath the selected one" };
      }
      const under = underlayOf(nav);
      if (under?.id != null && entryBeneath(under.shown, under.id)) {
        return navigation.travel(nav, -1).then((r) => ({
          ...r,
          back: way,
          ...kept()
        }));
      }
      barBack(route);
      return {
        back: way,
        delivery: "app-bar",
        ...kept()
      };
    },
    // @ref LLP 1038 D11 — the agent uses the real browser traversal.
    travel(nav, delta) {
      if (nav !== (NAV_ROOTS ? root.querySelector("[navigationBack]") : null)) {
        return { error: "history target is not the navigation root" };
      }
      if (!Number.isInteger(delta) || delta === 0) {
        return {
          malformed: true,
          error: "history must be a nonzero integer"
        };
      }
      return travel(delta);
    },
    observation(root) {
      const nav = NAV_ROOTS ? root.querySelector("[navigationBack]") : null;
      const hit = nav ? selectIn(stacksOf(nav), selectorOf(nav)) : null;
      const key = nav?.getAttribute("navigationKey") ?? null;
      const selected = hit?.route ?? null;
      return {
        url: last?.url ?? null,
        route: key,
        stack: hit ? hit.routes.slice(0, hit.index + 1).map((r) => r.getAttribute("navigationKey")) : [],
        presentation: ["modal", "fullscreen", "popover"].includes(selected?.getAttribute("navigationPresentation")) ? selected.getAttribute("navigationPresentation") : null,
        source: selected?.getAttribute("navigationSource") ?? null,
        closedby: selected?.getAttribute("closedby") ?? null,
        transition: {
          interactive: false,
          phase: "idle"
        },
        popover: popoverObservation(root)
      };
    },
  }),
};
export { queue, sheet, commit, root, log, settled, pop, last, navigate, hostBack, hostGo, canonicalOf, NAV_ROOTS };

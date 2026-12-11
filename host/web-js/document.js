// What a view says about its page's head (LLP 1048.003 D1) and which routes
// of its navigation roots it shows (LLP 1038 D6).
//
// The head is the runner's (runner/src/head.rs): the innermost active `head`
// wins field by field, a deeper head over a shallower one and, at one depth,
// the later in document order; a head inside a route its navigation root has
// not selected is inactive. A root is an element with `navigationBack` and
// `navigationKey`; its selected route is in its direct stack or one of its
// tabpanels (`unselectedForHead`, navigation.js). Selection comes from those
// attributes, never from what the projection hides (`projectRoots`).
// After each commit's tree update, once the page has had a head or has a
// navigation root, the active head is found again, so one that changes, leaves
// or is covered gives its fields to the next. The page's title follows it, and
// the document's head tags are those a render of the view at the page's
// address writes (head-tags.js), as the web host's `documentHead` keeps them
// (document-glue.js). Where no head sets a title it is the selected route's
// header's heading, else the app's name (navigation.js `pageTitle`, both web
// targets': LLP 1115.000 D4.1).
import { unselected, unselectedForHead, pageTitle, pageSaid, panelsOf, viewChildren, overPage, fitVisualViewport, onVisualViewport, refreshPreparedLinkHrefs, syncDialogFrame } from "./navigation.js";
import { Hooks } from "./tree.js";
import { rt as Link, probe } from "./rt-link.js";
import { syncThemeColor } from "./theme-color.js";
const THEME_COLOR = true, DOCUMENTS = true;
import { headTags } from "./head-tags.js";
import { canonical } from "./route-pattern.js";
import { scope, mounted, owner, onEnd, adopting, unadopted, end, stood, PrepareTasks, TASK_REGIONS, routeAt, launchLocation, say, After, Paint, useTraversal, pressFeedback, withTraversal, commit, inflight, Before } from "./rt.js";
import { adoptRow, startHead } from "./mount.js";
import { clock } from "./clock.js";
import { loadOnce } from "../web/load-once.js";

/** The active head's fields by prop name (`headTitle` …): what a renderer
 * reads (render.mjs), and the agent's `state.head`. */
export const Head = {};
const Heads = new Set();
let StatusGuards;

// Track the server's live effects: pending data can introduce a head in an unmounted arm
export function statusSubject(parent, subject, selections) {
  if (!globalThis.__exactRender) { return subject; }
  const guards = StatusGuards ??= new Set();
  let guard;
  onEnd(() => guards.delete(guard));
  return () => {
    if (!guard) {
      guard = { t: parent.nodeType === 11 ? parent.lastChild : parent, n: owner(), selections };
      guards.add(guard);
    }
    return subject();
  };
}

export function canSetStatus() {
  const root = document.getElementById('exact-root');
  for (const h of Heads) {
    if (Object.hasOwn(h.f, 'headStatus') && place(h.t, root)) { return true; }
  }
  // A source can be revalidated by another answer's store write or watched change.
  const seen = new Set();
  const readsData = n => {
    if (!n || seen.has(n)) { return false; }
    seen.add(n);
    return !!n.resource || n.src.some(readsData);
  };
  for (const guard of StatusGuards ?? []) {
    if (!guard.n?.gone && place(guard.t, root, guard.selections) && readsData(guard.n)) { return true; }
  }
  return false;
}

function place(t, root, selections) {
  if (!t) { return null; }
  const at = [], path = new Set([t]);
  // Panel lookup sees ids even inside an inactive nested root; only roots above its owner exclude them.
  let through;
  if (globalThis.__exactRender && selections?.length) for (let p = t; p; p = p.parentNode) if (selections.includes(p)) through = p;
  if (through === t) through = null;
  let c = t;
  for (let p = c.parentNode; p && c !== root; c = p, p = p.parentNode) {
    if (p.hasAttribute?.('navigationBack')) {
      if ((!globalThis.__exactRender || !through) && unselectedForHead(p).some(off => path.has(off))) { return null; }
    }
    if (globalThis.__exactRender && p === through) through = null;
    at.unshift([].indexOf.call(p.childNodes, c));
    path.add(p);
  }
  return c === root ? at : null;
}

/** A head: its node `t` (the comment mount.js `hd` placed) and its `fields`, each
 * text or a getter `effect` follows. Its fields are the page's while it is
 * the innermost active head, found after each commit (`after`, rt.js
 * `After`); the function returned forgets it, as its scope ends. */
export function head(t, fields, effect, after) {
  const h = { t, f: {} };
  for (const k in fields) { const v = fields[k]; if (typeof v === "function") effect(() => { h.f[k] = v(); }); else h.f[k] = v; }
  if (!after.includes(publish)) before(after, publish);
  Heads.add(h);
  return () => Heads.delete(h);
}
/** Whether `e` lies under a route or a tabpanel its navigation root leaves unselected (runner/src/head.rs `inactive`). */
export function inactive(e) { for (let p = e.parentNode; p; p = p.parentNode) if (p.hasAttribute?.("navigationBack") && unselected(p).some(off => off.contains(e))) return true; return false; }
let ThemeColorSynced = false;
function publish() {
  const root = document.getElementById("exact-root"), live = [], next = {}, depth = {};
  // Each active head with its place: its own and each ancestor's position
  // among its siblings, from the root's children down (the order without
  // `compareDocumentPosition`, which a render's DOM, dom.js, lacks).
  for (const h of Heads) {
    const at = place(h.t, root);
    if (at) live.push([at, h.f]);
  }
  live.sort(([a], [b]) => { let i = 0; while (i < a.length && a[i] === b[i]) i++; return (a[i] ?? -1) - (b[i] ?? -1); });
  for (const [at, f] of live) for (const k in f) {
    const v = f[k];
    if (v == null || at.length < depth[k]) continue;
    // A status that is not a whole 0–65535 sets none, and any head may set one after it (head.rs).
    if (k === "headStatus" && v !== (v & 65535)) { delete depth[k]; delete next[k]; continue; }
    depth[k] = at.length; next[k] = k === "headStatus" ? v : String(v);
  }
  if (JSON.stringify(next) === JSON.stringify(Head)) return;
  const prevThemeColor = THEME_COLOR ? (Head.headThemeColor ?? null) : null;
  for (const k in Head) delete Head[k];
  Object.assign(Head, next);
  Title = undefined;
  pageTitle(Head.headTitle ?? null);
  if (THEME_COLOR) {
    const nextThemeColor = Head.headThemeColor ?? null;
    if (!ThemeColorSynced || nextThemeColor !== prevThemeColor) {
      ThemeColorSynced = true;
      syncThemeColor(nextThemeColor);
    }
  }
}
// The manifest's origin, which the build writes (build.mjs), and a mounted build's `siteHref` (site.js).
const ORIGIN = null;
const MOUNTED = null;
// The title and address the document's tags last followed; `publish` forgets the title as the head changes.
let Title, Address;
// The head the document was served with stands for the address it was served at (LLP 1048.003 D1), since a server may
// serve a head the app's first view would not name (a crawler kept on a page's landing while the view starts on its
// results), or write its own tags in place of a render's: its title, as the runtime boots, and `Served`, what the
// runtime finds as it first keeps the tags: that address, what its view then names, and a server's tags (`servedHead`).
const ServedTitle = DOCUMENTS ? (globalThis.document?.title ?? null) : null;
const ServedAt = DOCUMENTS && globalThis.location ? (location.pathname + location.search).split("#")[0] : null;
let Served, ServedPage;
// True only on a rendered page (checkpoint present) or a document whose server wrote its own unmarked head tags;
// an un-rendered shell keeps its fallback <title> only until the view names one.
const isServed = () => DOCUMENTS && (ServedPage ??= !globalThis.__exactRender && (
  !!globalThis.document?.querySelector?.('script[type="application/vnd.exact.checkpoint"]') ||
  (!!globalThis.document?.head && servedHead().nodes.length > 0)
));
// The router's first projection (router.js) titles the page before a commit has kept its tags: it keeps the served
// title too, as the title said last (navigation.js `pageTitle`).
if (DOCUMENTS && ServedTitle && isServed()) pageTitle(ServedTitle);
/** The document's head tags are the view's (head-tags.js), found again as the head, the page's title or its
 * address changes: after each commit, once `publish` and the projection have set those. At the served address, the
 * served title stands while the view names the title it named as the runtime started (none included), and a server's
 * tags while it names all it then named; elsewhere they are the view's, and back there, the served ones again. */
function keepTags() {
  if (globalThis.__exactRender) return;
  const fields = { description: Head.headDescription, robots: Head.headRobots, canonical: Head.headCanonical, url: Head.headUrl, image: Head.headImage, languages: Head.headLanguages, locale: Head.headLocale, imageType: Head.headImageType, imageWidth: Head.headImageWidth, imageHeight: Head.headImageHeight };
  const address = pageSaid()[2], named = DOCUMENTS ? JSON.stringify([Head.headTitle ?? null, fields]) : null;
  const served = DOCUMENTS && isServed();
  if (DOCUMENTS && served) {
    // Kept across the start's own commits (the boot's, and the reader-device commit right after it, before any replay:
    // mount.js `startHead`) where the view starts with a head or a navigation root; kept first after the start, the view
    // named nothing at its start.
    if (startHead()) Served = { ...(Served ?? servedHead()), address, title: Head.headTitle ?? null, named };
    else Served ??= { address: ServedAt, title: null, named: JSON.stringify([null, {}]), ...servedHead() };
  } else if (DOCUMENTS) {
    Served ??= { address: null, title: null, named: null, nodes: [] };
  }
  const here = DOCUMENTS && served && address === Served.address;
  pageTitle(here && (Head.headTitle ?? null) === Served.title ? ServedTitle : Head.headTitle ?? null);
  const [title, name] = pageSaid();
  if (title === Title && address === Address) return;
  Title = title; Address = address;
  if (DOCUMENTS && Served.nodes.length) {
    if (here && named === Served.named) return putBack(Served);
    for (const e of Served.nodes) if (!e.hasAttribute("data-exact-head")) e.remove();
  }
  writeTags(headTags(fields, title, name, address, ORIGIN, MOUNTED), Object.keys(Head).length || Served.nodes.length);
}
// The names a render writes (head-tags.js), with the image's details a server writes beside it.
const SERVED = 'meta[name="description"],meta[name="robots"],link[rel="canonical"],meta[property="og:type"],meta[property="og:site_name"],meta[property="og:locale"],meta[property="og:title"],meta[property="og:description"],meta[property="og:url"],meta[property^="og:image"],meta[name="twitter:card"],meta[name="twitter:title"],meta[name="twitter:description"],meta[name^="twitter:image"],link[rel="alternate"][hreflang]';
/** A head a server wrote in place of a render's: on a page whose head holds an `og:title` and no `meta` a render
 * marked (a render marks each tag it writes, an `og:title` always), its tags of the names a render writes, which no
 * render marked, and those a render marked that the server kept, in the head's order; else none. */
function servedHead() {
  const head = document.head;
  if (head.querySelector("meta[data-exact-head]") || !head.querySelector('meta[property="og:title"]')) return { nodes: [] };
  return { nodes: [...head.querySelectorAll(`[data-exact-head],${SERVED}`)], order: [...head.childNodes] };
}
/** The served head back at its address: the view's tags leave, and each served one returns where it was. */
function putBack({ nodes, order }) {
  const head = document.head;
  for (const e of head.querySelectorAll("[data-exact-head]")) if (!nodes.includes(e)) e.remove();
  for (const node of nodes) if (node.parentNode !== head) head.insertBefore(node, order.slice(order.indexOf(node) + 1).find(next => next.parentNode === head) ?? null);
}
/** Publish any `head` mounted outside a commit (an adoption slice) without re-running commit hooks. */
export function syncHead() {
  if (!Heads.size) return;
  publish();
  keepTags();
}
/** `fs` among what a commit runs after its tree, before `keepTags`, which reads what they set. */
function before(after, ...fs) {
  const at = after.indexOf(keepTags);
  if (at < 0) after.push(...fs, keepTags); else after.splice(at, 0, ...fs);
}
/** The view's tags in the document's head (head-tags.js), on a page that has them or whose view has a head (`said`).
 * The document's are those a renderer or this wrote, each `data-exact-head`: any other tag is a server's or the
 * app's (`host.web.head`), and stays. Each is found by its name, wherever a server that rewrote the head left it, and
 * a tag whose value alone differs is rewritten in place, so a head that still says what the page was served with is
 * not written at all. A link is the canonical (`rel`) or one of the page's other languages (`hreflang`, an
 * alternate). */
function writeTags(tags, said) {
  const head = document.head, own = [...head.querySelectorAll("[data-exact-head]")], link = key => key === "rel" || key === "hreflang", value = key => link(key) ? "href" : "content";
  if (!own.length && !said) return;
  const at = tags.map(([key, name]) => own.find(e => e.getAttribute(key) === name));
  if (own.length === tags.length && own.every(e => at.includes(e))) {
    tags.forEach(([key, , v], i) => {
      const attr = value(key);
      if (at[i].getAttribute(attr) !== v) at[i].setAttribute(attr, v);
    });
    return;
  }
  const next = own.length ? own.at(-1).nextSibling : head.querySelector('meta[name="viewport"]')?.nextSibling ?? null;
  for (const e of own) e.remove();
  for (const [key, name, v] of tags) {
    const e = document.createElement(link(key) ? "link" : "meta");
    if (key === "hreflang") e.setAttribute("rel", "alternate");
    e.setAttribute(key, name); e.setAttribute(value(key), v); e.setAttribute("data-exact-head", "");
    head.insertBefore(e, next);
  }
}

export let History = null, Navigate = null;
let External;
/** The page's navigation.js, which the agent observes: its own copy's state is never written. */
export const pageHistory = () => History;
export const navigateTo = f => { Navigate = f; };
/** `location` to the root's `navigate`, with the Back or Forward it answers (`traversal`, rt.js `withTraversal`). */
export const dispatchNavigation = (location, traversal) => (Navigate ? (withTraversal(traversal, () => Navigate(location)), true) : false);
/** A route table's policy for an external navigation (router.js `routes`; LLP 1038 D8). */
export const useExternalNavigation = f => { External = f; };
export const navigateRoot = location => (External ?? dispatchNavigation)(location);

/** The plan's navigation roots, with a router or without. A router hands over its traversal, its Back and Go and its
 * route table's match (router.js `router`); without one a traversal is the history's own. A page with a root loads
 * the input piece after first paint: the focus follows its routes (input-glue.js `arrive`; LLP 1115.000 D4.2). */
export function navigationRoots(history, traversal = () => history.traversing?.ua, hostBack, hostGo, routeMatches) {
  History = history;
  useTraversal(traversal, history);
  projectRoots(history, dispatchNavigation, say, After, hostBack, hostGo, routeMatches, canonical);
  pressFeedback();
}

/** Each root's routes are projected (`history` is navigation.js's, the web host's own), the covered hidden and inert,
 * now and after every commit's tree (`after`, rt.js `After`), as the web host projects after every batch; Escape on a
 * modal route presses its back, and `navigate` takes a popstate's location (unheard, `hostBack` and `hostGo` are the
 * router's own). The page's marks follow each projection, which may offer another scroller. */
export function projectRoots(history, navigate, log, after, hostBack, hostGo, routeMatches, canonical) {
  Hooks.documentScroll.connect(history);
  const root = document.getElementById("exact-root"), project = () => history.project(root, log);
  history.connect(root, navigate, log, hostBack, hostGo, routeMatches, true, canonical);
  before(after, project, Hooks.documentScroll.mark);
  history.activate(root, log);
}

/** Project route visibility before startup. A modal, or a full-screen route
 * that paints its own background, keeps the underlying page and intervening
 * sheets visible but inert, as navigation.js `project` does. */
export function markRoutes(root) {
  for (const nav of [...root.getElementsByTagName("*")].filter(e => e.hasAttribute("navigationBack"))) {
    const key = nav.getAttribute("navigationKey"), panels = panelsOf(nav);
    const stacks = (panels.length ? panels : [nav]).map(p => viewChildren(p).filter(r => r.hasAttribute("navigationKey")));
    const at = stacks.findIndex(routes => routes.some(r => r.getAttribute("navigationKey") === key));
    if (at < 0) continue;
    const mark = (e, hidden, inert) => {
      if (hidden) e.setAttribute("data-exact-route-hidden", "");
      if (inert) e.setAttribute("inert", "");
    };
    panels.forEach((p, i) => mark(p, i !== at, i !== at));
    stacks.forEach((routes, i) => {
      const shown = i === at ? routes.findIndex(r => r.getAttribute("navigationKey") === key) : routes.length - 1;
      const sheet = overPage(routes[shown]);
      const beneath = routes.findLastIndex((r, j) => j < shown && !overPage(r));
      routes.forEach((r, j) => {
        mark(r, j !== shown && !(sheet && j >= beneath && j < shown), j !== shown);
        if (r.hasAttribute("navigationPresentation")) syncDialogFrame(r);
      });
    });
  }
}

/** `interactive-widget=resizes-content` on the root, which Safari ignores: the root follows the visual viewport
 * (`fitVisualViewport`) from before the first layout, again when the page starts or stops scrolling itself. */
export let Fit = null;
export function fitViewport() {
  const root = document.getElementById("exact-root");
  if (!root) return;
  Fit = () => fitVisualViewport(root, true);
  onVisualViewport(Fit);
  Fit();
}

// @ref LLP 1075.003 §3.7 — a navigation tab is built the first time it is
// selected, as the runner builds it (runner/src/instance/tabs.rs): a panel the
// compiler names (emit.rs, `panel_sites`) is made empty, and its contents are
// made after the tree update of the commit whose tree first selects it (rt.js
// `commit` runs `openTabs`), before its paint. The selection is the projection's: the panel whose
// routes hold the root's `navigationKey`; while no built panel holds it, the
// panel whose tab is `aria-selected` is built, else the first waiting one.
// A page rendered ahead holds every panel, as its renderer builds them all
// (`Runner::build_every_tab`; a render here likewise): the boot that adopts
// it builds every one, and none waits for the page's life.
const Waiting = new Map();
const WaitingRoutes = new Map();
let Every = false;
export const panelBuildsNow = () => Every || !!globalThis.__exactRender || adopting();
const openOne = (pick, map, unadopt, seq, runWith) => {
  const list = pick();
  if (!list.length) return false;
  const [e, els] = list[0];
  const w = map.get(e);
  if (!w) return true;
  map.delete(e);
  if (unadopt) e.removeAttribute('data-exact-unbuilt');
  if (dead(w.up)) return true;
  const build = () => {
    if (TASK_REGIONS && w.prepared && !dead(w.prepared.s)) {
      refreshPreparedLinkHrefs(w.prepared.shell);
      e.append(...w.prepared.shell.childNodes);
      Paint?.list(e);
      mounted(w.prepared.s);
    } else {
      const go = () => scope(() => w.build(e), w.up);
      if (unadopt) unadopted(go); else go();
    }
  };
  if (globalThis.__exactCommitTraps !== false) {
    let by;
    for (const el of els) if (el?.$tabSeq === seq) { by = el.$tabBy ?? null; break; }
    if (by === undefined && w.seq === seq) by = w.by ?? null;
    if (by !== undefined) { runWith(by, build); return true; }
  }
  build();
  return true;
};
/** Build each waiting panel its root now selects, and each deferred route now visible. */
function openDeferred(seq, runWith) {
  // Re-evaluate after each open so a reentrant switch inside mount/build hooks does not open a stale selection.
  while (Tabs.openPanels?.(seq, runWith) || Tabs.openRoutes?.(seq, runWith));
}
function prepareMap(map, pick, unadopt) {
  for (let open = pick(true); open.length; open = pick(true)) {
    const [e] = open[0], waiting = map.get(e);
    if (!waiting) continue;
    if (dead(waiting.up)) { map.delete(e); continue; }
    const shell = e.cloneNode(false);
    const run = () => scope(() => waiting.build(shell), waiting.up, true);
    const s = unadopt ? unadopted(run) : run();
    waiting.prepared = { shell, s };
    const keep = () => {};
    keep.refused = () => {
      if (map.get(e) === waiting && waiting.prepared?.s === s) {
        waiting.prepared = null;
        if (!s.gone) end(s);
      }
    };
    stood(keep);
  }
}
/** Validate a newly selected panel's or route's tasks before publishing the selection. */
function prepareDeferred() {
  if (!TASK_REGIONS || !PrepareTasks) return;
  Tabs.preparePanels?.();
  Tabs.prepareRoutes?.();
}
let PickPanels = null, PickRoutes = null;
/** What a commit runs for deferred panels and routes: installed by the first `tp` or `rc`. */
export const Tabs = { open: null, prepare: null };
const defer = (map, e, build, sh) => {
  Tabs.open = openDeferred;
  if (TASK_REGIONS) Tabs.prepare = prepareDeferred;
  map.set(e, globalThis.__exactCommitTraps !== false ? { build, up: owner(), prepared: null, sh, by: Tabs.by?.() ?? null, seq: Tabs.seq ?? 0 } : { build, up: owner(), prepared: null, sh });
  onEnd(() => map.delete(e));
};
/** Panel `e` waits; `build` makes its contents, in the scope in force here, when it is first selected. */
export function tp(e, build, sh) {
  Every = panelBuildsNow();
  if (Every) return scope(() => build(e), owner());
  PickPanels = toOpen;
  Tabs.openPanels = (seq, runWith) => openOne(toOpen, Waiting, false, seq, runWith);
  if (TASK_REGIONS) Tabs.preparePanels = () => prepareMap(Waiting, toOpen, false);
  defer(Waiting, e, build, sh);
}
/** Route `e` waits while covered on `render=build` (LLP 1038), and stays deferred through adoption until revealed. */
export function rc(e, build, sh) {
  const hold = () => {
    PickRoutes = toOpenRoutes;
    Tabs.openRoutes = (seq, runWith) => openOne(toOpenRoutes, WaitingRoutes, true, seq, runWith);
    if (TASK_REGIONS) Tabs.prepareRoutes = () => prepareMap(WaitingRoutes, toOpenRoutes, true);
    defer(WaitingRoutes, e, build, sh);
  };
  if (globalThis.__exactRender) {
    const pages = globalThis.__exactPages;
    const route = pages ? routeAt(launchLocation()) : -1;
    if (!pages || (pages[route]?.[0] ?? 'build') !== 'build') return scope(() => build(e), owner());
    e.setAttribute('data-exact-unbuilt', '');
    return hold();
  }
  if (adopting() && e.hasAttribute('data-exact-unbuilt')) return hold();
  return scope(() => build(e), owner());
}
export function waitingDeferred(overrides, leaving) {
  if (!Waiting.size && !WaitingRoutes.size) return null;
  const out = [];
  for (const [map, pick] of [[Waiting, PickPanels], [WaitingRoutes, PickRoutes]]) {
    if (!pick) continue;
    for (const [e] of pick(false, overrides, leaving)) {
      const w = map.get(e);
      if (!w || dead(w.up)) continue;
      const sh = Link.sharedRegions ? (w.sh ?? 0) : 1;
      if (sh) out.push(sh);
    }
  }
  return out;
}
/**
 * A view's body built when it is first needed (`defer`, emit.rs): for `open` and `idle`, the page a server writes
 * holds the element alone, so its first script and adoption hold none of the body; `build` makes the body in the scope
 * in force here, and a production build moves it into a module of its own (`defer-split.mjs`), which `load` imports.
 * `shown` writes the body on the server, preloads its module (`shownViews`, `preload_views`), and adopts it once both
 * arrive, retrying failed module loads on online, backoff, and retry button clicks.
 */
const Deferred = /*#__PURE__*/ new Map(), Due = [];
let Intent = false, Idle = false, Holding = false;
/** Once the page is idle, prefetch waiting bodies unless the reader requested reduced data or is offline. */
function fetchAtIdle() {
  if (Idle || clock.agent) return;
  Idle = true;
  (globalThis.requestIdleCallback ?? setTimeout)(() => {
    Idle = false;
    if (globalThis.navigator?.connection?.saveData || globalThis.navigator?.onLine === false) return;
    for (const d of Deferred.values()) if (!d.gone) fetched(d);
  });
}
/** The plan node of each body a render draws at once (`shown`), by its element, while it is on the page. */
const Shown = /*#__PURE__*/ new Map();
/** The plan nodes of the bodies a render drew at once, once each, in the order drawn: its page fetches their modules
 * with it (render.mjs, as host/render/src/page.rs `preload_views` does). */
export const shownViews = () => [...new Set(Shown.values())];
/** `node` is the body's plan node; `load`, which a production build adds (defer-split.mjs), imports its module. */
export function lv(e, when, build, node, load) {
  if (!Before.includes(openViews)) Before.push(openViews);
  if (globalThis.__exactRender) {
    if (when !== "shown") return;
    Shown.set(e, node);
    onEnd(() => Shown.delete(e));
    return build();
  }
  const d = { e, when, build, load, up: owner(), mod: load ? null : {}, loading: null, failed: 0, fallback: null, opener: null, gone: false, adopt: false, held: null };
  // A dialog's `showModal` waits for its body (popover.js).
  e.$deferred = then => viewReady(e, then);
  // An action's hidePopover or togglePopover reaches a held opening, which the platform does not see (popover.js).
  e.$hide = () => !!d.held && ((d.held = null), true);
  if (when === "shown" && d.mod) return build(d.mod);
  Deferred.set(e, d);
  onEnd(() => {
    d.gone = true;
    if (Deferred.get(e) === d) Deferred.delete(e);
  });
  if (when === "shown") {
    d.adopt = adopting() && e.firstChild !== null;
    showOnArrival(d);
    return;
  }
  holdOpenings();
  fetchAtIdle();
  if (!Intent && !clock.agent) {
    Intent = true;
    const intent = ev => {
      const invoker = ev.target?.closest?.("[popovertarget],[commandfor]");
      const id = invoker && (invoker.getAttribute("popovertarget") ?? invoker.getAttribute("commandfor"));
      const found = id && Deferred.get(document.getElementById(id));
      if (found) fetched(found);
    };
    addEventListener("pointerdown", intent, true);
    addEventListener("focusin", intent, true);
  }
  const open = e.matches?.(":popover-open, dialog[open]");
  const now = clock.agent || when === "idle" || open;
  if (!now) return;
  // An element opened before the runtime ran shows its loading/failure fallback and replaces it on arrival.
  if (open && !clock.agent && !d.mod) {
    const show = () => Deferred.get(e) === d && !d.gone && (openEarly(d, null) || showOnArrival(d));
    return void (adopting() ? queueMicrotask(show) : show());
  }
  const go = () => fetched(d).then(() => d.mod && Deferred.get(e) === d && due(d));
  if (when === "idle" && !clock.agent) (globalThis.requestIdleCallback ?? setTimeout)(go);
  else if (adopting()) queueMicrotask(go);
  else if (d.mod) { Deferred.delete(e); scope(() => d.build(d.mod), d.up); }
  else go();
}
/**
 * Hold openings of deferred bodies whose module has not arrived in the window's capture phase, so listeners past the
 * window hear only the opening that shows the body. Drop a held opening on Escape, outside press, another popover
 * opening, or toggling invoker re-press as allowed by popover/dialog dismissal rules.
 */
function holdOpenings() {
  if (Holding) return;
  Holding = true;
  addEventListener("beforetoggle", ev => {
    if (ev.newState !== "open") return;
    const e = ev.target, d = Deferred.get(e);
    if (e.localName === "dialog" || autoPopover(e)) drop(o => o !== d && autoPopover(o.e));
    if (!d || d.when === "shown") return;
    if (d.mod) return due(d);
    if (openEarly(d, ev.source ?? null)) return;
    ev.preventDefault();
    ev.stopPropagation();
    const source = ev.source;
    if (d.held && toggles(source)) return void (d.held = null);
    hold(d, source, e.localName === "dialog"
      ? () => e.isConnected && !e.open && e.showModal()
      : () => e.isConnected && !e.matches(":popover-open") && e.showPopover(source ? { source } : undefined));
  }, true);
  addEventListener("keydown", ev => {
    if (ev.key === "Escape") drop(o => (o.e.localName === "dialog" ? o.e.getAttribute("closedby") !== "none" : autoPopover(o.e)));
  }, true);
  addEventListener("pointerdown", ev => {
    const outside = o => !o.e.contains(ev.target) && !o.held.source?.contains?.(ev.target);
    drop(o => outside(o) && (o.e.localName === "dialog" ? o.e.getAttribute("closedby") === "any" : autoPopover(o.e)));
  }, true);
}
const autoPopover = e => ["", "auto", "hint"].includes(e.getAttribute?.("popover")?.toLowerCase());
function toggles(s) {
  const command = s?.getAttribute?.("command");
  if (command) return command.toLowerCase() === "toggle-popover";
  return !!s?.hasAttribute?.("popovertarget") && !["show", "hide"].includes(s.getAttribute("popovertargetaction")?.toLowerCase());
}
function hold(d, source, resume) {
  holdOpenings();
  d.opener = source;
  const held = (d.held = { source });
  fetched(d).then(() => {
    if (d.held !== held) return;
    d.held = null;
    if (d.gone) return;
    if (d.mod) return (due(d), resume());
    if (!d.e.hasAttribute?.("data-retry")) return;
    failedLoad(d);
    resume();
    focusRetry(d);
  });
}
/** Open at once with loading or failure fallback when declared on `d.e`; false if neither state is declared. */
function openEarly(d, opener) {
  if (d.fallback?.phase === "failed") {
    d.opener = opener;
    showOnArrival(d);
    setTimeout(() => focusRetry(d));
    return true;
  }
  if (!d.e.hasAttribute?.("data-loading")) return false;
  d.opener = opener;
  waitOpen(d);
  return true;
}
function waitOpen(d) {
  if (!d.fallback) {
    const box = document.createElement("div"), p = document.createElement("p"), label = d.e.getAttribute("data-loading");
    box.setAttribute("data-exact-loading-state", "");
    p.setAttribute("role", "status");
    box.append(p);
    showFallback(d, { phase: "loading", box, retry: null });
    (globalThis.requestAnimationFrame ?? setTimeout)(() => {
      p.textContent = label;
    });
  }
  showOnArrival(d);
}
const COMPOSITE = new Set(["menu", "menubar", "listbox", "tree", "treegrid", "grid", "tablist", "radiogroup"]);
function showFallback(d, next) {
  const { e } = d, was = d.fallback, role = was ? was.role : e.getAttribute?.("role");
  was?.box.remove();
  d.fallback = next && { ...next, role };
  if (next) e.prepend(next.box);
  if (!COMPOSITE.has(role) || !next === !was) return;
  e.setAttribute("role", next ? "group" : role);
}
function focusRetry(d) {
  const retry = d.fallback?.phase === "failed" ? d.fallback.retry : null;
  if (retry && d.e.matches?.(":popover-open, dialog[open]") && focusIsOwn(d)) retry.focus?.({ preventScroll: true });
}
function focusIsOwn(d) {
  const a = document.activeElement, id = d.e.id;
  return !a || a === document.body || a === document.documentElement || a === d.opener || !!d.e.contains?.(a)
    || (!!id && (a.getAttribute?.("popovertarget") === id || a.getAttribute?.("commandfor") === id));
}
const ITEMS = '[role="menuitem"],[role="menuitemcheckbox"],[role="menuitemradio"],[role="option"],a[href],button:not(:disabled),input:not(:disabled),select:not(:disabled),textarea:not(:disabled),[tabindex]';
function drop(which) {
  for (const d of Deferred.values()) if (d.held && which(d)) d.held = null;
}
/** Close every open auto popover, and drop every held opening of one, when link `a` is in one, open or held open
 * by a manual one inside it: a link to the page shown is a move in place, which closes them as a move to another page
 * does (host/web/menu-rows.js) and as the browser's load of the page would (router.js). Hiding a popover hides those it
 * holds open, so each is checked again before its own hide. Whether it was in one. */
export function closeAutoPopoversAt(a) {
  for (let p = a.closest?.(":popover-open"); p; p = p.parentElement?.closest(":popover-open")) {
    if (!autoPopover(p)) continue;
    drop(o => autoPopover(o.e));
    for (const q of document.querySelectorAll(":popover-open")) if (autoPopover(q) && q.matches(":popover-open")) q.hidePopover();
    return true;
  }
  return false;
}
function showOnArrival(d) {
  fetched(d).then(() => {
    if (d.gone) return;
    if (d.mod) return ((Retry.tries = 0), due(d));
    failedLoad(d);
  });
}
function failedLoad(d) {
  unloaded(d);
  Unloaded.add(d);
  if (!Retry.online) {
    Retry.online = true;
    addEventListener("online", fetchUnloaded);
  }
  if (!Retry.timer && !clock.agent && Retry.tries < 6) Retry.timer = setTimeout(fetchUnloaded, 1000 * 2 ** Retry.tries++);
}
const Unloaded = new Set(), Retry = { tries: 0, timer: 0, online: false };
function fetchUnloaded() {
  clearTimeout(Retry.timer);
  Retry.timer = 0;
  const again = [...Unloaded];
  Unloaded.clear();
  for (const d of again) if (!d.gone) showOnArrival(d);
}
function unloaded(d) {
  const { e } = d, label = e.getAttribute("data-retry");
  e.setAttribute("data-exact-unloaded", "");
  if (d.fallback?.phase === "failed") return;
  if (label === null) {
    if (d.fallback) showFallback(d, null);
    if (e.matches?.(":popover-open, dialog[open]")) e.localName === "dialog" ? e.close() : e.hidePopover();
    return;
  }
  const box = document.createElement("div"), note = e.getAttribute("data-retry-note");
  box.setAttribute("data-exact-unloaded-state", "");
  if (note) {
    const p = document.createElement("p");
    p.setAttribute("role", "alert");
    p.textContent = note;
    box.append(p);
  }
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = label;
  button.addEventListener("click", () => ((Retry.tries = 0), fetchUnloaded()));
  box.append(button);
  showFallback(d, { phase: "failed", box, retry: button });
  focusRetry(d);
}
const fetched = d =>
  d.mod ? Promise.resolve() :
  loadOnce(d, "loading", () => (inflight.n++, d.load(d.failed ? `?retry=${d.failed}` : "").then(m => { d.mod = m; }).finally(() => inflight.n--)),
    err => { d.failed++; say(`a deferred view did not load: ${err?.message ?? err}`); });
function due(d) {
  if (Deferred.get(d.e) !== d) return;
  Deferred.delete(d.e);
  Due.push(d);
  commit(() => {}, "building a deferred view");
}
function viewReady(e, then) {
  const d = Deferred.get(e);
  if (!d) return true;
  if (d.mod) return (due(d), true);
  if (openEarly(d, null)) return true;
  hold(d, null, then);
  return false;
}
function openViews() {
  for (const d of Due.splice(0)) {
    if (d.gone) continue;
    const retry = d.fallback?.retry, handed = !!retry && document.activeElement === retry;
    showFallback(d, null);
    if (d.failed) d.e.removeAttribute("data-exact-unloaded");
    const make = () => scope(() => d.build(d.mod), d.up);
    if (!d.adopt) make();
    else {
      d.e.$n = undefined;
      adoptRow(d.e, make, d.when === "shown");
    }
    if (handed) queueMicrotask(() => focusIsOwn(d) && d.e.querySelector?.(ITEMS)?.focus?.({ preventScroll: true }));
  }
}
/** Whether `e` is a panel whose tab has never been selected: the agent's `unopened`. */
export const unopened = e => Waiting.has(e);
const dead = s => { for (; s; s = s.up) if (s.gone) return true; return false; };
const readAttr = (e, name, preparing, overrides) => {
  const map = overrides?.get(e);
  if (map?.has(name)) return map.get(name);
  const f = preparing && e.$taskProps?.[name];
  if (!f) return e.getAttribute(name);
  const v = !globalThis.__exactProduction ? probe(f) : f();
  return v == null ? null : String(v);
};
function toOpenRoutes(preparing = false, overrides = null, leaving = null) {
  if (!WaitingRoutes.size) return [];
  const read = (e, name) => readAttr(e, name, preparing, overrides);
  const open = [];
  for (const [e, w] of WaitingRoutes) {
    if (preparing && w.prepared) continue;
    let root = e.parentElement;
    while (root && !root.hasAttribute("navigationKey")) root = root.parentElement;
    if (!root?.hasAttribute("navigationBack")) { open.push([e, [e]]); continue; }
    const panels = panelsOf(root);
    const stacks = (panels.length ? panels : [root]).map(p => viewChildren(p).filter(r => !leaving?.(r) && r.hasAttribute("navigationKey")));
    let sIdx = -1, rIdx = -1;
    for (let i = 0; i < stacks.length; i++) {
      const j = stacks[i].indexOf(e);
      if (j >= 0) { sIdx = i; rIdx = j; break; }
    }
    if (sIdx < 0) { open.push([e, [e, root]]); continue; }
    const key = read(root, "navigationKey");
    const at = stacks.findIndex(routes => routes.some(r => read(r, "navigationKey") === key));
    if (at < 0) { open.push([e, [e, root]]); continue; }
    if (sIdx !== at) continue;
    const routes = stacks[at];
    const shown = routes.findIndex(r => read(r, "navigationKey") === key);
    const sheet = overPage(routes[shown]);
    const beneath = routes.findLastIndex((r, j) => j < shown && !overPage(r));
    const split = read(e, "navigationSplit");
    const asksSplit = split === "split" || /^[1-9]\d{0,5}$/.test(split ?? "");
    if (rIdx === shown || (sheet && rIdx >= beneath && rIdx < shown) || (asksSplit && rIdx < shown)) open.push([e, [e, root]]);
  }
  return open;
}
function toOpen(preparing = false, overrides = null, leaving = null) {
  const read = (e, name) => readAttr(e, name, preparing, overrides);
  const made = e => !Waiting.has(e) || (preparing && Waiting.get(e).prepared);
  const contents = e => preparing ? Waiting.get(e)?.prepared?.shell ?? e : e;
  const open = [], roots = new Set();
  for (const e of Waiting.keys()) {
    if (preparing && made(e)) continue;
    let root = e.parentElement;
    while (root && !root.hasAttribute("navigationKey")) root = root.parentElement;
    if (!root?.hasAttribute("navigationBack")) root = null;
    const panels = root ? panelsOf(root) : [];
    if (!panels.includes(e)) { open.push([e, [e, root]]); continue; }
    if (roots.has(root)) continue;
    roots.add(root);
    const key = read(root, "navigationKey");
    // A panel holds the key once this runtime built it: an adopted page's
    // waiting panel already shows its rendered routes, which only `build` wires.
    if (panels.some(p => made(p) && viewChildren(contents(p)).some(r => !leaving?.(r) && read(r, "navigationKey") === key))) continue;
    const tabs = [...root.getElementsByTagName("*")].filter(t => read(t, "aria-selected") === "true" && read(t, "aria-controls"));
    const waiting = panels.filter(p => !made(p));
    let tab = null;
    const chosen = waiting.find(p => {
      const id = read(p, "id");
      tab = id ? tabs.find(t => read(t, "aria-controls") === id) ?? null : null;
      return !!tab;
    }) ?? waiting[0];
    if (chosen) open.push([chosen, [tab, chosen, root]]);
  }
  return open;
}

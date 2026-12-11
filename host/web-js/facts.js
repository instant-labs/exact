// The runner's reserved sources on the JS target, each answered before the
// app's (`data.reserved`, as the entry answers `exactTime`) by the declared
// fields' names, and re-answered in one commit when the fact changes.
// Imported by an app's module only for the sources its plan declares.
// - `exactViewport` (LLP 1039 D1–D4, 1061 D4; runner/src/viewport.rs): the
//   page's own readings (`navigation.js`), on every resize (glue.js
//   `mediaChanged`).
// - `exactPage` (LLP 1069.000 D2; runner/src/page.rs): visibility, online,
//   share sheet, pickers, focus, from the web host's own `pageReporter`;
//   under the agent the drive's (`prefer page`).
// - `exactDelivery` (LLP 1030 D7; runner/src/delivery.rs): what the build
//   baked; a JS build links no update store, so nothing is ever staged.
// - `exactSurface` (LLP 1047 D3; runner/src/surface_record.rs): a GPU
//   surface's published record, decoded against each reader's shape.
import { data, Resources, commit, R, Refusal, Kept, say, Sounds } from "./rt.js";
import * as rt from "./rt.js";
import { refreshOnResume } from "./resources.js";
import { environment, screenOrientation, keyboardInset, onKeyboard, displayMode, rootFullscreen, preferences, UPDATES, updateCode, anyInputCode, onPreferences, pageReporter, fold, foldEnv, onFold, preferFold, preferDisplayMode, preferAnyInput, drawnBox, launchPlatform, reportTime, reportPlace } from "./navigation.js";

const asShown = (shown, f) => rt.Origin ? rt.Origin.asShown(shown, f) : f();
const pageShown = () => rt.Origin ? rt.Origin.pageShown() : true;
const again = (source, why, snaps) => {
  const changed = () => {
    if (!rt.deferForReplacement(changed)) return asShown(pageShown(), () => commit(() => { for (const r of Resources) if (r.source === source) R(r); }, why, undefined, snaps?.()));
  };
  return changed;
};
// `readers`: resource name → [its fields, in its shape's order, …].
const byName = (readers, name, v) => readers[name][0].map(n => v[n]);

const CONTRAST = ["no-preference", "more", "less", "custom"];
const GAMUT = ["srgb", "p3", "rec2020", "rec2020"];
/** What `viewportFacts` reads of the page's layout: the window's size, what the keys cover (LLP 1039 D9), the fold
 * (LLP 1078 D6) and, with `geometry`, the safe-area insets. Reading one brings style and layout up to date with the
 * writes before it. The fold is read last: where only CSS tells of its segments, each is read from a probe written for
 * it (environment.js `foldRects`). */
const layoutFacts = geometry => ({ width: innerWidth, height: innerHeight, keyboardHeight: keyboardInset(), env: geometry && globalThis.document?.body ? environment() : {}, f: fold() });
const safeArea = name => name.startsWith("safeArea");
const anyInput = name => name === "anyPointer" || name === "anyHover";
/** Every viewport fact, by the runner's names, as the page reads them now, its layout as `layout` read it. */
export function viewportFacts(geometry = false, layout = layoutFacts(geometry)) {
  const p = preferences(), orientation = screenOrientation(), any = anyInputCode(p);
  const { width, height, keyboardHeight, f, env } = layout;
  const [safeAreaTop, safeAreaRight, safeAreaBottom, safeAreaLeft] = ["top", "right", "bottom", "left"].map(edge => env[`safe-area-inset-${edge}`] ?? 0);
  const segments = (f.cols === 1 && f.rows === 1 ? [[0, 0, width, height]] : f.rects ?? [])
    .map(([x, y, width, height]) => ({ x, y, width, height }));
  return { width, height, safeAreaTop, safeAreaRight, safeAreaBottom, safeAreaLeft, segments, devicePixelRatio: Number.isFinite(globalThis.devicePixelRatio) && globalThis.devicePixelRatio > 0 ? globalThis.devicePixelRatio : null, prefersReducedMotion: !!(p & 1), prefersReducedTransparency: !!(p & 2),
    orientationType: orientation.type, orientationAngle: orientation.angle,
    displayMode: displayMode(),
    update: UPDATES[updateCode()], // @ref LLP 1101.003 D6
    prefersContrast: CONTRAST[(p >> 2) & 3], prefersColorScheme: p & 16 ? "dark" : "light",
    devicePosture: f.posture, horizontalViewportSegments: f.cols, verticalViewportSegments: f.rows, // @ref LLP 1078 D2, D6
    colorGamut: GAMUT[(p >>> 26) & 3], dynamicRange: p & (1 << 28) ? "high" : "standard", // @ref LLP 1100 D9
    pointer: p & 64 ? "none" : p & 32 ? "coarse" : "fine", hover: p & 128 ? "none" : "hover",
    anyPointer: [...(any & 1 ? ["coarse"] : []), ...(any & 2 ? ["fine"] : [])], anyHover: any & 4 ? "hover" : "none",
    screenReader: reporter()?.fields()["screen-reader"] ?? "unknown",
    accessibilityTextSize: false, // a browser has no accessibility text sizes (runner/src/runner/root_font.rs)
    keyboardHeight,
    gpuTier: reporter()?.fields()["gpu-tier"] ?? "high" }; // @ref LLP 1139.003 D2: the page facts' tier; this target has no GPU module, so the screen's class, or the agent's
}
function sameViewportFacts(a, b) {
  for (const key in a) {
    const x = a[key], y = b[key];
    if (x === y) continue;
    if (key === "anyPointer") {
      if (x.length !== y.length || x.some((v, i) => v !== y[i])) return false;
      continue;
    }
    if (key === "segments") {
      if (x.length !== y.length || x.some((s, i) => s.x !== y[i].x || s.y !== y[i].y || s.width !== y[i].width || s.height !== y[i].height)) return false;
      continue;
    }
    return false;
  }
  return true;
}
let Ahead;
/** Takes the reading `viewport` answers the boot from, with the insets for `insets`. The plan calls it where its next
 * statement writes: `fitViewport`, which gives a root that says `resizes-content` its height. */
export const viewportAhead = insets => { Ahead = layoutFacts(insets); };
export function viewport(readers) {
  // The boot answers every reader from this one reading. The plan calls `viewport` in the task that boots, before
  // `mount` writes anything, and the browser delivers no resize or keyboard change inside a task; a reader asked
  // between the boot's writes would bring style and layout up to date with them. What those writes themselves
  // change, the listeners below hear after the boot, and from then on each answer reads the page.
  const needGeometry = Object.values(readers).some(([names]) => names.some(safeArea));
  const atBoot = Ahead ?? layoutFacts(needGeometry);
  let lastFacts = viewportFacts(needGeometry, atBoot), pendingFacts = null;
  (data.reserved ??= {}).exactViewport = (_, a, name) => {
    const [names, shape] = readers[name];
    const facts = pendingFacts ?? viewportFacts(names.some(safeArea), rt.booting?.() ? atBoot : undefined);
    return shape ? shaped(shape, facts, "viewport", name) : byName(readers, name, facts);
  };
  if (typeof addEventListener !== "function") return;
  // @ref LLP 1063 D6 — a resize takes new boxes without animating, what the app commits to answer it included
  const size = () => `${innerWidth}x${innerHeight}`;
  let told = `${atBoot.width}x${atBoot.height}`;
  const changed = () => {
    if (rt.deferForReplacement(changed)) return;
    const next = viewportFacts(needGeometry);
    if (sameViewportFacts(lastFacts, next)) return;
    const nextSize = size(), resized = told !== nextSize;
    pendingFacts = next;
    let ok;
    try {
      ok = asShown(pageShown(), () => commit(() => { for (const r of Resources) if (r.source === "exactViewport") R(r); }, "viewport", undefined, resized));
    } finally {
      pendingFacts = null;
    }
    if (ok !== false) {
      lastFacts = next;
      told = nextSize;
      rt.notifyKeyboardGeometry?.();
    }
  };
  addEventListener("resize", changed);
  globalThis.visualViewport?.addEventListener("resize", changed);
  onKeyboard(changed, globalThis, atBoot.keyboardHeight); // LLP 1039 D9
  onPreferences(changed, Object.values(readers).some(([names]) => names.some(anyInput)));
  onFold(changed);
  viewportChanged = changed;
  (globalThis.exact ??= {}).keyboardChanged = changed;
  shareReporter();
  // The agent's `prefer` fold group (LLP 1078 D7): an empty one re-reads the browser, a filled one is the substitute,
  // re-answered when the agent announces it (`FOLD_EVENT`, which `onFold` hears) once its whole `prefer` is applied.
  // Its `display-mode` is always the substitute (LLP 1039 D7).
  (globalThis.exact ??= {}).fold = { prefer: (f) => preferFold(f && Object.keys(f).length ? f : null), env: foldEnv };
  globalThis.exact.displayMode = { prefer: (mode) => { preferDisplayMode(mode); changed(); } };
  globalThis.exact.anyInput = { prefer: (value) => { preferAnyInput(value); changed(); } };
}
/** `viewport` with `exactViewport().fullscreen` (LLP 1039 D7): imported only by plans that declare `fullscreen`, so
 * plans without it bundle neither `rootFullscreen` nor the `fullscreenchange` listener. */
export function viewportFullscreen(readers) {
  viewport(readers);
  let reported = rootFullscreen();
  const base = data.reserved.exactViewport, at = name => readers[name]?.[0].indexOf("fullscreen") ?? -1;
  data.reserved.exactViewport = (s, a, name) => {
    const out = base(s, a, name), i = at(name);
    if (i >= 0) out[i] = readers[name][1] ? shaped(readers[name][1].fullscreen, reported, "viewport.fullscreen", name) : reported;
    return out;
  };
  const fullChanged = () => {
    if (rt.deferForReplacement(fullChanged)) return;
    const next = rootFullscreen();
    if (next === reported) return;
    const prev = reported, targets = Resources.filter(r => !r.gone && !r.asleep && r.source === "exactViewport" && at(r.name) >= 0);
    reported = next;
    if (targets.length && asShown(pageShown(), () => commit(() => { for (const r of targets) R(r); }, "viewport")) === false) reported = prev;
  };
  (globalThis.exact ??= {}).reportedFullscreen = () => reported;
  if (typeof addEventListener === "function") globalThis.document?.addEventListener?.("fullscreenchange", fullChanged);
}

// A release admits no agent mode (LLP 1069.007 D2): its build writes this false.
const AGENT_ADMITTED = true;
// One reporter per session for both sources (`exactViewport().gpuTier` is a
// page fact), and the agent's `prefer` page group (LLP 1069.000 D6) sets it,
// whichever of them the plan reads.
let pageFacts, pageReaders = {}, pageManifestLang = "en", pageFreezes = false, pageWatching = false, viewportChanged = () => {}, pageChanged = () => {};
const reporter = () => pageFacts !== undefined ? pageFacts : typeof document === "object" && document.createElement
  ? (pageFacts = pageReporter(AGENT_ADMITTED && typeof location === "object" && ["", "1"].includes(new URL(globalThis.performance?.getEntriesByType?.("navigation")[0]?.name ?? location.href).searchParams.get("agent")))) : null;
function shareReporter() {
  const facts = reporter();
  if (!facts) return;
  (globalThis.exact ??= {}).page = { prefer: p => { facts.prefer(p); pageChanged(); if (p?.["gpu-tier"] || p?.["screen-reader"]) viewportChanged(); return facts.read(); }, read: () => facts.read() };
}
// Read outside reactive tracking so `onLine`-only or `dir`-only `exactPage` readers do not subscribe to `#locale`.
const currentLanguage = () => rt.untracked ? rt.untracked(() => rt.resolvedLanguage?.()) : rt.resolvedLanguage?.();
const pageLang = () => currentLanguage()?.[0] || pageManifestLang;
const pageDir = () => currentLanguage()?.[1] ?? "ltr";
const pageFields = f => ({ platform: launchPlatform() ?? "web", visibilityState: f["visibility-state"], frozen: f.frozen, onLine: f.online, canShare: f["can-share"], canShareFiles: f["can-share-files"], canSharePictures: f["can-share-pictures"], canOpenFiles: f["can-open-files"], pictureInPictureEnabled: globalThis.document?.pictureInPictureEnabled === true, hasFocus: f["has-focus"], navigationType: f["navigation-type"], persisted: f.persisted, restores: f.restores, iframePartition: f["iframe-partition"] === true, name: windowName(), presented: f.presented === true, lang: pageLang(), dir: pageDir() });
// `window.name`, an empty one set to `main` the first time it is read, so the tab the person opened is `main` and one a
// link's `target` opened keeps its name (LLP 1030.004 D2). A render has no window: `main`.
const windowName = () => typeof window === "object" && typeof window.name === "string" ? (window.name ||= "main") : "main";
export function page(readers, manifestLang = "en") {
  pageReaders = readers;
  pageManifestLang = manifestLang || "en";
  rt.onLanguageRefresh?.(dirChanged => {
    for (const r of Resources) {
      if (r.source !== "exactPage") continue;
      const names = pageReaders[r.name]?.[0];
      if (!names || names.includes("lang") || (dirChanged && names.includes("dir"))) R(r);
    }
  });
  const facts = reporter();
  (data.reserved ??= {}).exactPage = (_, a, name) => {
    // A render has no page: the bake's answer (runner/src/page.rs `Page::default`).
    const f = facts ? facts.fields() : { "visibility-state": "visible", online: true, "can-share": false, "can-share-files": false, "can-share-pictures": false, "can-open-files": false, "has-focus": true, "navigation-type": "", frozen: false, persisted: false, restores: 0, "iframe-partition": false, presented: false };
    return byName(readers, name, pageFields(f));
  };
  if (!facts) return;
  watchPage();
  // `presented` (LLP 1069.000 D2 r7): true from the first animation frame after the first commit, at which the
  // browser presents its picture; under the agent from the first commit (the reporter's).
  let asked = false;
  if (!facts.agent && !facts.fields().presented && typeof requestAnimationFrame === "function" && rt.After) {
    if (rt.Hosts) rt.Hosts.presenting = true;
    rt.After.push(() => {
      if (asked) return;
      asked = true;
      requestAnimationFrame(() => {
        try { if (facts.presentedNow()) pageChanged(); }
        finally { if (rt.Hosts) { rt.Hosts.presenting = false; rt.Hosts.onPresented?.(); } }
      });
    });
  }
}

// Page fields' readers, and with `freezes` the freeze edge, which physical output and a sequence need even if the
// plan reads no page fields (output.js `watchOutput`).
export function watchPage(freezes = false) {
  pageFreezes ||= freezes;
  const facts = reporter();
  if (!facts || pageWatching) return;
  pageWatching = true;
  let previous = facts.fields();
  Sounds.frozen = previous.frozen;
  pageChanged = () => {
    if (rt.deferForReplacement(pageChanged)) return;
    const next = facts.fields();
    const before = pageFields(previous), after = pageFields(next);
    const readers = Resources.filter(r => r.source === "exactPage" && pageReaders[r.name]?.[0].some(k => before[k] !== after[k]));
    if (!readers.length && !(pageFreezes && previous.frozen !== next.frozen)) { previous = next; return; }
    // Transport consumes the edge in the readers' commit (LLP 1125 D4); a hidden page keeps no cause of its own (D7a).
    if (asShown(next["visibility-state"] !== "hidden", () => commit(() => {
      Sounds.frozen = next.frozen;
      for (const r of readers) R(r);
    }, "page")) !== false) previous = next;
    else Sounds.frozen = previous.frozen;
  };
  facts.onChange(pageChanged);
  watchResume();
  shareReporter();
}

let resumeWatching = false;
/** Subscribe once to browser resume edges to refresh resources with declarative `resume` freshness policies. */
export function watchResume() {
  if (resumeWatching) return;
  const facts = reporter();
  if (!facts?.onResume) return;
  resumeWatching = true;
  facts.onResume(reason => {
    if (rt.deferForReplacement(() => refreshOnResume(reason))) return;
    refreshOnResume(reason);
  });
}

// `exactTime` (runner/src/time.rs) is answered by the entry (build.mjs), the reader's device on a page and the
// unknown date in a render, each reader by its own fields: readers of one source may declare different shapes.
let timeReaders = {};
export function time(readers) { timeReaders = readers; }
/** `facts`: every `exactTime` field, by the runner's names; the fields resource `name` declares, in its order. */
export const timeFields = (name, facts) => byName(timeReaders, name, facts);
/** Answer `exactTime` from the browser's clock and locale, re-answering when the zone offset moves (LLP 1027.000.000 D2). */
export function installExactTime() {
  (data.reserved ??= {}).exactTime = (_, a, name) => {
    const [epochAtZero, utcOffset] = reportTime(rt.clock.now), [locale, timeZone, seed, formatLocale] = reportPlace().split("\0");
    return timeFields(name, { epochAtZero, utcOffset, locale, timeZone, seed: Number(seed), formatLocale: formatLocale || locale, resolvedLocale: rt.resolvedLocale() });
  };
  let told = reportTime(rt.clock.now)[1];
  rt.Clocked.push(() => { const o = reportTime(rt.clock.now)[1]; if (o === told) return; told = o; commit(() => { for (const r of Resources) if (r.source === "exactTime" || r.clock) R(r); }, "time"); });
}

/** Each reader's second entry: the value the build baked, if it baked one
 * (a plan built from source did not): the embedded answer. */
export function activities(readers) {
  (data.reserved ??= {}).exactActivities = (_, a, name) => byName(readers, name, { activities: [], frequentPushesEnabled: false, linked: false, pushToStartToken: null, pushToStartActivities: [] });
}

const geometryAbsent = { available: false, generation: 0, size: null, frame: null, observations: null, cornerInsets: null, cornerRadii: null, margins: null, regions: null, scroll: null, keyboard: null, chrome: null };
/** The geometry facts (LLP 1123 D6) as the browser has laid the page out, read after each commit settles: of the
 * element whose `id` a reader names, its border box's size and its frame in the space it asks for, as the browser
 * draws it, the document's outside every owner, the viewport's for `"window"` and a node's border box's for `"node"`,
 * `none` there where that node or an ancestor of it is transformed, since a bounding rectangle does not recover its
 * own coordinates; unavailable where the element is gone or has no box. The quantities only a native host has, and the observations and
 * margins, which reach the web's boxes through CSS (D17), are `none`. An answer the layout moves is answered again in a
 * commit of its own, its `generation` the number of the layout it reads, and so is one a scroll moves, compared once a
 * frame after it. At D6's bound of eight such commits in a row the answers hold until a layout with another cause: a
 * commit, a resize of the window, a scroll or the person's input. What continues a correction's chain instead is
 * what the correction itself caused: a resize report of an element its commit resized, and, while the chain is held,
 * any scroll or resize report, so a box whose resize handler answers its own growth stops at the bound while a
 * scroll, an animation or an outside resize after a settled correction is followed. */
export function geometry(readers) {
  // Track the active chain's participating readers so a feedback loop stops at eight total commits
  // and holds only its own readers while unrelated readers keep following scrolls and reports (LLP 1123 D6, D17)
  let generation = 0, chain = 0, ours = false;
  const looping = new Set(), held = new Set(), said = new Set();
  // What each reader was told, by its name and arguments, so instances of one declaration reading other elements keep
  // their own; compared with the generation left out, which a refresh moves for every reader
  const told = new Map();
  const answer = (args, generation) => {
    const find = (id) => typeof id === "string" ? globalThis.document?.getElementById?.(id) : null;
    const space = args?.[1] ?? "owner", box = drawnBox(find(args?.[0]), space, space === "node" ? find(args[2]) : null);
    if (!box) return { ...geometryAbsent, generation };
    const [width, height] = box.size, frame = box.frame && { x: box.frame[0], y: box.frame[1], width, height };
    return { ...geometryAbsent, available: true, generation, size: { width, height }, frame };
  };
  const shapedAnswer = (name, args, at = generation) => {
    const [fields, shape] = readers[name], v = answer(args, at);
    return shape ? shaped(shape, v, "geometry", name) : fields.map(n => v[n]);
  };
  const key = (name, args) => JSON.stringify([name, args ?? []]);
  (data.reserved ??= {}).exactGeometry = (_, args, name) => {
    told.set(key(name, args), { name, args, json: JSON.stringify(shapedAnswer(name, args, 0)) });
    return shapedAnswer(name, args);
  };
  // An answer the layout moved since it was read, answered again; at the bound, only the looping readers hold.
  // A correction's own commit counts toward the bound, a report of its layout (`"continue"`) neither counts nor
  // restarts it, a scroll or external resize report starts a fresh chain for non-held readers while keeping held
  // loops stopped, and an independent commit or window resize restarts every reader
  const check = (cause) => {
    if (cause === "geometry") {
      chain += 1;
    } else if (cause === "commit" || cause === "resize") {
      chain = 0;
      looping.clear();
      held.clear();
      said.clear();
      rt.Reporting?.own?.clear();
      rt.Reporting?.ownScroll?.clear();
    } else if (cause === "scroll" || cause === "report") {
      chain = 0;
      looping.clear();
      if (cause === "scroll") rt.Reporting?.own?.clear();
    }
    // Only what a live instance reads now is kept: arguments a reader has left, and a reader gone, leave nothing
    const live = new Set(Resources.filter((r) => r.source === "exactGeometry" && !r.gone).map((r) => key(r.name, r.asked)));
    for (const k of told.keys()) if (!live.has(k)) told.delete(k);
    const liveNames = new Set([...told.values()].map((t) => t.name));
    for (const set of [looping, held, said]) for (const name of [...set]) if (!liveNames.has(name)) set.delete(name);
    const moved = [...new Set([...told.values()].filter((t) => JSON.stringify(shapedAnswer(t.name, t.args, 0)) !== t.json).map((t) => t.name))]
      .filter((name) => !held.has(name));
    if (!moved.length) return;
    if (chain >= 8) {
      const newly = [];
      for (const name of new Set([...looping, ...moved])) {
        held.add(name);
        if (!said.has(name)) { said.add(name); newly.push(name); }
      }
      if (newly.length) say(`geometry-feedback: ${newly.map((n) => `\`${n}\``).join(", ")} moved its own layout eight times in a row; its answers hold until another cause lays the page out (LLP 1123 D6)`);
      return;
    }
    for (const name of moved) looping.add(name);
    generation++;
    ours = true;
    // Snapshot watched elements (resize, intersection, scroll) and scroll ancestors of moved geometry targets
    // before the correction commit so reports or deferred browser scrolls caused by this correction continue its chain (LLP 1123 D6, D17)
    const snap = (e) => {
      const r = e.getBoundingClientRect();
      return `${r.left},${r.top},${r.width},${r.height},${e.scrollLeft ?? 0},${e.scrollTop ?? 0},${e.scrollWidth ?? 0},${e.scrollHeight ?? 0}`;
    };
    const scrollSnap = (e) => `${e.scrollLeft ?? 0},${e.scrollTop ?? 0},${e.scrollWidth ?? 0},${e.scrollHeight ?? 0}`;
    const watchedBefore = [...rt.Reporting?.watched ?? []].map((e) => [e, snap(e), scrollSnap(e)]);
    const scrollTargets = new Set();
    for (const t of told.values()) {
      if (!moved.includes(t.name) || typeof t.args?.[0] !== "string") continue;
      for (let el = globalThis.document?.getElementById?.(t.args[0]); el; el = el.parentElement) scrollTargets.add(el);
    }
    const rootScroller = globalThis.document?.scrollingElement;
    if (rootScroller) scrollTargets.add(rootScroller);
    const scrollsBefore = [...scrollTargets].map((e) => [e, scrollSnap(e)]);
    const winBefore = `${globalThis.scrollX ?? 0},${globalThis.scrollY ?? 0}`;
    // A refreshed name's snapshots go, and those its readers still read come back with the reads: an instance that
    // has gone reads nothing and leaves none
    for (const [k, t] of told) if (moved.includes(t.name)) told.delete(k);
    if (rt.Reporting) rt.Reporting.trackingScroll = true;
    try {
      asShown(pageShown(), () => commit(() => { for (const r of Resources) if (r.source === "exactGeometry" && moved.includes(r.name)) R(r); }, "geometry"));
    } finally {
      if (rt.Reporting) rt.Reporting.trackingScroll = false;
    }
    for (const [e, s, ss] of watchedBefore) {
      if (!e.isConnected) continue;
      if (snap(e) !== s) rt.Reporting.own?.add(e);
      if (scrollSnap(e) !== ss) rt.Reporting.ownScroll?.add(e);
    }
    for (const [e, ss] of scrollsBefore) {
      if (e.isConnected && scrollSnap(e) !== ss) {
        rt.Reporting?.ownScroll?.add(e);
        if (e === rootScroller) {
          rt.Reporting?.ownScroll?.add(globalThis);
          if (globalThis.document) rt.Reporting?.ownScroll?.add(globalThis.document);
        }
      }
    }
    if (`${globalThis.scrollX ?? 0},${globalThis.scrollY ?? 0}` !== winBefore) {
      rt.Reporting?.ownScroll?.add(globalThis);
      if (globalThis.document) rt.Reporting?.ownScroll?.add(globalThis.document);
      if (rootScroller) rt.Reporting?.ownScroll?.add(rootScroller);
    }
  };
  rt.After?.push(() => {
    const reporting = rt.Reporting?.now;
    const own = reporting && rt.Reporting.own?.delete(reporting);
    const cause = ours ? "geometry" : reporting ? (own || (!rt.Reporting.own && held.size > 0) ? "continue" : "report") : "commit";
    ours = false;
    check(cause);
  });
  if (typeof addEventListener !== "function") return;
  addEventListener("resize", () => check("resize"));
  // A scroll moves the boxes it holds without a commit: compare them once a frame after one, while anything is read.
  // A scroll whose target moved during our own geometry correction continues that correction's chain rather than resetting it.
  let scrolled = 0, scrollCause = "scroll";
  addEventListener("scroll", (ev) => {
    const target = ev?.target;
    const isOwn = target != null
      ? !!rt.Reporting?.ownScroll?.delete(target)
      : !!rt.Reporting?.ownScroll?.delete(globalThis);
    if (isOwn && !scrolled) scrollCause = "continue";
    else if (!isOwn) scrollCause = "scroll";
    if (!scrolled && told.size) scrolled = requestAnimationFrame(() => {
      const cause = scrollCause;
      scrolled = 0;
      scrollCause = "scroll";
      check(cause);
    });
  }, { capture: true, passive: true });
  // The person's input lays the page out anew, so what follows it is no correction's
  for (const type of ["pointerdown", "wheel", "keydown", "touchstart"]) addEventListener(type, () => { chain = 0; looping.clear(); held.clear(); said.clear(); rt.Reporting?.own?.clear(); rt.Reporting?.ownScroll?.clear(); }, { capture: true, passive: true });
}
/** The web has no native chain, and no settle loop that leaves a box unsettled until D17: each answered unavailable. */
export function nativeChain(readers) {
  (data.reserved ??= {}).exactNativeChain = (_, a, name) => byName(readers, name, { available: false, generation: 0, entries: null });
}
export function safeAreaUnsettled(readers) {
  (data.reserved ??= {}).exactSafeAreaUnsettled = (_, a, name) => byName(readers, name, { available: false, generation: 0, count: 0, ids: [] });
}

// Replaced with string literals by build.mjs for both the page and its renderer.
export const deliveryFacts = { stream: "embedded", seq: 0, embeddedSeq: 0, staged: false, sunset: "", interpreted: [], compatibilityId: "", version: globalThis.__exactVersion ?? "", buildNumber: globalThis.__exactBuildNumber ?? "", production: globalThis.__exactProduction ?? false, refusedReason: "", refusedSeq: 0, L: "0", E: [] };
export function delivery(readers) {
  (data.reserved ??= {}).exactDelivery = (_, a, name) => {
    const [fields, baked] = readers[name];
    const value = { ...deliveryFacts, ...Object.fromEntries(fields.map((field, i) => [field, baked?.[i] ?? deliveryFacts[field]])), version: deliveryFacts.version, buildNumber: deliveryFacts.buildNumber, production: deliveryFacts.production };
    return byName(readers, name, value);
  };
}

/** `readers`: resource name → [surface name, the shape by field name
 * (names.js `types`)]. A record arrives from the GPU module (`gpu-glue.js`
 * calls the wasm host's `exact_surface_record`); the host's bytes are
 * `name` alone (disposed) or `name\0json`. */
export function canvasPerformance(readers) {
  (globalThis.exact ??= {}).canvasPerformanceRequested = name => Resources.some(r =>
    r.source === "exactCanvasPerformance" && readers[r.name]?.[0] === name && !r.asleep && !r.gone);
  rt.After?.push(() => globalThis.exact?.gpu?.syncPerformance?.());
  surfaces(readers, "exactCanvasPerformance", "canvasPerformanceRecord", 16 * 1024);
}

export function surfaces(readers, source = "exactSurface", report = "surfaceRecord", limit = MAX_RECORD) {
  const records = new Map(), refusals = new Map(), names = new Set(Object.values(readers).map(r => r[0]));
  const kept = source === "exactSurface" ? surfaceKeeps(readers) : null;
  let why = null;
  (data.reserved ??= {})[source] = (_, args, name) => {
    const [surface, shape] = readers[name];
    const text = records.get(surface);
    if (text === undefined) { const seed = kept?.seed(name); if (seed !== undefined) return seed; }
    let json;
    try {
      if (text != null) {
        // surface_record.rs MAX_BYTES (UTF-8 bytes; a third of it in UTF-16 units cannot exceed it).
        const bytes = text.length > limit / 3 ? new TextEncoder().encode(text).length : 0;
        if (bytes > limit) throw new Refusal(`${name}: record is ${bytes} bytes, over the ${limit}-byte limit`);
        try { json = JSON.parse(text); } catch (e) { throw new Refusal(`${name}: ${e.message}`); }
        if (!json || typeof json !== "object" || Array.isArray(json)) throw new Refusal(`${name}: record: expected JSON object`);
      }
      return shaped(shape, json, "record", name);
    } catch (e) { why = String(e?.message ?? e); throw e; }
  };
  const x = globalThis.exact ??= {};
  x[report] = function publish(surface, json) {
    if (rt.deferForReplacement(() => publish(surface, json))) return;
    if (!names.has(surface)) return;
    const was = records.get(surface) ?? null;
    if (was === (json ?? null)) return;
    const put = v => v == null ? records.delete(surface) : records.set(surface, v);
    put(json);
    // A record a reader refuses leaves the last one standing; `state.surfaceRefusals` says why.
    why = null;
    if (!asShown(pageShown(), () => commit(() => { for (const r of Resources) if (r.source === source && readers[r.name]?.[0] === surface) R(r); }, `surface ${surface}`))) {
      put(was); refusals.set(surface, why ?? "refused");
    } else {
      refusals.delete(surface);
      kept?.published(surface, json, name => data.reserved[source](null, null, name));
    }
  };
  x[report === "surfaceRecord" ? "surfaceRefusals" : "canvasPerformanceRefusals"] = () => Object.fromEntries(refusals);
}
const MAX_RECORD = 16 << 20;
// surface_record.rs `shaped`: absent fields are their type's zero, extra keys
// are ignored, anything else of the wrong kind is refused by its path.
function shaped(t, v, path, name) {
  const fail = () => { throw new Refusal(`${name}: ${path}: expected ${Array.isArray(t) ? (t[0] === "?" ? "Option" : "List") : typeof t === "string" ? KIND[t] : "Record"}`); };
  if (typeof t === "string") {
    if (v === undefined) return t === "n" ? 0 : t === "b" ? false : t === "s" ? "" : null;
    if (t === "u") return v === null ? null : fail();
    return (t === "n" && typeof v === "number" && Number.isFinite(v)) || (t === "b" && typeof v === "boolean") || (t === "s" && typeof v === "string") ? v : fail();
  }
  if (Array.isArray(t) && t[0] === "e") return v === undefined ? t[1][0] : typeof v === "string" ? v : fail();
  if (t[0] === "?") return v == null ? null : shaped(t[1], v, path, name);
  if (Array.isArray(t)) {
    if (v === undefined) return [];
    return Array.isArray(v) ? v.map((x, i) => shaped(t[1], x, `${path}[${i}]`, name)) : fail();
  }
  if (v !== undefined && (v === null || typeof v !== "object" || Array.isArray(v))) fail();
  return Object.keys(t).map(k => shaped(t[k], v?.[k], `${path}.${k}`, name));
}
const KIND = { n: "Number", b: "Bool", s: "String", u: "Unit" };


// The launch cache contains only typed values from successful publications.
function surfaceKeeps(readers) {
  const prefix = Kept('kept'), seeds = new Map(), live = new Set(), wanted = new Set(Object.entries(readers).filter(([, r]) => r[2]).map(([name]) => name));
  const limit = 256 * 1024, totalLimit = 2 * (limit + 5), bytes = text => new TextEncoder().encode(text).length;
  const entry = (name, text) => {
    if (typeof text !== 'string' || bytes(text) > 6 * (limit + 5)) throw Error('too large');
    const [surface, signature, value] = JSON.parse(text), row = readers[name];
    if (!row || !row[2] || surface !== row[0] || !sameKeepSignature(signature, row[2]) || !keptFits(row[1], value)) throw Error('shape changed');
    const size = keptSize(row[1], value) + 5 + bytes(surface) + signature.length / 2;
    if (size > limit) throw Error('too large');
    return {value, size:size + 5};
  };
  const available = () => {
    try { return !globalThis.__exactRender && typeof localStorage !== 'undefined'; } catch { return false; }
  };
  const entries = () => Array.from({length: localStorage.length}, (_, i) => localStorage.key(i)).filter(k => k?.startsWith(prefix));
  const remove = name => { try { if (available()) localStorage.removeItem(prefix + name); } catch {} };
  try { if (available()) for (const key of entries()) if (!wanted.has(key.slice(prefix.length))) localStorage.removeItem(key); } catch {}
  return {
    seed(name) {
      if (!wanted.has(name) || live.has(readers[name][0]) || !available()) return undefined;
      if (!seeds.has(name)) {
        let value;
        try {
          const text = localStorage.getItem(prefix + name);
          if (text !== null) {
            value = entry(name, text).value;
          }
        } catch { remove(name); }
        seeds.set(name, value);
      }
      return seeds.get(name);
    },
    published(surface, json, read) {
      live.add(surface);
      for (const [name, row] of Object.entries(readers)) {
        if (row[0] !== surface || !wanted.has(name)) continue;
        seeds.delete(name);
        if (json == null || !available()) continue;
        const value = withoutHostFacts(row[1], read(name)), text = `[${JSON.stringify(surface)},${JSON.stringify(row[2])},${keptEncode(row[1], value)}]`;
        let size;
        try { size = entry(name, text).size; } catch { remove(name); say(`too big to keep: resource ${name}`); continue; }
        try {
          const key = prefix + name, others = entries().filter(k => k !== key).flatMap(k => {
            try { return [[k, entry(k.slice(prefix.length), localStorage.getItem(k)).size]]; } catch { localStorage.removeItem(k); return []; }
          }).sort((a, b) => b[1] - a[1]);
          let total = size + others.reduce((n, [, size]) => n + size, 0);
          for (const [other, size] of others) { if (total <= totalLimit) break; localStorage.removeItem(other); total -= size; }
          if (localStorage.getItem(key) !== text) localStorage.setItem(key, text);
        } catch (e) { say(`kept surface ${name}: ${e}`); }
      }
    }
  };
}
// The members a host adds to a surface's record (a GPU canvas's `presented`, LLP 1009 D9) are this
// launch's: a kept record holds each as absent, as the runner's `HOST_FIELDS`.
function withoutHostFacts(t, v) {
  if (typeof t !== 'object' || Array.isArray(t) || !Object.hasOwn(t, 'presented')) return v;
  const at = Object.keys(t).indexOf('presented'), absent = t.presented === 'b' ? false : null;
  return v.map((x, i) => i === at ? absent : x);
}
function keptFits(t, v) {
  if (typeof t === 'string') return t === 'n' ? typeof v === 'number' && Number.isFinite(v) : t === 's' ? typeof v === 'string' : t === 'b' ? typeof v === 'boolean' : v === null;
  if (t[0] === '?') return v === null || keptFits(t[1], v);
  if (t[0] === 'e') return typeof v === 'string' && t[1].includes(v);
  if (Array.isArray(t)) return Array.isArray(v) && v.every(x => keptFits(t[1], x));
  const fields = Object.values(t); return Array.isArray(v) && v.length === fields.length && fields.every((f, i) => keptFits(f, v[i]));
}
function keptSize(t, v) {
  if (t === 'n') return 9;
  if (t === 'b') return 2;
  if (t === 's' || t[0] === 'e') return 5 + new TextEncoder().encode(v).length;
  if (t === 'u') return 1;
  if (t[0] === '?') return 1 + (v === null ? 0 : keptSize(t[1], v));
  if (Array.isArray(t)) return 5 + v.reduce((n, x) => n + keptSize(t[1], x), 0);
  return 5 + Object.values(t).reduce((n, f, i) => n + keptSize(f, v[i]), 0);
}

function keptEncode(t, v) {
  if (t === 'n') return Object.is(v, -0) ? '-0' : JSON.stringify(v);
  if (typeof t === 'string' || t[0] === 'e') return JSON.stringify(v);
  if (t[0] === '?') return v === null ? 'null' : keptEncode(t[1], v);
  if (Array.isArray(t)) return `[${v.map(x => keptEncode(t[1], x)).join(',')}]`;
  return `[${Object.values(t).map((f, i) => keptEncode(f, v[i])).join(',')}]`;
}
// Match `runner/src/surface_record.rs` `keep_signature_matches`: enum members
// (`TypeKind::String`, 2) compare as sets, keeping record field order significant.
function sameKeepSignature(saved, current) {
  if (typeof saved !== 'string' || typeof current !== 'string') return false;
  if (saved === current) return true;
  const a = canonicalKeepSig(saved);
  return a !== null && a === canonicalKeepSig(current);
}
function canonicalKeepSig(hex) {
  if (hex.length < 10 || (hex.length & 1) !== 0 || !/^[0-9a-f]+$/i.test(hex)) return null;
  const bytes = new Uint8Array(hex.length / 2);
  for (let i = 0; i < bytes.length; i++) bytes[i] = parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  if (bytes[0] !== 6) return null;
  const view = new DataView(bytes.buffer), utf8 = new TextDecoder('utf-8', { fatal: true });
  const count = view.getUint32(1, true);
  let pos = 5;
  if (count > bytes.length - pos) return null;
  const items = [];
  try {
    for (let i = 0; i < count; i++) {
      if (pos >= bytes.length) return null;
      const tag = bytes[pos++];
      if (tag === 0) {
        if (pos + 8 > bytes.length) return null;
        const n = view.getFloat64(pos, true); pos += 8;
        if (!Number.isFinite(n)) return null;
        items.push(n);
      } else if (tag === 1) {
        if (pos >= bytes.length || bytes[pos] > 1) return null;
        items.push(bytes[pos++] === 1);
      } else if (tag === 2) {
        if (pos + 4 > bytes.length) return null;
        const n = view.getUint32(pos, true); pos += 4;
        if (n > bytes.length - pos) return null;
        items.push(utf8.decode(bytes.subarray(pos, pos + n)));
        pos += n;
      } else return null;
    }
  } catch { return null; }
  if (pos !== bytes.length) return null;
  let at = 0;
  const node = (depth) => {
    if (depth > 32 || at + 3 > items.length) return null;
    const kind = items[at++], name = items[at++], hasElem = items[at++];
    if (typeof kind !== 'number' || !Number.isInteger(kind) || Object.is(kind, -0) || kind < 0 || kind > 6) return null;
    if (typeof name !== 'string' || typeof hasElem !== 'boolean') return null;
    const elem = hasElem ? node(depth + 1) : null;
    if (hasElem && elem === null) return null;
    if (at >= items.length) return null;
    const len = items[at++];
    if (typeof len !== 'number' || !Number.isInteger(len) || Object.is(len, -0) || len < 0 || len > (items.length - at) / 5) return null;
    const fields = [];
    for (let i = 0; i < len; i++) {
      if (at >= items.length) return null;
      const fname = items[at++];
      if (typeof fname !== 'string') return null;
      const fty = node(depth + 1);
      if (fty === null) return null;
      fields.push([fname, fty]);
    }
    if (kind === 2) {
      const seen = new Set(), members = [];
      for (const f of fields) {
        const key = JSON.stringify(f);
        if (!seen.has(key)) { seen.add(key); members.push(key); }
      }
      members.sort();
      return [kind, name, elem, members];
    }
    return [kind, name, elem, fields];
  };
  const root = node(0);
  return root !== null && at === items.length ? JSON.stringify(root) : null;
}

// The router on the JS target (LLP 1038; route/src), re-exported by rt.js: the verbs and reads, the route table, and the
// router slot's changes to the browser's history.
import { Refusal, effect, After, Before, journal, clock, commit, W, fact, Hosts, Resources, Assigned, refused, useRouterValidation, useRoutes, launchVisits, Origin, Answering, Delivered, flushReplay } from "./rt.js";
import { Counting } from "./held.js";
import { navigationRoots, History, Navigate, dispatchNavigation, useExternalNavigation, closeAutoPopoversAt } from "./document.js";
import { sampleBefore, putBack, waitFor, projected, fragmentPlaced, moveDone } from "./document-scroll.js";
import { canonical, fragmentOf, cleanURL, dec, matchPattern, segmentOf } from "./route-pattern.js";
import { loadOnce } from '../web/load-once.js';
import { linkDestination, launchLocation as browserLocation } from "./navigation.js";
import { documentScrolls } from "./document-places.js";

const loads = {};
export { canonical };
const say = line => journal.push(`t=${clock.now} ${line}`);
// A Router is [tab, tabs, next]; a Tab [name, stack]; an Entry
// [id, name, url, tab, params, fragment], params positional in the table's
// first-declaration order of distinct `:names`.
let Routes = [];
export let Names = [];
let ExtDefault = false, ExtFallback = -1;
const names = p => p.split("/").filter(s => s[0] === ":").map(s => s.slice(1));
const parseRoutes = table => table.map(([name, pattern, parent, tab, notfound, external = 0, fb = -1, links]) => ({ name, pattern, parent, tab, notfound, ext: !!external, fb, links }));
/** The plan's route table: [name, pattern, parent, tab, notfound, ext?, fb?] rows. EXACT: and `links`, the values of
 * the route's parameter that a link reaches in place, where the route lists them (`links=`). */
export function routes(table, ext = null) {
  Routes = parseRoutes(table);
  Valid = null;
  ExtDefault = !!ext?.[0];
  ExtFallback = ext?.[1] ?? -1;
  Names = [];
  for (const r of Routes) if (!r.notfound) for (const n of names(r.pattern)) if (!Names.includes(n)) Names.push(n);
  useRoutes(Routes, routeAt, routeMatches);
  useExternalNavigation(navigateExternal);
}
/** Whether this launch resolves (with no prior stack visits and no fragment) to one of `baked` static routes.
 * Mirrors `launch` without mutating `Routes`, journaling, or caching `checkpoint()`. */
export function bakedLaunch(baked, table, ext = null) {
  if (typeof location !== "object" || typeof location.pathname !== "string" || launchVisits().length) return false;
  let at = browserLocation();
  const rows = parseRoutes(table), extDefault = !!ext?.[0], extFallback = ext?.[1] ?? -1;
  const match = url => {
    const i = url.startsWith("/") ? matchPattern(rows, url) : -1;
    return i >= 0 ? i : rows.findIndex(r => r.notfound);
  };
  const external = at && at !== "/";
  at = stripShareIdParam(at);
  if (external) {
    const i = match(canonical(at));
    if (i < 0) {
      if (extDefault) at = extFallback >= 0 ? canonical(rows[extFallback].pattern) : "/";
    } else if (rows[i].ext) {
      at = rows[i].fb >= 0 ? canonical(rows[rows[i].fb].pattern) : "/";
    }
  }
  if (match(canonical(at)) < 0) at = "/";
  return fragmentOf(at) === "" && baked.includes(canonical(at));
}
/** Mirror of `exact_route::Table::check_external` (LLP 1038 D8). */
function checkExternal(location) {
  const url = canonical(location), m = matchRoute(url);
  if (!m) {
    if (!ExtDefault) return { ok: location };
    const fb = ExtFallback >= 0 ? Routes[ExtFallback] : null;
    if (fb) { const target = canonical(fb.pattern); return { ok: target, why: `no route accepts external entry (${url}); opening ${target}` }; }
    return { err: `no route accepts external entry (${url})` };
  }
  const r = Routes[m[0]];
  if (!r.ext) return { ok: location };
  const fb = r.fb >= 0 ? Routes[r.fb] : null;
  if (fb) { const target = canonical(fb.pattern); return { ok: target, why: `route \`${r.name}\` does not accept external entry (${url}); opening ${target}` }; }
  return { err: `route \`${r.name}\` does not accept external entry (${url})` };
}
const empty = () => Names.map(() => "");
function matchRoute(url) {
  const params = empty(), index = matchPattern(Routes, url, (name, value) => { params[Names.indexOf(name)] = value; });
  if (index >= 0) return [index, params];
  const nf = Routes.findIndex(r => r.notfound);
  return nf < 0 ? null : [nf, empty()];
}
const roots = () => { const r = Routes.map((x, i) => x.tab ? i : -1).filter(i => i >= 0); return r.length || !Routes.length ? r : [0]; };
/** EXACT: whether a link to `location` (a path and query) is followed in place: a declared route matches it, never only
 * the notfound fallback, and where the route lists its links (`links=`) its parameter's value is one of them. A link to
 * another value under the pattern is the browser's to load, fragment and all: the server says what is there, another
 * app's page or none. The path `shown` (the visit on top's location) is followed whatever its value, since the document
 * is already this app's there, as a fragment or query link names it (`linkDestination`). Only a link asks this: a
 * launch, Back, Forward, the app's own verbs and the development page's `navigate` take every value the pattern does. */
export function follows(location, shown = "") {
  const url = canonical(location), m = matchRoute(url), route = m && Routes[m[0]], path = u => u.split("?")[0];
  if (!route || route.notfound) return false;
  return !route.links || route.links.includes(m[1][Names.indexOf(names(route.pattern)[0])]) || path(url) === path(shown);
}
function rootFor(i) {
  const rs = roots();
  if (!Routes[i].notfound) for (let c = i, k = 0; c != null && c >= 0 && k <= Routes.length; c = Routes[c].parent, k++) if (rs.includes(c)) return c;
  return rs[0];
}
const path = (r, values) => r.pattern.split("/").map(s => s[0] === ":" ? segmentOf(values.shift() ?? "") : s).join("/");
const segments = p => p === "/" ? [] : p.replace(/^\//, "").split("/");
const isStructuralPrefix = (a, b) => !!b && a.length <= b.length && a.every((s, j) => s[0] === ":" ? b[j][0] === ":" : s === b[j]);
function chain(location) {
  const url = canonical(location), m = matchRoute(url);
  if (!m) return [];
  const [index, params] = m, root = rootFor(index);
  if (root == null) return [];
  const idx = [index], hasTabs = Routes.some(r => r.tab);
  for (let p = Routes[index].parent; idx.at(-1) !== root && p != null && p >= 0; p = Routes[p].parent) { if (idx.includes(p)) return []; idx.push(p); }
  if (hasTabs && !idx.includes(root)) idx.push(root);
  const leafPat = Routes[index].notfound ? null : segments(canonical(Routes[index].pattern)), parts = segments(url.split("?")[0]);
  return idx.reverse().map(i => {
    const r = Routes[i], own = empty(), pat = segments(canonical(r.pattern));
    const positional = i !== index && isStructuralPrefix(pat, leafPat), values = [];
    for (let j = 0; j < pat.length; j++) {
      if (pat[j][0] !== ":") continue;
      const n = pat[j].slice(1), v = positional ? dec(parts[j], false) : params[Names.indexOf(n)];
      own[Names.indexOf(n)] = v;
      values.push(v);
    }
    const at = i === index ? url : canonical(path(r, values));
    // An ancestor whose location an earlier, partly overlapping route names is left out (exact-route `chain`).
    return i === index || matchPattern(Routes, at) === i ? { name: r.name, url: at, tab: Routes[root].name, params: own } : null;
  }).filter(d => d);
}
const entry = (id, d, fragment = "") => [id, d.name, d.url, d.tab, d.params, fragment];
function refuse(r, why) { say(`router: ${why}`); return r; }
function mint(r, d, fragment) { const id = r[2]; r[2] = id + 1; return entry(id, d, fragment); }
/** The visit `e` with the fragment a location named: `e` itself when it already has it (LLP 1153 D5). */
const arrive = (e, fragment) => e[5] === fragment ? e : [...e.slice(0, 5), fragment];
const sel = r => r[1].findIndex(t => t[0] === r[0] && t[1].length);
const copy = r => [r[0], r[1].map(t => [t[0], t[1].slice()]), r[2]];
const Launched = new WeakMap();
const mapLaunched = list => list;
/** A launch: the location's chain, else, when no route matches it and no `notfound` route absorbs it (an app with no
 * navigation root, which the compiler writes none for: LLP 1116.009 D2), the first screen's (`/`), the refusal journaled;
 * the runner's `RouterContext::launch` (runner/src/runner/router.rs). The app boots, and its first commit puts `/` in the
 * address bar. After a reload the page's earlier visits (`before`), which Back returns to, are beneath it, as the
 * runner's own `go` to each in turn leaves them; `Launched` records each entry's visit, tab, fragment and stack for the
 * history's first commit (LLP 1038 D7). */
export function launch(location, before = launchVisits()) {
  const external = location && location !== "/"; // of the location as given, as the web host's boot judges it (host/web/src/abi.rs)
  location = stripShareIdParam(location); before = before.map(stripShareIdParam);
  if (external) {
    const ext = checkExternal(location);
    if (ext.err) { say(`router external launch refused: ${ext.err}`); location = "/"; before = []; }
    else if (ext.why) { say(`router external launch refused: ${ext.why}`); location = ext.ok; before = []; }
  }
  if (!chain(location).length) { say(`router launch refused: no route matches ${canonical(location)}`); location = "/"; before = []; }
  let r = null;
  const entries = [];
  for (const v of before) {
    if (!chain(v).length) { entries.push(null); continue; }
    r = r ? follow_(r, v) : open_(["", [], 0], v);
    const s = stack_(r), top = s.at(-1), frag = fragmentOf(v);
    entries.push({ id: top[0], url: frag ? `${top[2]}#${frag}` : top[2], tab: r[0], beneath: s.slice(0, -1).map(e => e[0]), under: s.slice(0, -1).map(e => e[2]) });
  }
  const out = r ? follow_(r, location) : open_(["", [], 0], location);
  if (entries.some(e => e)) Launched.set(out, entries);
  return out;
}
/** A reload's router carry: keep only a stack the new table still describes; otherwise launch its old top. */
export function carryRouter(old, location) { const tabs = roots().map(i => Routes[i].name), stacks = old?.[1], valid = Array.isArray(stacks) && stacks.length === tabs.length && stacks.every((t, i) => t?.[0] === tabs[i] && Array.isArray(t[1]) && t[1].every(e => { const m = e?.length === 6 && matchRoute(e[2] ?? ""); return m && Routes[m[0]].name === e[1]; })); if (!valid) return launch(stacks?.find(t => t?.[0] === old?.[0])?.[1]?.at(-1)?.[2] ?? location); const out = copy(old); for (const t of out[1]) for (const e of t[1]) { const clean = canonical(stripShareIdParam(e[2])); if (clean !== e[2]) e[2] = clean; e[4] = matchRoute(e[2])[1]; } return out; }
const SHARE_ID_PARAM = "_exact_share";
/** Strip the reserved `_exact_share` launch token on non-claim navigations (LLP 1133.024 D3).
 * Normalizes leading/trailing control characters and removes literal `\t`/`\n`/`\r` first
 * (matching `route-pattern.js::cleanURL`), and re-trims the new tail pair when removing a trailing
 * parameter without a fragment so normalization can never reassemble `_exact_share`. `launch`,
 * `navigating` and `navigateExternal` strip; the verbs beneath them take a stripped location. */
function stripShareIdParam(location) {
  const cleaned = cleanURL(location);
  const hashAt = cleaned.indexOf("#");
  const beforeFrag = hashAt < 0 ? cleaned : cleaned.slice(0, hashAt);
  const qAt = beforeFrag.indexOf("?");
  if (qAt < 0) return location;
  const query = beforeFrag.slice(qAt + 1);
  const pairs = query.split("&").filter(Boolean);
  let changed = false;
  const kept = [];
  for (const pair of pairs) {
    const eq = pair.indexOf("=");
    const key = eq < 0 ? pair : pair.slice(0, eq);
    if (dec(key, true) === SHARE_ID_PARAM) changed = true;
    else kept.push(pair);
  }
  if (!changed) return location;
  if (hashAt < 0) {
    while (kept.length) {
      const last = kept.at(-1);
      let end = last.length;
      while (end > 0 && last.charCodeAt(end - 1) <= 0x20) end--;
      if (end === last.length) break;
      const trimmed = last.slice(0, end), eq = trimmed.indexOf("=");
      if (dec(eq < 0 ? trimmed : trimmed.slice(0, eq), true) === SHARE_ID_PARAM) kept.pop();
      else break;
    }
  }
  const base = beforeFrag.slice(0, qAt);
  const fragment = hashAt < 0 ? "" : cleaned.slice(hashAt);
  return kept.length ? `${base}?${kept.join("&")}${fragment}` : `${base}${fragment}`;
}
function open_(r, location) {
  const c = chain(location);
  if (!c.length) return refuse(r, `no route matches ${canonical(location)}`);
  const out = copy(r);
  // The location's own tab is seeded at its chain's first visit: a query on a root location or a flat untabbed sibling spends id 0 (exact-route `open`).
  if (!out[1].length) for (const i of roots()) out[1].push([Routes[i].name, [mint(out, Routes[i].name === c[0].tab ? c[0] : { name: Routes[i].name, url: canonical(Routes[i].pattern), tab: Routes[i].name, params: empty() })]]);
  const t = out[1].find(t => t[0] === c[0].tab), leaf = c.length - 1, fragment = fragmentOf(location);
  if (!t) return refuse(r, `unknown tab ${c[0].tab}`);
  // The leaf takes the location's fragment; an ancestor kept keeps its own.
  t[1] = c.map((d, k) => t[1][k]?.[2] === d.url ? entry(t[1][k][0], d, k === leaf ? fragment : t[1][k][5]) : mint(out, d, k === leaf ? fragment : ""));
  out[0] = c[0].tab;
  return out;
}
function dest(r, location) { const url = canonical(location), m = matchRoute(url); return m && { name: Routes[m[0]].name, params: m[1], url, tab: r[0] }; }
function push_(r, location) {
  if (!r[1].length) return open_(r, location);
  const d = dest(r, location), i = sel(r);
  if (!d) return refuse(r, `no route matches ${canonical(location)}`);
  if (i < 0) return refuse(r, "router has no selected stack");
  const top = r[1][i][1].at(-1), fragment = fragmentOf(location);
  if (top?.[2] === d.url) { // the location on top: no new visit, a new fragment on it (route/src/router.rs)
    if (top[5] === fragment) return r;
    const out = copy(r), s = out[1][i][1]; s[s.length - 1] = arrive(top, fragment); return out;
  }
  const out = copy(r); out[1][i][1].push(mint(out, d, fragment)); return out;
}
function replace_(r, location) {
  if (!r[1].length) return open_(r, location);
  const d = dest(r, location), i = sel(r);
  if (!d) return refuse(r, `no route matches ${canonical(location)}`);
  if (i < 0) return refuse(r, "router has no selected stack");
  const out = copy(r), s = out[1][i][1]; s[s.length - 1] = entry(s.at(-1)[0], d, fragmentOf(location)); return out;
}
function back_(r) { const i = sel(r); if (i < 0 || r[1][i][1].length < 2) return r; const out = copy(r); out[1][i][1].pop(); return out; }
function select_(r, name) {
  const i = r[1].findIndex(t => t[0] === name && t[1].length);
  if (i < 0) return refuse(r, `unknown tab ${name}`);
  const out = copy(r); if (r[0] === name) out[1][i][1].length = 1; out[0] = name; return out;
}
function go_(r, location, returns = true) {
  const url = canonical(location), fragment = fragmentOf(location);
  if (!matchRoute(url)) return refuse(r, `no route matches ${url}`);
  const s = stack_(r), at = s.map(e => e[2]).lastIndexOf(url);
  if (at === s.length - 1 && s[at][5] === fragment) return r;
  // The top takes the location's fragment; a visit returned to takes it only when the location has one (route/src/router.rs).
  if (at >= 0 && (returns || at === s.length - 1)) { const i = sel(r); if (i < 0) return r; const out = copy(r), t = out[1][i][1]; if (at === t.length - 1 || fragment) t[at] = arrive(t[at], fragment); t.length = at + 1; return out; }
  const other = r[1].findIndex(t => t[0] !== r[0] && t[1].at(-1)?.[2] === url);
  if (other < 0) return push_(r, location);
  const out = copy(r), t = out[1][other][1]; if (fragment) t[t.length - 1] = arrive(t.at(-1), fragment); return select_(out, out[1][other][0]);
}
/** `go_` without popping to a visit beneath on the selected stack (LLP 1115.000 D4.3). */
const follow_ = (r, location) => go_(r, location, false);
/** Whether `go(r, location)` answers `t`: `r` still shows the visit `t` left and `location` is `t`'s, with no fragment
 * or `t`'s own (route/src/traversal.rs `Traversal::answers`). Returns `[url, fragment]` when it answers, else null. */
function answers(r, t, location) {
  const url = t && canonical(t.url), fragment = t && fragmentOf(t.url), f = fragmentOf(location);
  return t != null && top_(r)[0] === t.from && canonical(stripShareIdParam(location)) === url && (!f || f === fragment) ? [url, fragment] : null;
}
/** `go(r, location)` in answer to the Back or Forward `t` (LLP 1038 §3, a traversal's `go`; route/src/traversal.rs
 * `traverse`): when `r` still shows the visit it left and `location` is its entry's, with no fragment or the entry's,
 * the entry's visit selected, its stack ending at it, at the entry's whole location; else, when `r` no longer holds it, made
 * again in the entry's tab above the longest prefix of the visits beneath it the tab holds, the rest made again first.
 * Its receipt is `Traversed`'s. Null when it does not answer `t`, `t` names no visit, or what the visit needs is unknown: an ordinary `go`. */
function traverse_(r, t, dest) {
  if (t?.visit == null || !dest) return null;
  const [url, fragment] = dest;
  const place = (tab, u) => { const m = matchRoute(u); return m && { name: Routes[m[0]].name, params: m[1], url: u, tab }; };
  const out = copy(r), rebound = [], at = out[1].findIndex(s => s[1].some(e => e[0] === t.visit));
  if (at >= 0) {
    const s = out[1][at][1], k = s.findIndex(e => e[0] === t.visit), d = s[k][2] !== url && place(s[k][3], url);
    // The entry's location is what the address shows; a visit replaced since its entry was written takes it back
    if (d === null) return null;
    s.length = k + 1;
    s[k] = d ? entry(s[k][0], d, fragment) : arrive(s[k], fragment);
    out[0] = out[1][at][0];
  } else {
    const s = out[1].find(x => x[0] === t.tab)?.[1];
    if (!s) return null;
    let held = 0;
    while (held < t.beneath.length && s[held]?.[0] === t.beneath[held][0]) held++;
    s.length = held;
    for (const [id, u] of [...t.beneath.slice(held), [t.visit, url]]) {
      const d = u != null && place(t.tab, canonical(u));
      if (!d) return null;
      const e = mint(out, d, id === t.visit && u === url ? fragment : "");
      rebound.push([id, e[0]]);
      s.push(e);
    }
    out[0] = t.tab;
  }
  Traversed.set(out, { delivery: t.delivery, top: top_(out)[0], rebound });
  return out;
}
// What each traversal's `go` returned, with its receipt, which the history settles the Back or Forward by when the
// router is assigned that very value (`changeOf`)
const Traversed = new WeakMap();
/** `go` in answer to the Back or Forward `t`, when one delivers it; otherwise `follow_`, which adds a visit for a link
 * instead of popping to one beneath (LLP 1115.000 D4.3). */
const traversing = t => (r, location) => {
  const dest = answers(r, t, location);
  return traverse_(r, t, dest) ?? (dest ? go_(r, location) : follow_(r, location));
};
const opening = t => (r, location) => traverse_(r, t, answers(r, t, location)) ?? open_(r, location);
const stack_ = r => r[1].find(t => t[0] === r[0])?.[1] ?? [];
const top_ = r => stack_(r).at(-1) ?? [0, "", "", "", empty(), ""];
const depth_ = r => stack_(r).length;
const params_ = (r, name) => stack_(r).map(e => e[4][Names.indexOf(name)]).filter(v => v);
/** `fragment(entry)` (LLP 1153 D5): reads any entry, as `searchParam` does. */
export const x_fragment = e => e[5];
export function x_searchParam(e, name) {
  const at = e[2].indexOf("?"); if (at < 0) return "";
  const q = e[2].slice(at + 1);
  for (const pair of q.split("#")[0].split("&").filter(Boolean)) { const [k, ...v] = pair.split("="); if (dec(k, true) === name) return dec(v.join("="), true); }
  return "";
}
// A received share's files by token (LLP 1133.024 D3; runner/src/runner/router.rs `share`): a token not set this launch answers none.
const Shared = new Map(); let SharedSet = null; const sharedSet = () => SharedSet ??= fact(); // made at first use: rt.js imports this module before its own body runs
export function x_sharedFiles(e, name) {
  sharedSet().get();
  const token = x_searchParam(e, name), files = Shared.get(token);
  if (!files && token) say(`router sharedFiles refused: no share under \`${name}\` this launch`);
  return files ?? [[], 0, 0];
}
/** The web has no durable share inbox, so `shareId(entry)` always answers `""` (LLP 1133.024 D3). */
export const x_shareId = () => "";
/** What the host copied of a share so far: `files` Picked records, then the counts. */
export function setShared(token, files, dropped, pending) {
  say(`share: ${files.length} files set, ${pending} pending, ${dropped} dropped`);
  Shared.set(token, [files, dropped, pending]); Origin.as(Origin.person(), () => commit(() => sharedSet().bump(), "shared"));
}
export const x_path = (name, ...values) => path(Routes.find(r => r.name === name && !r.notfound), values);
/** The router slot's changes, to the browser's history (`navigation.js`,
 * the web host's own), and a popstate back as the navigation root's
 * `navigate` (LLP 1038 D7, D11). */
let RouterSlot = null, Shown = null, Early = null, Again = null;
const shownUrl = () => { const r = RouterSlot?.n?.v; return r && isValid(r) ? top_(r)[2] : ""; };
/** The platform's own Back from the selected visit `id`, with no `navigate` handler (LLP 1115 D5): the router's `back`
 * as a commit of its own, the runner's `host_back`, for the Back or Forward `t` when one delivers it. */
function hostBack(id, t) { const r = RouterSlot?.n.v; if (r && isValid(r) && top_(r)[0] === id && depth_(r) > 1) { const next = back_(r); if (t) Delivered.set(next, t); Origin.as(Origin.person(), () => commit(() => W(RouterSlot, next), "host back")); } }
/** The platform's own navigation to `location`, with no `navigate` handler (LLP 1115.000 D4.3), as a commit of its
 * own; nothing when it leaves the router as it is. In answer to a Back or Forward `t`, `traverse_` restores the
 * entry's visit by id (LLP 1038 §3, a traversal's `go`); otherwise `follow_` adds a visit as a browser link does. */
function hostGo(location, t) {
  const r = RouterSlot?.n.v; if (!r || !isValid(r)) return;
  const next = navigating(traversing(t), r, location); if (next === r) return; if (t) Delivered.set(next, t); Origin.as(Origin.person(), () => commit(() => W(RouterSlot, next), "host go"));
}
// @ref LLP 1153 D5 — the scroll to a fragment, the browser's own step made once the route's data has arrived (the
// runner's `fragment_command`): no resource waiting for its source and no owned request in flight, a mutation's
// included and a held or forgotten one not (held.js `Counting`, the runner's `has_pending`). `fragment.js` finds and holds the
// target while the route's pictures load; it loads at first use. `Navigations`: what each `open`, `push`, `replace`
// or `go` to a location with a fragment returned, with the visit and fragment it left on top: an explicit navigation,
// which scrolls even to the fragment the visit already shows, where a return by `back` or `select` keeps its place.
// It counts only when a commit that lands writes that very value to the router (`assigned`), never for a value merely
// computed. `Due` waits for the data; `Scheduled` waits for the module, and either is let go when its visit stops
// showing that fragment or the app scrolls into view itself.
let Navigations = [], Due = null, Scheduled = null, Activations = 0;
const fragments = () => loadOnce(loads, "Fragments", () => import("./fragment.js"));
const pageRoot = () => document.getElementById("exact-root");
function navigating(f, r, location) {
  location = stripShareIdParam(location);
  let next = f(r, location); const fragment = fragmentOf(location), t = top_(next);
  // A new value even where nothing changed, so that assigning it is told from assigning the router itself (`assigned`).
  if (fragment && t[2] === canonical(location) && t[5] === fragment) { if (next === r) next = copy(r); Navigations.push([next, t[0], fragment]); }
  return next;
}
/** The navigation the commit just made assigned the router, once: none when the commit was refused. */
function assigned() {
  const v = Assigned.v, found = v !== undefined && !refused() ? Navigations.find(n => n[0] === v) : null;
  Assigned.v = undefined; Navigations = [];
  return found ?? null;
}
const shows = ({ visit, fragment }) => { const r = RouterSlot?.n?.v, t = r && isValid(r) && top_(r); return !!t && t[0] === visit && t[5] === fragment; };
/** Whether the route's data has arrived: no resource waiting for its source and no owned request in flight, a
 * mutation's included and a held or forgotten one not (held.js `Counting`, the runner's `has_pending`). */
function arrived() {
  for (const t of Counting) if (t.held() && !t.r?.gone) return false;
  return !Resources.some(r => !r.gone && r.waiting);
}
function fragmentDue() {
  if (Due && !shows(Due)) Due = null;
  if (!Due || !Due.now && !arrived()) return;
  const due = Scheduled = Due; Due = null;
  fragments().then(f => { if (Scheduled !== due || !shows(due)) return; Scheduled = null; f.scroll(pageRoot(), due.visit, due.fragment, say, due.activation); fragmentPlaced(); }, e => say(`fragment: ${e.message}`));
}
/** The scroll `op` asks for, armed now: a scroll by the person from here cancels it (navigation.js `personScrolls`). */
function wantScroll(op) {
  op.activation = ++Activations; op.since = History?.personScrolls;
  // A plain-window document app's page that starts over has nothing to wait for: its top is its top before its content
  // arrives, as a page between documents opens at its top.
  Due = { visit: op.top, fragment: op.fragment, activation: op.activation, now: !op.fragment && !op.traversal && documentPlaces() }; Scheduled = null;
  fragments().then(f => f.arm(pageRoot(), op, History)); queueMicrotask(fragmentDue);
}
// `made`: the value the commit assigned, which names the delivery that made it and its receipt. `previous`: the visit
// `shown` before the change, where it still stands, at its whole location, which a push over a `replace` moves its
// entry to (navigation/history.js)
const changeOf = (r, top, scroll, removed = [], made = r, shown) => ({ top: top[0], url: top[5] ? `${top[2]}#${top[5]}` : top[2], fragment: top[5], scroll, removed, previous: (e => e && [e[0], e[5] ? `${e[2]}#${e[5]}` : e[2]])(r[1].flatMap(t => t[1]).find(e => e[0] === shown)), visits: r[1].flatMap(t => t[1].map(e => [e[0], e[2]])), roots: r[1].flatMap(t => t[1].slice(0, 1).map(e => e[0])), tab: r[0], chain: chain(top[2]).map(d => [d.url, d.tab]), traversed: Traversed.get(made), delivery: Delivered.get(made)?.delivery });
/** Tells page scrolling the visit on top of `r` and its location, which a tree update has shown (document-scroll.js
 * `showing`): the launched router's, then each commit's that changed it. */
let Projecting;
function project(r) {
  if (!r || r === Projecting) return;
  Projecting = r;
  const top = top_(r);
  projected(top[0], top[5] ? `${top[2]}#${top[5]}` : top[2]);
}
/** After a commit's tree update: its navigation to the fragment the top already shows, which `traversal` may have
 * published already, scrolls again (a Back or Forward to it restores its place, fragment.js). The check waits a
 * microtask, for the commit's requests to go out and its commands to run. */
function afterCommit() {
  moveDone();
  project(RouterSlot?.n?.v);
  const op = Again ?? again(); Again = null;
  if (op) wantScroll(op);
  queueMicrotask(fragmentDue);
  queueMicrotask(putBack);
}
/** A navigation to the fragment the top already shows changes no value, and is a change of its own to the history, as
 * the runner's. The slot keeps its equal value (rt.js `write`), so the value assigned (`n[0]`) says which Back or
 * Forward it answers. */
function again() {
  const n = assigned(), r = RouterSlot?.n?.v, t = n && r && isValid(r) && top_(r);
  if (!t || t[0] !== n[1] || t[5] !== n[2]) return null;
  const op = changeOf(r, t, true, [], n[0]); History.apply(op);
  return op;
}
/** The router's value `r`, to the history: the op it applied. */
function mirror(r) {
  const initial = !Shown, top = top_(r), ids = new Set(r[1].flatMap(t => t[1].map(e => e[0]))), before = Shown?.[1].flatMap(t => t[1]) ?? [];
  const removed = before.map(e => e[0]).filter(id => !ids.has(id)), was = before.find(e => e[0] === top[0]), shown = Shown && top_(Shown)[0];
  const shownTop = Shown && top_(Shown);
  Shown = r;
  // A navigation to a fragment, a new visit with one, a fragment that changed, or the visit at another path (a new
  // page) scrolls (LLP 1153 D5, D5.1); a visit returned to, or given only a new query, keeps its place. The history
  // mirrors the visit's url with its fragment.
  const n = assigned(), activated = !!n && n[1] === top[0] && n[2] === top[5], path = url => url.split("?")[0];
  const scroll = activated || (was ? was[5] !== top[5] || path(was[2]) !== path(top[2]) : !!top[5]);
  const op = changeOf(r, top, scroll || (!!shownTop && documentScrolls(shownTop, top, !!History.traversing) && documentPlaces()), removed, r, shown);
  if (initial) { const launched = mapLaunched(Launched.get(r)); if (launched) op.launched = launched; }
  History.apply(op);
  return op;
}
/** A page with neither a navigation root nor `scroll document` draws every visit in the window directly, with no
 * route or scroller for document-scroll.js `markDocument` to own: fragment.js places the window instead. One whose
 * root says `scroll-restoration="manual"` keeps its places itself. */
const hasNavigationRoot = () => !!pageRoot()?.querySelector("[navigationKey]");
const hasDocumentScroller = () => !!document.documentElement?.hasAttribute?.("data-scrolldocument");
const documentPlaces = () => !hasNavigationRoot() && !hasDocumentScroller() && pageRoot()?.firstElementChild?.dataset?.scrollrestoration !== "manual";
/** Before a commit's tree update, which a view transition may defer with the router's effect (rt.js): during a Back or
 * Forward the history mirrors the router's settled value now, or the navigation to the fragment shown that left it
 * equal, for `popped` to judge (LLP 1007 §4). Whether the update runs at once instead of flying: when the browser
 * animated the traversal itself (LLP 1013.000 D7). */
function traversal() {
  const pop = History.traversing, r = RouterSlot?.n.v;
  if (pop && r?.[1].length) {
    if (r !== Shown) Early = mirror(r);
    else Again = again();
  }
  return pop?.ua;
}
const rowIndex = fn => fn?.n ? fn.n.v : typeof fn === "function" ? fn() : -1;
const splitOracle = {
  triple: el => rowIndex(el?.$st) === 0,
  middle: el => {
    const m = el?.$sm;
    if (!m || rowIndex(m[0]) !== 1) return false;
    const r = RouterSlot?.n?.v, s = r && isValid(r) ? stack_(r) : null;
    return !!s && s.length >= 2 && s[0][1] === m[2] && s[1][1] === m[1];
  },
};
export function router(slot, history) {
  RouterSlot = slot; Assigned.n = slot.n; useRouterValidation(routerValid);
  history.setSplitOracle?.(splitOracle);
  navigationRoots(history, traversal, hostBack, hostGo, href => follows(href, shownUrl())); After.push(afterCommit); waitFor(arrived); project(slot.n?.v);
  // The page's place as it shows another visit, taken before the tree changes (document-scroll.js `sampleBefore`), read only
  // when the router has a new value, which its commit has checked (rt.js `routerValid`)
  let seen;
  Before.push(() => { const r = RouterSlot.n?.v; if (r === seen) return; seen = r; if (r) sampleBefore(top_(r)[0], top_(r)[2]); });
  // An author's own `scrollIntoView` wins over a fragment's scroll not yet made, or held while pictures load; its
  // `scrollBy` over one held.
  const own = Hosts.scrollIntoView; if (own) Hosts.scrollIntoView = (...a) => { const d = Due ?? Scheduled; if (d) { say(`fragment #${d.fragment}: the app's own scrollIntoView took its place`); Due = Scheduled = null; } globalThis.exact?.fragment?.cancel(); return own(...a); };
  const by = Hosts.scrollBy; if (by) Hosts.scrollBy = (...a) => { globalThis.exact?.fragment?.cancel(false); return by(...a); };
  // @ref LLP 1038 §7 — a plain click on a same-origin link to a declared
  // route stays in this document, as input-glue.js's rule for the wasm host:
  // a link with its own `press` navigates by it; any other goes to the
  // root's `navigate` handler, as popstate does, and with no handler is the
  // platform's own (`hostGo`). A fragment or query refers to the shown
  // visit (LLP 1153 D5), which may differ from the address bar. A
  // modified click, a `target` or `download`, another origin or an
  // undeclared path (a file) is the browser's alone. EXACT: a link to the
  // page shown, with or without a fragment, pressed in an open auto popover
  // closes it, as the browser's load of the page would: the router moves in
  // place, and a move to another page closes them in host/web/menu-rows.js.
  document.addEventListener("click", ev => {
    const a = ev.target.closest?.("a[href]"), root = document.getElementById("exact-root");
    if (!a || !root?.contains(a) || ev.defaultPrevented) return;
    const press = (a.dataset.exactOn ?? "").split(" ").includes("press");
    if (ev.button !== 0 || ev.metaKey || ev.ctrlKey || ev.shiftKey || ev.altKey || (a.target && a.target !== "_self") || a.hasAttribute("download")) { if (press) ev.stopPropagation(); return; }
    const r = RouterSlot.n?.v, shown = r && isValid(r) ? top_(r) : null;
    if (!shown) return;
    const url = linkDestination(a, shown[2]);
    if (!url) return;
    const to = url.pathname + url.search;
    const here = canonical(stripShareIdParam(to)) === shown?.[2];
    if (url.origin !== location.origin || !follows(to, shown?.[2])) return;
    ev.preventDefault();
    if (!press && here) closeAutoPopoversAt(a);
    if (press || (here && !url.hash && !shown?.[5])) return;
    // A link that is a Back control passes on the Back its press stands for (navigation.js `capturePress`)
    const target = to + url.hash;
    const beforeScroll = Activations, beforeAgain = Again, beforeAssigned = Assigned.v;
    if (Navigate) dispatchNavigation(target, ev.exactTraversal); else hostGo(target, ev.exactTraversal);
    const scrolled = Activations !== beforeScroll || (Again !== null && Again !== beforeAgain) || (Assigned.v !== beforeAssigned && !refused() && Navigations.some(n => n[0] === Assigned.v));
    if (RouterSlot.n?.v === r && !scrolled) say(`history: link ${JSON.stringify(target)} refused`);
  }, true);
  // A value `traversal` mirrored already is not applied again: its scroll waited for the tree.
  effect(() => {
    const r = slot(); if (!r || !r[1].length) return;
    const op = r === Shown ? Early : mirror(r); Early = null;
    if (op?.scroll || op?.firstShow) wantScroll(op);
    else if (op) {
      Due = Scheduled = null; loads.Fragments?.then(f => f.cancel());
      if (op.launched?.some(e => e?.url.includes("#"))) fragments().then(f => f.bind(History));
    }
  });
  // `effect` runs once synchronously. Its first apply follows
  // `navigationRoots`' projection, so publish those initial visits now.
  history.project(document.getElementById("exact-root"), say);
  flushReplay();
  // A plain-window document app's entries keep their places from the start, before its first move (fragment.js `kept`).
  if (documentPlaces()) fragments().then(f => f.bind(History), e => say(`fragment: ${e.message}`));
}
/** `location` (a path and query) routed in place as a link to it is: the navigation root's `navigate` handler, else the
 * platform's own, `hostGo` (the development page's `navigate` command, LLP 1122 T7). Why not, or "". */
export function goTo(location) {
  const m = matchRoute(canonical(location)), said = JSON.stringify(location.length > 200 ? `${location.slice(0, 200)}…` : location);
  if (m === null || Routes[m[0]].notfound) return `${said} is no route of this app`;
  const before = RouterSlot?.n?.v;
  if (Navigate) Navigate(location); else hostGo(location);
  return RouterSlot?.n?.v === before ? `the app's router took no step to ${said}` : "";
}
/** External navigation (agent `type <root> <location>`, notification `navigate=`; LLP 1038 D8/D11). */
function navigateExternal(location) {
  const ext = checkExternal(stripShareIdParam(location));
  if (ext.err) { say(`router external refused: ${ext.err}`); return false; }
  if (ext.why) say(`router external refused: ${ext.why}`);
  return dispatchNavigation(ext.ok);
}
const routeAt = location => matchRoute(canonical(location))?.[0] ?? -1;
/** Whether `location` names a declared route, never only the notfound fallback: the runner's `route_matches`. */
const routeMatches = location => { const m = matchRoute(canonical(location)); return m !== null && !Routes[m[0]].notfound; };
// ---------------------------------------------------------------- validity
const int = n => typeof n === "number" && Number.isInteger(n) && n >= 0 && n <= 9007199254740991, str = s => typeof s === "string";
/** Whether `r` is a valid router (runner/src/runner/router.rs `router`): its shape; tabs of distinct names, each stack
 * non-empty; entries of distinct ids below `next`, each URL canonical and matching the entry's
 * route name and params; and a top on the selected tab. A source can answer a forged one. */
export function validRouter(r) {
  if (!Array.isArray(r) || r.length !== 3 || !str(r[0]) || !Array.isArray(r[1]) || !int(r[2])) return false;
  const tabs = new Set(), ids = new Set();
  for (const t of r[1]) {
    if (!Array.isArray(t) || t.length !== 2 || !str(t[0]) || !Array.isArray(t[1]) || tabs.has(t[0]) || !t[1].length) return false;
    tabs.add(t[0]);
    for (const e of t[1]) {
      if (!Array.isArray(e) || e.length !== 6 || !int(e[0]) || !str(e[1]) || !str(e[2]) || !str(e[3]) || !Array.isArray(e[4]) || e[4].length !== Names.length || !e[4].every(str) || !str(e[5])) return false;
      if (e[3] !== t[0] || e[0] >= r[2] || ids.has(e[0]) || canonical(e[2]) !== e[2]) return false;
      ids.add(e[0]);
      const m = matchRoute(e[2]);
      if (!m || Routes[m[0]].name !== e[1] || m[1].some((v, k) => v !== e[4][k])) return false;
    }
  }
  return stack_(r).length > 0;
}
/** At each commit (rt.js), before settlement: the router slot holds a valid router, or the commit is refused, as the
 * runner's `router_change`. The last value found valid is remembered. */
let Valid = null;
const isValid = r => r === Valid || validRouter(r);
function routerValid() {
  const v = RouterSlot.n.v;
  if (v === Valid) return true;
  if (!validRouter(v)) return false;
  Valid = v; return true;
}
/** A verb or read of an invalid router traps, as the runner's (its `call_verb`); `searchParam` reads any entry. */
function check(r) {
  if (!isValid(r)) throw new Refusal("a router verb or read of an invalid router");
}
export function x_open(r, location) { check(r); return navigating(opening(Answering), r, location); }
export function x_push(r, location) { check(r); return navigating(push_, r, location); }
export function x_replace(r, location) { check(r); return navigating(replace_, r, location); }
export function x_go(r, location) { check(r); return navigating(traversing(Answering), r, location); }
export function x_back(r) { check(r); return back_(r); }
export function x_select(r, name) { check(r); return select_(r, name); }
export function x_stack(r) { check(r); return stack_(r); }
export function x_top(r) { check(r); return top_(r); }
export function x_depth(r) { check(r); return depth_(r); }
export function x_params(r, name) { check(r); return params_(r, name); }

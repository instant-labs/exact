// The web JS target's half of a differential run (`difftest --js`): each
// program compiled once by `exact-web-js` (host/web-js, LLP 1071) and its
// module bundled with its runtime; each case run headless under Bun, in a
// fresh VM context over the render DOM (host/web-js/dom.js) given event
// listeners, its data sources answered synchronously from the runner's
// oracle transcript, and its state printed as `Contract.Observe` prints it
// (semantics/Contract/Observe.lean).
//
//   bun semantics/difftest/js/drive.mjs --prepare <programs.json>
//   bun semantics/difftest/js/drive.mjs <batch.json>
//
// `--prepare` takes { compiler, work, files: [file…] }, lays out the runtime
// under `work` and prints one JSON line per file: {file, bundle, css} (the
// bundle and sheet it wrote under `work`), {file, outside} (exact-web-js
// refused the program: outside the JS target) or {file, error} (the driver
// failed). A batch compiles nothing: { programs: [those lines…], cases:
// [{ file, events, hostSources: [name…], launchAnswers?: [name…], answers:
// [[revision, source, [arg…], answer]…], facts: {resource: value} }] }, every
// number as {"$": "<16 hex digits of IEEE bits>"}. It prints one JSON line
// per case: {lines} (the observation), or its program's {outside} or {error}.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';
import { createCSS, createDocument } from '../../../host/web-js/dom.js';
import { bundleHostModule, copyBytes, driverRuntime, localImports } from '../../../host/web-js/glue.mjs';
import { stageHostHelpers } from '../../../host/web/tests/stand-ins.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '../../..');
const webJs = resolve(root, 'host/web-js');

// ---------------------------------------------------------------- values
const bits = new DataView(new ArrayBuffer(8));
const hex = n => { bits.setFloat64(0, n); return bits.getBigUint64(0).toString(16).padStart(16, '0'); };
const fromHex = h => { bits.setBigUint64(0, BigInt('0x' + h)); return bits.getFloat64(0); };
/** A batch value (numbers as their bits) as a runtime value. */
const decode = v => v === null || typeof v !== 'object' ? v : Array.isArray(v) ? v.map(decode) : fromHex(v.$);
/** A runtime value's key, numbers by their bits, NaN canonical (the oracle's `canonical`):
 * the runner's NaN and the module's may differ in sign. */
const key = v => typeof v === 'number' ? number(v) : Array.isArray(v) ? '[' + v.map(key).join(',') + ']' : JSON.stringify(v ?? null);
const quote = s => '"' + [...s].map(c => c === '"' ? '\\"' : c === '\\' ? '\\\\' : c === '\n' ? '\\n' : c === '\r' ? '\\r' : c === '\t' ? '\\t'
  : c.codePointAt(0) < 0x20 ? '\\u00' + c.codePointAt(0).toString(16).padStart(2, '0') : c).join('') + '"';
const number = n => 'n' + (n !== n ? '7ff8000000000000' : hex(n));
/** A runtime value as the observation prints it, by its type as names.js
 * `types` gives it (`"n" "b" "s" "u"`, `["?", T]`, `["[", T]`, a record
 * `{field: T}`): lists and records are arrays, unit and `none` null,
 * `some(v)` v. */
function typed(v, t) {
  if (t === '*') return untyped(v);
  if (t === 'u') return v == null ? '()' : `?${untyped(v)}`;
  if (typeof t === 'string') return untyped(v);
  if (Array.isArray(t) && t[0] === '?') return v == null ? 'none' : `some(${typed(v, t[1])})`;
  if (Array.isArray(t) && t[0] === '#') return Array.isArray(v) && v.length === t[1].length ? `[${v.map((x, k) => typed(x, t[1][k])).join(',')}]` : `?${untyped(v)}`;
  if (Array.isArray(t)) return Array.isArray(v) ? `[${v.map(x => typed(x, t[1])).join(',')}]` : `?${untyped(v)}`;
  const fields = Object.values(t);
  return Array.isArray(v) && v.length === fields.length ? `{${fields.map((ft, k) => typed(v[k], ft)).join(',')}}` : `?${untyped(v)}`;
}
/** A value with no type to read it by (a command's argument): null is `none`. */
const untyped = v => typeof v === 'number' ? number(v) : typeof v === 'string' ? quote(v) : typeof v === 'boolean' ? String(v)
  : v == null ? 'none' : Array.isArray(v) ? `[${v.map(untyped).join(',')}]` : `?${String(v)}`;
const NONFINITE = { NaN: NaN, Infinity: Infinity, '-Infinity': -Infinity };
function reviveStore(v, t) {
  if (t === 'n') return typeof v === 'number' ? v : typeof v === 'string' && Object.hasOwn(NONFINITE, v) ? NONFINITE[v] : undefined;
  if (t === 's') return typeof v === 'string' ? v : undefined;
  if (t === 'b') return typeof v === 'boolean' ? v : undefined;
  if (Array.isArray(t) && t[0] === '?') return v === null ? null : reviveStore(v, t[1]);
  if (!Array.isArray(t) || !Array.isArray(v)) return undefined;
  const out = v.map(x => reviveStore(x, t[1]));
  return out.includes(undefined) ? undefined : out;
}
/** What a `store <name> …` line prints for raw storage text `text` of type `t`.
 * Only an absent key (`null`) prints `-`; present bytes that do not decode to `t` print `?<quoted>`. */
export function observeStore(text, t) {
  if (text == null) return '-';
  try {
    const v = reviveStore(JSON.parse(text), t);
    if (v !== undefined) return typed(v, t);
  } catch {}
  return `?${quote(text)}`;
}

// ---------------------------------------------------------------- the DOM
const captureListener = options => options === true || options?.capture === true;
/** A node's listeners, kept apart by phase as `fire` runs them. */
export const listening = {
  addEventListener(type, f, options) {
    const table = captureListener(options) ? (this.$captures ??= {}) : (this.$listeners ??= {});
    (table[type] ??= []).push(f);
  },
  removeEventListener(type, f, options) {
    const listeners = (captureListener(options) ? this.$captures : this.$listeners)?.[type];
    if (listeners?.includes(f)) listeners.splice(listeners.indexOf(f), 1);
  },
};
// dom.js renders pages; a drive also needs listeners and the few element
// reads rt.js's handlers make. They go on dom.js's prototypes, which every
// document of the process shares, so only a process that drives installs them.
const NODE_CONSTANTS = {
  ELEMENT_NODE: 1, TEXT_NODE: 3, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_FRAGMENT_NODE: 11,
  DOCUMENT_POSITION_DISCONNECTED: 1, DOCUMENT_POSITION_PRECEDING: 2, DOCUMENT_POSITION_FOLLOWING: 4,
  DOCUMENT_POSITION_CONTAINS: 8, DOCUMENT_POSITION_CONTAINED_BY: 16, DOCUMENT_POSITION_IMPLEMENTATION_SPECIFIC: 32,
};
let DOMNode, DOMElement;
function installDOM() {
  const probe = createDocument();
  const ElementProto = Object.getPrototypeOf(probe.createElement('div'));
  const NodeProto = Object.getPrototypeOf(ElementProto);
  DOMNode = Object.assign(NodeProto.constructor, NODE_CONSTANTS);
  DOMElement = ElementProto.constructor;
  // Expose `parentNode` as a prototype getter so runtime code reading
  // `Object.getOwnPropertyDescriptor(Node.prototype, 'parentNode').get` works as in the DOM.
  const parents = new WeakMap();
  Object.defineProperty(NodeProto, 'parentNode', {
    get() { return parents.get(this) ?? null; },
    set(v) { parents.set(this, v); },
    configurable: true,
  });
  Object.assign(NodeProto, listening, {
    contains(n) { for (; n; n = n.parentNode) if (n === this) return true; return false; },
    getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; },
    getElementsByClassName(names) {
      const classes = names.split(/\s+/).filter(Boolean), found = [];
      const walk = n => { for (const c of n.childNodes) { if (c.nodeType === 1 && classes.every(k => c.classList.contains(k))) found.push(c); walk(c); } };
      walk(this); return found;
    },
  });
  Object.defineProperty(NodeProto, 'ownerDocument', {
    get() { const r = this.getRootNode(); return r.nodeType === 9 ? r : null; },
    configurable: true,
  });
  Object.defineProperties(ElementProto, {
    type: { get() { return this.getAttribute('type') ?? ''; }, configurable: true },
    children: { get() { return this.childNodes.filter(c => c.nodeType === 1); }, configurable: true },
    parentElement: { get() { return this.parentNode?.nodeType === 1 ? this.parentNode : null; }, configurable: true },
  });
  Object.assign(ElementProto, {
    querySelectorAll(sel) { return this.getElementsByTagName('*').filter(el => el.matches(sel)); },
    closest(sel) { for (let e = this; e; e = e.parentElement) if (e.matches(sel)) return e; return null; },
    focus() {}, blur() {}, click() {}, scrollTo() {},
    getBoundingClientRect() { return { x: 0, y: 0, width: 0, height: 0, top: 0, right: 0, bottom: 0, left: 0 }; },
    getClientRects() { return []; },
  });
  // A `<style>`'s sheet, as much as lower.js's arms sheet uses: each rule one nested
  // rule's declarations, kept unread, since a drive observes no style.
  const Declarations = probe.createElement('i').style.constructor;
  Object.defineProperty(ElementProto, 'sheet', {
    get() {
      if (this.localName !== 'style') return undefined;
      return this.$sheet ??= {
        cssRules: [],
        insertRule(_, at) { this.cssRules.splice(at, 0, { cssRules: [{ style: new Declarations() }] }); return at; },
        deleteRule(at) { this.cssRules.splice(at, 1); },
      };
    },
    configurable: true,
  });
}
// A date, time or datetime-local input holds HTML's value format, within its
// `min` and `max` compared as the times they name, or nothing: the runner's
// checks (runner/src/runner/control.rs `control_payload`) on the kernel's
// parse (kernel/src/control.rs `date_value`), in milliseconds as a BigInt.
const twoDigits = (s, below) => /^\d\d$/.test(s) && Number(s) < below ? BigInt(s) : null;
function dateValue(s) {
  const m = /^(\d{4,})-(\d\d)-(\d\d)$/.exec(s);
  // The year is a u32 there, and never 0.
  if (!m || Number(m[1]) > 0xffffffff || Number(m[1]) === 0) return null;
  const y = BigInt(m[1]), month = Number(m[2]), day = Number(m[3]);
  const leap = y % 4n === 0n && (y % 100n !== 0n || y % 400n === 0n);
  const lengths = [31, leap ? 29 : 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
  if (month < 1 || month > 12 || day < 1 || day > lengths[month - 1]) return null;
  const years = y - 1n, before = lengths.slice(0, month - 1).reduce((a, b) => a + b, 0) + day - 1;
  // 719162 days precede 1970-01-01 in the proleptic Gregorian calendar.
  return (365n * years + years / 4n - years / 100n + years / 400n + BigInt(before) - 719162n) * 86400000n;
}
function timeValue(s) {
  const [hh, mm, sec, ...rest] = s.split(':');
  const h = twoDigits(hh, 24), m = mm === undefined ? null : twoDigits(mm, 60);
  if (h === null || m === null || rest.length) return null;
  let seconds = 0n;
  if (sec !== undefined) {
    const dot = sec.indexOf('.'), whole = twoDigits(dot < 0 ? sec : sec.slice(0, dot), 60), fraction = dot < 0 ? '' : sec.slice(dot + 1);
    if (whole === null || (dot >= 0 && !/^\d{1,3}$/.test(fraction))) return null;
    seconds = whole * 1000n + BigInt((fraction || '0').padEnd(3, '0'));
  }
  return (h * 60n + m) * 60000n + seconds;
}
const VALUES = {
  date: dateValue,
  time: timeValue,
  'datetime-local': s => { const at = s.search(/[T ]/); if (at < 0) return null; const d = dateValue(s.slice(0, at)), t = timeValue(s.slice(at + 1)); return d === null || t === null ? null : d + t; },
};
function datetime(e, text) {
  const kind = e.localName === 'input' && e.type.toLowerCase(), value = VALUES[kind];
  if (!value || text === '') return true;
  const n = value(text);
  if (n === null) return false;
  const bound = k => { const b = e.getAttribute(k); return b == null ? null : value(b); };
  const lo = bound('min'), hi = bound('max');
  // HTML's time domain wraps at midnight.
  if (kind === 'time' && lo !== null && hi !== null && lo > hi) return !(n < lo && n > hi);
  return !(lo !== null && n < lo) && !(hi !== null && n > hi);
}
function fireKey(target, type, key) {
  const path = [];
  for (let e = target; e; e = e.parentNode) path.push(e);
  const event = {
    ...key, type, target, defaultPrevented: false, composedPath: () => path,
    preventDefault() { this.defaultPrevented = true; },
    stopPropagation() { this.$stopped = true; },
  };
  for (const capture of [true, false]) {
    for (const e of capture ? [...path].reverse() : path) {
      event.currentTarget = e;
      for (const f of [...((capture ? e.$captures : e.$listeners)?.[type] ?? [])]) f(event);
      if (event.$stopped) return;
    }
  }
}
// A click, an input or a change at `e` alone: its capture listeners, then its others, as a browser runs them at a target.
export const fire = (e, type) => { for (const f of [...(e.$captures?.[type] ?? []), ...(e.$listeners?.[type] ?? [])]) f({ type, target: e, currentTarget: e, composedPath() { const path = []; for (let n = e; n; n = n.parentNode) path.push(n); return path; }, stopPropagation() {}, preventDefault() {}, key: '' }); };

// ---------------------------------------------------------------- the runtime
// Every file the bundle may reach, as host/web-js/build.mjs lays them out.
async function runtime(dir) {
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  for (const f of driverRuntime(root)) {
    if (f.startsWith('host/web/navigation/') || ['host/web/navigation.js', 'host/web/grant-admission.js'].includes(f)) continue;
    if (f.startsWith('host/web-js/')) writeFileSync(resolve(dir, basename(f)), localImports(readFileSync(resolve(root, f), 'utf8')));
    else copyBytes(resolve(root, f), resolve(dir, basename(f)));
  }
  stageHostHelpers(dir);
  writeFileSync(resolve(dir, 'navigation.js'), await bundleHostModule(root, 'navigation.js', { grants: true }));
  writeFileSync(resolve(dir, 'grant-admission.js'), await bundleHostModule(root, 'grant-admission.js'));
  // `sin`, `cos`, `cbrt`, `atan2` and `exp` answer the runner's bits (`trig` below), not `Math`'s.
  const roster = resolve(dir, 'roster.js');
  let text = readFileSync(roster, 'utf8');
  for (const [from, to] of [
    ['export const x_sin = Math.sin, x_cos = Math.cos;', 'export const x_sin = x => globalThis.__trig.sin(x), x_cos = x => globalThis.__trig.cos(x);'],
    ['export const x_cbrt = Math.cbrt, x_atan2 = Math.atan2;', 'export const x_cbrt = x => globalThis.__trig.cbrt(x), x_atan2 = (y, x) => globalThis.__trig.atan2(y, x);'],
    ['export const x_sqrt = Math.sqrt, x_exp = Math.exp;', 'export const x_sqrt = Math.sqrt, x_exp = x => globalThis.__trig.exp(x);'],
  ]) {
    if (!text.includes(from)) throw new Error(`roster.js no longer has \`${from}\``);
    text = text.replace(from, to);
  }
  writeFileSync(roster, text);
  writeFileSync(resolve(dir, 'draw.js'), 'export const drawer = null;\n');
  writeFileSync(resolve(dir, 'path2d.js'), 'export const browserPath2D = globalThis.Path2D;\n');
  writeFileSync(resolve(dir, 'admission-data.js'), "import {createGrantSet} from './admission.js';export const tsGrantSet=createGrantSet(''),rustGrantSet=createGrantSet('');\n");
}

/** The bundle's entry for the program just compiled into `dir`: its voice
 * table installed when the compiler flags one, as host/web-js/build.mjs's
 * `main.js` does, so a sequence (transport.js) has the table to play into. */
function entry(dir) {
  const flag = resolve(dir, 'sounds.flag');
  writeFileSync(resolve(dir, 'entry.js'), [
    "import app from './app.js';",
    ...(existsSync(flag) ? [`import { install as sounds } from './sounds.js'; sounds(${readFileSync(flag, 'utf8')});`] : []),
    "import names, { types } from './names.js';",
    "import { data, journal, clock, advance, advanceBeforeInput, Hosts, inflight, Mutations, Sounds, Resources, sourceChanged, commit } from './rt.js';",
    'globalThis.__drive = { app, names, types, data, journal, clock, advance, advanceBeforeInput, Hosts, inflight, Mutations, Sounds, Resources, sourceChanged, commit };',
  ].join('\n'));
}

/** Compile and bundle one program; the bundle's text, or {outside}. */
async function build(compiler, dir, file) {
  for (const f of ['app.js', 'names.js']) rmSync(resolve(dir, f), { force: true });
  const c = spawnSync(compiler, ['js', file, '-o', dir], { encoding: 'utf8' });
  if (c.status !== 0) return { outside: (c.stderr || c.stdout || `exit ${c.status}`).trim() };
  // Each native extension's chunk, which the module's loaders import: here
  // without a web implementation, as build.mjs writes one that has none.
  const modules = resolve(dir, 'modules.flag');
  for (const extension of existsSync(modules) ? Object.keys(JSON.parse(readFileSync(modules, 'utf8')).extensions) : []) {
    writeFileSync(resolve(dir, `ext-${extension}.js`), 'export const implementation = null;\n');
  }
  entry(dir);
  // A failed bundle throws an AggregateError whose message is only "Bundle failed": its causes are its `errors`.
  const r = await Bun.build({ entrypoints: [resolve(dir, 'entry.js')], format: 'iife', target: 'browser', define: { 'import.meta.url': '"http://difftest.invalid/app.js"', 'import.meta.exactPageAdmits': 'undefined' } })
    .catch(e => { throw new Error((e.errors ?? [e]).map(String).join('\n')); });
  if (!r.success) throw new Error(r.logs.map(String).join('\n'));
  const cssPath = resolve(dir, 'app.css');
  return { code: await r.outputs[0].text(), css: existsSync(cssPath) ? readFileSync(cssPath, 'utf8') : '' };
}

// ---------------------------------------------------------------- one case
async function drive(script, c, hostSources, css = '') {
  const document = createDocument(css);
  const hiddenClasses = new Set();
  for (const rule of css.matchAll(/\.([\w-]+)\{([^}]+)\}/g)) {
    if (/(?:^|;)display:none(?:;|$)/.test(rule[2])) hiddenClasses.add(rule[1]);
  }
  // The page's storage: the device's store at launch (LLP 1116 D5), which
  // persist.js reads as a slot is made and updates after standing commits; a missing key stays absent until it changes.
  const storage = windowScoped => {
    const kept = new Map(Object.entries(c.stored ?? {}).filter(([key]) => key.startsWith('exact.state.#window.') === windowScoped));
    return {
      get length() { return kept.size; }, key: i => [...kept.keys()][i] ?? null,
      getItem: k => kept.get(k) ?? null, setItem: (k, v) => kept.set(k, String(v)), removeItem: k => kept.delete(k),
    };
  };
  const localStorage = storage(false), sessionStorage = storage(true);
  // The launch location, as the runner boots at it: the page's own query with
  // the agent's flag and a preferred platform, which `launchLocation` takes off again.
  const launched = new URL(c.location ?? '/', 'http://difftest.invalid');
  const agent = c.platform ? `agent&platform=${encodeURIComponent(c.platform)}` : 'agent';
  launched.search = launched.search ? `${launched.search}&${agent}` : `?${agent}`;
  const ctx = vm.createContext({
    // Agent mode owns the clock without prerender's eager tab construction.
    document, location: { pathname: launched.pathname, search: launched.search, hash: launched.hash, href: launched.href, origin: launched.origin },
    history: { replaceState() {}, pushState() {}, go() {}, state: null }, localStorage, sessionStorage,
    addEventListener() {}, removeEventListener() {}, navigator: {},
    // Default viewport and CSS globals matching render.mjs / runner/src/viewport.rs.
    innerWidth: 390, innerHeight: 844, devicePixelRatio: 1, CSS: createCSS(),
    Node: DOMNode,
    Element: DOMElement,
    matchMedia: () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} }),
    getComputedStyle: el => {
      const display = el?.style?.getPropertyValue('display') || (el?.classList?.some(k => hiddenClasses.has(k)) ? 'none' : '');
      return { getPropertyValue: k => k === 'display' ? display : (el?.style?.getPropertyValue(k) ?? ''), display };
    },
    // No network replies land in a drive: declared fetch requests stay pending, as the runner leaves unanswered RequestOuts pending.
    setTimeout, clearTimeout, queueMicrotask, performance, structuredClone, console: quiet, fetch: () => new Promise(() => {}), URL, URLSearchParams, TextEncoder, TextDecoder, Headers, Request, Response, ReadableStream, Blob, FormData, AbortController, AbortSignal,
    Event: class {}, CustomEvent: class {},
    // No browser layout runs here; symbol projection's observer has nothing to report.
    MutationObserver: class { observe() {} disconnect() {} },
    // The render DOM has one element class: the runtime's `instanceof HTML…Element` is a tag check here.
    ...Object.fromEntries([['HTMLInputElement', 'input'], ['HTMLTextAreaElement', 'textarea'], ['HTMLSelectElement', 'select'], ['HTMLOptionElement', 'option'],
      ['HTMLButtonElement', 'button'], ['HTMLIFrameElement', 'iframe']].map(([name, tag]) => [name, { [Symbol.hasInstance]: el => el?.localName === tag }])),
  });
  ctx.globalThis = ctx; ctx.self = ctx; ctx.window = ctx;
  // The JS target's `sin`, `cos`, `cbrt`, `atan2` and `exp` are the engine's `Math`
  // functions, held to the runner's libm by value, not by bits (LLP 1003 §7).
  // Here they answer the runner's bits for each input the harness computed
  // (`c.trig`, by `<fn>:<bits>` or `atan2:<ybits>:<xbits>`); an input it has
  // not computed yet is asked for (`asked`) and the case is driven again.
  const trig = new Map(Object.entries(c.trig ?? {})), asked = new Set();
  const answer = (f, ...xs) => {
    const k = `${f}:${xs.map(hex).join(':')}`;
    if (trig.has(k)) return fromHex(trig.get(k));
    asked.add(k);
    return Math[f](...xs);
  };
  ctx.__trig = {
    sin: x => answer('sin', x),
    cos: x => answer('cos', x),
    cbrt: x => answer('cbrt', x),
    atan2: (y, x) => answer('atan2', y, x),
    exp: x => answer('exp', x),
  };
  script.runInContext(ctx);
  const { app, names, types, data, journal, clock, advance, advanceBeforeInput, Hosts, Mutations, Sounds, Resources, sourceChanged, commit } = ctx.__drive;
  const notes = [];
  // The runner's transcript answers every call; one it never made is a divergence.
  const revisions = new Map((c.launchAnswers ?? []).map(source => [source, 0]));
  const answerKey = (revision, source, args) => JSON.stringify([revision, source, key(args)]);
  const answers = new Map(c.answers.map(([revision, source, args, answer]) => [answerKey(revision, source, decode(args)), answer]));
  const unanswered = (source, args) => {
    notes.push(`# js: the oracle has no answer for ${source}${key(args)}`);
    const e = new Error(`the oracle has no answer for ${source}`); e.refuse = true; throw e;
  };
  data.answer = (source, args) => {
    const k = answerKey(revisions.get(source) ?? 0, source, args);
    return answers.has(k) ? { v: decode(answers.get(k)) } : unanswered(source, args);
  };
  // The host's facts (viewport, page, time…) as the runner answered them at
  // boot: the module's own readers of the page (facts.js) assign in vain.
  data.reserved = {};
  for (const s of new Set(hostSources)) {
    const f = (source, args, name) => revisions.has(source) ? data.answer(source, args).v
      : name in c.facts ? decode(c.facts[name]) : unanswered(source, args);
    Object.defineProperty(data.reserved, s, { get: () => f, set() {}, enumerable: true });
  }
  // Every command, in order: the runtime's own and any it does not carry.
  // Declared module effects run through `modules.js` and are observed separately (`effect <name> …`).
  const moduleEffects = new Set(c.moduleEffects ?? []);
  let commands = [], effects = [];
  const record = name => (...args) => { commands.push([name, args]); };
  const recordEffect = (name, f) => Object.assign((...raw) => {
    effects.push([name, f.cause || f.origin ? raw.slice(1) : raw]);
    return f(...raw);
  }, { cause: f.cause, origin: f.origin });
  // A keyboard command acts on the event currently being delivered as well as appearing in the trace.
  const eventCommand = name => name === 'stopPropagation' || name === 'preventDefault';
  const recording = (name, f) => {
    const log = record(name);
    return eventCommand(name) ? (...args) => { log(...args); return f(...args); } : log;
  };
  for (const k of Object.keys(Hosts)) Hosts[k] = recording(k, Hosts[k]);
  // `setMode` is the runtime's own, as the runner's (LLP 1121 D5): no host is
  // told, and the window's mode selects presentation, which no line shows.
  Hosts.setMode = () => {};
  // So is the row form of `scrollIntoView`, seven arguments (list.js; LLP
  // 1070.000 §12–13); an element's, four, is a host's (`hostCommands` in the
  // Lean semantics).
  const rowScroll = (name, args) => name === 'scrollIntoView' && args.length === 7;
  const toldScroll = record('scrollIntoView');
  Hosts.scrollIntoView = (...args) => { if (!rowScroll('scrollIntoView', args)) toldScroll(...args); };
  // The voice table's commands are the runtime's own (rt.js `Sounds.own`): they reach `Sounds.apply`
  // with the commit's whole command list, in order, not `Hosts`. Record the list as the runner does:
  // the host commands just recorded from it are replaced by the whole of it.
  let applySounds = Sounds.apply;
  Object.defineProperty(Sounds, 'apply', {
    configurable: true,
    get: () => cmds => {
      // `setMode`, a row's `scrollIntoView`, and declared module effects are never host commands.
      const shown = cmds.filter(([name, args]) => name !== 'setMode' && !rowScroll(name, args) && !moduleEffects.has(name));
      if (shown.some(([name]) => Sounds.own.has(name))) {
        const hosts = shown.filter(([name]) => !Sounds.own.has(name)).length;
        commands.splice(commands.length - hosts, hosts, ...shown);
      }
      return applySounds?.(cmds);
    },
    set: f => { applySounds = f; },
  });
  Object.setPrototypeOf(Hosts, new Proxy({}, {
    get: (_, name) => typeof name === 'string' ? record(name) : undefined,
    set: (_, name, f) => {
      if (eventCommand(name)) Object.defineProperty(Hosts, name, { value: recording(name, f), configurable: true, writable: true });
      else if (moduleEffects.has(name)) Object.defineProperty(Hosts, name, { value: recordEffect(name, f), configurable: true, writable: true });
      return true;
    },
  }));

  const out = ['== boot'];
  const mark = () => journal.start + journal.length;
  const since = at => journal.slice(Math.max(0, at - journal.start));
  const outcome = lines => lines.some(l => /\bpoisoned\b/.test(l)) ? 'poisoned'
    : lines.some(l => /^t=\S+ refused (?!reply |message )/.test(l)) ? 'refused' : 'ok';
  const settle = async () => { await new Promise(r => setTimeout(r, 0)); };
  let state;
  const before = mark();
  try { state = app(); } catch (e) {
    out.push(/poison/.test(e.message) ? 'outcome poisoned' : 'outcome refused', `# ${e.message}`);
    return { lines: [...out, ...notes], asked: [...asked] };
  }
  await settle();
  const booted = outcome(since(before)) === 'poisoned' ? 'poisoned' : 'ok';
  out.push(`outcome ${booted}`);
  if (booted === 'poisoned') return { lines: [...out, ...notes], asked: [...asked] };
  const root = document.root;
  // Elements in preorder, omitting virtualized data rows and retaining fixed children, as observe.rs does.
  // list.js attaches its collection as `$list`, regardless of the author's role.
  // A grouped list (`list appearance="auto"`) scrolls too but builds every row.
  const walk = (e, f, windowed) => { for (const k of e.childNodes) if (k.nodeType === 1) {
    f(k);
    if (windowed && windowedList(k)) {
      if (k.$list.fixed) {
        const { a, b } = k.$list.fixed;
        let fixed = true;
        for (const child of k.childNodes) {
          if (child === a) { fixed = false; continue; }
          if (child === b) { fixed = true; continue; }
          if (fixed && child.nodeType === 1) { f(child); walk(child, f, windowed); }
        }
      }
    } else walk(k, f, windowed);
  } };
  const windowedList = e => !!e.$list;
  const find = id => { let hit = null; walk(root, e => { if (!hit && e.getAttribute('data-testid') === id) hit = e; }, false); return hit; };
  const storeLines = () => {
    for (const [name, windowScoped] of c.persisted ?? []) {
      const i = names[0].indexOf(name);
      const text = windowScoped ? sessionStorage.getItem('exact.state.#window.' + name) : localStorage.getItem('exact.state.' + name);
      out.push(`store ${name} ${observeStore(text, types[0][i])}`);
    }
  };
  let stepIndex = 0;
  const observe = () => {
    names.forEach((group, g) => {
      if (g === 1) storeLines(); // after the slots, as observe.rs writes them
      group.forEach((name, i) => {
        // The locale and format slots (`#locale`, `#format`) are no root slots
        // the runner shows.
        if (name.startsWith('#')) return;
        let v;
        try { v = state[g][i](); } catch (e) { notes.push(`# js: ${['slot', 'derive', 'resource'][g]} ${name}: ${e.message}`); return; }
        out.push(`${['slot', 'derive', 'resource'][g]} ${name} ${typed(v, types[g][i])}`);
      });
    });
    // Each queue's waiting sends (LLP 1092 D12), in declaration order, as observe.rs writes them.
    for (const m of Mutations) if (m.queue) out.push(`queued ${m.name} ${m.wait?.length ?? 0}`);
    const stepCommands = c.commandTypes?.[stepIndex] ?? [];
    const stepEffects = c.effectTypes?.[stepIndex] ?? [];
    stepIndex++;
    commands.forEach(([name, args], idx) => {
      const spec = stepCommands[idx];
      const argTypes = spec && spec[0] === name && spec[1].length === args.length ? spec[1] : null;
      out.push(`command ${name}${args.map((a, k) => ' ' + (argTypes ? typed(a, argTypes[k]) : untyped(a))).join('')}`);
    });
    commands = [];
    effects.forEach(([name, args], idx) => {
      const spec = stepEffects[idx];
      const argTypes = spec && spec[0] === name && spec[1].length === args.length ? spec[1] : null;
      out.push(`effect ${name}${args.map((a, k) => ' ' + (argTypes ? typed(a, argTypes[k]) : untyped(a))).join('')}`);
    });
    effects = [];
    walk(root, e => {
      const id = e.getAttribute('data-testid');
      if (id == null) return;
      // A text, an inline run at any depth inside a plain paragraph (agent.js `run`), an option (its label) or an SVG
      // text reads as its own value, and `-` with none, as the runner's node has a `Text` or has none (observe.rs,
      // Observe.lean `viewLines`). What it holds, its runs or a slot's region, reads on its own lines.
      const nonRun = n => /^(img|button|input|textarea|select|option|progress|video|audio|iframe|canvas|svg)$/.test(n.localName)
        || n.hasAttribute('data-exact-progress') || n.hasAttribute('data-hatch') || n.hasAttribute('data-scroll') || n.hasAttribute('data-exact-list');
      const isRun = n => {
        if (n.hasAttribute('data-exact-text') || nonRun(n)) return false;
        for (let p = n.parentElement; p; p = p.parentElement) {
          if (p.hasAttribute('data-exact-text')) return p.getAttribute('markup') !== 'markdown' && !p.hasAttribute('data-atoms');
          if (nonRun(p)) return false;
        }
        return false;
      };
      const textual = e.hasAttribute('data-exact-text') || e.localName === 'option' || e.localName === 'text' || e.localName === 'tspan' || isRun(e);
      // A live `time`'s text is a host presentation the runner's observation leaves out (observe.rs).
      const liveTime = e.localName === 'time' && e.hasAttribute('datetime');
      const own = e.$source ?? e.childNodes.filter(c => c.nodeType === 3).map(c => c.data).join('');
      // A bound text says whether it has a value (tree.js `$unset`). A static one with no text is `text ""` or a
      // text with no value: the compiler writes both the same (rows.rs `attributes`), so the line says either.
      const text = !textual || liveTime || e.$unset ? '-' : own === '' && e.$unset === undefined ? '-|""' : quote(own);
      out.push(`view ${quote(id)} ${text}`);
    }, true);
  };
  observe();
  for (const ev of c.events) {
    const at = mark();
    let refused = false;
    if (ev.tap !== undefined) {
      out.push(`== tap ${quote(ev.tap)}`);
      const e = find(ev.tap);
      // The runner dispatches even a disabled control; a browser cannot
      // deliver that press, so it is outside this host comparison.
      if (e?.hasAttribute('disabled')) return { outside: 'a press on a disabled control: the runner dispatches it, the browser does not' };
      if (!e || !e.$listeners?.click?.length) refused = true; else fire(e, 'click');
    } else if (ev.key !== undefined) {
      out.push(`== ${ev.label}`);
      const e = find(ev.target);
      if (!e) refused = true;
      else {
        if (advanceBeforeInput(clock.now, false)) {
          return { outside: 'change tasks keep the key pending at the timer fire limit' };
        }
        const down = e.isConnected ? e : root.firstElementChild;
        if (down) fireKey(down, 'keydown', ev.key[0]);
        const release = e.isConnected ? e : root.firstElementChild;
        if (release) fireKey(release, 'keyup', ev.key[1]);
      }
    } else if (ev.type !== undefined) {
      const [id, text] = ev.type;
      out.push(`== type ${quote(id)} ${quote(text)}`);
      const e = find(id);
      // What a browser can deliver, as the runner holds a host to it
      // (runner/src/runner/control.rs): a select reports one of its enabled
      // options, a checkbox no text, and a radio its own value: its `value`
      // attribute, else "on" (HTML, "the input element"). An option's value
      // is its `value` attribute, else its text with HTML's ASCII whitespace
      // stripped and collapsed (HTML, "the option element"; kernel
      // `option_label`): a nonbreaking space stays.
      const options = e?.localName === 'select' ? e.getElementsByTagName('option') : null;
      const optionValue = o => o.getAttribute('value') ?? o.textContent.split(/[\t\n\f\r ]+/).filter(Boolean).join(' ');
      const kind = e?.type.toLowerCase();
      const deliverable = e && kind !== 'checkbox' && (kind !== 'radio' || text === (e.getAttribute('value') ?? 'on')) && datetime(e, text)
        && (!options || options.some(o => !o.hasAttribute('disabled') && optionValue(o) === text));
      const event = e?.$listeners?.input?.length ? 'input' : 'change';
      if (!deliverable || !e.$listeners?.[event]?.length) refused = true; else { e.value = text; fire(e, event); }
    } else if (ev.answer !== undefined) {
      out.push(`== ${ev.label}`);
      revisions.set(ev.answer, (revisions.get(ev.answer) ?? 0) + 1);
      const readers = Resources.filter(r => !r.gone && r.source === ev.answer);
      if (readers.length) commit(() => { for (const r of readers) sourceChanged(r, ev.answer); }, 'changed');
    } else if (ev.land) {
      out.push('== land');
      advance(clock.now, false, undefined, false);
    } else {
      const ms = fromHex(ev.clock.$);
      out.push(`== clock +${String(ms)}`);
      advance(clock.now + ms);
    }
    await settle();
    const o = refused ? 'refused' : outcome(since(at));
    out.push(`outcome ${o}`);
    if (o !== 'ok') out.push(...since(at).map(l => `# ${l}`));
    if (o === 'poisoned') break;
    observe();
  }
  return { lines: [...out, ...notes], asked: [...asked] };
}

const quiet = process.env.DIFFTEST_JS_DEBUG ? console : { ...console, error() {}, warn() {} };
if (import.meta.main && process.argv[2] === '--prepare') {
  const { compiler, work, files } = JSON.parse(readFileSync(process.argv[3], 'utf8'));
  const dir = resolve(work, 'runtime');
  await runtime(dir);
  for (const [i, file] of files.entries()) {
    let result;
    try {
      const b = await build(compiler, dir, file);
      if (b.outside !== undefined) result = b;
      else {
        result = { bundle: resolve(work, `${i}.js`), css: resolve(work, `${i}.css`) };
        writeFileSync(result.bundle, b.code);
        writeFileSync(result.css, b.css);
      }
    } catch (e) { result = { error: String(e?.stack ?? e) }; }
    process.stdout.write(JSON.stringify({ file, ...result }) + '\n');
  }
} else if (import.meta.main) {
  // A loaded piece the drive does not carry (the Markdown wasm, a fetch)
  // fails after its case: never the process.
  process.on('unhandledRejection', () => {});
  installDOM();
  const batch = JSON.parse(readFileSync(process.argv[2], 'utf8'));
  const programs = new Map(batch.programs.map(p => [p.file, p]));
  // A program's bundle, compiled at its first case for every context that runs it, and its sheet.
  const loaded = p => p.loaded ??= { script: new vm.Script(readFileSync(p.bundle, 'utf8'), { filename: 'app.js' }), css: readFileSync(p.css, 'utf8') };
  for (const c of batch.cases) {
    let result;
    try {
      const p = programs.get(c.file);
      if (p.bundle === undefined) result = p.outside !== undefined ? { outside: p.outside } : { error: p.error };
      else result = await drive(loaded(p).script, c, c.hostSources, loaded(p).css);
    } catch (e) { result = { error: String(e?.stack ?? e) }; }
    process.stdout.write(JSON.stringify(result) + '\n');
  }
}

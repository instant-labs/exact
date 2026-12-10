// The app's modes on the JS target (LLP 1121 D7), imported by an app's
// module only when its plan has app axes, or a theme and a `color-scheme`
// boundary (exact-web-js `modes.rs`). The page's rules declare each varying
// token per full tuple, `[data-x-modes="axis=value,…"]`; this gives the root
// the window's tuple and each boundary (`data-x-b`) its own, its pins
// (`data-x-pin`) over the tuple around it, and writes on the boundary every
// inherited colour row it does not set, from the text of the nearest
// ancestor's row when that row read a token, as the runner's implied rows
// are (`instance/theme.rs`); a boundary that does not set its own colour
// names the state looks whose colour reaches it (`data-x-lc`), so it takes
// theirs, resolved in its own modes, while one holds. It runs after each
// commit, a pin's change and `setMode`. Like the runner's, the window's modes
// do not persist (§9 Q5).
import { After, PropHooks, say } from "./rt.js";

// The rows by bit (`modes.rs` `CHANNELS`).
const CH = ["color", "caret-color", "fill", "stroke", "accent-color", "text-shadow", "-webkit-text-stroke-color"];
// A value that sets no row: the row is the one around (`StyleValue::text_unsets`).
const UNSETS = /^\s*(unset|inherit)?\s*$/i;
let Axes = [], Classes = {}, Texts = [], Vars = {}, Accent = [], Names = {}, Win = [], Pending = false;
// A development build's design digest (LLP 1121 stage 4): the base a live
// batch applies to. Null in a release build, which takes none.
let Design = null, Structure = null, Rules = null, AccentRules = null;
const key = d => Axes.map(([a, values], i) => `${a}=${values[d[i]]}`).join(",");
const rendering = () => typeof document === "undefined" || !!globalThis.__exactRender;
const observing = () => !!globalThis.MutationObserver?.prototype.takeRecords && !!globalThis.CSS?.escape;

/** The digits `text`'s pins make over `base` (`bridge::pinned`): `null` for
 * none, or one naming no axis or value, or an axis twice. */
function pinned(text, base) {
  const d = [...base], seen = new Set(), pins = String(text).split(/[ ,]/).filter(Boolean);
  for (const pin of pins) {
    const at = pin.indexOf("="), i = at < 0 ? -1 : Axes.findIndex(([a]) => a === pin.slice(0, at)), v = i < 0 ? -1 : Axes[i][1].indexOf(pin.slice(at + 1));
    if (v < 0 || seen.has(i)) return null;
    seen.add(i); d[i] = v;
  }
  return pins.length ? d : null;
}

/** Row `j` at `e`, as the nearest element that sets it wrote it: its text
 * (`property:value`) when it read a token, null when it read none or none
 * sets it. A binding's is on its element (`Sx`), a class's in `Texts`.
 * `seen` takes the state looks (`data-exact-looks`) of the elements walked,
 * that one included (`sets`: those whose `color` reaches `e`), and that
 * element (`from`). */
function channel(e, j, seen) {
  for (; e?.nodeType === 1; e = e.parentElement) {
    const looks = seen && e.getAttribute("data-exact-looks");
    if (looks) seen.sets.push(looks);
    const own = e.$xi?.[j];
    if (own !== undefined) { if (seen) seen.from = e; return own; }
    for (const c of e.classList) { const at = Classes[c]?.[j]; if (at !== undefined) { if (seen) seen.from = e; return at >= 0 ? Texts[at] : null; } }
  }
  return null;
}

/** A boundary that does not set its own colour takes the colour of the
 * looks `sets` names, nearest first, while one holds (the sheet's
 * `[data-x-lc~=…]` rules, looks.rs `colour_below`), resolved in its own
 * modes, as a token it inherits is. Each is named by its position, so the
 * nearest that holds wins; those past `LOOK_DEPTH` share the last. */
const LOOK_DEPTH = 3;
const mark = (b, sets) => {
  const lc = sets.map((set, k) => `${Math.min(k + 1, LOOK_DEPTH)}:${set}`).join(" ") || null;
  if (b.getAttribute("data-x-lc") === lc) return;
  if (lc) b.setAttribute("data-x-lc", lc); else b.removeAttribute("data-x-lc");
};

/** The boundaries under `root`, in document order (the render DOM has no
 * selectors). */
function boundaries(root, out = []) {
  if (!rendering() && observing()) return root.querySelectorAll("[data-x-b]");
  for (const c of root.childNodes ?? []) if (c.nodeType === 1) { if (c.getAttribute("data-x-b") != null) out.push(c); boundaries(c, out); }
  return out;
}
const around = b => { for (let e = b.parentElement; e; e = e.parentElement) if (e.$xd) return e.$xd; return Win; };

/** Give baked token properties back to their classes on browser and drive DOMs. */
function clear(e, c) {
  if (e.$xc) return;
  e.$xc = true;
  // A page rendered ahead wrote its classes inline (rt.js `adopt`): a baked
  // value gives way to the class's `var()`; one that is a `var()` (a
  // symbol's, emit.rs) stays.
  // An accent-naming token's companion comes from its tuple, not its class.
  for (const p of e.getAttribute("data-x-accent") == null ? Vars[c] : [...Vars[c], "--exact-accent"]) { const v = e.style.getPropertyValue(p); if (v && !v.includes("var(--x-")) e.style.removeProperty(p); }
}

let Watch = null, Bounds = new Set(), Records = [], TokenClasses = [], Selector = "";
/** Discover only added subtrees and changed elements after the first pass.
 * Observer delivery also schedules a pass: an exit can finish after the last commit. */
function discover() {
  const root = document.getElementById("exact-root") ?? document;
  let order = false;
  const visit = e => {
    if (e.nodeType !== 1 || !e.isConnected) return;
    if (e !== root && root.contains(e) && e.hasAttribute("data-x-b")) { Bounds.add(e); order = true; }
    if (e.$xc) return;
    // Table order, not DOM class order, decides which baked properties give way.
    const c = TokenClasses.find(c => e.classList.contains(c));
    if (c == null) return;
    clear(e, c);
  };
  const subtree = e => { if (!e.isConnected) return; visit(e); if (e.firstElementChild) for (const b of e.querySelectorAll(Selector)) visit(b); };
  if (!Watch) {
    TokenClasses = Object.keys(Vars);
    Selector = ["[data-x-b]", ...TokenClasses.map(c => `.${CSS.escape(c)}`)].join(",");
    Watch = new MutationObserver(records => { for (const r of records) Records.push(r); schedule(); });
    Watch.observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ["class", "data-x-b"] });
    subtree(document);
  } else {
    const records = Records.concat(Watch.takeRecords()); Records = [];
    for (const r of records) {
      if (r.type === "attributes") visit(r.target);
      else for (const e of r.addedNodes) if (e.nodeType === 1) subtree(e);
    }
  }
  for (const b of Bounds) if (!root.contains(b) || !b.hasAttribute("data-x-b")) { Bounds.delete(b); delete b.$xd; }
  // An existing boundary may have moved, even when membership did not change.
  if (order) Bounds = new Set([...Bounds].sort((a, b) => a.compareDocumentPosition(b) & 4 ? -1 : 1));
  return Bounds;
}

function apply() {
  Pending = false;
  const cached = !rendering() && observing();
  // The agent's drive DOM has neither selectors nor mutation delivery.
  if (!rendering() && !cached) for (const c in Vars) for (const e of document.getElementsByClassName(c)) clear(e, c);
  const list = cached ? discover() : boundaries(document.getElementById("exact-root") ?? document);
  // Every token is a property in a development build: its boundaries take
  // the empty tuple too, so one naming the accent resolves there.
  const tuples = Axes.length > 0 || Design != null;
  if (tuples) set(document.documentElement, key(Win));
  // Document order: a boundary's tuple is known before those inside it.
  for (const b of list) {
    const base = around(b), pin = b.getAttribute("data-x-pin");
    let d = pin == null || UNSETS.test(pin) ? base : pinned(pin, base);
    if (!d) { if (b.$xbad !== pin) say(`invalid -exact-mode value ${JSON.stringify(pin)}: an axis of the app's design and one of its values, each axis once; unset`); b.$xbad = pin; d = base; }
    else b.$xbad = undefined;
    b.$xd = d;
    if (tuples) set(b, key(d));
    const own = Number(b.getAttribute("data-x-b")), was = b.$xs ??= [], seen = { sets: [], from: null };
    for (let j = 0; j < CH.length; j++) {
      // Its own row stands, from its CSS or a binding that sets it now.
      if (own & 1 << j || b.$xi?.[j] !== undefined) { was[j] = undefined; continue; }
      const text = channel(b.parentElement, j, j === 0 ? seen : null);
      if (was[j] === text) continue;
      write(b, j, was[j], text);
      was[j] = text;
    }
    mark(b, seen.sets);
    b.$xfrom = was[0] == null ? null : seen.from;
  }
  globalThis.exact?.repaintPress?.(); // a held press eases over the tuples as they are now (input-glue.js)
}
const set = (e, k) => { if (e.getAttribute("data-x-modes") !== k) e.setAttribute("data-x-modes", k); };

/** The boundaries under `el` that write again a colour `el` gives them:
 * one it sets or one from above it, no element between setting its own. A
 * press's colour on `el` reaches them as the input glue paints it (its
 * `paintRule`), as it reaches the text beside them. */
(globalThis.exact ??= {}).pressBelow = el => [...boundaries(el)].filter(b => b.$xfrom && (b.$xfrom === el || !el.contains(b.$xfrom)));

/** Row `j` written again on `b` as `text` (`property:value`), over `was`. An
 * accent names the property buttons read too, unless it names the accent
 * (it would name itself here, as css.rs leaves it out). */
function write(b, j, was, text) {
  const decl = t => { const at = t.indexOf(":"); return [t.slice(0, at), t.slice(at + 1)]; };
  if (was != null) { const [p] = decl(was); b.style.removeProperty(p); if (j === 4) { b.style.removeProperty("--exact-accent"); b.removeAttribute("data-x-accent"); } }
  if (text == null) return;
  const [p, v] = decl(text);
  b.style.setProperty(p, v);
  if (j === 4) accent(b, v);
}

/** An accent `v` on boundary `b`: its companion, or, when it names a token
 * that names the accent, that token's colour by tuple (`data-x-accent`, the
 * page's rules) and the accent around where the token is the accent. */
function accent(b, v) {
  const named = Accent.find(a => v.includes(`var(${a})`));
  if (named) b.setAttribute("data-x-accent", named);
  else if (!v.includes("--exact-accent")) b.style.setProperty("--exact-accent", v);
}

// A page rendered ahead resolves its boundaries after each commit's writes
// (`After`), as it is built.
function schedule() {
  if (Pending || rendering()) return;
  Pending = true;
  queueMicrotask(apply);
}

/** A bound inherited colour row (`S`, `Sm` or `Sr` as `s`): its value as
 * the binding writes it, and on the element what it says of the row, which
 * the boundaries below read: unset (a clear, or a value the property does
 * not take, which the runner refuses), its text when it read a token (the
 * theme map says, style.rs `theme_map`), else null. A clear writes nothing,
 * so on a boundary the row written again stands. A reference (`url(#…)`) is
 * resolved per instance (`Sr`): no boundary writes it again; a stroke's
 * shorthand is written again by its colour alone. */
export function Sx(s, e, prop, unit, f, j) {
  const after = { "-webkit-text-stroke": "-webkit-text-stroke-color" }[prop] ?? prop;
  s(e, prop, unit, () => {
    const x = globalThis.exact ??= {};
    x.$th = 0;
    const v = f(), text = v == null ? null : typeof v === "number" ? v + unit : String(v);
    const clear = text == null || UNSETS.test(text) || j === 0 && /^\s*currentcolor\s*$/i.test(text);
    const refused = !clear && typeof CSS !== "undefined" && CSS.supports && !CSS.supports(prop, text);
    let said = clear || refused ? undefined : null;
    if (said === null && x.$th && !text.includes("url(")) said = `${after}:${after === prop ? text : colourOf(text)}`;
    const xi = e.$xi ??= {};
    // A refused value is written (and journaled, rt.js `css`) as `unset`,
    // and a cleared accent drops its marker (rows.rs), over a row written
    // again: it is written again after.
    const over = said === undefined && e.$xs?.[j] != null;
    if (xi[j] !== said || over) { xi[j] = said; if (over) e.$xs[j] = undefined; schedule(); }
    // Off a boundary a clear is written as itself (a control's own colour
    // gives way to it); on one the row written again stands.
    return clear && e.getAttribute("data-x-b") != null ? null : v;
  });
}
/** A stroke shorthand's colour: what is not its width. */
const colourOf = t => (t.match(/(?:[^\s(]+|\((?:[^()]|\([^()]*\))*\))+/g) ?? []).filter(w => !/^([+-]?[\d.]+[a-z%]*|thin|medium|thick)$/i.test(w)).join(" ") || "currentcolor";

/** Each pin `[axis, value]` checked: an error naming them, or null. */
const refused = pins => {
  const seen = new Set();
  for (const [a, v] of pins) {
    const i = Axes.findIndex(([n]) => n === a), k = i < 0 ? -1 : Axes[i][1].indexOf(v);
    if (k < 0 || seen.has(i)) return `${pins.map(([p, q]) => `\`${p}=${q}\``).join(" ")} names an axis or value the app's design lacks, or an axis twice`;
    seen.add(i);
  }
  return null;
};

// dev-only {: the live table's runtime, which a release build's copy leaves
// out (build.mjs `withoutDev`).
// The last scrub frame applied (`{id, rev}`), which an older one is not.
let Scrubbed = null;
// The runs a later run's frame has followed: theirs are older (a few kept).
const Retired = [];
/** The page's rule for each full tuple, by its key, and its accent
 * companions (`[data-x-accent]`, modes.rs `rules`), by key and property. */
function tupleRules() {
  if (Rules) return Rules;
  Rules = new Map(); AccentRules = new Map();
  const add = (r, suffix) => {
    const m = /\[data-x-modes="([^"]*)"\]/.exec(r.selectorText ?? "");
    if (!m) return;
    const k = suffix ? (m[1] ? `${m[1]},${suffix}` : suffix) : m[1];
    const a = /\[data-x-accent="([^"]*)"\]/.exec(r.selectorText);
    if (a) AccentRules.set(`${k}|${a[1]}`, r); else Rules.set(k, r);
  };
  for (const sheet of document.styleSheets ?? []) {
    let rules;
    try { rules = sheet.cssRules; } catch { continue; }
    for (const r of rules) {
      if (r.cssRules && /prefers-contrast:\s*more/.test(r.conditionText ?? "")) {
        for (const inner of r.cssRules) add(inner, "contrast=more");
      } else add(r, "");
    }
  }
  return Rules;
}
/** The theme's own `:root` rule that declares `prop` (roles.rs `theme_css`). */
function themeRule(prop) {
  for (const sheet of document.styleSheets ?? []) {
    let rules;
    try { rules = sheet.cssRules; } catch { continue; }
    for (const r of rules) if (r.selectorText === ":root" && r.style?.getPropertyValue(prop)) return r;
  }
  return null;
}
/** Full tuple `t`'s key (mixed radix over the axes, the first most
 * significant), as modes.rs `key` writes it. */
const tupleKey = t => {
  const pins = [];
  for (let i = Axes.length - 1; i >= 0; i--) { const [a, values] = Axes[i]; pins.unshift(`${a}=${values[t % values.length]}`); t = Math.floor(t / values.length); }
  return pins.join(",");
};
/** A live batch or snapshot (LLP 1121 stage 4): each changed token's
 * property set again in every tuple's rule, in one style update. Stale when
 * its base is not this page's design. */
function design(frame) {
  if (frame.structure !== Structure) return { live: "structure" };
  // A frame sent before the last applied is shown over already: one of a
  // retired run, or one after a mark of its own run (with no
  // run on either, its scrub) not above it; one with a run after a mark
  // with none is a new run's.
  const mark = frame.scrub;
  const same = mark && Scrubbed && (mark.run != null && Scrubbed.run != null ? mark.run === Scrubbed.run : mark.run == null && Scrubbed.run == null && mark.id === Scrubbed.id);
  const older = mark && (Retired.includes(mark.run) || (same && mark.rev <= Scrubbed.rev));
  if (older) return { live: "applied" };
  if (frame.base != null && frame.base !== Design) return { live: "stale" };
  if (mark) {
    if (Scrubbed?.run != null && mark.run !== Scrubbed.run && !Retired.includes(Scrubbed.run)) { Retired.push(Scrubbed.run); if (Retired.length > 8) Retired.shift(); }
    Scrubbed = mark;
  }
  if (frame.design === Design || !frame.tokens?.length) return { live: "applied" };
  return mark ? still(() => setTokens(frame)) : setTokens(frame);
}
/** A scrub's frame shows with no transition, as the tool drags it (LLP 1121
 * D13): every transition off while its values are set and styled, then back
 * on, with nothing left to move. */
function still(apply) {
  const root = document.documentElement;
  const scrubCss = "[data-x-scrub],[data-x-scrub] *,[data-x-scrub] *::before,[data-x-scrub] *::after{transition:none!important}";
  const scrubSym = Symbol.for("exact.scrub-still");
  if (typeof CSSStyleSheet === "function" && "adoptedStyleSheets" in document) {
    if (!document[scrubSym]) {
      const s = new CSSStyleSheet();
      s.replaceSync(scrubCss);
      document[scrubSym] = s;
      document.adoptedStyleSheets = [...document.adoptedStyleSheets, s];
    }
  } else if (!document.getElementById("x-scrub-still")) {
    const sheet = document.createElement("style");
    sheet.setAttribute("id", "x-scrub-still");
    sheet.textContent = scrubCss;
    document.head.append(sheet);
  }
  // Off through the drag (one style change of the whole page as it starts
  // and one as it rests, not two each frame), its last values styled before
  // transitions come back.
  if (!root.hasAttribute("data-x-scrub")) root.setAttribute("data-x-scrub", "");
  try { return apply(); } finally {
    clearTimeout(StillUntil);
    StillUntil = setTimeout(() => { void root.offsetWidth; root.removeAttribute("data-x-scrub"); }, 150);
  }
}
let StillUntil = null;
/** Set a frame's tokens in every tuple's rule, in one style update. */
function setTokens(frame) {
  const rules = tupleRules();
  // A type token is a property a row it writes (`parts`, modes.rs `design`).
  for (const t of frame.tokens.flatMap(t => t.parts ?? [t])) {
    if (!t.prop || !Array.isArray(t.css)) continue;
    // The tint's override: the theme's `:root` rule, under an authored
    // `accent-color`'s redeclaration (LLP 1121 stage 5).
    if (t.root) { themeRule(t.prop)?.style.setProperty(t.prop, t.css[0]); continue; }
    const appTuples = Axes.reduce((p, [, v]) => p * v.length, 1);
    const hasContrast = t.css.length === appTuples * 2;
    t.css.forEach((css, i) => {
      const base = tupleKey(hasContrast ? (i >> 1) : i);
      const k = hasContrast && (i & 1) ? (base ? `${base},contrast=more` : "contrast=more") : base;
      rules.get(k)?.style.setProperty(t.prop, css);
      if (t.mixProp && Array.isArray(t.mixCss) && t.mixCss[i] != null) rules.get(k)?.style.setProperty(t.mixProp, t.mixCss[i]);
      // Its accent companion: the token's colour where it is one, else the
      // accent around (no companion, as the build writes none).
      const companion = AccentRules.get(`${k}|${t.prop}`)?.style;
      if (companion) { if (css.includes("--exact-accent")) companion.removeProperty("--exact-accent"); else companion.setProperty("--exact-accent", css); }
    });
  }
  Design = (globalThis.exact ??= {}).designDigest = frame.design;
  globalThis.exact.repaintPress?.(); // a held press eases over the new values (LLP 1121 D8, input-glue.js)
  // A symbol sized by a type token's property redraws its mask, as the
  // build channel's scheme pin asks it (image-pass.js listens for a resize);
  // live color token updates also recolor button-face symbols.
  if (frame.tokens.some(t => t.parts) && typeof dispatchEvent === "function") dispatchEvent(new Event("resize"));
  else globalThis.exact.refreshSymbols?.();
  return { live: "applied" };
}
// dev-only }

/** `axes`: [name, values] as declared, the first value the default;
 * `classes`: each class's rows by bit, the text's index or -1; `texts`,
 * each `property:value`; `vars`: each class's properties that name a
 * varying token; `accent`: the properties of those that name the accent;
 * `names`: each varying token's name by its property; `devDesign` and
 * `devStructure`: a development build's design and structure digests, which
 * install `exact.design`. */
export function modes(axes, classes, texts, vars, accent, names, devDesign, devStructure) {
  Axes = axes; Classes = classes; Texts = texts; Vars = vars; Accent = accent; Names = names ?? {}; Win = axes.map(() => 0);
  Watch?.disconnect(); Watch = null; Bounds.clear(); Records = [];
  // dev-only {
  if (devDesign != null && typeof document !== "undefined") { Design = devDesign; Structure = devStructure; Rules = null; Object.assign(globalThis.exact ??= {}, { design, designDigest: devDesign }); }
  // A dev reload's checkpoint (dev.mjs `capture`) carries the window's modes the design still has.
  const kept = JSON.parse(globalThis.document?.querySelector?.('script[type="application/vnd.exact.dev-checkpoint"]')?.textContent ?? "null")?.modes;
  if (kept) Axes.forEach(([a, values], i) => { const j = values.indexOf(kept[a]); if (j >= 0) Win[i] = j; });
  // dev-only }
  After.push(() => rendering() ? typeof document !== "undefined" && apply() : schedule());
  PropHooks["data-x-pin"] = (e, v) => { if (v == null) e.removeAttribute("data-x-pin"); else e.setAttribute("data-x-pin", v); schedule(); return true; };
  (globalThis.exact ??= {}).modes = {
    // The window's modes, `{axis: value}`.
    read: () => Object.fromEntries(Axes.map(([a, values], i) => [a, values[Win[i]]])),
    check: pins => refused(pins),
    // `layout <id>`'s token beside a row's value (agent.js): the varying
    // tokens `text` names, the tuple the element is in, and whether the
    // boundary wrote the row again. A token folded inline is not one.
    token: (e, prop, text) => {
      // (Any property this table names: a token's `--x-…`, and a role's override, `--exact-canvas-text`.)
      const names = [...new Set([...String(text).matchAll(/var\((--[\w-]+)\)/g)].map(m => Names[m[1]]).filter(Boolean))];
      if (!names.length) return undefined;
      const j = CH.indexOf(prop === "--exact-accent" ? "accent-color" : prop);
      let at = e;
      while (at && at.getAttribute?.("data-x-modes") == null) at = at.parentElement;
      return { names, text: String(text), modes: at?.getAttribute("data-x-modes") ?? "", implied: j >= 0 && e.$xs?.[j] != null && e.$css?.[prop] == null };
    },
    // The agent's `prefer mode`: every pin checked first, then all set, now.
    set: pins => {
      const why = refused(pins);
      if (why) return why;
      for (const [a, v] of pins) { const i = Axes.findIndex(([n]) => n === a); Win[i] = Axes[i][1].indexOf(v); }
      if (typeof document !== "undefined") apply();
      return null;
    },
    // The app's `setMode(axis, value)` (commands.js), as the runner takes it.
    command: args => {
      const [a, v] = args;
      if (args.length === 2 && typeof a === "string" && typeof v === "string" && !refused([[a, v]])) {
        // (A development page may hold the axis over the app's own, LLP 1122 T7: kept as asked, applied when handed back.)
        const x = globalThis.exact, apply = () => x.modes.set([[a, v]]);
        (x.asked ??= {})[`mode:${a}`] = { value: v, apply };
        return void (x.held?.[`mode:${a}`] ? x.onAsked?.() : apply());
      }
      say(`setMode(${args.map(x => JSON.stringify(x)).join(", ")}) refused: an axis of the app's design and one of its values`);
    },
  };
}

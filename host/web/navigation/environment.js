import { beneathApp, onAppRootFontSize, readRootFontSize } from "./type.js";
import { agentParameters, editQuery } from "../agent-parameters.js";
const AGENT_ADMITTED = true; // false in a release, as the release gate writes it (agent-gate.mjs, LLP 1069.007 D2)
// Read safe-area insets from probe padding and keyboard height from the visual viewport
let probe;
export function environment() {
  if (!probe) {
    probe = document.createElement("div");
    probe.style.cssText = "position:fixed;inset:0;visibility:hidden;pointer-events:none;padding:env(safe-area-inset-top) env(safe-area-inset-right) env(safe-area-inset-bottom) env(safe-area-inset-left)";
    document.body.append(probe);
  }
  const cs = getComputedStyle(probe);
  return {
    "safe-area-inset-top": r2(parseFloat(cs.paddingTop) || 0),
    "safe-area-inset-right": r2(parseFloat(cs.paddingRight) || 0),
    "safe-area-inset-bottom": r2(parseFloat(cs.paddingBottom) || 0),
    "safe-area-inset-left": r2(parseFloat(cs.paddingLeft) || 0),
    "keyboard-inset-height": keyboardInset(),
    ...foldEnv()
  };
}
// Values passed to the wasm runner at launch. The render process has no reader.
export function shortcutKeyboard(nav = globalThis.navigator) {
  const platform = nav?.userAgentData?.platform || nav?.platform;
  if (globalThis.__exactRender || platform == null) return 0;
  if (/^(Mac|iPhone|iPad|iPod|iOS)/i.test(platform)) return 1;
  if (/^Win/i.test(platform)) return 2;
  return /^Android/i.test(platform) ? 4 : 3;
}
// The runner's ten `Platform::name()` values and their `formatShortcut` keyboard codes (`null` keeps the reader's).
const AGENT_PLATFORMS = { android: 4, ios: 1, linux: 3, macos: 1, terminal: null, tvos: 1, web: null, windows: 2, watchos: 1, headless: 0 };
const readLaunched = () => { try { return launched(); } catch { return null; } };
/** Launch-only `prefer platform`: the platform reported by `exactPage().platform` and `formatShortcut`. */
export function launchPlatform(params = null) {
  const p = AGENT_ADMITTED ? (params ?? readLaunched()) : null;
  if (!(AGENT_ADMITTED && p && ["", "1"].includes(p.get("agent")))) return null;
  const value = p.get("platform");
  if (!value) return null;
  if (!Object.hasOwn(AGENT_PLATFORMS, value)) {
    throw new Error(`platform: unknown platform ${JSON.stringify(value)}; choose from ${Object.keys(AGENT_PLATFORMS).join(", ")}`);
  }
  return value;
}
function resolveChord(chords, keyboard) {
  if (!chords || !/(?:^|[+\s\u0085])Mod(?=$|[+\s\u0085])/.test(chords)) return chords;
  if (!keyboard) return null;
  const primary = keyboard === 1 ? "Meta" : "Control";
  return chords.split(/[\s\u0085]+/).filter(Boolean).flatMap(chord => {
    const parts = chord.split("+");
    if (!parts.includes("Mod")) return [chord];
    if (parts.at(-1) === "Mod") return [];
    if (parts.includes("Control") || parts.includes("Meta")) return [];
    const resolved = parts.map(part => part === "Mod" ? primary : part).join("+");
    return shortcutParts(resolved) ? [resolved] : [];
  }).join(" ") || null;
}
/** Resolve only modifier tokens. A server render has no reader's platform. */
export function resolveShortcuts(chords, nav = globalThis.navigator) {
  return resolveChord(chords, shortcutKeyboard(nav));
}
let keyboardHeightOverride = null;
/** What the browser's software keyboard itself covers of the layout viewport, ignoring any drive override. */
function readHostKeyboardInset(platform = globalThis) {
  const rect = platform.navigator?.virtualKeyboard?.boundingRect;
  if (rect?.height > 0) {
    return r2(rect.height);
  }
  const vv = platform.visualViewport, height = platform.document?.documentElement?.clientHeight ?? platform.innerHeight;
  if (!vv || !height) return 0;
  const keys = (height - vv.height * vv.scale) / vv.scale;
  return keys > 0 ? r2(Math.min(keys, Math.max(0, height - vv.height - vv.offsetTop))) : 0;
}
/** What the software keyboard covers of the layout viewport (LLP 1039 D9's `keyboardHeight`), or the drive's synthetic overlap while set (D11). */
export function keyboardInset(platform = globalThis) {
  return keyboardHeightOverride !== null ? keyboardHeightOverride : readHostKeyboardInset(platform);
}
/** Set or clear the drive's synthetic keyboard overlap in logical points (LLP 1039 D11). */
export function preferKeyboardHeight(points) {
  if (points === null || points === undefined) {
    keyboardHeightOverride = null;
    return keyboardInset();
  }
  if (typeof points !== "number" || !Number.isFinite(points) || points < 0) {
    throw Object.assign(new Error("keyboard height: expected a finite number of logical points from 0 up, or clear"), { malformed: true });
  }
  keyboardHeightOverride = r2(points);
  return keyboardHeightOverride;
}
/** The page's keyboard policy (D7): the `interactive-widget` its viewport meta names, which the host writes from its first root and the browser obeys (`resizes-visual`, `resizes-content` or `overlays-content`), and `overlays-content` while the VirtualKeyboard API overlays the keys; `resizes-visual` unsaid, as browsers take it. */
export function keyboardPolicy(platform = globalThis) {
  if (platform.navigator?.virtualKeyboard?.overlaysContent) return "overlays-content";
  const meta = platform.document?.querySelector?.('meta[name="viewport"]')?.content ?? "";
  // A value CSS does not define is `resizes-visual`, as the browser takes it (CSS Viewport, "interactive-widget")
  const said = /(?:^|,)\s*interactive-widget\s*=\s*([^,\s]*)\s*(?:,|$)/.exec(meta)?.[1];
  return said === "resizes-content" || said === "overlays-content" ? said : "resizes-visual";
}
/** `changed` when the keyboard moves without a resize: the VirtualKeyboard API's `geometrychange`, and a pan of the visual viewport that changes what `keyboardInset` reads (from 300 to 200 as an 800-point layout viewport's 500-point visual viewport pans down 100). Each of those and a resize record what they read, so a pan is compared with the geometry the last of them left; a resize's own listeners tell of it. While a synthetic height is active (D11), real keyboard geometry is still tracked underneath without publishing it. */
export function onKeyboard(changed, platform = globalThis, read = readHostKeyboardInset(platform)) {
  const record = () => {
    read = readHostKeyboardInset(platform);
  };
  platform.navigator?.virtualKeyboard?.addEventListener?.("geometrychange", () => {
    record();
    if (keyboardHeightOverride === null) changed();
  });
  platform.visualViewport?.addEventListener?.("resize", record);
  platform.addEventListener?.("resize", record);
  platform.visualViewport?.addEventListener?.("scroll", () => {
    const next = readHostKeyboardInset(platform);
    if (read !== next) {
      read = next;
      if (keyboardHeightOverride === null) changed();
    }
  });
}
/** The root's height under `interactive-widget=resizes-content` (`resizes`), which Safari before iOS 27.3 ignores: its keys shrink only the visual viewport. The root then takes the visual viewport's height while the page is at its own scale, does not scroll itself and has no VirtualKeyboard overlaying it (the page's policy is then `overlays-content`, `keyboardPolicy`), so what ends at the root's bottom stays above the keys. While the visual viewport is so a pixel or more shorter than the layout viewport's client box, keys cover what the root gave up and the root is marked `data-exact-above-keys`: its tab bar along the bottom is hidden, as the keys cover UIKit's (tab-bar.js). A pan of the visual viewport returns none of that height, so the mark stays through one. Chromium's keys resize the layout viewport as well and leave nothing below the root, so no mark. A marked root that this call made shorter can have left the editor that has the focus below its bottom, where Safari does not bring it back. In the next frame's callbacks, so after the commit that answers the keys has laid the page out and before that frame is painted, what has the focus inside the root and can be typed in (`:read-write`: a text field, a textarea or an editable region), unless it is whole in view, is scrolled to the middle of its scroller, where WebKit's `scrollIntoViewIfNeeded` puts one: flush against the keys, a field's focus ring is cut off. A root that grows, or whose height changes with nothing over the page, as a window's does and as Chromium's keys make it, moves no scroller: the reader may have scrolled the field away. Each target calls it as the visual viewport resizes (`onVisualViewport`). */
function focusedEditor(root) {
  const active = document.activeElement;
  if (!active || !root.contains(active)) return null;
  let editor = active, target = active;
  while (editor?.shadowRoot?.activeElement) {
    editor = editor.shadowRoot.activeElement;
    target = editor;
  }
  if (editor?.tagName === "IFRAME") {
    try {
      let inner = editor.contentDocument?.activeElement;
      while (inner?.shadowRoot?.activeElement) inner = inner.shadowRoot.activeElement;
      if (inner?.matches?.(":read-write")) return { editor: inner, target: editor };
    } catch {}
    return null;
  }
  return editor?.matches?.(":read-write") ? { editor, target } : null;
}
function revealCaret(editor, rootBox) {
  if (editor.tagName === "INPUT" || editor.tagName === "TEXTAREA") return false;
  const s = editor.getRootNode?.()?.getSelection?.() ?? editor.ownerDocument?.getSelection?.();
  if (!s?.rangeCount || !editor.contains(s.focusNode)) return false;
  const range = s.getRangeAt(0);
  let caret = range.getBoundingClientRect();
  if (!caret?.height) {
    const focus = s.focusNode?.nodeType === 3 ? s.focusNode.parentElement : s.focusNode;
    caret = focus?.getBoundingClientRect?.();
  }
  if (!caret || (!caret.height && !caret.top && !caret.bottom)) return false;
  if (caret.top >= rootBox.top && caret.bottom <= rootBox.bottom) return true;
  let remaining = (caret.top + caret.bottom) / 2 - (rootBox.top + rootBox.bottom) / 2;
  let scrolled = false;
  for (let p = editor; p && p !== document.documentElement; p = p.parentElement ?? p.getRootNode?.()?.host) {
    const ov = getComputedStyle(p).overflowY;
    if ((ov === "auto" || ov === "scroll" || ov === "overlay") && p.scrollHeight > p.clientHeight) {
      const before = p.scrollTop;
      p.scrollTop += remaining;
      const moved = p.scrollTop - before;
      if (moved !== 0) scrolled = true;
      remaining -= moved;
      if (Math.abs(remaining) < 1) return true;
    }
  }
  return scrolled;
}
export function fitVisualViewport(root, resizes) {
  const vv = globalThis.visualViewport;
  const fit = !!resizes && vv?.scale === 1 && !document.documentElement.hasAttribute("data-scrolldocument") && globalThis.navigator?.virtualKeyboard?.overlaysContent !== true;
  const above = fit && document.documentElement.clientHeight - vv.height >= 1, was = parseFloat(root.style.height);
  // Read before the mark is written: a read after it would lay the page out for the mark alone
  const height = fit ? `${Math.min(innerHeight, vv.height)}px` : "";
  root.toggleAttribute("data-exact-above-keys", above);
  if (root.style.height !== height) root.style.height = height;
  // A root that was not fitted has no height to compare (`NaN`), and is taken as made shorter
  if (above && !(parseFloat(root.style.height) >= was)) {
    requestAnimationFrame(() => {
      const found = focusedEditor(root);
      if (!found) return;
      const box = found.target.getBoundingClientRect(), rootBox = root.getBoundingClientRect();
      if (found.target === found.editor && box.height > rootBox.height && revealCaret(found.editor, rootBox)) return;
      if (box.top >= rootBox.top && box.bottom <= rootBox.bottom) return;
      found.target.scrollIntoView({ block: "center", inline: "nearest", behavior: "instant" });
    });
  }
}
/** Calls `fit` as the visual viewport resizes, as the window does, and as VirtualKeyboard geometry changes. Each target calls this before it adds a listener of either event that commits or projects, so a commit that answers the resize, and its projection, measure the root at its new height. The capture phase would not put `fit` first: Chromium runs a window's and a visual viewport's listeners in the order they were added, whatever their phase. */
export function onVisualViewport(fit) {
  globalThis.visualViewport?.addEventListener("resize", fit);
  addEventListener("resize", fit);
  globalThis.navigator?.virtualKeyboard?.addEventListener?.("geometrychange", fit);
}
// Read CSS when the JS fold interfaces are absent (LLP 1078 D6). Share agent substitutes with agent-navigation.js; they change facts, not CSS env() resolution (D7).
// Where the browser reports segments to script, that report alone is read: as the device opens, Safari on the iPhone Duo
// (iOS 27.1 simulator) reports one segment to script while a segment media query read earlier still counts two and
// `env(viewport-segment-*)` places none, until the frame's media queries are evaluated. Both read together would be two
// segments with no rectangles, which ends a split for that moment.
const r2 = (x) => Math.round(x * 100) / 100;
const readPosture = () => globalThis.navigator?.devicePosture?.type ?? (foldMedia("(device-posture: folded)") ? "folded" : "continuous");
function readFold() {
  const posture = readPosture();
  const segments = globalThis.viewport?.segments;
  if (Array.isArray(segments) && segments.length < 2) {
    return { posture, cols: 1, rows: 1, rects: [] };
  }
  if (Array.isArray(segments)) {
    const rects = segments.map((s) => [
      s.x,
      s.y,
      s.width,
      s.height
    ]).sort((a, b) => a[1] - b[1] || a[0] - b[0]);
    return {
      posture,
      cols: new Set(rects.map((r) => r[0])).size,
      rows: new Set(rects.map((r) => r[1])).size,
      rects
    };
  }
  const cols = foldCount("horizontal"), rows = foldCount("vertical");
  return {
    posture,
    cols,
    rows,
    rects: foldRects(cols, rows)
  };
}
const foldQueries = new Map(), foldListeners = new Set();
let foldProbe;
function foldMedia(query) {
  let list = foldQueries.get(query);
  if (!list && typeof globalThis.matchMedia === "function") {
    list = matchMedia(query);
    foldQueries.set(query, list);
    list.addEventListener("change", () => {
      for (const changed of foldListeners) {
        changed();
      }
    });
  }
  return list?.matches === true;
}
function foldCount(axis) {
  let count = 1;
  while (count < 255 && foldMedia(`(${axis}-viewport-segments >= ${count + 1})`)) {
    count++;
  }
  return count;
}
function foldRects(cols, rows) {
  if (cols * rows === 1 || !globalThis.document?.body || typeof globalThis.getComputedStyle !== "function") {
    return [];
  }
  if (!foldProbe) {
    foldProbe = document.createElement("div");
    foldProbe.style.cssText = "position:fixed;width:0;height:0;visibility:hidden;pointer-events:none;contain:strict";
    document.body.append(foldProbe);
  }
  const rects = [], fields = [
    "left",
    "top",
    "width",
    "height"
  ];
  for (let row = 0; row < rows; row++) {
    for (let column = 0; column < cols; column++) {
      for (const field of fields) {
        foldProbe.style.setProperty(`--exact-segment-${field}`, `env(viewport-segment-${field} ${column} ${row}, -1px)`);
      }
      const style = getComputedStyle(foldProbe), rect = fields.map((field) => parseFloat(style.getPropertyValue(`--exact-segment-${field}`)));
      if (!rect.every((value) => Number.isFinite(value) && value >= 0)) {
        return [];
      }
      rects.push(rect);
    }
  }
  return rects;
}
export const fold = () => globalThis.exact?.foldSubstitute ?? readFold();
/** @ref LLP 1078 D6 (amended 2026-11-20) — where a list and its detail split across a fold, two viewport segments side
 * by side, as distances from the inline-start edge of `route`'s containing block: the list ends where the segment at the
 * inline start ends and the detail starts where the other begins, so the band between them holds neither column. The web
 * gives a column no safe area of its own to keep content off the band, which UIKit's columns, meeting at the fold's
 * centre, clear (LLP 1127 §1). Null unless the containing block covers both segments, as a stack that fills the window
 * does: one that reaches part of the way keeps the wide rule rather than split into a sliver. */
export function foldColumns(route) {
  const { cols, rows, rects } = fold();
  if (cols !== 2 || rows !== 1 || rects.length !== 2) {
    return null;
  }
  const style = getComputedStyle(route), parent = route.offsetParent;
  if (style.position !== "fixed" && !parent) {
    return null;
  }
  // The border box must cover both segments; the padding box places an absolute route, and the viewport a fixed one
  const fixed = style.position === "fixed", box = fixed ? null : parent.getBoundingClientRect();
  const [[x0, , w0], [x1, , w1]] = rects;
  if (!fixed && (box.left > x0 + 0.5 || box.right < x1 + w1 - 0.5)) {
    return null;
  }
  const left = fixed ? 0 : box.left + parent.clientLeft, right = left + (fixed ? document.documentElement.clientWidth : parent.clientWidth);
  return style.direction === "rtl" ? { list: right - x1, detail: right - (x0 + w0) } : { list: x0 + w0 - left, detail: x1 - left };
}
/** layout.env's names (LLP 1012 section 1). */
export function foldEnv() {
  const f = fold();
  return {
    "device-posture": f.posture,
    "horizontal-viewport-segments": f.cols,
    "vertical-viewport-segments": f.rows,
    "viewport-segments": f.rects.map((r) => r.map(r2))
  };
}
/** LLP 1078 D6, LLP 1039 D7: bit 8 is folded, bits 9–16 count columns, 17–24 count rows, bit 25 is fullscreen (default rootFullscreen()). */
export function foldBits(fullscreen = rootFullscreen()) {
  const f = fold();
  return (f.posture === "folded" ? 256 : 0) | (f.cols & 255) << 9 | (f.rows & 255) << 17 | (fullscreen ? 1 << 25 : 0);
}
export function onFold(changed) {
  // Install the segment media queries even when no resource reads viewport facts, and where `window.viewport.segments`
  // answers the read: a fold or an unfold that keeps the window's size fires no resize, and the posture's change can
  // come before the segments change, so these queries' `change` reports a change in the segments' count. No event
  // reports a fold that moves while the count, the window's size and the posture stay, or a containing block that moves
  // without a resize: the columns follow either at the next projection. The segments are not read here: where
  // only CSS tells of them a read writes a probe (`foldRects`), and a caller that boots has already written
  readPosture();
  foldCount("horizontal");
  foldCount("vertical");
  foldListeners.add(changed);
  // The agent's substitute, which it announces once a `prefer` is applied: from its own copy of this module on the JS target
  addEventListener(FOLD_EVENT, changed);
  globalThis.navigator?.devicePosture?.addEventListener?.("change", changed);
  addEventListener("resize", changed);
}
/** 8-bit `foldBits` wire and kernel axis limit (LLP 1078 D6) and 16×16 `env(viewport-segment-*)` rectangle cap (D10). */
export const MAX_FOLD_AXIS = 255, MAX_SEGMENT_RECTS = 256;
function segmentSpans(width, height, cols, rows, gap = 0) {
  if (!(Number.isInteger(cols) && Number.isInteger(rows) && cols >= 1 && rows >= 1)) {
    throw Object.assign(new Error(`segments ${cols}x${rows}: each count is at least 1`), { malformed: true });
  }
  if (cols > MAX_FOLD_AXIS || rows > MAX_FOLD_AXIS) {
    throw new Error(`segments ${cols}x${rows}: each count is at most ${MAX_FOLD_AXIS}`);
  }
  if (!(Number.isFinite(gap) && gap >= 0)) {
    throw Object.assign(new Error(`segments: gap ${gap} is not a non-negative length`), { malformed: true });
  }
  if (cols === 1 && rows === 1) return null;
  const span = (total, n) => {
    const bands = (n - 1) * gap;
    if (!(bands < total)) {
      throw new Error(`segments ${cols}x${rows} gap ${gap}: the gap is wider than the viewport (${width} × ${height})`);
    }
    return (total - bands) / n;
  };
  return [span(width, cols), span(height, rows)];
}
/** The grid a host without a fold makes for `prefer segments <cols>x<rows> [gap <points>]`: the viewport split evenly, the gap centred on each divider; refused by name. */
export function evenSegments(width, height, cols, rows, gap = 0) {
  const spans = segmentSpans(width, height, cols, rows, gap);
  if (!spans) return [];
  if (cols * rows > MAX_SEGMENT_RECTS) {
    throw new Error(`segments ${cols}x${rows}: at most ${MAX_SEGMENT_RECTS} segments`);
  }
  const [w, h] = spans, out = [];
  for (let y = 0; y < rows; y++) {
    for (let x = 0; x < cols; x++) {
      out.push([
        x * (w + gap),
        y * (h + gap),
        w,
        h
      ]);
    }
  }
  return out;
}
/** The window event an agent dispatches once its fold substitute is set or dropped, which no browser event reports. */
export const FOLD_EVENT = "exact-fold";
/** The agent's substitute (`prefer`'s `fold` group): `posture`, `cols`, `rows`, `gap`; `null` drops it and the browser's own readings return. The caller announces it (`FOLD_EVENT`) once the whole `prefer` is applied. */
export function checkFold(request, checkSize = true, current = null, size = null, buildRects = true) {
  if (request == null) return null;
  const next = { ...(current ?? fold()) };
  let gap = 0, grid = false;
  for (const [name, raw] of Object.entries(request)) {
    const n = typeof raw === "number" || typeof raw === "string" && raw.trim() !== "" ? Number(raw) : NaN;
    switch (name) {
      case "posture":
        if (raw !== "folded" && raw !== "continuous") {
          throw Object.assign(new Error(`prefer: posture: ${raw} is folded or continuous`), { malformed: true });
        }
        next.posture = raw;
        break;
      case "cols":
      case "rows":
        if (!(Number.isInteger(n) && n >= 1)) {
          throw Object.assign(new Error(`prefer: segments: ${raw} ${name === "cols" ? "columns" : "rows"} is not a count`), { malformed: true });
        }
        if (n > MAX_FOLD_AXIS) {
          throw new Error(`prefer: segments: ${raw} ${name === "cols" ? "columns" : "rows"} is at most ${MAX_FOLD_AXIS}`);
        }
        next[name] = n;
        grid = true;
        break;
      case "gap":
        if (!(Number.isFinite(n) && n >= 0)) {
          throw Object.assign(new Error(`prefer: segments: gap ${raw} is not a length`), { malformed: true });
        }
        gap = n;
        grid = true;
        break;
      default: throw Object.assign(new Error(`prefer: ${name} is not a fold fact this host sets`), { malformed: true });
    }
  }
  if (grid) {
    if (checkSize) {
      const w = size?.w ?? innerWidth, h = size?.h ?? innerHeight;
      try {
        if (buildRects) next.rects = evenSegments(w, h, next.cols, next.rows, gap);
        else segmentSpans(w, h, next.cols, next.rows, gap);
      } catch (e) {
        throw Object.assign(new Error(`prefer: ${e.message}`), { malformed: e.malformed });
      }
    } else if (buildRects && next.cols * next.rows > MAX_SEGMENT_RECTS) {
      throw new Error(`prefer: segments ${next.cols}x${next.rows}: at most ${MAX_SEGMENT_RECTS} segments`);
    }
  }
  return next;
}
export function preferFold(request) {
  (globalThis.exact ??= {}).foldSubstitute = checkFold(request);
  return foldEnv();
}
// @ref LLP 1061 D4, LLP 1069.000 D1: media facts ride each boot and resize.
// Bits 0–4: motion, transparency, contrast (more|less), dark; 5–7: coarse|none pointer, no hover.
const DISPLAY_MODES = [
  "standalone",
  "browser",
  "fullscreen",
  "minimal-ui",
  "window-controls-overlay",
  "picture-in-picture",
  "tabbed"
];
let preferenceQueries;
// Bits 8–24 belong to foldBits(); 25 is rootFullscreen() on the wasm wire (LLP 1039 D7), 26–27 gamut, 28 HDR (LLP 1100 D9), 29–31 display-mode (LLP 1039 D7).
const queries = () => preferenceQueries ??= [
  ["(prefers-reduced-motion: reduce)", 1],
  ["(prefers-reduced-transparency: reduce)", 2],
  ["(prefers-contrast: more)", 4],
  ["(prefers-contrast: less)", 8],
  ["(prefers-contrast: custom)", 12],
  ["(prefers-color-scheme: dark)", 16],
  ["(pointer: coarse)", 32],
  ["(pointer: none)", 64],
  ["(hover: none)", 128],
  ["(color-gamut: p3)", 1 << 26],
  ["(color-gamut: rec2020)", 1 << 27],
  ["(dynamic-range: high)", 1 << 28],
  ...DISPLAY_MODES.map((v, i) => [`(display-mode: ${v})`, i << 29])
].map(([q, bits]) => [matchMedia(q), bits]);
/** Whether the document's root element holds the full screen `exitFullscreen()` leaves (LLP 1039 D7). */
export const rootFullscreen = () => Boolean(globalThis.document?.documentElement && globalThis.document.fullscreenElement === globalThis.document.documentElement);
export const preferences = () => {
  const bits = queries().reduce((bits, [q, bit]) => bits | (q.matches ? bit : 0), 0), meta = globalThis.document?.querySelector?.("meta[name=\"color-scheme\"]")?.content, pinned = globalThis.exact?.systemScheme ?? (meta === "light" || meta === "dark" ? meta : null);
  const schemed = pinned ? bits & ~16 | (pinned === "dark" ? 16 : 0) : bits, mode = DISPLAY_MODES.indexOf(globalThis.__exactDisplayMode);
  return mode < 0 ? schemed : schemed & ~(7 << 29) | mode << 29;
};
// @ref LLP 1039 D7 — the agent's `prefer display-mode`, which Chrome's emulation cannot set: the facts read `value`
// until the next one, and the page's own `display-mode` query does not change. It is a global of its own, which the
// carrier also sets in each new document before the page's scripts run: the web-js agent reads its own copy of this
// module, and the wasm glue replaces `globalThis.exact` at boot. The caller re-answers the runner.
export function checkDisplayMode(value) {
  if (!DISPLAY_MODES.includes(value)) {
    throw Object.assign(new Error(`prefer: display-mode: ${value} is not a display mode`), { malformed: true });
  }
}
export function preferDisplayMode(value) {
  checkDisplayMode(value);
  globalThis.__exactDisplayMode = value;
}
// a dev pin's scheme is the system's (LLP 1122 D4; dev.js), else the manifest's fixed `userInterfaceStyle` (the shell's `<meta name="color-scheme">`, look.mjs), as `UIUserInterfaceStyle` is an iOS app's
export const displayMode = () => DISPLAY_MODES[preferences() >>> 29 & 7];
// @ref LLP 1101.003 D6 — Media Queries 4's `update`: 0 `fast` (a screen, and a page that cannot ask), 1 `slow`, 2 `none` (print). The preference bits have no room for it; the wasm host takes it through `exact_set_update`.
let updateQueries;
const updates = () => updateQueries ??= ["(update: slow)", "(update: none)"].map(q => globalThis.matchMedia?.(q));
export const UPDATES = ["fast", "slow", "none"];
export const updateCode = () => updates()[1]?.matches ? 2 : updates()[0]?.matches ? 1 : 0;
// @ref LLP 1069.000 D1, D6 — `any-pointer` (bit 0 coarse, bit 1 fine) and `any-hover` (bit 2 hover) ride beside the full facts word.
export const ANY_POINTERS = ["none", "coarse", "fine", "coarse fine"];
let anyInputQueries;
const anyInputs = () => anyInputQueries ??= ["(any-pointer: coarse)", "(any-pointer: fine)", "(any-hover: hover)"].map(q => globalThis.matchMedia?.(q));
function parseAnyPointer(value) {
  if (value === null) return null;
  const words = typeof value === "string" ? value.trim().split(/\s+/).filter(Boolean) : [];
  if (words.length === 1 && words[0] === "none") return 0;
  if (words.length === 1 && words[0] === "coarse") return 1;
  if (words.length === 1 && words[0] === "fine") return 2;
  if (words.length === 2 && ((words[0] === "coarse" && words[1] === "fine") || (words[0] === "fine" && words[1] === "coarse"))) return 3;
  throw Object.assign(new Error(`prefer: any-pointer: ${value} is not an any-pointer value`), { malformed: true });
}
function parseAnyHover(value) {
  if (value === null) return null;
  if (value === "none") return 0;
  if (value === "hover") return 4;
  throw Object.assign(new Error(`prefer: any-hover: ${value} is not an any-hover value`), { malformed: true });
}
export function checkAnyInput(media, primary = null) {
  const hasPointer = Boolean(media && Object.hasOwn(media, "any-pointer"));
  const hasHover = Boolean(media && Object.hasOwn(media, "any-hover"));
  if (!hasPointer && !hasHover) return null;
  if (!primary) {
    const p = preferences();
    primary = { pointer: p & 64 ? "none" : p & 32 ? "coarse" : "fine", hover: p & 128 ? "none" : "hover" };
  }
  const primaryPtr = primary.pointer === "none" ? 0 : primary.pointer === "coarse" ? 1 : 2;
  const primaryHov = primary.hover === "none" ? 0 : 4;
  const pointer = hasPointer ? parseAnyPointer(media["any-pointer"]) : undefined;
  if (hasPointer && pointer !== null && (pointer & primaryPtr) !== primaryPtr) {
    throw new Error(`prefer: any-pointer ${ANY_POINTERS[pointer]}: must include the primary pointer (${primary.pointer})`);
  }
  const hover = hasHover ? parseAnyHover(media["any-hover"]) : undefined;
  if (hasHover && hover === 0 && primaryHov !== 0) {
    throw new Error("prefer: any-hover none: cannot be none while the primary input hovers");
  }
  return { hasPointer, pointer, hasHover, hover };
}
export function mergeAnyInput(current, patch) {
  const next = { ...(current ?? {}) };
  if (patch.hasPointer) {
    if (patch.pointer == null) delete next.pointer;
    else next.pointer = patch.pointer;
  }
  if (patch.hasHover) {
    if (patch.hover == null) delete next.hover;
    else next.hover = patch.hover;
  }
  return next.pointer == null && next.hover == null ? null : next;
}
export function preferAnyInput(next) {
  if (next == null) delete globalThis.__exactAnyInput;
  else globalThis.__exactAnyInput = { ...next };
}
export function anyInputCode(p = preferences()) {
  const [coarse, fine, hover] = anyInputs();
  const primary = p & 64 ? 0 : p & 32 ? 1 : 2;
  const primaryHover = p & 128 ? 0 : 4;
  const sub = globalThis.__exactAnyInput;
  const ptr = sub?.pointer != null ? (primary | sub.pointer) : (primary | (coarse?.matches ? 1 : 0) | (fine?.matches ? 2 : 0));
  const hov = sub?.hover != null ? (primaryHover | sub.hover) : (primaryHover | (hover?.matches ? 4 : 0));
  return ptr | hov;
}
/** A phone-sized screen (its short side under 600 CSS px): the GPU tier's class when the adapter says nothing it knows, and never `high` (LLP 1139.003 D2). */ export const handheld = (platform = globalThis) => Math.min(platform.screen?.width ?? Infinity, platform.screen?.height ?? Infinity) < 600;
export function screenOrientation() {
  const screen = globalThis.screen;
  return screen?.orientation ?? {type: (screen?.height ?? innerHeight) >= (screen?.width ?? innerWidth) ? "portrait-primary" : "landscape-primary", angle: 0};
}
export function orientationCode() {
  const {type, angle} = screenOrientation();
  const kind = ["portrait-primary", "landscape-primary", "portrait-secondary", "landscape-secondary"].indexOf(type);
  return 16 | (angle / 90 << 2) | kind;
}
export const onPreferences = (changed, watchAnyInput = true) => {
  globalThis.screen?.orientation?.addEventListener?.("change", changed);
  queries().forEach(([q]) => q.addEventListener("change", changed));
  updates().forEach(q => q?.addEventListener?.("change", changed));
  if (watchAnyInput) anyInputs().forEach(q => q?.addEventListener?.("change", changed));
  // A window can move between displays without changing its logical size.
  let resolution;
  const watch = () => {
    resolution?.removeEventListener?.("change", rescaled);
    resolution = globalThis.matchMedia?.(`(resolution: ${globalThis.devicePixelRatio || 1}dppx)`);
    resolution?.addEventListener("change", rescaled);
  };
  const rescaled = () => { watch(); changed(); };
  watch();
};
const BOOL_PAGE = new Set(["frozen", "online", "can-share", "can-share-files", "can-share-pictures", "can-open-files", "has-focus", "iframe-partition", "presented"]);
const ENUM_PAGE = new Map([["screen-reader", ["on", "off", "unknown"]], ["visibility-state", ["visible", "hidden"]], ["gpu-tier", ["low", "mid", "high"]]]);
export function checkPage(page, platform = globalThis) {
  const scale = platform.devicePixelRatio > 0 ? platform.devicePixelRatio : 1, next = {};
  for (const [name, raw] of Object.entries(page ?? {})) {
    const value = String(raw), n = Number(value);
    if (ENUM_PAGE.get(name)?.includes(value)) next[name] = value;
    else if (BOOL_PAGE.has(name) && (value === "true" || value === "false")) next[name] = value === "true";
    else if (name === "root-font-size" && n > 0 && Number.isFinite(n)) next[name] = n;
    else if (name === "display-scale" && n > 0 && Number.isFinite(n)) {
      if (Math.abs(scale - n) > .01) throw new Error(`prefer: display-scale: ${value}: the page's is ${scale}, which the browser sets (its own emulation, or the device)`);
    } else throw Object.assign(new Error(`prefer: ${name}: ${value} is not a page fact this host sets`), ["keyboard-navigation", "bold-text", "ask-siri"].includes(name) ? {} : { malformed: true });
  }
  return next;
}
/** A `prefer`'s steps in order. Applying, a failed step throws; restoring, every step still runs, so one restore that
 * fails leaves no other fact as the refused command set it, and what failed is returned to add to the refusal. */
export function preferSteps(restoring, steps) {
  const failed = [];
  for (const step of steps) {
    try {
      step();
    } catch (e) {
      if (!restoring) throw e;
      failed.push(e?.message ?? String(e));
    }
  }
  return failed.length ? ` (rollback failed: ${failed.join("; ")})` : "";
}
const PREFER_ROOT_FONT = "exact-prefer-root-font-size";
// Pending-substitution `font: var(...)` (even after CSSOM splits a sibling longhand) serializes `font-size` as "";
// writing `style.fontSize` would overwrite the live variable binding, so use a reversible low-specificity rule instead.
const isPendingFontSize = (style) => Boolean(style && style.length > 0 && Array.prototype.includes.call(style, "font-size") && !style.getPropertyValue?.("font-size"));
function preferRootFontRule(doc, root, text) {
  const existing = doc?.getElementById?.(PREFER_ROOT_FONT);
  if (text == null) { existing?.remove(); return; }
  const rule = existing ?? doc?.createElement?.("style");
  if (!rule) return;
  if (!existing) {
    rule.id = PREFER_ROOT_FONT;
    const host = doc.head ?? root;
    if (host?.prepend) host.prepend(rule);
    else host?.append?.(rule);
  }
  rule.textContent = text;
}
// Snapshot only the root font declarations `prefer root-font-size` writes (`font-size`, `#exact-prefer-root-font-size`,
// and `--exact-host-font-size`), preserving priority, sibling longhands and unrelated inline styles written later.
function snapshotRootFont(root) {
  const el = root?.style ? root : null, style = el ? el.style : root, doc = el?.ownerDocument ?? null;
  const val = (p) => style.getPropertyValue?.(p) ?? (p === "font-size" ? style.fontSize ?? "" : "");
  const prio = (p) => style.getPropertyPriority?.(p) ?? "";
  const has = (p) => style.length > 0 ? Array.prototype.includes.call(style, p) : Boolean(val(p) || prio(p));
  const size = val("font-size"), sizePrio = prio("font-size"), pending = isPendingFontSize(style);
  const ruleText = doc?.getElementById?.(PREFER_ROOT_FONT)?.textContent ?? null;
  const host = val("--exact-host-font-size"), hostPrio = prio("--exact-host-font-size"), hasHost = has("--exact-host-font-size");
  return () => {
    const set = (p, v, pr) => style.setProperty ? style.setProperty(p, v, pr) : p === "font-size" && (style.fontSize = v);
    const del = (p) => style.removeProperty ? style.removeProperty(p) : p === "font-size" && (style.fontSize = "");
    const failed = [];
    const step = (fn) => { try { fn(); } catch (e) { failed.push(e); } };
    step(() => preferRootFontRule(doc, el, ruleText));
    if (!pending) step(() => {
      if (size) set("font-size", size, sizePrio);
      else del("font-size");
    });
    step(() => {
      if (hasHost) set("--exact-host-font-size", host || " ", hostPrio);
      else del("--exact-host-font-size");
    });
    step(() => { doc?.defaultView?.exact?.onRootFontSize?.(); });
    if (failed.length) throw failed.length === 1 ? failed[0] : new Error(failed.map((e) => e?.message ?? String(e)).join("; "));
  };
}
export function preparePrefer(req, readBefore, root, checkFoldSize = true) {
  const display = req.media?.["display-mode"] ?? undefined, foldReq = req.fold ? (Object.keys(req.fold).length ? req.fold : null) : undefined;
  if (req.page) checkPage(req.page);
  if (display != null) checkDisplayMode(display);
  const anyInputPatch = checkAnyInput(req.media);
  const anyInput = anyInputPatch ? mergeAnyInput(globalThis.__exactAnyInput ?? null, anyInputPatch) : undefined;
  const nextFold = foldReq !== undefined ? checkFold(foldReq, checkFoldSize) : undefined;
  const read = req.page ? readBefore() : null;
  const page = read ? Object.fromEntries(Object.keys(req.page).filter((k) => k !== "display-scale" && Object.hasOwn(read, k)).map((k) => [k, read[k]])) : undefined;
  const before = { page, font: req.page?.["root-font-size"] !== undefined && root ? snapshotRootFont(root) : null, fold: req.fold ? (globalThis.exact?.foldSubstitute ? { ...globalThis.exact.foldSubstitute } : null) : undefined, display: display != null ? ("__exactDisplayMode" in globalThis ? globalThis.__exactDisplayMode : null) : undefined, anyInput: anyInputPatch ? (globalThis.__exactAnyInput ? { ...globalThis.__exactAnyInput } : null) : undefined };
  return { display, anyInput, foldReq, nextFold, before };
}
/** Observe changes to `:root`'s computed `font-size` — from browser settings, stylesheets, or direct DOM writes —
 * including sub-pixel changes (10000rem amplifies 1 ULP of f32 at 16px past Blink's 1/64 px LayoutUnit quantum,
 * while 1rem height still tracks sizes past 3355px). The measuring element stays inside a zero-size clipped wrapper
 * so a transformed `body` (fixed containing block) never gains scrollable overflow. Returns a cleanup callback. */
export function watchRootFontSize(changed, platform = globalThis) {
  const doc = platform.document, root = doc?.documentElement;
  if (!doc || !root || (typeof root.computedStyleMap !== "function" && typeof platform.getComputedStyle !== "function")) return () => {};
  let wrap = null, probe = null, resize = null, mutate = null, waiting = false, stopped = false;
  const check = () => { if (!stopped) changed(); };
  const attachProbe = () => {
    waiting = false;
    if (stopped || resize || !doc.body || typeof platform.ResizeObserver !== "function") return;
    wrap = doc.createElement("div");
    wrap.setAttribute("aria-hidden", "true");
    wrap.style.cssText = "all:initial;display:block;position:fixed;top:0;left:0;width:0;height:0;overflow:hidden;visibility:hidden;pointer-events:none;contain:strict";
    probe = doc.createElement("div");
    probe.style.cssText = "all:initial;display:block;width:10000rem;height:1rem";
    wrap.append(probe);
    doc.body.append(wrap);
    resize = new platform.ResizeObserver(check);
    resize.observe(probe);
  };
  if (typeof platform.ResizeObserver === "function") {
    if (doc.body) attachProbe();
    else if (typeof doc.addEventListener === "function") {
      waiting = true;
      doc.addEventListener("DOMContentLoaded", attachProbe, { once: true });
    }
  }
  if (typeof platform.MutationObserver === "function") {
    mutate = new platform.MutationObserver(check);
    mutate.observe(root, { attributes: true, attributeFilter: ["style", "class"] });
  }
  return () => {
    stopped = true;
    if (waiting) doc.removeEventListener?.("DOMContentLoaded", attachProbe);
    resize?.disconnect();
    mutate?.disconnect();
    wrap?.remove();
    resize = mutate = probe = wrap = null;
  };
}
// LLP 1069.000 D2/D6: pack page facts; agent preferences replace browser readings except display scale.
// Picture sharing is agent-only; persisted pageshow events count back/forward cache restores.
/** Subscribe to browser resume edges (bfcache restore, freeze resume, online, tab visible).
 * Returns an unsubscribe function removing all listeners. */
export function onResume(fn, platform = globalThis) {
  if (typeof fn !== "function" || !platform?.addEventListener) return () => {};
  const onPageShow = (e) => { if (e?.persisted) fn("bfcache"); };
  const onFreezeResume = () => fn("freeze");
  const onOnline = () => fn("online");
  const onVisibility = () => { if (platform.document?.visibilityState === "visible") fn("visible"); };
  platform.addEventListener("pageshow", onPageShow);
  platform.addEventListener("online", onOnline);
  platform.document?.addEventListener?.("resume", onFreezeResume);
  platform.document?.addEventListener?.("visibilitychange", onVisibility);
  return () => {
    platform.removeEventListener?.("pageshow", onPageShow);
    platform.removeEventListener?.("online", onOnline);
    platform.document?.removeEventListener?.("resume", onFreezeResume);
    platform.document?.removeEventListener?.("visibilitychange", onVisibility);
  };
}
export function pageReporter(agent, platform = globalThis) {
  const coldCall = AGENT_ADMITTED && agent && (() => {
    try { return launchURL(platform).searchParams.get("coldCall") === "1"; } catch { return false; }
  })();
  const facts = {
    "visibility-state": coldCall ? "hidden" : "visible",
    frozen: false,
    online: true,
    "can-share": true,
    "can-share-files": true,
    "can-share-pictures": false,
    "can-open-files": true,
    "has-focus": true,
    "root-font-size": 16,
    "screen-reader": "unknown",
    "gpu-tier": "high",
    "iframe-partition": false,
    presented: true
  }, cache = {
    persisted: false,
    restores: 0
  };
  // cache: the drive's page is never put away
  let frozen = false;
  // `presented` (LLP 1069.000 D2 r7): the browser has presented a picture of this page. Under the agent each frame is
  // presented at its commit (true, until `prefer presented`); on the page, false until `presentedNow`.
  let seen = false;
  let sharesFiles;
  const canShareFiles = () => sharesFiles ??= (() => {
    try {
      return typeof platform.navigator.canShare === "function" && platform.navigator.canShare({ files: [new platform.File([""], "a.txt", { type: "text/plain" })] }) === true;
    } catch {
      return false;
    }
  })();
  // LLP 1069.000 D3: read the browser root font beneath the app override; the agent supplies its preference.
  const rootFontSize = () => agent ? facts["root-font-size"] : beneathApp(platform, () => readRootFontSize(platform)), displayScale = () => platform.devicePixelRatio > 0 ? platform.devicePixelRatio : 1;
  // @ref LLP 1115.000 D10.3 — the display's scale is the page's own `devicePixelRatio`, read under the agent too: the drive sets it through the browser's emulation (`prefer display-scale`), never by a substitute, and a zoom fires `resize`, which tells it again
  const loaded = agent ? "" : platform.performance?.getEntriesByType?.("navigation")?.[0]?.type;
  let told;
  const gpuTier = () => told ?? (handheld(platform) ? "low" : "high");
  // @ref LLP 1139.003 D2 — the GPU tier: the adapter's, told by gpu-glue.js before the device is made (gpu-tier.js), else the screen's class; the agent's is `high` until `prefer gpu-tier`
  const navigationType = ["reload", "back_forward"].includes(loaded) ? loaded : "navigate";
  const read = () => agent ? {
    ...facts,
    "navigation-type": navigationType,
    ...cache
  } : {
    ...cache,
    "screen-reader": "unknown",
    frozen,
    "visibility-state": platform.document.visibilityState === "hidden" ? "hidden" : "visible",
    online: platform.navigator.onLine !== false,
    "can-share": typeof platform.navigator.share === "function",
    "can-share-files": canShareFiles(),
    "can-share-pictures": false,
    "can-open-files": typeof platform.showOpenFilePicker === "function",
    "has-focus": typeof platform.document.hasFocus !== "function" || platform.document.hasFocus(),
    "navigation-type": navigationType,
    "gpu-tier": gpuTier(),
    "iframe-partition": false,
    presented: seen
  };
  // iframe-partition: a browser never honours an iframe's `partition` (LLP 1020.002 Q4)
  const bits = () => {
    const f = read();
    return ((f["visibility-state"] === "hidden" ? 1 : 0) | (f.frozen ? 128 : 0) | (f.online ? 0 : 2) | (f["can-share"] ? 4 : 0) | (f["can-open-files"] ? 8 : 0) | (f["has-focus"] ? 0 : 16) | (f["can-share-files"] ? 256 : 0) | (f["can-share-pictures"] ? 512 : 0) | [
      "navigate",
      "reload",
      "back_forward"
    ].indexOf(f["navigation-type"]) + 1 << 5 | (f.persisted ? 1024 : 0) | Math.max(0, [
      "high",
      "mid",
      "low"
    ].indexOf(f["gpu-tier"])) << 11 | (f["iframe-partition"] ? 8192 : 0) | (f.restores & 65535) << 16) >>> 0;
  };
  const prefer = (page) => {
    Object.assign(facts, checkPage(page, platform));
    if (page?.["root-font-size"] !== undefined) {
      const doc = platform.document, root = doc.documentElement, { style } = root, px = `${facts["root-font-size"]}px`;
      if (isPendingFontSize(style)) {
        preferRootFontRule(doc, root, `:where(:root){font-size:${px}!important}`);
      } else {
        preferRootFontRule(doc, root, null);
        style.fontSize = px;
      }
      style.setProperty("--exact-host-font-size", px);
      platform.exact?.onRootFontSize?.();
    }
    // the size an app's percentage is of
  };
  const onChange = (changed) => {
    if (agent) {
      return;
    }
    platform.document.addEventListener("visibilitychange", changed);
    for (const name of ["freeze", "resume"]) {
      platform.document.addEventListener(name, () => {
        frozen = name === "freeze";
        changed();
      });
    }
    for (const name of [
      "online",
      "offline",
      "focus",
      "blur"
    ]) {
      platform.addEventListener(name, changed);
    }
    for (const name of ["pagehide", "pageshow"]) {
      platform.addEventListener(name, (e) => {
        if (!e.persisted) {
          return;
        }
        cache.persisted = name === "pagehide";
        if (name === "pageshow") {
          cache.restores = cache.restores + 1 & 65535;
        }
        changed();
      });
    }
    const rootEl = platform.document?.documentElement;
    const canReadRoot = Boolean(rootEl && (typeof rootEl.computedStyleMap === "function" || typeof platform.getComputedStyle === "function"));
    let lastRoot = canReadRoot ? rootFontSize() : null;
    const checkRoot = () => {
      const next = rootFontSize();
      if (next !== lastRoot) {
        lastRoot = next;
        changed();
      }
    };
    watchRootFontSize(checkRoot, platform);
    if (canReadRoot) {
      let queued = false;
      onAppRootFontSize(platform.document, () => {
        if (queued) return;
        queued = true;
        queueMicrotask(() => {
          queued = false;
          checkRoot();
        });
      });
    }
  };
  return {
    bits,
    screenReaderCode: () => ["unknown", "off", "on"].indexOf(read()["screen-reader"]),
    // `read` without the root's font size, a read of computed style, which brings style up to date with the writes before it.
    fields: read,
    read: () => ({
      ...read(),
      "root-font-size": rootFontSize(),
      "display-scale": displayScale()
    }),
    prefer,
    onChange,
    onResume: (fn) => (agent ? () => {} : onResume(fn, platform)),
    rootFontSize,
    displayScale,
    agent,
    tell: (tier) => {
      if (!agent) {
        told = tier;
      }
    },
    // The present of the page's first picture; whether this changed it.
    presentedNow: () => !agent && !seen && (seen = true)
  };
}
// The page launch owns its seed, a whole number below 2^32 on every host (LLP 1116.005 D5); a new runner during
// development reuses it. Agent facts are supplied by the drive, never by the browser's environment.
export function placeReporter(params, platform = globalThis) {
  let seed;
  return () => {
    if (AGENT_ADMITTED && ["", "1"].includes(params.get("agent"))) {
      const value = Number(params.get("seed") ?? 1);
      if (!Number.isSafeInteger(value) || value < 0 || value >= 2 ** 32) {
        throw new Error("seed: a whole number from 0 through 2^32 - 1 (4294967295)");
      }
      const preferred = launchPlatform(params);
      const sourceFaults = params.has("failFetch") && typeof platform.__exactLaunchFaults === "string"
        ? platform.__exactLaunchFaults.split(/\r?\n/).filter((line) => {
            const payload = line.split("\t")[5];
            if (!payload) return false;
            try { return JSON.parse(payload)?.source === true; } catch { return false; }
          }).join("\n")
        : "";
      return [
        params.get("locale") ?? "en-US",
        params.get("timeZone") ?? "UTC",
        value,
        params.get("formatLocale") ?? "",
        ...(sourceFaults ? [preferred ?? "", sourceFaults] : preferred ? [preferred] : [])
      ].join("\0");
    }
    // Take a render's seed, 0, as its time facts do (host/web-js/build.mjs `exactTime`), since a draw there would count
    // as the page's own (LLP 1069.005 D2)
    if (seed === undefined) {
      // A drawn page's launch was its render: its checkpoint names the seed its server drew (`data-seed`,
      // host/render/src/deferred.rs `checkpoint`), so what the document read of it the runtime reads too.
      // Its decimal digits alone, as the server writes them (serve.rs reads `\d+`): `Number` reads "" as 0 and "0x10" as 16.
      const written = platform.document?.querySelector?.('script[type="application/vnd.exact.checkpoint"]')?.dataset?.seed;
      const drawn = typeof written === "string" && /^\d+$/.test(written) ? Number(written) : NaN;
      seed = drawn < 2 ** 32 ? drawn : platform.__exactRender ? 0 : platform.crypto.getRandomValues(new Uint32Array(1))[0];
    }
    return [
      platform.navigator.language,
      platform.Intl.DateTimeFormat().resolvedOptions().timeZone,
      seed,
      platform.Intl.DateTimeFormat().resolvedOptions().locale
    ].join("\0");
    // the last: ECMA-402's default locale, which a browser's formatters use
  };
}
// LLP 1027.000.000 D3: agent time starts at the drive epoch; clock movement updates the date and zone offset.
export function timeReporter(params, platform = globalThis) {
  return (elapsed) => {
    if (!(AGENT_ADMITTED && ["", "1"].includes(params.get("agent")))) {
      return [Math.max(0, Math.floor(platform.Date.now() - elapsed)), -new platform.Date().getTimezoneOffset() || 0];
    }
    const epoch = Number(params.get("epoch") ?? Date.UTC(2026, 0, 1));
    if (!Number.isSafeInteger(epoch) || epoch < 0) {
      throw new Error("epoch: Unix milliseconds at or after 1970");
    }
    const at = {};
    for (const { type, value } of new Intl.DateTimeFormat("en-US", {
      timeZone: params.get("timeZone") ?? "UTC",
      hourCycle: "h23",
      year: "numeric",
      month: "numeric",
      day: "numeric",
      hour: "numeric",
      minute: "numeric",
      second: "numeric"
    }).formatToParts(epoch + elapsed)) {
      at[type] = Number(value);
    }
    return [epoch, (Date.UTC(at.year, at.month - 1, at.day, at.hour, at.minute, at.second) - Math.floor((epoch + elapsed) / 1e3) * 1e3) / 6e4];
  };
}
// LLP 1038 D5: the platform's location as the launch reads it, its path, query and fragment, excluding agent-only
// parameters where the launch is a drive. Agent mode is the launch's, so a later location's own `agent` is the app's query.
export function launchLocation(platform = globalThis, launch = launchURL(platform)) {
  const { pathname, search, hash = "" } = platform.location;
  // the fragment is the launch's too (LLP 1153 D5)
  if (!(AGENT_ADMITTED && ["", "1"].includes(launch.searchParams.get("agent")))) {
    return pathname + search + hash;
  }
  return pathname + editQuery(search, agentParameters) + hash;
}
/** The locations of this document's history entries before the current one, oldest first, by the Navigation API: after
 * a reload, the visits Back returns to without loading a page (`NavigationHistoryEntry.sameDocument`), each as the launch
 * reads it. Stops at the first entry with no readable URL (the HTML spec permits `NavigationHistoryEntry.url === null`,
 * as WebKit reports after a reload) so returned visits stay aligned with their history indices. */
export function launchVisits(platform = globalThis) {
  const entries = platform.navigation?.entries?.() ?? [], at = platform.navigation?.currentEntry?.index ?? -1;
  if (at <= 0 || at >= entries.length) {
    return [];
  }
  const urls = [];
  for (let i = at - 1; i >= 0; i--) {
    const entry = entries[i];
    if (!entry?.sameDocument || typeof entry.url !== "string" || !entry.url) {
      break;
    }
    try {
      urls.push(new URL(entry.url));
    } catch {
      break;
    }
  }
  // Read the launch only for a visit: without one the platform may have no location (a test's)
  if (!urls.length) {
    return [];
  }
  urls.reverse();
  const launch = launchURL(platform);
  return urls.map((location) => launchLocation({ location }, launch));
}
// The URL this document launched at, its navigation's, which history entries the app pushes leave as it was (Navigation
// Timing): agent mode and a drive's facts are the launch's (storage-environment.js `launchHref`)
const launchURL = (platform = globalThis) => new URL(platform.performance?.getEntriesByType?.("navigation")[0]?.name || platform.location.href);
const launched = () => launchURL().searchParams;
let pageTime;
export const reportTime = (elapsed) => (pageTime ??= timeReporter(launched()))(elapsed);
let pagePlace;
export const reportPlace = () => (pagePlace ??= placeReporter(launched()))();
export { launched };

// The same key spellings the web keydown handler accepts.
function shortcutParts(chord) {
  const parts = chord.split("+");
  let key;
  if (chord === "+") { parts.length = 0; key = "Plus"; }
  else if (chord.endsWith("++")) { parts.splice(-2); key = "Plus"; }
  else key = parts.pop();
  if (!parts.every(m => ["Control", "Alt", "Shift", "Meta"].includes(m))) return null;
  if ((key.length === 1 && !/[\s\p{Cc}]/u.test(key)) || /^(Arrow(?:Up|Down|Left|Right)|Enter|Escape|Space|Tab|Backspace|Delete|Home|End|PageUp|PageDown|Insert|PrintScreen|Plus|F(?:[1-9]|[12]\d|3[0-5]))$/.test(key)) return { key, parts };
  return null;
}
function shortcutDisplayKeyboard(nav, platform) {
  const preferred = platform !== undefined ? platform : nav === globalThis.navigator ? launchPlatform() : null;
  if (preferred && Object.hasOwn(AGENT_PLATFORMS, preferred)) {
    const code = AGENT_PLATFORMS[preferred];
    if (code !== null) return code;
  }
  return shortcutKeyboard(nav);
}
/** The cap for one aria-keyshortcuts chord, in the reader's keyboard notation (LLP 1021 §5.3). */
export function formatShortcut(chord, nav = globalThis.navigator, platform = undefined) {
  const keyboard = shortcutDisplayKeyboard(nav, platform);
  if (!keyboard || /[\s\p{Cc}]/u.test(chord)) return "";
  const resolved = resolveChord(chord, keyboard);
  if (!resolved) return "";
  const parsed = shortcutParts(resolved);
  if (!parsed) return "";
  let { key, parts } = parsed;
  const mods = ["Control", "Alt", "Shift", "Meta"];
  const apple = keyboard === 1, windows = keyboard === 2;
  const named = {
    ArrowUp: ["↑", "Up arrow", "Up"], ArrowDown: ["↓", "Down arrow", "Down"],
    ArrowLeft: ["←", "Left arrow", "Left"], ArrowRight: ["→", "Right arrow", "Right"],
    Enter: ["↩", "Enter", "Enter"], Escape: ["⎋", "Esc", "Esc"], Space: ["Space", "Spacebar", "Space"],
    Tab: ["⇥", "Tab", "Tab"], Backspace: ["⌫", "Backspace", "Backspace"], Delete: ["⌦", "Delete", "Delete"],
    Home: ["↖", "Home", "Home"], End: ["↘", "End", "End"], PageUp: ["⇞", "Page up", "Page Up"],
    PageDown: ["⇟", "Page down", "Page Down"], Insert: ["Insert", "Insert", "Insert"], PrintScreen: ["Print Screen", "Print Screen", "Print"], Plus: ["+", "Plus sign", "+"],
    ",": [",", "Comma", ","], ".": [".", "Period", "."], "-": ["-", "Minus sign", "-"]
  };
  if (Object.hasOwn(named, key)) key = named[key][apple ? 0 : windows ? 1 : 2];
  else if (/^[a-z]$/.test(key)) key = key.toUpperCase();
  const names = apple ? ["⌃", "⌥", "⇧", "⌘"] : ["Ctrl", "Alt", "Shift", windows ? "Windows logo key" : keyboard === 3 ? "Super" : "Meta"];
  const order = windows ? [3, 0, 1, 2] : [0, 1, 2, 3];
  return [...order.filter(i => parts.includes(mods[i])).map(i => names[i]), key].join(apple ? "" : "+");
}

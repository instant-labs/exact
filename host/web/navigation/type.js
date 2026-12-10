import { childrenOf, hasAttr, leaving, viewParent } from "./lists.js";
// @ref LLP 1069.000 D3, LLP 1121 D6 — the app's `setRootFontSize(px)`: `:root { font-size: <px> !important }`, an author rule over the root element's own size (the browser's setting, or the agent's
// `prefer root-font-size`), which can change beneath it; a percentage is a share of that size which follows it (CSS's `125%` of `medium`, or of the agent's substitute); `"medium"` removes the rule. The wasm runner checked the value; the JS target checks it here, by the runner's grammar (exact_num's `css_percent`) and its share, `host * ratio` as an f32 above 0.
const APP_ROOT = "exact-root-font-size", APP_ROOT_SHEET = Symbol.for("exact.root-font-size"), PERCENT = /^[+-]?(\d+|\d*\.\d+)(e[+-]?\d+)?%$/i;
const appRootListeners = new WeakMap();
let fitRefit = null;
/** Read `:root`'s computed `font-size` in px, preferring CSS Typed OM's numeric
 * value so sub-pixel changes `getComputedStyle` rounds to text are preserved. */
export function readRootFontSize(platform = globalThis) {
  const root = platform.document?.documentElement;
  if (typeof root?.computedStyleMap === "function") {
    try {
      const value = root.computedStyleMap().get("font-size");
      if (value && value.unit === "px" && Number.isFinite(value.value) && value.value > 0) {
        return value.value;
      }
    } catch {}
  }
  if (typeof platform.getComputedStyle === "function" && root) {
    const px = parseFloat(platform.getComputedStyle(root).fontSize);
    if (Number.isFinite(px) && px > 0) {
      return px;
    }
  }
  return 16;
}
export function onAppRootFontSize(doc, fn) {
  if (!doc || typeof doc !== "object") {
    return () => {};
  }
  let set = appRootListeners.get(doc);
  if (!set) {
    appRootListeners.set(doc, set = new Set());
  }
  set.add(fn);
  return () => {
    set.delete(fn);
    if (set.size === 0) {
      appRootListeners.delete(doc);
    }
  };
}
function notifyAppRootFontSize(doc) {
  const set = appRootListeners.get(doc);
  if (!set) {
    return;
  }
  for (const fn of [...set]) {
    fn();
  }
}
export function appRootFontSize(value, say, platform = globalThis) {
  const doc = platform.document, root = doc?.documentElement;
  const host = root && (typeof root.computedStyleMap === "function" || typeof platform.getComputedStyle === "function")
    ? beneathApp(platform, () => readRootFontSize(platform))
    : 16;
  const canAdopt = typeof platform.CSSStyleSheet === "function" && doc && "adoptedStyleSheets" in doc;
  let sheet = canAdopt ? doc[APP_ROOT_SHEET] : null;
  let rule = doc.getElementById?.(APP_ROOT);
  if (value === "medium") {
    if (sheet) sheet.replaceSync("");
    rule?.remove();
    fitRefit?.();
    notifyAppRootFontSize(doc);
    platform.exact?.onRootFontSize?.();
    return;
  }
  const ratio = typeof value === "string" && PERCENT.test(value) ? parseFloat(value) / 100 : NaN, share = Math.fround(host * ratio), px = typeof value === "number" && Math.fround(value) > 0 && Number.isFinite(Math.fround(value));
  if (!px && !(share > 0 && Number.isFinite(share))) {
    return say?.(`setRootFontSize(${JSON.stringify(value) ?? ""}) refused: the root font size is a number of px above 0, a percentage of the host's above 0 ("125%"), or "medium"`);
  }
  const css = px ? `:root{font-size:${value}px!important}` : `:root{font-size:calc(var(--exact-host-font-size, 100%) * ${ratio})!important}`;
  if (canAdopt) {
    if (!sheet) {
      sheet = new platform.CSSStyleSheet();
      doc[APP_ROOT_SHEET] = sheet;
      doc.adoptedStyleSheets = [...doc.adoptedStyleSheets, sheet];
    }
    sheet.replaceSync(css);
  } else {
    if (!rule) {
      rule = doc.createElement("style");
      rule.id = APP_ROOT;
      doc.head.append(rule);
    }
    rule.textContent = css;
  }
  fitRefit?.();
  notifyAppRootFontSize(doc);
  platform.exact?.onRootFontSize?.();
}
// LLP 1116.001 D1.4: fit a text's min-content width to its room, down to half size (or the root size for text above twice the root), as kernel/src/layout/fit.rs does.
// Natural width is measured offscreen in a contain:strict shadow probe so live layout, transitions, and scroll positions are untouched; zoom is written at most once per pass.
const FIT_TEXT_PROPS = [
  "fontFamily", "fontSize", "fontWeight", "fontStyle", "fontStretch",
  "fontVariant", "fontVariantNumeric", "fontVariantLigatures", "fontVariantCaps",
  "fontVariantEastAsian", "fontVariantAlternates", "fontVariantPosition",
  "fontFeatureSettings", "fontVariationSettings", "fontOpticalSizing",
  "fontKerning", "fontSynthesis",
  "lineHeight", "letterSpacing", "wordSpacing", "textTransform", "textIndent",
  "tabSize", "whiteSpace", "wordBreak", "overflowWrap", "hyphens", "hyphenateCharacter",
  "direction", "unicodeBidi", "writingMode", "textOrientation", "textRendering",
];
const FIT_INLINE_BOX_PROPS = [
  "paddingLeft", "paddingRight", "borderLeftWidth", "borderRightWidth",
  "borderLeftStyle", "borderRightStyle", "marginLeft", "marginRight", "display",
];
const FIT_ATOMIC_TAGS = new Set([
  "IMG", "SVG", "CANVAS", "INPUT", "SELECT", "TEXTAREA",
  "VIDEO", "AUDIO", "IFRAME", "OBJECT", "EMBED", "PROGRESS", "METER",
]);
const fitMeasurers = new WeakMap();
const fitShrinkWrapped = new WeakMap();
const fitPctConstrained = new WeakSet();
const fitPx = (v) => parseFloat(v) || 0;
const fitPadH = (s) => fitPx(s.paddingLeft) + fitPx(s.paddingRight);
const fitBdrH = (s) => fitPx(s.borderLeftWidth) + fitPx(s.borderRightWidth);
const fitIsRowFlex = (s) => (s.display === "flex" || s.display === "inline-flex")
  && (s.flexDirection === "row" || s.flexDirection === "row-reverse");
const fitIsColFlex = (s) => (s.display === "flex" || s.display === "inline-flex")
  && (s.flexDirection === "column" || s.flexDirection === "column-reverse");

function fitLocalBorderWidth(el, s) {
  const w = parseFloat(s.width);
  if (Number.isFinite(w)) {
    return s.boxSizing === "border-box" ? w : w + fitPadH(s) + fitBdrH(s);
  }
  return el.offsetWidth;
}
function fitLocalContentWidth(el, s) {
  const w = parseFloat(s.width), bdr = fitBdrH(s);
  let content = Number.isFinite(w)
    ? (s.boxSizing === "border-box" ? w - fitPadH(s) - bdr : w)
    : el.offsetWidth - fitPadH(s) - bdr;
  if (s.overflowY === "scroll" || s.overflowY === "auto" || (s.scrollbarGutter && s.scrollbarGutter !== "auto")) {
    const gutter = el.offsetWidth - el.clientWidth - Math.round(bdr);
    if (gutter >= 4) content -= gutter;
  }
  return Math.max(0, content);
}
function fitRawStyle(el, prop) {
  if (typeof el.computedStyleMap === "function") {
    try {
      const v = el.computedStyleMap().get(prop);
      if (v) return v.toString();
    } catch {}
  }
  return null;
}
function fitNonAutoMargin(el, side, s) {
  const raw = fitRawStyle(el, side === "Left" ? "margin-left" : "margin-right");
  if (raw === "auto") return 0;
  if (raw === null && el.style?.[`margin${side}`] === "auto") return 0;
  return fitPx(s[`margin${side}`]);
}
function fitPosMargins(el, s) {
  return Math.max(0, fitNonAutoMargin(el, "Left", s)) + Math.max(0, fitNonAutoMargin(el, "Right", s));
}
function fitResolveBound(val, s, parentAvail, allowZero) {
  if (!val || val === "none" || val === "auto") return null;
  let v;
  if (val.endsWith("px")) v = parseFloat(val);
  else if (val.endsWith("%")) v = parseFloat(val) / 100 * parentAvail;
  else return null;
  if (!Number.isFinite(v) || (allowZero ? v < 0 : v <= 0)) return null;
  return s.boxSizing === "border-box" ? v : v + fitPadH(s) + fitBdrH(s);
}
function fitLayoutParent(node, win) {
  let p = viewParent(node);
  const rootEl = node.ownerDocument?.documentElement;
  while (p && p !== rootEl && win.getComputedStyle(p).display === "contents") {
    p = viewParent(p);
  }
  return p;
}
function fitLayoutChildren(container, win, out = [], watch = null, watchZero = null) {
  for (const c of childrenOf(container)) {
    if (leaving(c)) continue;
    const cs = win.getComputedStyle(c);
    if (cs.position === "absolute" || cs.position === "fixed") continue;
    if (cs.display === "none") {
      watch?.add(c);
      watchZero?.add(c);
      continue;
    }
    if (hasAttr(c, "data-exact-list-item") || cs.display === "contents") {
      fitLayoutChildren(c, win, out, watch, watchZero);
    } else {
      out.push([c, cs]);
      watch?.add(c);
    }
  }
  return out;
}
function fitFreeInParent(parent, ps, parentAvail, child, cs, childZoomed, win, plannedZoom = null, watch = null, watchZero = null) {
  const mPos = fitPosMargins(child, cs);
  if (fitIsRowFlex(ps) && ps.flexWrap === "nowrap") {
    const items = fitLayoutChildren(parent, win, [], watch, watchZero);
    const gap = fitPx(ps.columnGap);
    let used = gap * Math.max(0, items.length - 1);
    const childGrows = fitPx(cs.flexGrow) > 0;
    const doc = parent.ownerDocument;
    for (const [sib, ss] of items) {
      if (sib === child) continue;
      const sz = plannedZoom?.get(sib) ?? (parseFloat(ss.zoom) || 1);
      let bw = fitLocalBorderWidth(sib, ss);
      if (childZoomed && !childGrows && fitPx(ss.flexGrow) > 0) {
        const minBorder = fitResolveBound(ss.minWidth, ss, parentAvail, false) ?? 0;
        const inset = fitPadH(ss) + fitBdrH(ss);
        const rawFb = fitRawStyle(sib, "flex-basis") ?? ss.flexBasis;
        const zeroBasis = rawFb === "0%" || rawFb === "0px";
        if (sib.childNodes.length === 0) {
          bw = Math.min(bw, Math.max(minBorder, inset));
        } else if (zeroBasis && ss.minWidth === "0px") {
          bw = Math.min(bw, inset);
        } else if (sib.childElementCount === 0 && doc) {
          const intrinsic = fitMeasureIntrinsic(sib, ss, doc, win, zeroBasis ? "min-content" : "max-content");
          if (intrinsic !== null) bw = Math.min(bw, Math.max(minBorder, intrinsic + inset));
        }
      }
      const ml = fitNonAutoMargin(sib, "Left", ss), mr = fitNonAutoMargin(sib, "Right", ss);
      used += Math.max(0, (bw + ml + mr) * sz);
    }
    return Math.max(0, parentAvail - used - mPos);
  }
  return Math.max(0, parentAvail - mPos);
}
function fitAvailableContent(node, zoomedDescendant, wrapped, win, plannedZoom = null, watch = null, watchZero = null) {
  watch?.add(node);
  const s = win.getComputedStyle(node);
  const ownContent = fitLocalContentWidth(node, s);
  const doc = node.ownerDocument;
  const parent = fitLayoutParent(node, win);
  if (!parent || node === doc?.documentElement || node === doc?.body
    || s.position === "fixed" || s.position === "absolute") {
    return ownContent;
  }
  const ps = win.getComputedStyle(parent);
  if (ps.overflowX === "auto" || ps.overflowX === "scroll") {
    return ownContent;
  }
  const rowParent = fitIsRowFlex(ps) && ps.flexWrap === "nowrap";
  const colParent = fitIsColFlex(ps);
  const align = s.alignSelf === "auto" ? ps.alignItems : s.alignSelf;
  const rawW = fitRawStyle(node, "width");
  const autoW = rawW === "auto" || rawW === "fit-content" || rawW === "max-content" || rawW === "min-content"
    || (rawW === null && !node.style?.width);
  const canConstrain = rowParent
    ? fitPx(s.flexShrink) > 0
    : (colParent && align !== "stretch" && autoW)
      || ((s.display === "inline-flex" || s.display === "inline-block") && autoW);
  if (!canConstrain) {
    return ownContent;
  }
  const parentAvail = fitAvailableContent(parent, zoomedDescendant, wrapped, win, plannedZoom, watch, watchZero);
  const nz = parseFloat(s.zoom) || 1;
  let roomBorder = fitFreeInParent(parent, ps, parentAvail, node, s, zoomedDescendant, win, plannedZoom, watch, watchZero) / nz;
  const minBorder = fitResolveBound(s.minWidth, s, parentAvail, false);
  if (minBorder !== null) roomBorder = Math.max(roomBorder, minBorder);
  const maxBorder = fitResolveBound(s.maxWidth, s, parentAvail, true);
  if (maxBorder !== null) roomBorder = Math.min(roomBorder, maxBorder);
  const roomContent = Math.max(0, roomBorder - fitPadH(s) - fitBdrH(s));
  if (ownContent > roomContent + .5) {
    wrapped.add(node);
    return roomContent;
  }
  if (zoomedDescendant && autoW && wrapped.has(node)) {
    return roomContent;
  }
  return ownContent;
}
function fitMeasurer(doc) {
  let entry = fitMeasurers.get(doc);
  if (entry && entry.host.isConnected) return entry;
  const mount = doc.body || doc.documentElement;
  if (!mount) return null;
  const host = doc.createElement("div");
  host.setAttribute("aria-hidden", "true");
  host.style.cssText = "all:initial;display:block;position:fixed;top:0;left:0;width:0;height:0;overflow:hidden;visibility:hidden;pointer-events:none;contain:strict";
  const shadow = typeof host.attachShadow === "function" ? host.attachShadow({ mode: "closed" }) : null;
  const probe = doc.createElement("div");
  probe.style.cssText = "all:initial;display:block;position:absolute;top:0;left:0;width:min-content;max-width:none;min-width:0;box-sizing:content-box;zoom:1";
  const ruler = doc.createElement("div");
  ruler.style.cssText = "all:initial;display:block;position:absolute;top:0;left:0;width:1000px;height:0";
  (shadow || host).append(probe, ruler);
  mount.append(host);
  entry = { host, probe, ruler, shadow: !!shadow, owner: null };
  fitMeasurers.set(doc, entry);
  return entry;
}
function fitMirrorChildren(src, dst, doc, win) {
  for (const node of src.childNodes) {
    if (node.nodeType === 3) {
      dst.append(doc.createTextNode(node.data));
      continue;
    }
    if (node.nodeType !== 1 || leaving(node)) continue;
    const ccs = win.getComputedStyle(node);
    if (ccs.display === "none") continue;
    if (node.tagName === "BR") {
      dst.append(doc.createElement("br"));
      continue;
    }
    if (ccs.display === "contents") {
      fitMirrorChildren(node, dst, doc, win);
      continue;
    }
    const span = doc.createElement("span");
    const atomic = FIT_ATOMIC_TAGS.has(node.tagName)
      || (ccs.display !== "inline" && ccs.display !== "ruby" && !ccs.display.startsWith("ruby-"));
    if (atomic) {
      const sz = parseFloat(ccs.zoom) || 1;
      const bw = fitLocalBorderWidth(node, ccs) * sz;
      span.style.cssText = `display:${ccs.display.startsWith("inline") || FIT_ATOMIC_TAGS.has(node.tagName) ? "inline-block" : "block"};box-sizing:border-box;width:${bw}px;height:1px;margin-left:${fitPx(ccs.marginLeft) * sz}px;margin-right:${fitPx(ccs.marginRight) * sz}px`;
    } else {
      for (const p of FIT_TEXT_PROPS) span.style[p] = ccs[p];
      for (const p of FIT_INLINE_BOX_PROPS) span.style[p] = ccs[p];
      fitMirrorChildren(node, span, doc, win);
    }
    dst.append(span);
  }
}
function fitPrepareProbe(el, cs, doc, win, widthMode = "min-content") {
  const m = fitMeasurer(doc);
  if (!m) return null;
  const { probe } = m;
  probe.style.zoom = "1";
  probe.style.width = widthMode;
  for (const p of FIT_TEXT_PROPS) probe.style[p] = cs[p];
  const lang = el.closest?.("[lang]")?.getAttribute("lang");
  if (lang) probe.lang = lang;
  else probe.removeAttribute("lang");
  if (el.childElementCount === 0) {
    probe.textContent = el.textContent;
  } else {
    probe.textContent = "";
    fitMirrorChildren(el, probe, doc, win);
  }
  m.owner = widthMode === "min-content" ? el : null;
  return m;
}
function fitMeasureIntrinsic(el, cs, doc, win, widthMode) {
  const m = fitPrepareProbe(el, cs, doc, win, widthMode);
  if (!m) return null;
  const rulerScale = m.ruler.getBoundingClientRect().width / 1000 || 1;
  const width = m.probe.getBoundingClientRect().width / rulerScale;
  if (!m.shadow) m.probe.textContent = "";
  return width;
}
const FIT_PROBE_CACHE_MAX = 512;
let fitSeen = false, fitListeners = false, fitScheduled = 0, fitFontGen = 0, fitGlobalGen = 0;
let fitRO = null;
const zoomed = new Set();
const fitTracked = new Set();
const fitState = new WeakMap();
const fitDirty = new Set();
const fitWatchers = new Map();
const fitObservedSize = new WeakMap();
const fitProbeCache = new Map();

function fitFontKey(cs) {
  let k = "";
  for (const p of FIT_TEXT_PROPS) k += `${cs[p]}\0`;
  return k;
}
function fitContentKey(el) {
  return el.childElementCount === 0 ? el.textContent : el.innerHTML;
}
function fitRootKey(doc) {
  const root = doc.documentElement;
  if (!root) return `${fitGlobalGen}|${fitFontGen}`;
  let k = `${fitGlobalGen}|${fitFontGen}|${root.className}|${root.getAttribute("style") ?? ""}|${root.getAttribute("lang") ?? ""}|${root.getAttribute("dir") ?? ""}`;
  if (root.dataset) {
    for (const key in root.dataset) k += `|${key}=${root.dataset[key]}`;
  }
  return k;
}
function fitSnapshotAncestors(el, doc) {
  const out = [];
  const root = doc.documentElement;
  for (let p = el.parentElement; p && p !== root; p = p.parentElement) {
    out.push(p, p.className, p.getAttribute("style") ?? "", p.getAttribute("dir") ?? "", p.getAttribute("lang") ?? "", p.childElementCount);
  }
  return out;
}
function fitAncestorsUnchanged(el, doc, snap) {
  const root = doc.documentElement;
  let i = 0;
  for (let p = el.parentElement; p && p !== root; p = p.parentElement) {
    if (
      i + 5 >= snap.length
      || snap[i] !== p
      || snap[i + 1] !== p.className
      || snap[i + 2] !== (p.getAttribute("style") ?? "")
      || snap[i + 3] !== (p.getAttribute("dir") ?? "")
      || snap[i + 4] !== (p.getAttribute("lang") ?? "")
      || snap[i + 5] !== p.childElementCount
    ) return false;
    i += 6;
  }
  return i === snap.length;
}
function fitElementUnchanged(el, memo, doc, rootKey) {
  if (!memo || memo.rootKey !== rootKey) return false;
  if (memo.styleAttr !== (el.getAttribute("style") ?? "")) return false;
  if (memo.className !== el.className) return false;
  if (memo.zoom !== el.style.zoom) return false;
  if (!fitAncestorsUnchanged(el, doc, memo.ancestors)) return false;
  if (memo.off) return true;
  if (memo.childCount !== el.childElementCount) return false;
  return memo.text === fitContentKey(el);
}
function fitCollectAtomicChildren(el, watch) {
  if (!watch || el.childElementCount === 0) return;
  for (const c of el.children) {
    if (FIT_ATOMIC_TAGS.has(c.tagName)) watch.add(c);
    else if (c.childElementCount > 0) fitCollectAtomicChildren(c, watch);
  }
}
function fitEnsureRO() {
  if (fitRO || typeof ResizeObserver !== "function") return fitRO;
  fitRO = new ResizeObserver((entries) => {
    let changed = false;
    for (const entry of entries) {
      const node = entry.target;
      const deps = fitWatchers.get(node);
      if (!deps || deps.size === 0) continue;
      const cInline = entry.contentBoxSize?.[0]?.inlineSize ?? entry.contentRect?.width ?? 0;
      const bInline = entry.borderBoxSize?.[0]?.inlineSize ?? cInline;
      const prev = fitObservedSize.get(node);
      fitObservedSize.set(node, [cInline, bInline]);
      if (prev == null) {
        if (bInline > 0) {
          for (const dep of [...deps]) {
            if (!dep.isConnected) { fitUntrack(dep); continue; }
            if (fitState.get(dep)?.hadZeroWidth) {
              fitDirty.add(dep);
              changed = true;
            }
          }
        }
        continue;
      }
      if (Math.abs(prev[0] - cInline) > 0.01 || Math.abs(prev[1] - bInline) > 0.01) {
        for (const dep of [...deps]) {
          if (!dep.isConnected) { fitUntrack(dep); continue; }
          fitDirty.add(dep);
          changed = true;
        }
      }
    }
    if (changed) scheduleRefitTexts();
  });
  return fitRO;
}
function fitSyncObserved(el, next, zeroNodes = null) {
  const prev = fitState.get(el)?.observed ?? null;
  if (prev) {
    for (const node of prev) {
      if (next && next.has(node)) continue;
      const deps = fitWatchers.get(node);
      if (!deps) continue;
      deps.delete(el);
      if (deps.size === 0) {
        fitWatchers.delete(node);
        fitObservedSize.delete(node);
        fitRO?.unobserve(node);
      }
    }
  }
  if (!next || next.size === 0) return;
  const ro = fitEnsureRO();
  if (!ro) return;
  for (const node of next) {
    if (prev && prev.has(node)) continue;
    let deps = fitWatchers.get(node);
    if (!deps) {
      deps = new Set();
      fitWatchers.set(node, deps);
      fitObservedSize.set(node, zeroNodes?.has(node) ? [0, 0] : null);
      ro.observe(node);
    }
    deps.add(el);
  }
}
function fitUntrack(el) {
  fitSyncObserved(el, null);
  fitTracked.delete(el);
  fitDirty.delete(el);
  fitState.delete(el);
}
function fitClearZoom(el) {
  if (el.style.zoom) el.style.zoom = "";
  zoomed.delete(el);
  fitShrinkWrapped.delete(el);
  fitPctConstrained.delete(el);
}
function fitMeasureBatch(elements, doc, win, rootKey, track = true) {
  if (!elements.length) return;
  const rootSize = readRootFontSize(win);
  const plannedZoom = new Map();
  const writes = [];
  let probeBox = null, rulerScale = 0;
  const getRulerScale = () => {
    if (rulerScale) return rulerScale;
    probeBox ??= fitMeasurer(doc);
    if (!probeBox) return 0;
    return rulerScale = probeBox.ruler.getBoundingClientRect().width / 1000 || 1;
  };
  for (const el of elements) {
    const cs = win.getComputedStyle(el);
    if (cs.getPropertyValue("--exact-fit").trim() !== "shrink") {
      writes.push({ el, off: true });
      continue;
    }
    if (cs.display === "none" || !el.offsetWidth) {
      const watch = new Set([el]);
      const watchZero = new Set([el]);
      const up = fitLayoutParent(el, win);
      if (up) watch.add(up);
      writes.push({ el, zero: true, watch, watchZero });
      continue;
    }
    const prev = fitState.get(el);
    const leaf = el.childElementCount === 0;
    const text = fitContentKey(el);
    const fontKey = fitFontKey(cs);
    const lang = el.closest?.("[lang]")?.getAttribute("lang") ?? "";
    const cacheKey = leaf ? `${lang}\0${fontKey}\0${text}` : null;
    let natural = null;
    if (prev && !prev.off && !prev.zero && prev.fontGen === fitFontGen && prev.text === text && prev.fontKey === fontKey && prev.lang === lang && prev.natural > 0 && (leaf || !prev.hasAtomic)) {
      natural = prev.natural;
    } else if (cacheKey !== null && fitProbeCache.has(cacheKey)) {
      natural = fitProbeCache.get(cacheKey);
    } else {
      probeBox = fitPrepareProbe(el, cs, doc, win);
      if (!probeBox) continue;
      const scale = getRulerScale();
      natural = probeBox.probe.getBoundingClientRect().width / scale;
      if (cacheKey !== null && natural > 0) {
        if (fitProbeCache.size >= FIT_PROBE_CACHE_MAX) fitProbeCache.clear();
        fitProbeCache.set(cacheKey, natural);
      }
    }
    if (!(natural > 0)) {
      writes.push({ el, empty: true, text, fontKey, lang, natural: 0, rootSize });
      continue;
    }
    const watch = new Set([el]);
    const watchZero = new Set();
    let hasAtomic = false;
    if (!leaf) {
      const before = watch.size;
      fitCollectAtomicChildren(el, watch);
      hasAtomic = watch.size > before;
    }
    const ownZoom = parseFloat(cs.zoom) || 1;
    const inset = fitPadH(cs) + fitBdrH(cs);
    const localContent = fitLocalContentWidth(el, cs);
    const visualContent = cs.boxSizing === "border-box"
      ? Math.max(0, fitLocalBorderWidth(el, cs) * ownZoom - inset)
      : localContent * ownZoom;
    const up = fitLayoutParent(el, win);
    let room;
    if (!up) {
      room = localContent;
    } else {
      const ps = win.getComputedStyle(up);
      let wrapped = fitShrinkWrapped.get(el);
      if (!wrapped) fitShrinkWrapped.set(el, wrapped = new Set());
      const upAvail = fitAvailableContent(up, ownZoom < 1, wrapped, win, plannedZoom, watch, watchZero);
      let parentRoomBorder = fitFreeInParent(up, ps, upAvail, el, cs, ownZoom < 1, win, plannedZoom, watch, watchZero);
      const maxBorder = fitResolveBound(cs.maxWidth, cs, upAvail, true);
      if (maxBorder !== null) parentRoomBorder = Math.min(parentRoomBorder, maxBorder);
      const parentRoomContent = Math.max(0, parentRoomBorder - inset);
      const rawW = fitRawStyle(el, "width");
      const rawFb = fitIsRowFlex(ps) ? fitRawStyle(el, "flex-basis") : null;
      const pctSized = (rawW && rawW.includes("%"))
        || (rawFb && rawFb.includes("%") && fitPx(cs.flexGrow) === 0);
      const gridParent = ps.display === "grid" || ps.display === "inline-grid";
      const js = cs.justifySelf === "auto" ? ps.justifyItems : cs.justifySelf;
      const gridStretched = gridParent && (js === "normal" || js === "stretch" || js === "auto");
      if (localContent + .5 < natural) {
        room = Math.min(localContent, parentRoomContent);
        if (rawW === null && ownZoom === 1 && localContent + .5 < parentRoomContent) {
          fitPctConstrained.add(el);
        }
      } else if (pctSized || gridStretched || (rawW === null && ownZoom < 1 && fitPctConstrained.has(el))) {
        room = Math.min(visualContent, parentRoomContent);
      } else {
        room = parentRoomContent;
      }
    }
    let nextZoom = "";
    if (prev && !prev.off && !prev.zero && prev.fontGen === fitFontGen && prev.natural === natural && prev.room === room && prev.rootSize === rootSize && prev.fontKey === fontKey && prev.lang === lang && prev.text === text) {
      nextZoom = prev.nextZoom;
    } else if (natural > room + .01) {
      const size = fitPx(cs.fontSize);
      const floor = size > 0 && rootSize > 0 ? Math.min(.5, rootSize / size) : .5;
      let scale = Math.max(floor, Math.max(0, room) / natural);
      if (scale > floor && scale < 1) {
        probeBox ??= fitMeasurer(doc);
        if (probeBox) {
          if (probeBox.owner !== el) fitPrepareProbe(el, cs, doc, win);
          const rs = getRulerScale();
          probeBox.probe.style.zoom = String(scale);
          const scaled = probeBox.probe.getBoundingClientRect().width / rs;
          probeBox.probe.style.zoom = "1";
          if (scaled > room + .01) {
            scale = Math.max(floor, scale * Math.max(0, room) / scaled);
          }
        }
      }
      nextZoom = String(scale);
    }
    plannedZoom.set(el, nextZoom ? parseFloat(nextZoom) : 1);
    writes.push({ el, nextZoom, natural, room, rootSize, fontKey, lang, text, hasAtomic, watch, watchZero });
  }
  if (probeBox && !probeBox.shadow) {
    probeBox.probe.textContent = "";
    probeBox.owner = null;
  }
  for (const w of writes) {
    const { el } = w;
    if (w.off) {
      fitClearZoom(el);
      if (track) {
        fitSyncObserved(el, null);
        fitTracked.add(el);
        fitState.set(el, {
          off: true, styleAttr: el.getAttribute("style") ?? "", className: el.className,
          zoom: el.style.zoom, rootKey, ancestors: fitSnapshotAncestors(el, doc), observed: null,
        });
      }
      continue;
    }
    if (w.zero) {
      if (el.style.zoom) el.style.zoom = "";
      if (track) {
        fitSyncObserved(el, w.watch, w.watchZero);
        fitTracked.add(el);
        fitState.set(el, {
          zero: true, hadZeroWidth: true, childCount: el.childElementCount, text: fitContentKey(el),
          styleAttr: el.getAttribute("style") ?? "", className: el.className, zoom: el.style.zoom,
          rootKey, ancestors: fitSnapshotAncestors(el, doc), observed: w.watch,
        });
      }
      continue;
    }
    if (w.empty) {
      fitClearZoom(el);
      if (track) {
        fitSyncObserved(el, null);
        fitTracked.add(el);
        fitState.set(el, {
          childCount: el.childElementCount, text: w.text, styleAttr: el.getAttribute("style") ?? "",
          className: el.className, zoom: el.style.zoom, rootKey, fontGen: fitFontGen,
          ancestors: fitSnapshotAncestors(el, doc), fontKey: w.fontKey, lang: w.lang,
          natural: 0, room: 0, rootSize: w.rootSize, nextZoom: "", hadZeroWidth: false, observed: null,
        });
      }
      continue;
    }
    const cur = el.style.zoom;
    if (w.nextZoom) {
      if (!cur || Math.abs(parseFloat(cur) - parseFloat(w.nextZoom)) * w.natural > .25) {
        el.style.zoom = w.nextZoom;
      }
      zoomed.add(el);
    } else {
      fitClearZoom(el);
    }
    if (track) {
      fitSyncObserved(el, w.watch, w.watchZero);
      fitTracked.add(el);
      fitState.set(el, {
        childCount: el.childElementCount, text: w.text, styleAttr: el.getAttribute("style") ?? "",
        className: el.className, zoom: el.style.zoom, rootKey, fontGen: fitFontGen,
        ancestors: fitSnapshotAncestors(el, doc), fontKey: w.fontKey, lang: w.lang,
        natural: w.natural, room: w.room, rootSize: w.rootSize, nextZoom: w.nextZoom,
        hasAtomic: w.hasAtomic, hadZeroWidth: false, observed: w.watch,
      });
    }
  }
}
export function fitText(el) {
  const doc = el?.ownerDocument || (typeof document !== "undefined" ? document : null);
  const win = doc?.defaultView || globalThis;
  if (!doc || typeof win.getComputedStyle !== "function") return;
  fitDirty.delete(el);
  fitMeasureBatch([el], doc, win, fitRootKey(doc), fitSeen);
}
function runRefitPass(force) {
  if (!fitSeen || typeof document === "undefined") return;
  const doc = document, win = doc.defaultView || globalThis;
  if (typeof win.getComputedStyle !== "function") return;
  const fittedList = doc.querySelectorAll("[data-exact-fit]");
  const fitted = new Set(fittedList);
  for (const el of zoomed) {
    if (!fitted.has(el)) fitClearZoom(el);
  }
  for (const el of fitTracked) {
    if (!fitted.has(el)) fitUntrack(el);
  }
  if (fitted.size === 0) {
    fitDirty.clear();
    return;
  }
  const rootKey = fitRootKey(doc);
  const dirty = [];
  for (const el of fitted) {
    const wasDirty = fitDirty.delete(el);
    if (force || wasDirty || !fitElementUnchanged(el, fitState.get(el), doc, rootKey)) {
      dirty.push(el);
    }
  }
  fitDirty.clear();
  if (dirty.length) {
    fitMeasureBatch(dirty, doc, win, rootKey);
  }
}
function scheduleRefitTexts() {
  if (!fitSeen || typeof document === "undefined" || globalThis.__exactRender) return;
  if (typeof requestAnimationFrame !== "function") {
    runRefitPass(false);
    return;
  }
  if (fitScheduled) return;
  fitScheduled = requestAnimationFrame(() => {
    fitScheduled = 0;
    runRefitPass(false);
  });
}
/** Synchronously finish any pending rAF refit before layout inspection. */
export function flushFits() {
  if (!fitScheduled) return;
  if (typeof cancelAnimationFrame === "function") cancelAnimationFrame(fitScheduled);
  fitScheduled = 0;
  runRefitPass(false);
}
function onFitResize() {
  fitGlobalGen++;
  scheduleRefitTexts();
}
function onFitFonts() {
  fitFontGen++;
  fitGlobalGen++;
  fitProbeCache.clear();
  scheduleRefitTexts();
}
function installFitListeners() {
  if (fitListeners || typeof document === "undefined" || typeof addEventListener !== "function" || globalThis.__exactRender) {
    return;
  }
  fitListeners = true;
  (globalThis.exact ??= {}).flushFits = flushFits;
  addEventListener("resize", onFitResize);
  document.fonts?.ready.then(onFitFonts);
  document.fonts?.addEventListener?.("loadingdone", onFitFonts);
}
/** Whether a style the page writes fits a text: then every pass refits. */
export const noteFit = (css) => {
  if (!fitSeen && css?.includes("--exact-fit")) {
    fitSeen = true;
    fitRefit = () => { fitGlobalGen++; refitTexts(); };
    installFitListeners();
  }
};
/** Every fitted text again: synchronously when called directly, or rAF-coalesced when `defer` is true. */
export function refitTexts(defer = false) {
  if (!fitSeen) {
    return;
  }
  if (defer) {
    scheduleRefitTexts();
    return;
  }
  if (fitScheduled) {
    if (typeof cancelAnimationFrame === "function") cancelAnimationFrame(fitScheduled);
    fitScheduled = 0;
  }
  fitGlobalGen++;
  runRefitPass(true);
}
/** The JS target's: coalesced after tree updates (rt.js `After`), on resize and when fonts load. */
export function installFits(after) {
  if (fitSeen || typeof document === "undefined" || typeof addEventListener !== "function" || globalThis.__exactRender) {
    return;
  }
  fitSeen = true;
  fitRefit = () => { fitGlobalGen++; refitTexts(); };
  after.push(scheduleRefitTexts);
  installFitListeners();
}
// What `read` gives with the app's rule set aside: the host's own reading.
function beneathApp(platform, read) {
  const sheet = platform.document?.[APP_ROOT_SHEET];
  const rule = platform.document?.getElementById?.(APP_ROOT);
  if (!sheet && !rule) {
    return read();
  }
  if (sheet) sheet.disabled = true;
  if (rule) rule.disabled = true;
  try {
    return read();
  } finally {
    if (sheet) sheet.disabled = false;
    if (rule) rule.disabled = false;
  }
}
export { beneathApp };

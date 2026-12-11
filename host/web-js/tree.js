// The element tree: elements built or adopted from a rendered page, their props and styles, and view ids.
import { markdownText } from './markdown.js';
import { oneActivation, suppressedInvocation, releaseAsset as rel, assetUrl } from './elements.js';
import { listRow, listOwner, fieldText, renderMarkup, adoptVirtualRowPosition, authorRole, projectedRole, linkHref, htmlAnchor, writeLinkHref } from './navigation.js';
import { Refusal } from './shape.js';
import { declare } from './declarations.js';
import { backdropValue as backdropCss } from './backdrop.js';
import { onEnd, onMount, effect, untracked, say, inflight, After, Paint, Probes, Media, Links, Scrolls, Selects } from './rt.js';
import { Adopt, adopting, PrepareTasks, TASK_REGIONS } from './mount.js';
import { autofocusProp } from './focus.js';
const SVG = 'http://www.w3.org/2000/svg', HTML = 'http://www.w3.org/1999/xhtml';
const LINK_HREFS = true, DOCUMENTS = true, LISTS = true, STATIC_STYLE = true, SCROLL_DOCUMENT = true, MENU_ROLES = true, DYNAMIC_ROLE = true;
const propURL = LINK_HREFS ? (key, value) => key === 'href' ? linkHref(value) : rel(key, value) : rel;
const className = cls => (cls === 0 || !cls ? '' : typeof cls === 'number' ? 'c' + cls : cls);
/** An element under `p`: its static class, attributes and text. */
// Apply static `style` entries via CSSOM (`setProperty`) instead of `setAttribute('style', ...)`,
// keeping strict CSP `style-src-attr 'none'` intact while unowned presence readers still check inline style.
function applyStaticStyle(e, v, adopting = false) {
  const s = (Scratch ??= document.createElement('i').style);
  s.cssText = v;
  for (let i = 0; i < s.length; i++) {
    const p = s[i], val = s.getPropertyValue(p);
    if (!adopting || same(ownStyle(e, p)) !== same(val)) e.style.setProperty(p, val);
  }
  s.cssText = '';
}
export function h(p, tag, cls, attrs, text, ns) {
  if (DOCUMENTS && Adopt) {
    const e = adopt(p, tag, cls, attrs, ns);
    if (Unmarked) Unmarked.push([e, cls, attrs]);
    if (text !== 0 && tag !== 'textarea') {
      const n = e.firstChild;
      if (n?.nodeType !== 3) text && e.prepend(text);
      else if (n.data !== text) n.data = text;
    }
    // Literal `draggable` and drop-policy/springload attributes hook into their runtime owners on adoption too.
    if (attrs?.draggable !== undefined) PropHooks.draggable?.(e, attrs.draggable);
    for (const k of ['data-dropaccept', 'data-dropreject', 'data-springload'])
      if (attrs?.[k] !== undefined) PropHooks[k]?.(e, attrs[k]);
    if (tag === 'video' || tag === 'audio') Media.media(e, attrs);
    if (tag === 'iframe') Hooks.frame(e, attrs?.['data-app-src']);
    if (tag === 'button') oneActivation(e);
    return e;
  }
  const e = ns ? document.createElementNS(ns, tag) : document.createElement(tag),
    owner = LISTS ? listOwner(p) : null;
  e.$exactTree = true;
  e.authoredInert = attrs?.inert !== undefined;
  if (attrs?.['aria-labelledby'] !== undefined) e.exactAuthoredLabelledBy = attrs['aria-labelledby'];
  // `bits`, below: the paint facts the compiler wrote, kept as paint.js `facts` reads them rather than read back from
  // the attribute names; a bound fact's `Pf` clears them (LLP 1071.001 A6)
  const cn = className(cls);
  if (cn) e.setAttribute('class', cn);
  let bits = 0, hasF = false;
  if (attrs) {
    for (const k in attrs)
      if (NOT_DOM.test(k)) e['$' + k] = attrs[k];
      else if (k === 'autofocus') autofocusProp(e, attrs[k] !== 'false');
      else if (LINK_HREFS && k === 'href' && htmlAnchor(e)) writeLinkHref(e, attrs[k], linkHref(attrs[k]));
      else if ((k === 'draggable' || k === 'data-dropaccept' || k === 'data-dropreject' || k === 'data-springload') && PropHooks[k]) PropHooks[k](e, attrs[k]);
      else if (STATIC_STYLE && k === 'style') applyStaticStyle(e, attrs[k]);
      else {
        e.setAttribute(k, assetUrl(tag, k, propURL(k, attrs[k]), e));
        if (k === 'data-exact-f' || k.startsWith('data-exact-f-')) {
          bits |= Number(attrs[k]);
          if (k === 'data-exact-f') hasF = true;
        }
      }
    if (tag === 'a') Links?.made(e, attrs);
    if (SCROLL_DOCUMENT && 'data-scrolldocument' in attrs) Hooks.documentScroll.track(e);
    if (tag === 'img') Hooks.image?.(e);
  }
  if (Paint) {
    e.$paintFacts = bits;
    e.$paintHasF = hasF;
    if (!attrs || (!('style' in attrs) && !('data-exact-policy' in attrs))) e.$paintClean = true;
  }
  if (text !== 0) e.textContent = text;
  if (tag === 'iframe') Hooks.frame(e, attrs?.['data-app-src']);
  if (tag === 'button') oneActivation(e);
  p.append(LISTS && owner ? Hooks.listItem(e, owner) : e);
  // an `audio` is the same media host (LLP 1042 §8)
  if (tag === 'video' || tag === 'audio') Media.media(e, attrs);
  Paint?.list(p);
  return e;
}
/** A block text takes its HTML tag from its initial role and level. Later changes update the ARIA attributes on that element. */
export function headingText(p, cls, attrs, text, role, level) {
  const heading = (role ? untracked(role) : attrs.role) === 'heading';
  const value = level ? untracked(level) : Number(attrs['aria-level']);
  const n = Number.isInteger(value) && value >= 1 ? value : 2;
  return h(p, heading && n <= 6 ? 'h' + n : 'div', cls, attrs, text);
}
/** An SVG element (the compiler knows the node's type; element.rs's tag). */
export const hs = (p, tag, cls, attrs, text) => h(p, tag, cls, attrs, text, SVG);
const StaticTemplates = /*#__PURE__*/ new Map(),
  StaticHtml = /*#__PURE__*/ new Map();
/** HTML-only static subtree: skips all descendants in O(1) during adoption, optionally detaches
 * and caches the root element on unmount inside toggling arms (`cacheable`), and materializes
 * once via a cached `<template>` on fresh client render. */
export function st(p, id, html, cacheable) {
  if (DOCUMENTS && Adopt) {
    let e = at(p);
    while (e && (e.nodeType !== 1 || (Served && e.$served))) {
      if (isBoundary(e)) throw new Mismatch(`adoption: expected static subtree, found <!--${e.data}-->`);
      e = e.nextSibling;
    }
    const shell = e;
    if (LISTS && e?.hasAttribute('data-exact-list-item')) e = listRow(e);
    const wantTag = /^<([a-z][a-z0-9-]*)/i.exec(html)?.[1]?.toLowerCase();
    if (!e || (wantTag && e.localName.toLowerCase() !== wantTag))
      throw new Mismatch(`adoption: expected <${wantTag ?? 'element'}>, found ${e ? '<' + e.localName + '>' : 'nothing'}`);
    p.$n = shell.nextSibling;
    e.$exactTree = true;
    Paint?.wait(e);
    if (cacheable) {
      onEnd(() => {
        if (e.parentNode && !StaticTemplates.has(id)) {
          e.remove();
          StaticTemplates.set(id, e);
        }
      });
    }
    return e;
  }
  let e;
  if (cacheable && StaticTemplates.has(id)) {
    const cached = StaticTemplates.get(id);
    if (cached.parentNode) {
      e = cached.cloneNode(true);
    } else {
      StaticTemplates.delete(id);
      e = cached;
    }
  } else {
    let tpl = StaticHtml.get(id);
    if (!tpl) {
      tpl = document.createElement('template');
      tpl.innerHTML = html;
      StaticHtml.set(id, tpl);
    }
    e = tpl.content.firstElementChild.cloneNode(true);
  }
  e.$exactTree = true;
  e.$paintWaiting = false;
  if (cacheable) {
    onEnd(() => {
      if (e.parentNode && !StaticTemplates.has(id)) {
        e.remove();
        StaticTemplates.set(id, e);
      }
    });
  }
  const owner = LISTS ? listOwner(p) : null;
  p.append(LISTS && owner ? Hooks.listItem(e, owner) : e);
  Paint?.list(p);
  return e;
}
/** A canvas: the host's surface element under its children (`glue.js`). Adopted, its inline alignment goes, as a
 * spinner's: its class follows the live parent. */
export function cv(e) {
  if (DOCUMENTS && Adopt) {
    e.style.removeProperty('justify-self'); pruneStyle(e);
    const s = at(e);
    if (s?.dataset?.surface !== undefined) {
      e.$n = s.nextSibling;
      return;
    }
  }
  const s = document.createElement('canvas');
  s.dataset.surface = '';
  if (DOCUMENTS && Adopt) e.insertBefore(s, at(e));
  else e.append(s);
}
// Adopt with a cursor per parent: match tags, restore classes and region anchors, and drop renderer view ids.
// A mismatch abandons adoption and builds afresh (LLP 1048.000 D6).
export class Mismatch extends Refusal {}
// Static node-kind markers (host/web/src/element_semantic.rs): disagreement on an unmarked legacy arm proves the
// served element came from another view kind even when tags match (such as a `scroll` adopted as `text`).
const KIND_MARKERS = ['data-scroll', 'data-exact-text', 'data-exact-list', 'data-exact-progress', 'data-hatch'];
// Built-in `data-*` attributes cleared on an unmarked legacy arm when undeclared; custom `dataset` words stay because
// `ds` runs in an effect after construction.
const CLEAR_DATA = /^data-(?:scroll|scrolldocument|testid|navigationscroll|dropaccept|dropreject|springload|autofocus|view|button-style|native|datatransfer.*)$/;
let Unmarked = null;
/** Run an unmarked legacy `when`/`match` arm's adoption, verifying each adopted element's kind and child count and
 * clearing stale attributes the live arm cannot write while preserving runtime-owned attributes and zero writes on
 * matching pages. */
export function adoptUnmarked(f) {
  const prev = Unmarked, list = (Unmarked = []);
  let res;
  try {
    res = f();
  } finally {
    Unmarked = prev;
  }
  for (const [e, cls, attrs] of list) scrubUnmarked(e, cls, attrs);
  return res;
}
function scrubUnmarked(e, cls, attrs) {
  const bound = e.$adoptProps, keepKids = e.$adoptKids;
  delete e.$adoptProps;
  delete e.$adoptKids;
  for (const k of KIND_MARKERS) {
    if (e.hasAttribute(k) !== (attrs?.[k] !== undefined))
      throw new Mismatch(`adoption: served element ${k} does not match`);
  }
  if (
    !keepKids &&
    !e.$list &&
    !e.exactNative &&
    attrs?.markup === undefined &&
    attrs?.['data-hatch'] === undefined &&
    !e.hasAttribute('data-exact-unbuilt')
  ) {
    for (let n = e.$n === undefined ? e.firstChild : e.$n; n; n = n.nextSibling) {
      if (n.nodeType === 1 && !passed(n) && n.dataset?.surface === undefined)
        throw new Mismatch('adoption: served element holds unexpected children');
    }
  }
  const tag = e.localName, html = e.namespaceURI !== SVG;
  const staticNames = attrs && html ? new Set(Object.keys(attrs).map(k => k.toLowerCase())) : null;
  for (const attr of [...e.attributes]) {
    const name = attr.name;
    if (
      name === 'style' ||
      (staticNames ? staticNames.has(name) : attrs && Object.hasOwn(attrs, name)) ||
      bound?.has(name) ||
      (name === 'class' && (!!className(cls) || e.$lowered || /\bxd\d+\b/.test(attr.value))) ||
      name.startsWith('data-exact-') ||
      name.startsWith('data-symbol-') ||
      name.startsWith('data-x-') ||
      name === 'data-listitemkey' ||
      name === 'elementtiming' ||
      (name.startsWith('data-') && !CLEAR_DATA.test(name)) ||
      (name === 'role' && (
        (MENU_ROLES && projectedRole(e)) ||
        (LISTS && e.hasAttribute('data-exact-list-item')) ||
        e.hasAttribute('data-exact-dialog') ||
        (tag === 'a' && !e.hasAttribute('href') && attr.value === 'link')
      )) ||
      (LISTS && (name === 'aria-posinset' || name === 'aria-setsize') && e.$listRoleOwner) ||
      (name === 'aria-labelledby' && e.getAttribute('data-exact-dialog') === 'named') ||
      (name === 'aria-disabled' && e.exactMarkup) ||
      (name === 'id' && e.hasAttribute('data-exact-id')) ||
      ((name === 'rel' || name === 'target') && tag === 'a' && (Links || attrs?.href !== undefined || bound?.has('href'))) ||
      (name === 'datetime' && tag === 'time') ||
      (name === 'crossorigin' && tag === 'img' && e.$cors) ||
      (name === 'data-autofocus' && (attrs?.autofocus !== undefined || bound?.has('autofocus'))) ||
      (name === 'loading' && tag === 'img' && (attrs?.decoding !== undefined || bound?.has('decoding')))
    )
      continue;
    e.removeAttribute(name);
  }
}
// The next node to adopt under `p`; insertions go before it and never move it.
export const at = p => (p.$n === undefined ? (p.$n = p.firstChild) : p.$n);
// A page served with `portal` elements (LLP 1013.002 D7): each stands where it is shown, its declaration claims it by
// its key (portal.js `claim`), and every cursor passes over it. `Claimed`: the one the next `h` adopts.
let Served = false,
  Claimed = null;
export const servedMovers = on => (Served = on);
export const adoptNext = e => (Claimed = e);
/** Whether a cursor that looks for a comment passes over `n`: a text's own value, or a served `portal` element. */
export const passed = n => n.nodeType === 3 || (Served && n.$served);
// Exact served boundary comments (LLP 1048.000 D6): region arms, keyed lists,
// bracketed rows, and portal placeholders. Element adoption and unmarked
// anchor lookups refuse to cross or claim them.
export const isBoundary = n =>
  n.nodeType === 8 && /^(?:a[01]|\/a|e(?:! | |$)|\/e|r|\/r|portal(?: |$))/.test(n.data);
function adopt(p, tag, cls, attrs, ns) {
  let e = Claimed;
  if (e) {
    Claimed = null;
    if (e.localName !== tag || e.namespaceURI !== (ns ?? HTML))
      throw new Mismatch(`adoption: a \`portal\` declares <${tag}>, its served element is <${e.localName}> in ${e.namespaceURI}`);
  } else {
    e = at(p);
    while (e && (e.nodeType !== 1 || (Served && e.$served))) {
      if (isBoundary(e)) throw new Mismatch(`adoption: expected <${tag}>, found <!--${e.data}-->`);
      e = e.nextSibling;
    }
    const shell = e;
    if (LISTS && e?.hasAttribute('data-exact-list-item')) e = listRow(e);
    if (!e || e.localName.toLowerCase() !== tag.toLowerCase())
      throw new Mismatch(`adoption: expected <${tag}>, found ${e ? '<' + e.localName + '>' : 'nothing'}`);
    p.$n = shell.nextSibling;
  }
  if (LISTS) adoptVirtualRowPosition(e);
  e.$exactTree = true;
  e.authoredInert = attrs?.inert !== undefined;
  if (attrs?.['aria-labelledby'] !== undefined) e.exactAuthoredLabelledBy = attrs['aria-labelledby'];
  // The served paint summary (`data-exact-paint`) stays: only a waiting row's is read (paint.js `paintWait`), and
  // taking it off every element restyled each one.
  e.$paintWaiting = false;
  e.$paintFacts = null;
  e.$paintHasF = false;
  e.$paintClean = false;
  // Inline rows stay, except spinner alignment: its class follows the live parent.
  if (attrs?.['data-exact-progress'] !== undefined) { e.style.removeProperty('justify-self'); pruneStyle(e); }
  // A renderer's view id goes. A link's `data-view` is among its `attrs`, which give it its value below.
  if (attrs?.['data-view'] === undefined) e.removeAttribute('data-view');
  // With the paint piece, this commit's flush decides the served `isolation` (paint.js `paintFlush`).
  if (
    !Paint &&
    attrs?.['data-exact-own-isolation'] === undefined &&
    !e.hasAttribute('data-exact-own-isolation') &&
    !e.hasAttribute('data-exact-policy') &&
    ownStyle(e, 'isolation')
  ) {
    if (e.style.isolation) { e.style.removeProperty('isolation'); pruneStyle(e); }
    else releaseDynClass(e, 'isolation');
  }
  const cn = className(cls);
  if (cn) {
    const cur = e.getAttribute('class') ?? '';
    const base = cur.replace(/(?:^|\s+)xd\d+(?=\s|$)/g, '').trim();
    if (base !== cn) {
      const xd = cur.match(/\bxd\d+\b/g);
      e.setAttribute('class', xd ? cn + ' ' + xd.join(' ') : cn);
    }
  }
  if (attrs) {
    // The served page marks a role the menu projection wrote; this branch's own replaces it.
    if (MENU_ROLES && 'role' in attrs) authorRole(e);
    // A served link's `rel` and `target` are links.js's to write, once its bound props have their first values: after
    // this construction, which is synchronous.
    const link = Links && tag === 'a';
    // A served symbol's `src` is the placeholder its renderer sized by its font. The plan's is one size for every
    // symbol, and the picture pass writes the computed font's where the served one differs (symbols.js `refresh`).
    const symbol = tag === 'img' && attrs['data-symbol-source'] !== undefined;
    for (const k in attrs) {
      const v = assetUrl(tag, k, propURL(k, attrs[k]), e);
      if (NOT_DOM.test(k)) e['$' + k] = v;
      else if (k === 'autofocus') autofocusProp(e, v !== 'false');
      else if (LINK_HREFS && k === 'href' && htmlAnchor(e)) writeLinkHref(e, attrs[k], v);
      else if (STATIC_STYLE && k === 'style') applyStaticStyle(e, v, true);
      else if (e.getAttribute(k) !== String(v) && !(link && (k === 'rel' || k === 'target')) && !(symbol && k === 'src') && !(k === 'data-exact-said' && Hooks.said?.(e, v))) e.setAttribute(k, v);
    }
    if (link) Links.made(e, attrs, queueMicrotask);
    if (SCROLL_DOCUMENT && 'data-scrolldocument' in attrs) Hooks.documentScroll.track(e);
    if (tag === 'img') Hooks.image?.(e);
  }
  Paint?.list(e);
  return e;
}
// A region's anchor or a head's place while adopting: the served comment at the cursor, or one made there for a legacy
// page served without. Marked regions (`a0`/`a1`/`/a`, `e`/`/e`, `r`/`/r`) are matched strictly and never crossed.
export function mark(p, expect) {
  let n = at(p);
  // A served text's own value comes before the regions it holds.
  while (n && passed(n)) n = n.nextSibling;
  const comment = n?.nodeType === 8;
  if (expect === '/a' || expect === '/e' || expect === 'r' || expect === '/r') {
    if (!comment || n.data !== expect) {
      const found = comment ? `<!--${n.data}-->` : n ? `<${n.localName}>` : 'nothing';
      throw new Mismatch(`adoption: expected <!--${expect}-->, found ${found}`);
    }
    p.$n = n.nextSibling;
    return n;
  }
  if (comment) {
    const d = n.data;
    if (d !== '') {
      const ok =
        expect === 'a' ? d === 'a0' || d === 'a1'
        : expect === 'e' ? d === 'e' || d.startsWith('e ') || d.startsWith('e! ')
        : false;
      if (!ok) {
        if (isBoundary(n)) throw new Mismatch(`adoption: unexpected boundary <!--${d}-->`);
        p.$n = n;
        return p.insertBefore(document.createComment(''), n);
      }
    }
    p.$n = n.nextSibling;
    return n;
  }
  p.$n = n;
  return p.insertBefore(document.createComment(''), n);
}
// Present means true: a bound `autofocus` false is no attribute (rows.rs writes the static one so).
const BOOL =
    /^(disabled|readonly|inert|checked|multiple|autoplay|controls|loop|muted|playsinline|disablepictureinpicture|disableremoteplayback|autofocus)$/,
  // An iframe's partition and Apple words, kept on the element, never DOM attributes (a browser has neither,
  // LLP 1020.002 Q4).
  NOT_DOM =
    /^(partition|appleAllowsBackForwardNavigationGestures|appleAllowsMagnification|appleInactiveSchedulingPolicy)$/i;
/** A loaded piece's own handling of a prop (symbols.js's `src`): true when handled. */
export const PropHooks = {};
// Which field composes, for a piece loaded later (LLP 1114.007). A `compositionstart` handler that takes the focus
// hands the composition, and its end, to the field that took it (Chromium), which hears its composing edits and no
// start: the field it left composes no more.
if (typeof addEventListener === 'function') {
  for (const [type, on] of [
    ['compositionstart', true],
    ['compositionend', false],
  ])
    addEventListener(
      type,
      ev => {
        ev.target.exactComposing = on;
      },
      true,
    );
  addEventListener(
    'input',
    ev => {
      if (ev.isComposing) ev.target.exactComposing = true;
    },
    true,
  );
  addEventListener(
    'blur',
    ev => {
      if (ev.target.exactComposing) ev.target.exactComposing = false;
    },
    true,
  );
}
const Composing = new WeakSet(),
  Held = new WeakMap(),
  HeldTask = new WeakMap();
// `e`'s composition ended: once its last `input` is heard, the value the app wrote meanwhile is written.
function heldEnded(e) {
  clearTimeout(HeldTask.get(e));
  HeldTask.set(
    e,
    setTimeout(() => {
      Composing.delete(e);
      if (Held.has(e)) writeValue(e, ...Held.get(e));
      e.exactDecorations?.sync();
    }, 0),
  );
}
/** The app ended `e`'s composition, which the browser may compose on (navigation/controls.js `compositionSession`):
 * the field holds the app's values no more. */
export const releaseHeld = e => Composing.has(e) && heldEnded(e);
function writeValue(e, v, replace) {
  // An option's getter may equal its label without carrying an explicit value.
  if (e.localName === 'option') {
    if (e.getAttribute('value') !== v) e.value = v;
    return;
  }
  // the app's `value` never ends a composition (LLP 1115.000 §5, ruling 6; the wasm host's `writeValue`, glue.js):
  // another value written while a field's text composes is held, the last one, and written when the composition has
  // ended and its last `input` was heard.
  // A `compositionstart` handler that takes the focus hands the composition to the field that took it (Chromium), and
  // no `compositionend` reaches this one: a field composes only while it holds the focus. One that takes the field's
  // editing ends the hold (`releaseHeld`); this start listener captures, so it runs before that handler's.
  if (!HeldTask.has(e) && (e.localName === 'input' || e.localName === 'textarea')) {
    HeldTask.set(e, 0);
    e.addEventListener(
      'compositionstart',
      () => {
        clearTimeout(HeldTask.get(e));
        if (e.ownerDocument.activeElement === (e._exactEditor ?? e)) Composing.add(e);
      },
      true,
    );
    e.addEventListener('compositionend', () => heldEnded(e));
    e.addEventListener('blur', () => Composing.has(e) && heldEnded(e));
  }
  if (e.value !== v && Composing.has(e)) {
    Held.set(e, [v, replace]);
    e.$echo?.(() => {
      if (Held.get(e)?.[0] === e.value) { Held.delete(e); e.$echo(); }
    });
    return;
  }
  if (Held.delete(e)) e.$echo?.();
  if (e.value !== v) {
    if (replace) replace(e, v);
    else e.value = v;
    return true;
  }
}
// A field can share a record with another editor. A change to another member
// only reaches the widget when its own bound text changes.
export function fieldValue(e, f) {
  if (DOCUMENTS && Unmarked) (e.$adoptProps ??= new Set()).add('value');
  let accepted;
  const show = () => {
    if (writeValue(e, accepted, e.$field?.replace)) e.exactDecorations?.sync();
  };
  const binding = effect(() => {
    // the bound value, which an input shows without its line breaks: the agent's `state` masks a password's (agent.js `masked`)
    const value = fieldText(e, (e.$value = String(f() ?? '')));
    if (accepted === value) return;
    accepted = value;
    show();
  });
  return { binding, show };
}
// a URL that navigates (navigation.js `navigableURL`); an iframe's is iframes.js's
const navigable = v => {
  try {
    return ['http:', 'https:', 'mailto:', 'tel:'].includes(new URL(v, document.baseURI).protocol);
  } catch {
    return false;
  }
};
/** A bound paint fact (src/paint.rs `binding_with_props`): its bits, kept on the element under `k`, where paint.js
 * `said` reads them with the template's. An attribute would be a write on every element that adopts a page. */
export function Pf(e, k, f) {
  effect(() => {
    const bits = f(),
      said = (e.$pf ??= {});
    if ((said[k] ?? 0) === bits) return;
    said[k] = bits;
    Paint?.facts(e);
  });
}
/** Active `@media` paint facts (src/paint.rs `media_facts`): each entry is
 * `[query, bits]` or `[query, bits, zi]` for a disjoint width interval where
 * static paint facts differ from the base template. */
export function Pm(e, rules, baseZi) {
  if (!Paint || typeof matchMedia !== 'function') return;
  const hasZi = baseZi !== undefined;
  if (hasZi) e.$paintZi = baseZi;
  const queries = rules.map(r => [matchMedia(r[0]), r[1], r[2]]);
  const sync = () => {
    let bits, zi = baseZi;
    for (const [m, b, z] of queries) if (m.matches) { bits = b; zi = z; break; }
    if (e.$paintBase === bits && (!hasZi || e.$paintZi === zi)) return false;
    e.$paintBase = bits;
    if (hasZi) e.$paintZi = zi;
    Paint.facts(e);
    return true;
  };
  sync();
  const onChange = () => { if (sync()) Paint.flush(); };
  for (const [m] of queries) m.addEventListener?.('change', onChange);
  onEnd(() => { for (const [m] of queries) m.removeEventListener?.('change', onChange); });
}
/** Clear stale DOM attributes for literal `""` props stripped by `omits_empty`
 * or omitted ARIA positions and counts when adoption reuses a served element from
 * another branch, keeping positions owned by virtualized lists. */
export function Po(e, names) {
  if (DOCUMENTS && Adopt) for (const name of names) if (e.hasAttribute(name) && !(LISTS && e.$listRoleOwner && (name === 'aria-posinset' || name === 'aria-setsize'))) e.removeAttribute(name);
}
// The role an element has natively, read from its live attributes (host/web/src/roles.rs `implicit_role`).
const nativeRole = e => {
  const tag = e.localName, t = tag === 'input' && e.getAttribute('type')?.toLowerCase();
  return tag === 'button' ? tag : t === 'checkbox' || t === 'radio' ? t : LINK_HREFS && htmlAnchor(e) ? (e.hasAttribute('href') ? 'link' : null) : tag === 'progress' ? 'progressbar' : tag === 'select' && !e.hasAttribute('multiple') ? 'combobox' : null;
};
// A bound `role`, kept as `$role`. One that restates the native role is none, as the Rust renderer's `props_of` has
// it, and none leaves a role the menu projection gave. `P` writes it again when `href` or `multiple` changes the
// native role.
function writeRole(e, authored, keep) {
  const v = authored != null && authored !== keep && authored === nativeRole(e) ? null : authored;
  if (v == null) {
    if (e.hasAttribute('role') && !(MENU_ROLES ? projectedRole(e) : e.hasAttribute('data-exact-dialog') || e.$gripRole)) e.removeAttribute('role');
  } else {
    if (e.getAttribute('role') !== v) e.setAttribute('role', v);
    if (MENU_ROLES) authorRole(e); else delete e.$gripRole;
  }
  if (LISTS) Hooks.listRoles?.(e);
}
/** A dynamic prop, by the DOM name the live host uses (`applyProps`).
 * `fallback` is a fallback string for `tabindex`/`decoding`, or `1` (`element_semantic.rs`
 * `omits_empty`) so `""` removes the DOM attribute. */
export function P(e, name, f, fallback) {
  if (DOCUMENTS && Unmarked) (e.$adoptProps ??= new Set()).add(e.namespaceURI === SVG ? name : name.toLowerCase());
  if (TASK_REGIONS && PrepareTasks && ['navigationKey', 'navigationBack', 'aria-selected', 'aria-controls', 'id'].includes(name))
    (e.$taskProps ??= {})[name] = f;
  if (SCROLL_DOCUMENT && name === 'data-scrolldocument') Hooks.documentScroll.track(e);
  const tag = e.localName, fx = effect(() => {
    let v = f();
    if (fallback === 1 && v === '') v = null;
    const authored = v == null ? null : String(v);
    const raw = propURL(name, authored);
    v = assetUrl(tag, name, raw, e);
    if (name === 'tabindex') {
      e.exactAuthoredTabIndex = v;
      if (v == null && fallback != null) v = fallback;
    }
    let prevLabel;
    if (name === 'aria-labelledby') {
      prevLabel = e.exactAuthoredLabelledBy;
      e.exactAuthoredLabelledBy = v;
    }
    if (name === 'decoding' && tag === 'img') {
      v = v === 'sync' || v === 'auto' ? v : 'async';
      if (fallback === 'lazy') {
        if (v === 'sync') e.removeAttribute('loading');
        else if (e.getAttribute('loading') !== 'lazy') e.setAttribute('loading', 'lazy');
      }
    }
    // A URL that navigates is written only if the web host's policy takes it (navigation.js `navigableURL`): a refused
    // link loses its `href`. An iframe's `src` and `sandbox` are iframes.js's `PropHooks`.
    if (name === 'href' && v != null && (!navigable(v) || v === '')) v = null;
    // no material, cleared as the runner clears it (bridge.rs `prop_value`)
    if (name === 'backgroundMaterial' && v === 'none') v = null;
    if (name === 'src' && tag === 'img' && e.$authoredSrc !== raw) {
      e.$authoredSrc = raw;
      e.$srcGen = (e.$srcGen ?? 0) + 1;
    }
    if (PropHooks[name]?.(e, v)) return;
    // links.js writes a link's `href`, and its `rel` and `target` with what the three need. `fallback` is the `role`
    // its author wrote, which links.js writes while the link has no `href`.
    if (LINK_HREFS && name === 'href' && htmlAnchor(e)) {
      if (Links) Links.prop(e, name, v, fallback, v == null ? null : authored);
      else writeLinkHref(e, v == null ? null : authored, v);
      if (DYNAMIC_ROLE && '$role' in e) writeRole(e, e.$role, e.$keepRole);
      Hooks.virtualRowChanged?.(e, name);
      return;
    }
    if (Links && htmlAnchor(e) && /^(rel|target)$/.test(name)) return Links.prop(e, name, v, fallback);
    if (NOT_DOM.test(name)) return void (e['$' + name] = v);
    // media.js: `paused`, `volume`, `currentTime` … are the glue's; an `app:/` source its own
    if (e.$media && Media.mediaProp(e, name, v)) return;
    // `$unset`: no text, as the runner's cleared row, not an empty one (difftest's drive.mjs)
    if (name === 'text') {
      e.$unset = v == null;
      // Its value is its first text node; the runs and the anchors of the regions it holds follow it and stay.
      const t = v ?? '', n = e.firstChild;
      if (n?.nodeType !== 3) t && e.prepend(t);
      else if (n.data !== t) n.data = t;
    } else if (name === 'value') {
      if (tag === 'select') {
        onMount(() => Selects.add(e), (e.$selectMountKey ??= {}));
        e.$value = v ?? '';
        e.$set = true;
      }
      // an input's bound value, which the browser shows without its line breaks: the agent's `state` masks a password's (agent.js `masked`)
      // a cleared option's value is its label again
      if (v == null && tag === 'option') e.removeAttribute('value');
      else writeValue(e, v ?? '');
      e.exactDecorations?.sync();
    } else if (name === 'scrollTop' || name === 'scrollLeft') {
      // Kept as `$scrollTop`, `$scrollLeft`: where the scroller opens when its page arrives (fragment.js, LLP 1153 D5.1).
      const at = v == null ? undefined : Number(v);
      e['$' + name] = at;
      if (at != null)
        onMount(() => {
          if (e['$' + name] === at) (Scrolls.get(e) ?? Scrolls.set(e, {}).get(e))[name] = at;
        }, (e['$scrollMountKey' + name] ??= {}));
    } else if (BOOL.test(name)) {
      const on = v === 'true';
      if (name === 'inert') e.authoredInert = on;
      if (name === 'autofocus') autofocusProp(e, on);
      else e.toggleAttribute(name, on);
      // HTML focus fixup, now, for a control only (glue.js)
      if (name === 'disabled' && on && document.activeElement === e && e.matches(':disabled')) e.blur();
      if (name === 'checked') e.checked = e.$checked = on;
      if (name === 'muted') e.muted = on;
      if (DYNAMIC_ROLE && name === 'multiple' && tag === 'select' && ('$role' in e || fallback)) writeRole(e, '$role' in e ? e.$role : fallback);
    } else if (DYNAMIC_ROLE && name === 'role') {
      writeRole(e, (e.$role = v), (e.$keepRole = fallback));
    } else {
      let wrote = false;
      if (v == null) {
        if ((e.hasAttribute(name) || suppressedInvocation(e, name)) && !(name === 'aria-labelledby' && prevLabel == null && e.getAttribute('data-exact-dialog') === 'named')) {
          e.removeAttribute(name); wrote = true;
        }
      } else if (e.getAttribute(name) !== v) {
        e.setAttribute(name, v); wrote = true;
      }
      if (wrote && name.startsWith('data-exact-')) Paint?.facts(e);
      if (DYNAMIC_ROLE && (v == null || wrote) && name === 'type' && tag === 'input' && '$role' in e) writeRole(e, e.$role);
    }
    if (LISTS && name === 'popover' && e.parentElement?.hasAttribute('data-exact-list-item')) Hooks.listItem(e);
    Hooks.virtualRowChanged?.(e, name);
  });
  if (name === 'data-shared-element') fx.$sharedProp = [e, f];
  else if (name === 'scrollTop' || name === 'scrollLeft') fx.$scroll = e;
  else if (name === 'navigationKey' || name === 'aria-selected' || name === 'aria-controls' || name === 'id' || name === 'navigationSplit')
    fx.$tabAttr = [e, name, f];
}
// The `value` of a select, a range or a date, time or colour input whose `input` or `change` action writes state: the
// action that assigns what the value reads shows the committed value, an equal one too (events.js `filterInput`, which
// follows `binding` to what the value reads).
export function controlValue(e, f) {
  let bound;
  e.$field = {
    binding: effect(() => {
      bound = String(f() ?? '');
    }),
    show() {
      if (e.value !== bound) e.value = bound;
    },
  };
  P(e, 'value', f);
}
/** A reader uses built pieces; new text loads the parser on demand. */
export function md(e, f, prepared, plain = false) {
  if (DOCUMENTS && Unmarked) e.$adoptKids = true;
  markdownText(e, f, prepared, { effect, inflight, adopting, renderMarkup }, plain);
}
/** Views by id, one id space for the agent and the GPU module (the web
 * host's `exact.views`): an element gets an id when either first asks. */
export const Views = new Map();
export const Ids = new WeakMap();
let NextView = 1;
/** Allocate a unique positive view id without registering a DOM node in `Views`
 * (for virtualized-list fixed-content measurement slots, matching `runner/`). */
export const reserveViewId = () => NextView++;
const forgetView = e => {
  const i = Ids.get(e);
  if (!e.isConnected && Views.get(i) === e) Views.delete(i);
};
let ViewObserver = null;
export function viewId(e) {
  let i = Ids.get(e);
  if (!i) {
    i = reserveViewId();
    Ids.set(e, i);
  }
  if (!Views.has(i)) onEnd(() => queueMicrotask(() => forgetView(e)));
  Views.set(i, e);
  watchViews();
  return i;
}
// The launch and agent ledger uses the same view ids as the tree.
export const busy = () =>
  [...document.querySelectorAll('[aria-busy="true"]')].map(el => el.getAttribute('data-testid') ?? String(viewId(el)));
function watchViews() {
  if (ViewObserver || typeof MutationObserver !== 'function') return;
  ViewObserver = new MutationObserver(records => {
    for (const r of records)
      for (const e of r.removedNodes) {
        forgetView(e);
        for (const child of e.querySelectorAll?.('*') ?? []) forgetView(child);
      }
  });
  ViewObserver.observe(document.documentElement, { childList: true, subtree: true });
}
export const mapped = (v, map, clear) =>
  typeof v === 'string' && !v.trim() ? (clear === undefined ? map(null) : clear) : map(v);
function splitCssValues(text) {
  const parts = [];
  let depth = 0, start = -1;
  for (let i = 0; i <= text.length; i++) {
    const c = text[i];
    if (c === '(') { if (start < 0) start = i; depth++; }
    else if (c === ')') {
      if (--depth < 0) return null;
      if (depth === 0 && start >= 0) { parts.push(text.slice(start, i + 1)); start = -1; }
    } else if ((c === undefined || /\s/.test(c)) && depth === 0) {
      if (start >= 0) { parts.push(text.slice(start, i)); start = -1; }
    } else if (start < 0) start = i;
  }
  return depth === 0 ? parts : null;
}
function splitAsciiValues(text) {
  const parts = [];
  let depth = 0, start = -1;
  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (c === '(') { if (start < 0) start = i; depth++; }
    else if (c === ')') { if (start < 0) start = i; if (depth > 0) depth--; }
    else if (/[\t\n\f\r ]/.test(c) && depth === 0) {
      if (start >= 0) { parts.push(text.slice(start, i)); start = -1; }
    } else if (start < 0) start = i;
  }
  if (start >= 0) parts.push(text.slice(start));
  return parts;
}
function cssSupports(prop, text) {
  return typeof CSS !== 'undefined' && typeof CSS.supports === 'function' ? CSS.supports(prop, text) : false;
}
const CSS_WIDE_OR_NONE = /^(?:none|unset|initial|inherit|revert|revert-layer)$/i;
const stripCssComments = s => s.replace(/\/\*[\s\S]*?(?:\*\/|$)/g, ' ').trim();
const TR_PX_SCALE = { px: 1, in: 96, cm: 96 / 2.54, mm: 96 / 25.4, q: 96 / 101.6, pt: 96 / 72, pc: 16, ch: 8, lh: 16 };
const TR_VP_UNITS = ['vmin', 'vmax', 'svw', 'svh', 'lvw', 'lvh', 'dvw', 'dvh', 'vw', 'vh'];
const TR_VP = new Set(TR_VP_UNITS);
const TR_CONST = { e: Math.E, pi: Math.PI, infinity: Infinity, '-infinity': -Infinity, nan: NaN };
const TR_NUM = /^[+-]?(?:\d+(?:\.\d+)?|\.\d+)(?:e[+-]?\d+)?$/i;
const TR_ZERO = /^[+-]?(?:0+(?:\.0+)?|\.0+)(?:e[+-]?\d+)?$/i;
const LARGEST_CALC_PX = 33554432;
const clampCalcNum = v => Math.max(-Number.MAX_VALUE, Math.min(Number.MAX_VALUE, v)) + 0;
const pickNum = (a, b, max) => Number.isNaN(a) || Number.isNaN(b) ? NaN
  : a === b ? (Object.is(a, -0) !== max ? a : b) : ((a < b) !== max ? a : b);
const comparableTerm = x => x.t === 'n' ? ['n', x.v]
  : x.hp && !x.hr && !x.hc && !x.vu ? ['px', x.px]
  : x.hr && !x.hp && !x.hc && !x.vu ? ['rem', x.rem]
  : x.vu && !x.vm && !x.hp && !x.hr && !x.hc ? [x.vu, x.vp] : null;
const fromComparableTerm = (u, v) => u === 'n' ? { t: 'n', v }
  : u === 'px' ? { t: 'l', px: v, rem: 0, vp: 0, vu: null, vm: false, pct: 0, hp: true, hr: false, hc: false }
  : u === 'rem' ? { t: 'l', px: 0, rem: v, vp: 0, vu: null, vm: false, pct: 0, hp: false, hr: true, hc: false }
  : { t: 'l', px: 0, rem: 0, vp: v, vu: u, vm: false, pct: 0, hp: false, hr: false, hc: false };
function formatTranslateAxis(px, rem, pct, vu = null, vp = 0) {
  const parts = [];
  if (vu && vp) parts.push(`${vp}${vu}`);
  if (rem) parts.push(`${rem}rem`);
  if (px) parts.push(`${px}px`);
  if (pct) parts.push(`${pct}%`);
  return !parts.length ? '0px' : parts.length === 1 ? parts[0] : `calc(${parts.join(' + ')})`;
}
function parseTranslateMath(raw, allowPct, preserveClampNone) {
  const toks = lhTokens(raw, true);
  if (!toks || !toks.length || toks[0].k !== 'f' || !LH_FN.test(toks[0].v)) return null;
  let i = 0, values = 0, rewrite = raw.includes('\\') || Boolean(toks.unclosed);
  const scaleLen = (x, k, div) => ({
    t: 'l',
    px: x.hp ? (div ? x.px / k : x.px * k) : 0,
    rem: x.hr ? (div ? x.rem / k : x.rem * k) : 0,
    vp: x.vu ? (div ? x.vp / k : x.vp * k) : 0,
    vu: x.vu, vm: x.vm,
    pct: x.hc ? (div ? x.pct / k : x.pct * k) : 0,
    hp: x.hp, hr: x.hr, hc: x.hc,
  });
  const sum = d => {
    let left = prod(d);
    if (!left) return null;
    while (i < toks.length && (toks[i].k === '+' || toks[i].k === '-')) {
      const op = toks[i];
      if (!op.ws || i + 1 >= toks.length || !toks[i + 1].ws) return null;
      i++;
      const right = prod(d);
      if (!right || right.t !== left.t) return null;
      const s = op.k === '-' ? -1 : 1;
      if (left.t === 'n') left = { t: 'n', v: left.v + s * right.v };
      else {
        const vu = left.vu ?? right.vu;
        const vm = left.vm || right.vm || (left.vu != null && right.vu != null && left.vu !== right.vu);
        const vp = vm ? NaN : (left.vu ? left.vp : 0) + (right.vu ? s * right.vp : 0);
        left = { t: 'l', px: left.px + s * right.px, rem: left.rem + s * right.rem, vp, vu, vm, pct: left.pct + s * right.pct, hp: left.hp || right.hp, hr: left.hr || right.hr, hc: left.hc || right.hc };
      }
    }
    return left;
  };
  const prod = d => {
    let left = atom(d);
    if (!left) return null;
    while (i < toks.length && (toks[i].k === '*' || toks[i].k === '/')) {
      const op = toks[i++].k;
      const right = atom(d);
      if (!right || (op === '/' ? right.t !== 'n' : left.t === 'l' && right.t === 'l')) return null;
      if (left.t === 'n' && right.t === 'n') left = { t: 'n', v: op === '/' ? left.v / right.v : left.v * right.v };
      else if (left.t === 'l') left = scaleLen(left, right.v, op === '/');
      else left = scaleLen(right, left.v, false);
    }
    return left;
  };
  const atom = d => {
    const t = toks[i++];
    if (!t) return null;
    if (t.k === 'n') return ++values <= 32 ? { t: 'n', v: clampCalcNum(Number(t.v)) } : null;
    if (t.k === 'i') return Object.hasOwn(TR_CONST, t.v) && ++values <= 32 ? { t: 'n', v: TR_CONST[t.v] } : null;
    if (t.k === 'd') {
      if (++values > 32) return null;
      const v = clampCalcNum(Number(t.v));
      if (t.u === '%') return { t: 'l', px: 0, rem: 0, vp: 0, vu: null, vm: false, pct: v, hp: false, hr: false, hc: true };
      if (t.u === 'rem') return { t: 'l', px: 0, rem: v, vp: 0, vu: null, vm: false, pct: 0, hp: false, hr: true, hc: false };
      if (TR_VP.has(t.u)) return allowPct ? { t: 'l', px: 0, rem: 0, vp: v, vu: t.u, vm: false, pct: 0, hp: false, hr: false, hc: false } : null;
      if (!Object.hasOwn(TR_PX_SCALE, t.u)) return null;
      if (t.u === 'ch' || t.u === 'lh') rewrite = true;
      return { t: 'l', px: v * TR_PX_SCALE[t.u], rem: 0, vp: 0, vu: null, vm: false, pct: 0, hp: true, hr: false, hc: false };
    }
    if (t.k === '(') {
      if (d >= 32) return null;
      const v = sum(d + 1);
      const close = toks[i++];
      if (!v || (close && close.k !== ')')) return null;
      if (!close) rewrite = true;
      return v;
    }
    if (t.k === 'f' && LH_FN.test(t.v)) {
      if (d >= 32) return null;
      if (t.v === 'calc') {
        const v = sum(d + 1);
        const close = toks[i++];
        if (!v || (close && close.k !== ')')) return null;
        if (!close) rewrite = true;
        return v;
      }
      const args = [];
      let ty = null;
      for (;;) {
        if (args.length > 32) return null;
        const none = t.v === 'clamp' && args.length !== 1 && toks[i]?.k === 'i' && toks[i].v === 'none'
          && (!toks[i + 1] || toks[i + 1].k === ',' || toks[i + 1].k === ')');
        if (none) { i++; if (!preserveClampNone) rewrite = true; args.push(null); }
        else {
          const a = sum(d + 1);
          if (!a || (ty && ty !== a.t)) return null;
          ty = a.t;
          args.push(a);
        }
        const sep = toks[i++];
        if (sep?.k === ',') continue;
        if (!sep) { rewrite = true; break; }
        if (sep.k === ')') break;
        return null;
      }
      if (!ty || (t.v === 'clamp' ? args.length !== 3 : args.length === 0)) return null;
      if (t.v !== 'clamp' && args.length === 1) return args[0];
      const comps = args.map(a => a ? comparableTerm(a) : null);
      if (args.some((a, idx) => a && !comps[idx])) return null;
      const unit = comps.find(Boolean)?.[0];
      if (!unit || comps.some(c => c && c[0] !== unit)) return null;
      if (t.v === 'clamp') {
        let v = comps[1][1];
        if (comps[2]) v = pickNum(v, comps[2][1], false);
        if (comps[0]) v = pickNum(comps[0][1], v, true);
        return fromComparableTerm(unit, v);
      }
      const isMax = t.v === 'max';
      let v = comps[0][1];
      for (let k = 1; k < comps.length; k++) v = pickNum(v, comps[k][1], isMax);
      return fromComparableTerm(unit, v);
    }
    return null;
  };
  const res = atom(0);
  if (!res || res.t !== 'l' || i < toks.length) return null;
  if (res.hp && !res.hr && !res.hc && !res.vu) {
    const px = Number.isNaN(res.px) ? 0 : Math.fround(Math.max(-LARGEST_CALC_PX, Math.min(LARGEST_CALC_PX, res.px))) + 0;
    if (!Number.isFinite(res.px) || Math.abs(res.px) > LARGEST_CALC_PX) rewrite = true;
    return !rewrite && (typeof CSS === 'undefined' || !CSS.supports || CSS.supports('translate', raw))
      ? raw : `${px}px`;
  }
  if (res.vu) {
    if (!allowPct || res.vm || res.hp || res.hr) return null;
    if (!Number.isFinite(res.vp) || !Number.isFinite(res.pct)) return null;
    const vp32 = Math.fround(res.vp) + 0, pct32 = Math.fround(res.pct) + 0;
    if (!Number.isFinite(vp32) || !Number.isFinite(pct32)) return null;
    return !rewrite && (typeof CSS === 'undefined' || !CSS.supports || CSS.supports('translate', raw))
      ? raw : formatTranslateAxis(0, 0, res.pct + 0, vp32 ? res.vu : null, vp32);
  }
  if (!allowPct && res.hc) return null;
  if (!Number.isFinite(res.px) || !Number.isFinite(res.rem) || !Number.isFinite(res.pct)) return null;
  if (!Number.isFinite(Math.fround(res.pct)) || !Number.isFinite(Math.fround(res.px + res.rem * 16))) return null;
  return !rewrite && (typeof CSS === 'undefined' || !CSS.supports || CSS.supports('translate', raw))
    ? raw : formatTranslateAxis(res.px + 0, res.rem + 0, res.pct + 0);
}
function parseTranslateAxis(tok, allowPct, preserveClampNone) {
  if (!tok) return null;
  if (tok.includes('(')) return parseTranslateMath(tok, allowPct, preserveClampNone);
  if (TR_ZERO.test(tok)) return '0px';
  const lower = tok.toLowerCase();
  if (allowPct && lower.endsWith('%')) {
    const s = tok.slice(0, -1);
    return TR_NUM.test(s) && Number.isFinite(Math.fround(Number(s))) ? tok : null;
  }
  if (lower.endsWith('px')) {
    const s = tok.slice(0, -2);
    return TR_NUM.test(s) && Number.isFinite(Math.fround(Number(s))) ? tok : null;
  }
  if (lower.endsWith('rem')) {
    const s = tok.slice(0, -3);
    return TR_NUM.test(s) && Number.isFinite(Math.fround(Number(s) * 16)) ? tok : null;
  }
  if (allowPct) {
    for (const u of TR_VP_UNITS) {
      if (lower.endsWith(u)) {
        const s = tok.slice(0, -u.length);
        if (TR_NUM.test(s)) return Number.isFinite(Math.fround(Number(s))) ? tok : null;
      }
    }
  }
  return null;
}
function parseTranslateParts(v, allowZ, preserveClampNone) {
  if (v == null) return null;
  const text = String(v).replace(/^[\t\n\f\r ]+|[\t\n\f\r ]+$/g, '');
  if (!text) return null;
  const parts = splitAsciiValues(text);
  const max = allowZ ? 3 : 2;
  if (!parts || parts.length < 1 || parts.length > max) return null;
  const out = [];
  for (let k = 0; k < parts.length; k++) {
    const axis = parseTranslateAxis(parts[k], k < 2, preserveClampNone);
    if (!axis) return null;
    out.push(axis);
  }
  return out;
}
export function translateValue(v) {
  if (typeof v !== 'string') return v;
  const parts = parseTranslateParts(v, true, true);
  return parts ? parts.join(' ') : v;
}
export function translateParts(v) {
  const exact = parseTranslateParts(v, true, true);
  if (exact) return exact;
  const text = String(v ?? '').trim(), clean = stripCssComments(text);
  if (!clean || CSS_WIDE_OR_NONE.test(clean) || !cssSupports('translate', text)) return null;
  const parts = splitCssValues(clean);
  return parts && parts.length >= 1 && parts.length <= 3 ? parts : null;
}
export function pressTranslateParts(v) {
  return parseTranslateParts(v, false, false);
}
export function scaleAxis(v, axis) {
  const text = String(v ?? '').trim(), clean = stripCssComments(text);
  if (!clean || CSS_WIDE_OR_NONE.test(clean) || !cssSupports('scale', text)) return '1';
  const parts = splitCssValues(clean);
  if (!parts || parts.length < 1 || parts.length > 3) return '1';
  const n = parts[axis] ?? parts[0];
  return n.endsWith('%') ? parseFloat(n) / 100 : n;
}
const LH_UNIT = /^(?:px|in|cm|mm|q|pt|pc|ch|lh|rem|[sld]?v[wh]|vmin|vmax|cq[whib]|cqmin|cqmax)$/i;
const LH_CONST = /^(?:e|pi|-?infinity|nan)$/i;
const LH_FN = /^(?:calc|min|max|clamp)$/i;
function lhTokens(raw, allowPct = false) {
  const out = [];
  let i = 0, ws = false, n = raw.length;
  const esc = () => {
    if (i + 1 >= n || /[\n\f\r]/.test(raw[i + 1])) return null;
    i++;
    const hex = /^[0-9a-f]{1,6}/i.exec(raw.slice(i));
    if (hex) {
      i += hex[0].length;
      if (i < n && /[\t\n\f\r ]/.test(raw[i])) { if (raw[i] === '\r' && raw[i + 1] === '\n') i++; i++; }
      const cp = parseInt(hex[0], 16);
      return cp === 0 || cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff) ? '\uFFFD' : String.fromCodePoint(cp);
    }
    const cp = raw.codePointAt(i);
    i += cp > 0xffff ? 2 : 1;
    return String.fromCodePoint(cp);
  };
  const ident = () => {
    let s = '';
    while (i < n) {
      if (raw[i] === '\\') { const c = esc(); if (c === null) return null; s += c; }
      else if (/[\w\u0080-\uffff-]/.test(raw[i])) s += raw[i++];
      else break;
    }
    return s;
  };
  while (i < n) {
    const c = raw[i];
    if (/[\t\n\f\r ]/.test(c)) { ws = true; i++; continue; }
    if (c === '/' && raw[i + 1] === '*') { const end = raw.indexOf('*/', i + 2); if (end < 0) out.unclosed = true; i = end < 0 ? n : end + 2; continue; }
    if ('(),*/'.includes(c)) { out.push({ k: c, ws }); ws = false; i++; continue; }
    if ((c === '+' || c === '-') && (i + 1 >= n || (!/[\d.]/.test(raw[i + 1]) && !(c === '-' && (raw[i + 1] === '\\' || /[a-z_\u0080-\uffff-]/i.test(raw[i + 1])))))) {
      out.push({ k: c, ws }); ws = false; i++; continue;
    }
    const num = /^[+-]?(?:\d+(?:\.\d+)?|\.\d+)(?:e[+-]?\d+)?/i.exec(raw.slice(i));
    if (num) {
      i += num[0].length;
      if (raw[i] === '%') {
        if (!allowPct) return null;
        i++;
        out.push({ k: 'd', v: num[0], u: '%', ws });
        ws = false;
        continue;
      }
      const unit = raw[i] === '\\' || /[a-z_\u0080-\uffff-]/i.test(raw[i] ?? '') ? ident() : '';
      if (unit === null) return null;
      out.push({ k: unit ? 'd' : 'n', v: num[0], u: unit.toLowerCase(), ws });
      ws = false;
      continue;
    }
    if (c === '\\' || /[a-z_\u0080-\uffff-]/i.test(c)) {
      const id = ident();
      if (!id) return null;
      if (raw[i] === '(') { i++; out.push({ k: 'f', v: id.toLowerCase(), ws }); }
      else out.push({ k: 'i', v: id.toLowerCase(), ws });
      ws = false;
      continue;
    }
    return null;
  }
  return out;
}
function parseLineHeightMath(raw) {
  const toks = lhTokens(raw);
  if (!toks || !toks.length || toks[0].k !== 'f' || !LH_FN.test(toks[0].v)) return null;
  let i = 0, values = 0;
  const sum = d => {
    let left = prod(d);
    if (!left) return null;
    while (i < toks.length && (toks[i].k === '+' || toks[i].k === '-')) {
      const op = toks[i];
      if (!op.ws || i + 1 >= toks.length || !toks[i + 1].ws) return null;
      i++;
      const right = prod(d);
      if (!right || right.t !== left.t) return null;
      left = { t: left.t, s: `${left.s} ${op.k} ${right.s}` };
    }
    return left;
  };
  const prod = d => {
    let left = atom(d);
    if (!left) return null;
    while (i < toks.length && (toks[i].k === '*' || toks[i].k === '/')) {
      const op = toks[i++].k;
      const right = atom(d);
      if (!right || (op === '/' ? right.t !== 'n' : left.t === 'l' && right.t === 'l')) return null;
      left = { t: left.t === 'l' || right.t === 'l' ? 'l' : 'n', s: `${left.s} ${op} ${right.s}` };
    }
    return left;
  };
  const atom = d => {
    const t = toks[i++];
    if (!t) return null;
    if (t.k === 'n') return ++values <= 32 ? { t: 'n', s: t.v } : null;
    if (t.k === 'i') return LH_CONST.test(t.v) && ++values <= 32 ? { t: 'n', s: t.v } : null;
    if (t.k === 'd') {
      if (!LH_UNIT.test(t.u) || ++values > 32) return null;
      if (t.u === 'ch' || t.u === 'lh') {
        const px = Number(t.v) * (t.u === 'ch' ? 8 : 16);
        return { t: 'l', s: Number.isFinite(px) ? `${px}px` : `(${px < 0 ? '-infinity' : 'infinity'} * 1px)` };
      }
      return { t: 'l', s: `${t.v}${t.u}` };
    }
    if (t.k === '(') {
      if (d >= 32) return null;
      const v = sum(d + 1);
      const close = toks[i++];
      if (!v || (close && close.k !== ')')) return null;
      return { t: v.t, s: `(${v.s})` };
    }
    if (t.k === 'f' && LH_FN.test(t.v)) {
      if (d >= 32) return null;
      if (t.v === 'calc') {
        const v = sum(d + 1);
        const close = toks[i++];
        if (!v || (close && close.k !== ')')) return null;
        return { t: v.t, s: `calc(${v.s})` };
      }
      const args = [];
      let ty = null;
      for (;;) {
        if (args.length > 32) return null;
        const none = t.v === 'clamp' && args.length !== 1 && toks[i]?.k === 'i' && toks[i].v === 'none'
          && (!toks[i + 1] || toks[i + 1].k === ',' || toks[i + 1].k === ')');
        if (none) { i++; args.push('none'); }
        else {
          const a = sum(d + 1);
          if (!a || (ty && ty !== a.t)) return null;
          ty = a.t;
          args.push(a.s);
        }
        const sep = toks[i++];
        if (sep?.k === ',') continue;
        if (!sep || sep.k === ')') break;
        return null;
      }
      if (!ty || (t.v === 'clamp' && args.length !== 3)) return null;
      return { t: ty, s: `${t.v}(${args.join(', ')})` };
    }
    return null;
  };
  const res = atom(0);
  return res && res.t === 'l' && i >= toks.length ? res.s : null;
}
// Both line-height and its inheritance marker read this binding. Journal a refused value once per change.
export function lineHeight(e, value) {
  const t = typeof value === 'string' && value.trim();
  // Theme and metric names are resolved by the next projection. A CSS value
  // the browser accepts still has to fit the kernel's line-height grammar.
  const length = t && /^([+-]?(?:\d+(?:\.\d+)?|\.\d+)(?:e[+-]?\d+)?)(px|rem|em|ch|lh|[sld]?v[wh]|vmin|vmax|cq[whib]|cqmin|cqmax)$/i.exec(t);
  if (length && Number(length[1]) >= 0 && Number.isFinite(Math.fround(Number(length[1]))) &&
    (length[2].toLowerCase() !== 'px' || length[2] === 'px')) {
    delete e.$badLeading;
    return value;
  }
  const math = typeof value === 'string' ? parseLineHeightMath(value) : null;
  if (math) { delete e.$badLeading; return math; }
  const isVar = t && /^var\(/i.test(t);
  if (t && ((t.includes('(') && !isVar) || !Number.isNaN(Number(t)) ||
    (cssSupports('line-height', t) && !/^(?:normal|unset|inherit)$/i.test(t) && !isVar))) {
    if (value !== e.$badLeading) invalidStyle(e, 'line-height', value);
    e.$badLeading = value;
    return 'unset';
  }
  delete e.$badLeading;
  return value;
}
export function invalidStyle(e, prop, v) {
  say(`view ${viewId(e)}: invalid ${prop} value ${JSON.stringify(v)}; unset`);
}
export function S(e, prop, unit, f) {
  Probes?.bind(e, prop, unit, f);
  let rendered = DOCUMENTS && Adopt;
  const fx = effect(() => {
    css(e, prop, unit, f(), rendered);
    rendered = false;
  });
  Probes?.track(e, prop, fx);
}
let Scratch = null;
const Normal = new Map(),
  same = v =>
    v
      .replace(/\btransparent\b/g, 'rgba(0, 0, 0, 0)')
      .replace(/(-?\d+(?:\.\d+)?)ms\b/g, (_, n) => Number(n) / 1000 + 's');
export function normal(prop, t) {
  const k = prop + '\0' + t;
  let v = Normal.get(k);
  if (v === undefined) {
    const s = (Scratch ??= document.createElement('i').style);
    s.removeProperty(prop);
    s.setProperty(prop, t);
    Normal.set(k, (v = same(s.getPropertyValue(prop))));
    if (Normal.size > 4096) Normal.clear();
  }
  return v;
}
// A row's CSS text: authored blanks explicitly clear (LLP 1115.000 D2); internal custom properties may carry an empty
// token (text-style presence); `auto` on a maximum is CSS's unbounded `none` (LLP 1102 §3.11); a bound
// `-exact-hairline` is the sheet's one device pixel, as css.rs writes a literal one (LLP 1115.000 D10.3).
export const cssText = (prop, unit, v) => {
  const t =
    v == null
      ? null
      : typeof v === 'number'
        ? v + unit
        : !String(v).trim() && !prop.startsWith('--')
          ? 'unset'
          : /^\s*-exact-hairline\s*$/i.test(v)
            ? 'var(--exact-hairline, 1px)'
            : String(v);
  return t === 'auto' && (prop === 'max-width' || prop === 'max-height') ? 'none' : t;
};
let DynSheetEl = null, DynRules = null;
export function dynRuleFor(e) {
  if (!DOCUMENTS) return null;
  const cls = e?.getAttribute?.('class');
  if (!cls || !cls.includes('xd')) return null;
  const match = /(?:^|\s)(xd\d+)(?=\s|$)/.exec(cls);
  if (!match) return null;
  const el = typeof document !== 'undefined' ? document.querySelector?.('style[data-exact-dyn]') : null;
  if (!el) return null;
  if (el !== DynSheetEl) {
    DynSheetEl = el;
    DynRules = new Map();
    try {
      for (const r of el.sheet?.cssRules ?? []) {
        const m = /\.(xd\d+)\b/.exec(r.selectorText ?? '');
        if (m && r.style) DynRules.set(m[1], r.style);
      }
    } catch {}
  }
  return DynRules?.get(match[1]) ?? null;
}
function hasProp(style, prop) {
  if (!style) return false;
  if (style.getPropertyValue(prop) !== '') return true;
  for (let i = 0; i < style.length; i++) if (style[i] === prop) return true;
  return false;
}
export function ownStyle(e, prop) {
  if (!e?.style) return '';
  return e.style.getPropertyValue(prop) || (DOCUMENTS ? dynRuleFor(e)?.getPropertyValue(prop) || '' : '');
}
export function releaseDynClass(e, skipProp) {
  if (!DOCUMENTS) return;
  const cls = e?.getAttribute?.('class');
  if (!cls || !cls.includes('xd')) return;
  const rule = dynRuleFor(e);
  if (rule) {
    const prefix = skipProp ? skipProp + '-' : '';
    for (let i = 0; i < rule.length; i++) {
      const p = rule[i];
      if (p !== skipProp && !(prefix && p.startsWith(prefix)) && !hasProp(e.style, p)) {
        const val = rule.getPropertyValue(p);
        e.style.setProperty(p, !val && p.startsWith('--') ? ' ' : val, rule.getPropertyPriority(p));
      }
    }
  }
  const next = cls.replace(/(?:^|\s+)xd\d+(?=\s|$)/g, '').trim();
  if (next) e.setAttribute('class', next);
  else e.removeAttribute('class');
}
function shows(e, prop, t) {
  if (!DOCUMENTS) return false;
  if (prop.startsWith('--')) {
    const dyn = dynRuleFor(e);
    const onEl = hasProp(e.style, prop);
    if (t == null) return !onEl && !hasProp(dyn, prop);
    const src = onEl ? e.style : hasProp(dyn, prop) ? dyn : null;
    if (!src) return false;
    const now = src.getPropertyValue(prop);
    if (!t.trim()) return !now.trim();
    if (prop === '--exact-tint') {
      const a = normal('color', now.trim()), b = normal('color', t.trim());
      if (a && b) return a === b;
    }
    return same(now.trim()) === same(normal(prop, t).trim());
  }
  const now = ownStyle(e, prop);
  if (t == null) return !now;
  return (
    same(now) === (normal(prop, t) || 'unset') ||
    same(now) === same(t) ||
    (now === 'unset' && (/^inherit$/i.test(t) || (prop === 'color' && /^currentcolor$/i.test(t))))
  );
}
// Read `hasAttribute` before removing an empty `style` so Blink flushes its lazy dirty-style flag first.
export function pruneStyle(e) { if (e.style.length === 0 && e.hasAttribute('style')) e.removeAttribute('style'); }
export const GPU_PLACEMENT = true; // The build clears this for apps without a GPU module.
export function css(e, prop, unit, v, rendered) {
  // The value this binding last wrote: the same again writes nothing (a write restyles and repaints the node, for every
  // dynamic row a list update touched).
  const last = (e.$css ??= {}),
    t = cssText(prop, unit, v);
  if (last[prop] === t) return;
  last[prop] = t;
  if (prop === '--') return declare(e, t);
  if (prop === '--exact-animation-trigger') {
    if (v === 'none') e.setAttribute('data-exact-animation-trigger', 'none');
    else e.removeAttribute('data-exact-animation-trigger');
    return;
  }
  // The `animation` shorthand resets the longhands a timeline's consumer writes again after it (LLP 1057.003 D5).
  // Mark them as `null` rather than deleting them so a follow-up `null` (auto/none/clock) does not
  // `removeProperty('animation-play-state')` and clear a `paused` written by the shorthand.
  if (prop === 'animation')
    for (const p of ['animation-timeline', 'animation-range', 'animation-play-state']) last[p] = null;
  // An adopted node's style is the renderer's (inline or `.xdN`): a value it already shows is not written again (a write
  // restyles and repaints the node). (`transparent` is the color the renderer writes as rgba(0, 0, 0, 0).)
  const valid = t == null || prop.startsWith('--') || t === 'unset' || normal(prop, t);
  if (!valid) invalidStyle(e, prop, v);
  if (DOCUMENTS && rendered && shows(e, prop, t)) return;
  if (DOCUMENTS && t == null) {
    const dyn = dynRuleFor(e);
    if (dyn) {
      const prefix = prop + '-';
      let hits = hasProp(dyn, prop);
      if (!hits) {
        for (let i = 0; i < dyn.length; i++) {
          if (dyn[i].startsWith(prefix)) { hits = true; break; }
        }
      }
      if (hits) releaseDynClass(e, prop);
    }
  }
  if (prop in MOVES) moved(e, MOVES[prop]);
  const placement = GPU_PLACEMENT && e.exactPlaced && /^(position|transform|transform-origin|z-index|visibility|clip-path)$/.test(prop)
    ? globalThis.exact?.gpu : null;
  placement?.beforeStyle(e);
  if (t == null) {
    if (prop === 'animation-play-state' && last.animation) {
      const s = (Scratch ??= document.createElement('i').style);
      s.cssText = '';
      s.setProperty('animation', last.animation);
      const ps = s.getPropertyValue('animation-play-state');
      s.cssText = '';
      if (ps) e.style.setProperty(prop, ps);
      else { e.style.removeProperty(prop); pruneStyle(e); }
    } else { e.style.removeProperty(prop); pruneStyle(e); }
  } else {
    // A value not yet seen is probed on the detached style `normal` keeps, so the live node gets only the final
    // write (LLP 1071.001 A8). Every property takes `unset`: one that reads back empty is a property this browser
    // does not have (Chrome's `-moz-osx-font-smoothing`), not a refusal.
    e.style.setProperty(prop, valid ? t : 'unset');
  }
  placement?.afterStyle(e);
}
// A box whose transform changes frame after frame is promoted to a compositor layer of its own while it changes, as
// `will-change` asks (CSS Will Change 1 §2): the browser then moves and scales the layer's pixels instead of
// rasterizing its content again at each step, which for a box of iframes costs frames and input latency
// (expo/exact#543). The hint goes once the transform has held for `SETTLED` ms, so the content is rasterized sharp
// at its new scale. Two changes within `STEADY` ms of each other are a change every frame (a 10 Hz floor).
const MOVES = { transform: 'transform', translate: 'translate', scale: 'scale', rotate: 'rotate', '--exact-scale': 'scale' },
  STEADY = 100,
  SETTLED = 200;
function moved(e, prop) {
  const now = performance.now(),
    m = (e.$moved ??= { at: -Infinity, props: new Set(), timer: 0 }),
    steady = now - m.at < STEADY;
  m.at = now;
  if (!steady || m.props.has(prop)) return;
  m.props.add(prop);
  e.style.setProperty('will-change', [...m.props].join(', '));
  if (!m.timer) {
    const settle = () => {
      const held = performance.now() - m.at;
      if (held < SETTLED) return void (m.timer = setTimeout(settle, SETTLED - held));
      m.timer = 0;
      m.props.clear();
      e.style.removeProperty('will-change'); pruneStyle(e);
    };
    m.timer = setTimeout(settle, SETTLED);
  }
}
/** `S` for a row that can reference an element (`url(#…)`): an authored id
 * names the node the kernel's `resolve_id` would, the nearest in the tree
 * (the deepest common ancestor's first, LLP 1055.000 D3), by its DOM id; a
 * name not yet in the tree is resolved again after the commit builds it. */
let Refs = null,
  SvgId = 0;
function findRef(e, target) {
  const esc = typeof CSS !== 'undefined' && typeof CSS.escape === 'function';
  for (let a = e.parentElement; a; a = a.parentElement) {
    let c = null;
    if (esc) {
      c = a.querySelector(`[data-exact-id="${CSS.escape(target)}"]`);
    } else {
      for (const el of a.getElementsByTagName('*'))
        if (el.getAttribute('data-exact-id') === target) {
          c = el;
          break;
        }
    }
    if (c) return c.id || null;
  }
  return null;
}
function retryRef(write) {
  if (!Refs) {
    Refs = [];
    After.push(() => {
      for (const w of Refs.splice(0)) w();
    });
  }
  Refs.push(write);
}
/** Mint a unique DOM `id` for an SVG element repeated under a `for`, keeping a served `id` on adoption. */
export function Sid(e) {
  if (DOCUMENTS && Adopt) {
    const m = /^xr(\d+)$/.exec(e.id);
    if (m && +m[1] > SvgId) SvgId = +m[1];
    if (e.id) return;
  }
  let id;
  do id = 'xr' + ++SvgId;
  while (document.getElementById?.(id));
  e.setAttribute('id', id);
}
/** Resolve a literal SVG `href="#…"` to a repeated SVG element's DOM `id`, keeping a matching served `href`. */
export function Hr(e, ref) {
  if (DOCUMENTS && Unmarked) (e.$adoptProps ??= new Set()).add('href');
  const trimmed = ref.trim(),
    name = trimmed.slice(1),
    write = () => {
      const id = findRef(e, name),
        next = id ? '#' + id : trimmed;
      if (e.getAttribute('href') !== next) e.setAttribute('href', next);
      return !id;
    };
  if (write()) retryRef(write);
}
export function Sr(e, prop, unit, f) {
  Probes?.bind(e, prop, unit, f);
  let rendered = DOCUMENTS && Adopt;
  const fx = effect(() => {
    const v = f(),
      wasRendered = rendered,
      write = () => {
        let missing = false;
        const r =
          v == null
            ? v
            : String(v).replace(/url\(\s*["']?#([^"')\s]+)["']?\s*\)/gi, (m, name) => {
                const id = findRef(e, name);
                if (id) return `url(#${id})`;
                missing = true;
                return m;
              });
        css(e, prop, unit, r, wasRendered);
        return missing;
      };
    rendered = false;
    if (write()) retryRef(write);
  });
  Probes?.track(e, prop, fx);
}
/** `P` for an SVG `href` that can reference a rewritten literal `id` (`#name`). */
export function Pr(e, name, f) {
  if (DOCUMENTS && Unmarked) (e.$adoptProps ??= new Set()).add(name);
  effect(() => {
    let v = f();
    const authored = v == null ? null : String(v);
    v = assetUrl(e.localName, name, propURL(name, authored), e);
    if (v != null && (!navigable(v) || v === '')) v = null;
    const write = () => {
      let r = v,
        missing = false;
      if (r != null && r.startsWith('#') && r.length > 1) {
        const id = findRef(e, r.slice(1));
        if (id) r = `#${id}`;
        else missing = true;
      }
      if (r == null) {
        if (e.hasAttribute(name)) e.removeAttribute(name);
      } else if (e.getAttribute(name) !== r) e.setAttribute(name, r);
      return missing;
    };
    if (write()) retryRef(write);
  });
}
export const backdropValue = (v, report = true) =>
  backdropCss(v, report ? why => say(`unset backdrop-filter: ${why}`) : undefined);
/** Loaded pieces' hooks: `style(e, prop, value)` takes a dynamic row's write on a node the motion piece holds
 * (motion.js); `image(e)` an image built or adopted (image-pass.js, symbols.js); `frame(e, v)` an
 * iframe's app file (iframes.js); `listItem(e, owner)` and `listRoles(e)` a List's row and its role (list-items.js);
 * `said(e, words)` whether an adopted element keeps the `data-exact-said` it was served, where its template's is
 * `words` (button-fill.js); `dismissalLeaves(e)` whether a removed popover stays for the exit it began as it closed
 * (navigation.js, installed with the popovers' glue by build.mjs);
 * `documentScroll.track(e)` an element that may be the page's scroller and `documentScroll.mark()` the page's marks
 * after a tree update (document-scroll.js), installed by a plan that can have one: without `?.` where an element
 * says `data-scrolldocument`, so a plan the compiler's rule missed fails at that element. */
export const Hooks = {};
/** `S` on a node the motion engine follows (`mo`): while a hold owns it, a
 * write goes to the authored style the hold restores. */
export function Sm(e, prop, unit, f) {
  Probes?.bind(e, prop, unit, f);
  effect(() => {
    const v = f();
    // Held: the hold's authored style takes it, and what css() last wrote no longer says what shows.
    if (Hooks.style?.(e, prop, cssText(prop, unit, v))) {
      if (e.$css) delete e.$css[prop];
    } else css(e, prop, unit, v);
  });
}

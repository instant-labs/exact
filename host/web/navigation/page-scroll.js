// @ref LLP 1048.003 D4 — a route that fills the window scrolls the page. Where one route shows alone in the window, or a
// split's detail beside its list (r6), the scroller its bar follows (LLP 1115.000 D11.1) is the page's, as an authored
// `scroll document` is: the document scrolls, so the browser's own scroll bar runs at the window's edge (outside
// Safari's buttons beside a closed iPhone Duo or a split's detail on an open one), its toolbars collapse as the reader
// scrolls, and Safari shows HDR pictures, which it shows in standard range inside an inner scroller. The projection
// offers that scroller here; the runtime's marker makes it the page's unless the app writes or follows its own offsets
// (host/web-js/document-scroll.js `markDocument`).
import { barUnderKeys } from "./tab-bar.js";
import { descendantsWithId, treeWatch } from "./watch.js";

/** Marks the scroller that is the page's in place of an authored `scroll document`. */
export const PAGE = "data-exact-page-scroller";
/** Marks a page route's bar and each box between it and the scroller, which the shell fixes to the window where they
 * were (`hold`). */
const HELD = "data-exact-page-held";
/** Marks the page route whose boxes are held, which keeps their room above the scroller (`--exact-page-room`). */
const HOLDS = "data-exact-page-holds";
/** Marks the page route while its scroller's content ends within the window. The shell then gives the route the
 * window's height as its own, so a percentage height written under it resolves, as it did while the route had its own
 * scroller; a route taller than the window is as tall as its content, which no percentage follows. */
const FITS = "data-exact-page-fits";
/** Each top-level navigation root's offer from its last projection: `{ route, scroller, held, position, clear }`,
 * `held` the boxes to hold (`measure`), null where the route does not lay out as the page's, `position` the route's
 * own (`ownPosition`), `clear` whether its bar is a clear one. */
const offers = new Map();
/** The runtime's marker, which a projection that changed an offer runs again (`projected`), since a projection follows
 * a resize, a fold or a transition's end as well as a commit; and whether one changed since. */
let marker = null, changed = false, markQueued = false;
/** The offer whose boxes are held, what places them and keeps their room, the room it keeps, the observer that
 * places them again as they resize, and the queued frame that writes the mark and room outside its delivery. */
let holding = null, place = null, room = 0, resized = null, resizeFrame = 0;
/** Marks the route held as its scroller's content now ends: within the height the shell gives a route so marked, or
 * past it. That height is the route's `min-height` there, the small viewport's (CSS Values 4), which is less than the
 * window's while a browser's toolbars are retracted, as iPhone Safari's are once the reader scrolls: compared with the
 * window's, content between the two would keep the mark and overflow the route. */
const fit = () => holding && holding.scroller !== holding.route && holding.route.toggleAttribute(FITS, holding.scroller.getBoundingClientRect().bottom - holding.route.getBoundingClientRect().top < parseFloat(getComputedStyle(holding.route).minHeight) + 1);
/** Each inner scroller's place as it last scrolled, kept once a navigation root is offered for. A resize that ends a
 * split lays the detail column out at the new width before the projection makes its scroller the page's, and the
 * browser moves the column's offset there (WebKit to its end), so the page takes the place the reader left instead. */
const places = new WeakMap();
let watching = false, noScroller = new WeakMap();

/** The place `el` last scrolled to, or where it is. */
export const placeOf = (el) => places.get(el) ?? [el.scrollLeft, el.scrollTop];
/** `el` was moved to `at` without its scroll yet heard. */
export const keepPlace = (el, at) => places.set(el, at);

/** Runs `mark` after each projection that changed an offer. */
export function onPageOffer(mark) {
  marker = mark;
}

/** The projection has ended. */
export function projected() {
  if (!changed) return;
  changed = false;
  const cp = globalThis.__exactCommitPhase;
  if (cp && cp.getPhase() >= cp.PHASE_PRE_READ && cp.getPhase() <= cp.PHASE_WRITE) {
    if (!markQueued) {
      markQueued = true;
      cp.enqueuePostLayoutWrite(() => {
        markQueued = false;
        marker?.();
      });
    }
    return;
  }
  marker?.();
}

/** Whether `el` is an authored `scroll document`, and whether it is off the page. */
const authored = (el) => el.getAttribute("data-scrolldocument") === "true", offpage = (el) => el.hasAttribute("data-exact-offpage");

/** The scroller a route's bar follows: the one `navigationScroll` names, else the shallowest under the route that
 * scrolls up and down, eight levels at most, outside its popovers and dialogs, which show in the top layer. The page's
 * scroller and an authored `scroll document` are still the route's, though the document scrolls them and the shell
 * lays them out `overflow: visible`; the walk ends at one, so no box inside it is read. */
export function routeScroller(route) {
  const scrolls = (el) => !offpage(el) && (el.hasAttribute(PAGE) || authored(el) || /^(auto|scroll)$/.test(getComputedStyle(el).overflowY)), named = route.getAttribute("data-navigationscroll");
  if (named) {
    // Among the document's elements with the id (watch.js), not by a query over the route, which reads every row it
    // holds. A route out of the document is queried.
    const own = descendantsWithId(route, named);
    return own.find(scrolls) ?? null;
  }
  let level = [route];
  for (let depth = 0; depth < 8 && level.length && level.length <= 256; depth++) {
    const hit = level.find(scrolls);
    if (hit) {
      return hit;
    }
    level = level.flatMap((el) => offpage(el) || getComputedStyle(el).display === "none" ? [] : [...el.children].filter((child) => !child.hasAttribute("popover") && child.localName !== "dialog"));
  }
  return null;
}

/** The scroller whose offset a route's bar reads (presenter/bars.rs `content_scroller`): the document's while the
 * route's own is the page's, or an authored `scroll document` on the page. */
export function contentScroller(route) {
  const scroller = routeScroller(route);
  return scroller && (scroller.hasAttribute(PAGE) || authored(scroller)) ? document.scrollingElement : scroller;
}

/** `nav`'s selected stack shows `route` alone in the window from `start` pixels in from the window's inline start (a
 * split's detail beside its list, which the shell pins to the window while the detail scrolls the page), or no route so
 * (null: an empty split, or nothing framed); `clear` says its bar is a clear one, and `written` the height last
 * written for that bar, if any (routes.js `clearBar`). Only a navigation root that no route holds offers one: a stack
 * inside a route scrolls inside it. Nothing is offered where no runtime makes an offer the page's (the wasm
 * runtime's), or without layout (the server's renderer). */
export function offerPage(nav, route, start = 0, clear = false, written = NaN) {
  if (!marker || typeof nav.getBoundingClientRect !== "function" || nav.parentElement?.closest("[navigationKey]")) {
    return;
  }
  if (!watching) {
    watching = true;
    addEventListener("scroll", (event) => event.target.nodeType === 1 && !event.target.hasAttribute(PAGE) && places.set(event.target, [event.target.scrollLeft, event.target.scrollTop]), { capture: true, passive: true });
    addEventListener("resize", () => { noScroller = new WeakMap(); fit(); }, { passive: true });
  }
  marker(1);
  const was = offers.get(nav);
  // The keys cover the root's bar where it stands in the window, under the route (tab-bar.js), so no route shows alone;
  // one that does fill the window is offered by the first projection after the keys go
  let scroller = null;
  if (route && !barUnderKeys(nav)) {
    const root = document.getElementById("exact-root"), gen = root ? treeWatch(root).generation() : null;
    if (gen === null || noScroller.get(route) !== gen) {
      scroller = routeScroller(route);
      if (!scroller && gen !== null) noScroller.set(route, gen);
    }
  }
  // A scroller the author marked, `scroll document` or not, is the author's
  if (!scroller || scroller.hasAttribute("data-scrolldocument")) {
    changed ||= !!was;
    offers.delete(nav);
    return;
  }
  // Measures a scroller that is not the page's yet: as the page's, it is as tall as its content, and stays so
  if (!scroller.hasAttribute(PAGE) || was?.scroller !== scroller) {
    const offer = { route, scroller, held: measure(route, scroller, start, clear, written), position: was?.route === route ? was.position : getComputedStyle(route).position, clear };
    changed ||= was?.route !== route || was.scroller !== scroller || !was.held !== !offer.held;
    offers.set(nav, offer);
  } else if (was.clear !== clear && clear && was.held?.boxes.length > 1) {
    // The page's route made its bar clear over a box it holds: it keeps its own scroller, as `measure` has it
    offers.set(nav, { ...was, held: null, clear });
    changed = true;
  } else if (was.clear !== clear) {
    // The page's route made its bar clear, or opaque: the scroller moves under it, or out from under it
    was.clear = clear;
    holding === was && place?.();
  }
}

/** The position `route`'s own styles give it. The route that scrolls the page is in flow while it does (the shell's
 * `data-exact-frame` rule), so it is the one it had when it was offered, which decides, as it would without the page,
 * whether the route's stack splits as the window widens (routes.js `splitOf`). */
export function ownPosition(route) {
  return holding?.route === route ? holding.position : getComputedStyle(route).position;
}

/** The offer to make the page's, `{ route, scroller }`, unless the app owns its scroller's offsets (`owns`). */
export function pageOffer(owns) {
  let found = null;
  for (const [nav, offer] of offers) {
    if (!nav.isConnected) {
      offers.delete(nav);
    } else if (!found && offer.held && offer.route.isConnected && offer.scroller.isConnected && !owns(offer.scroller)) {
      found = offer;
    }
  }
  return found;
}

/** Holds the boxes of the offer the page now scrolls (null for none), once the page lays it out as the page's, and lets
 * go of those of an offer before it. */
export function holdPage(offer) {
  if (offer !== holding) {
    hold(offer);
  }
}

/** The boxes the route holds, where it lays out as the page's (else null): `{ boxes, top, under, above, bar }`, each
 * box `{ el, top, under, above, left, right }`. It does where it fills the window from `start` in, and its scroller
 * spans the route and ends at its bottom, scrolling up and down only (its computed `overflow-x` is `auto` whenever it
 * scrolls up and down, so its content says), so the document scrolling it lays out what the inner scroller did. Beside
 * the scroller the route holds its bar, which stays at the window's top, and boxes in flow above the scroller, which
 * stay under the bar where they were; it leaves boxes fixed to the window or showing nothing. The bar is the shell's
 * sticky header, a clear bar in flow (`clear`), which lies over the scroller's top, or a header in flow above the
 * scroller, as one with a material is (the compiler makes it `position: relative`, LLP 1074 T1). Anything else would
 * scroll away with the page, or end at its end. A clear bar with a box between it and the scroller keeps the route's
 * own scroller: held at the bar's top, the box would lie over the bar. The window is the root, or the viewport while
 * the page scrolls, since the root then grows with the page.
 *
 * Each box's `top` is its place from the route's top and `above` the boxes whose heights move it, as the scroller's
 * `top` and `above` are; `left` and `right` are the edges of the box it lies in, from the route's. What follows the
 * bar (`under`) has its `top` without the bar's part, which `hold` adds as the bar then is: its height and bottom
 * margin (`bar.margin`), or nothing while it is clear and the shell's margin draws the scroller under it
 * (`bar.over`; neutral.css). The shell's margin is the height `written`, which may be an earlier one than the bar
 * now has; an author's own margin takes its place. None is written until the frame after the bar is marked (routes.js
 * `clearBar`), so a clear bar measured before then with no margin is taken as lying over the scroller, as is an
 * opaque one that later turns clear. */
function measure(route, scroller, start, clear, written) {
  const root = document.getElementById("exact-root"), html = document.documentElement;
  if (!root) {
    return null;
  }
  const w = html.hasAttribute("data-scrolldocument") ? { left: 0, top: 0, right: html.clientWidth, bottom: html.clientHeight } : root.getBoundingClientRect();
  const r = route.getBoundingClientRect(), s = scroller.getBoundingClientRect(), style = getComputedStyle(scroller);
  const header = [...route.children].find((child) => child.localName === "header");
  const near = (a, b) => Math.abs(a - b) < 1, routeStyle = getComputedStyle(route), rtl = routeStyle.direction === "rtl";
  if (!(near(r.left, w.left + (rtl ? 0 : start)) && near(r.top, w.top) && near(r.right, w.right - (rtl ? start : 0)) && near(r.bottom, w.bottom)
    && near(s.left, r.left) && near(s.right, r.right) && near(s.bottom, r.bottom)
    && style.overflowX !== "scroll" && scroller.scrollWidth <= scroller.clientWidth + 1 && style.scrollSnapType === "none")) {
    return null;
  }
  const barStyle = header && getComputedStyle(header), self = scroller === route;
  const ssr = clear === 2 && barStyle?.position === "absolute";
  let bar = !!header && (barStyle.position === "sticky" || ssr || !!clear && /^(static|relative)$/.test(barStyle.position));
  if (self && bar) {
    for (const beside of route.children) {
      if (beside === header) break;
      const box = beside.getBoundingClientRect(), position = getComputedStyle(beside).position;
      if (box.width && box.height && position !== "fixed" && position !== "absolute") return null;
    }
  }
  const besides = [];
  for (let a = scroller; a !== route; a = a.parentElement) {
    for (const beside of a.parentElement.children) {
      const box = beside.getBoundingClientRect(), position = getComputedStyle(beside).position;
      if (beside === a || (beside === header && bar) || !box.width || !box.height || position === "fixed") {
        continue;
      }
      if (box.bottom > s.top + 1 || position === "absolute") {
        return null;
      }
      beside === header ? bar = true : besides.push(beside);
    }
  }
  if (clear && bar && besides.length) {
    return null;
  }
  // A bar that is not shown has no part in the layout, whatever margin its styles compute
  const boxed = bar && header.getClientRects().length > 0, margin = boxed ? parseFloat(barStyle.marginBottom) : 0, ssrOver = ssr && !margin;
  const flow = boxed && !ssrOver ? header.getBoundingClientRect().height + margin : 0, shell = !!clear && (ssrOver || (Number.isNaN(written) ? !margin : margin === -written));
  const under = (el) => bar && el !== header && !!(header.compareDocumentPosition(el) & Node.DOCUMENT_POSITION_FOLLOWING);
  const spot = (el) => ({ top: el.getBoundingClientRect().top - r.top - (under(el) ? flow : 0), under: under(el) });
  const boxes = (bar ? [header, ...besides] : besides).map((el) => {
    const within = el.parentElement, edges = within.getBoundingClientRect(), own = getComputedStyle(within);
    return {
      el,
      ...spot(el),
      left: edges.left + parseFloat(own.borderLeftWidth) + parseFloat(own.paddingLeft) - r.left,
      right: r.right - edges.right + parseFloat(own.borderRightWidth) + parseFloat(own.paddingRight),
    };
  });
  const sizes = (top) => boxes.filter((box) => box.top < top && !(bar && box.el === header)).map(({ el }) => [el, el.offsetHeight]);
  for (const box of boxes) {
    box.above = sizes(box.top);
  }
  const simpleFlow = scroller.parentElement === route
    && boxes.every((b) => b.el.parentElement === route)
    && (routeStyle.display === "block" || (routeStyle.display === "flex" && routeStyle.flexDirection === "column" && /^(normal|flex-start|start)$/.test(routeStyle.justifyContent)))
    && (routeStyle.rowGap === "normal" || (parseFloat(routeStyle.rowGap) || 0) === 0)
    && (parseFloat(style.marginTop) || 0) === 0;
  const exactTop = simpleFlow ? (parseFloat(routeStyle.borderTopWidth) || 0) + (parseFloat(routeStyle.paddingTop) || 0) : null;
  const scrollPadding = ["scroll-padding-top", "scroll-padding-right", "scroll-padding-bottom", "scroll-padding-left"].map((n) => style.getPropertyValue(n));
  return { boxes, ...spot(scroller), above: sizes(Infinity), rtl, fits: !self && scroller.scrollHeight <= scroller.clientHeight + 1, exactTop, scrollPadding, bar: bar ? { el: header, margin: shell ? 0 : margin, over: clear ? shell : !margin, flow } : null };
}

/** Holds the boxes of `offer` (null for none) fixed to the window, each at its place under the bar (`--exact-page-top`),
 * moved by as much as the boxes above it have grown since, and between the inline edges of the box it lies in, which
 * follow the route's start (`--exact-page-start`, a split's detail column's); the bar's start is the window's, where
 * the shell reaches it under a split's list so that Safari colors its toolbar from it. Fixed, not sticky: while Safari
 * pulls the page past its end, WebKit drops the backing store of each layer that is not fixed and falls outside the
 * rect it then draws, which blanked a sticky bar for several frames (iPhone Duo simulator, iOS 27.1; WebKit bug 298709,
 * whose fix was reverted for its memory cost, bug 301145). A transform on the route, which no shell motion writes,
 * would carry them with it. The route keeps their room in flow above the scroller (`--exact-page-room`): as much as
 * places the scroller where it was, moved by as much as the boxes have grown. What follows the bar is placed below it
 * as it now is, or under it while it is clear (`measure`). */
function hold(offer) {
  for (const { el } of holding?.held.boxes ?? []) {
    el.removeAttribute(HELD);
    for (const name of ["--exact-page-top", "--exact-page-left", "--exact-page-right"]) {
      el.style.removeProperty(name);
    }
  }
  holding?.route.removeAttribute(HOLDS);
  holding?.route.removeAttribute(FITS);
  holding?.route.style.removeProperty("--exact-page-room");
  if (resizeFrame) {
    (typeof cancelAnimationFrame === "function" ? cancelAnimationFrame : clearTimeout)(resizeFrame);
    resizeFrame = 0;
  }
  resized?.disconnect();
  holding = offer;
  place = null;
  room = 0;
  if (!offer) {
    return;
  }
  const { route, scroller, held } = offer;
  // As the bounded layout had it, with no layout read here; then as the scroller's content or a held box resizes, and
  // the window (`offerPage`). Writing `FITS` or `--exact-page-room` inside a ResizeObserver delivery can resize an
  // observed `flex: 1` scroller at the same depth (on shrink or when a sibling held bar grows), which the browser
  // reports to the window as a resize loop error (Resize Observer 1, "deliver resize loop error"), so the observer
  // applies the update on the next animation frame instead.
  route.toggleAttribute(FITS, held.fits);
  resized ??= typeof ResizeObserver === "function" ? new ResizeObserver(() => {
    place?.(false, true);
    if (resizeFrame) return;
    const schedule = typeof requestAnimationFrame === "function" ? requestAnimationFrame : (f) => setTimeout(f, 0);
    resizeFrame = schedule(() => {
      resizeFrame = 0;
      if (!holding) return;
      place ? place(true) : fit();
    });
  }) : null;
  resized?.observe(scroller);
  if (!held.boxes.length) {
    return;
  }
  for (const { el, left, right } of held.boxes) {
    const start = el.parentElement === route && el.localName === "header" ? "0px" : "var(--exact-page-start, 0px)";
    el.setAttribute(HELD, "");
    el.style.setProperty("--exact-page-left", held.rtl ? `${left}px` : `calc(${start} + ${left}px)`);
    el.style.setProperty("--exact-page-right", held.rtl ? `calc(${start} + ${right}px)` : `${right}px`);
  }
  route.setAttribute(HOLDS, "");
  place = (checkFit = false, inObserver = false) => {
    // Batch all layout reads before mutating CSS custom properties or `FITS` so one pass avoids write-then-read thrash
    const grown = (above) => above.reduce((by, [el, height]) => by + el.offsetHeight - height, 0);
    const { bar } = held, lift = !bar || offer.clear && bar.over ? 0 : bar.el.getBoundingClientRect().height + bar.margin;
    const at = ({ top, under, above }) => top + (under ? lift : 0) + grown(above);
    const tops = held.boxes.map(at);
    const scrollerRect = scroller.getBoundingClientRect(), routeRect = route.getBoundingClientRect();
    const minHeight = checkFit || inObserver ? parseFloat(getComputedStyle(route).minHeight) : NaN;
    const self = scroller === route, nextRoom = self ? lift : Math.max(0, room + at(held) - (scrollerRect.top - routeRect.top));
    const delta = nextRoom - room;
    const fits = !self && scrollerRect.bottom + delta - routeRect.top < minHeight + 1;
    // Inside a ResizeObserver delivery, mutating `--exact-page-room` when the route fits its min-height (before or
    // after) can resize an observed `flex: 1` scroller at the same depth; defer it to `resizeFrame`, while keeping
    // tall-page room adjustments synchronous so scroll anchoring settles in the same frame.
    if (inObserver && (route.hasAttribute(FITS) || fits)) return;
    room = nextRoom;
    held.boxes.forEach(({ el }, i) => {
      const val = `${tops[i]}px`;
      if (el.style.getPropertyValue("--exact-page-top") !== val) el.style.setProperty("--exact-page-top", val);
    });
    const roomVal = `${room}px`;
    if (route.style.getPropertyValue("--exact-page-room") !== roomVal) route.style.setProperty("--exact-page-room", roomVal);
    if (checkFit) route.toggleAttribute(FITS, fits);
  };
  if (held.exactTop !== null) {
    // Initial positions follow directly from `measure()`, avoiding a second synchronous layout inside the commit (#3648).
    const { bar } = held, lift = !bar || offer.clear && bar.over ? 0 : bar.flow;
    const at0 = ({ top, under }) => top + (under ? lift : 0);
    room = Math.max(0, at0(held) - held.exactTop);
    for (const box of held.boxes) box.el.style.setProperty("--exact-page-top", `${at0(box)}px`);
    route.style.setProperty("--exact-page-room", `${room}px`);
  } else {
    route.style.setProperty("--exact-page-room", "0px");
    const cp = globalThis.__exactCommitPhase;
    if (cp && cp.getPhase() === cp.PHASE_POST_LAYOUT_WRITE) {
      cp.enqueuePostMeasure(() => { if (holding === offer) place?.(false); });
    } else {
      place(false);
    }
  }
  for (const { el } of held.boxes) {
    resized?.observe(el);
  }
}

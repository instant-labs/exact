import { pop, liveById, root } from "./routes.js";
import { live } from "./lists.js";
import { syncDocumentScrollLock } from "./scroll.js";
import { drop, inlineStyle, own } from "./inputs.js";
import { knowsPopoverOpen, openPopover } from "./facts.js";
import { closingDialogs, clearDialogExit, dismissing, leaveDialog, leavePopover, reopenPopover } from "./dismissal.js";
// The point a context menu asks its popover to open at (`contextAt`), until that opening places it (`placeOpening`).
const contextPoints = new WeakMap();
function placeAtPoint(p, [x, y]) {
  // Owned, so the wasm host's `style` op, which replaces the inline style, keeps the point.
  own(p, "--exact-context-x", `${x}px`);
  own(p, "--exact-context-y", `${y}px`);
  p.setAttribute("data-exact-context-point", "");
  p.toggleAttribute("data-exact-popover-lower", y > innerHeight / 2);
  p.exactAt ??= (p.addEventListener("toggle", (t) => {
    if (t.newState === "closed") {
      for (const axis of "xy") {
        drop(p, `--exact-context-${axis}`);
      }
      p.removeAttribute("data-exact-context-point");
      p.removeAttribute("data-exact-popover-lower");
    }
  }), true);
}
/** A context menu's popover, opened for the `contextmenu` event `e` (LLP 1021 §5.1): `find` answers `[popover, source]` when there is still one to open. It opens once the press that asked is over: a Mac's `contextmenu` comes with the button still down, and Firefox and WebKit take the release that follows, outside a popover just opened, for its light dismiss, so the menu never showed there. And it opens at the pointer (LLP 1115.000 D4.7): where the press was is left on the popover (`--exact-context-x`, `-y`) until it closes, for the page's sheet to place it by (neutral.css; the shell's own reads neither), and `data-exact-context-point` with it, which that sheet finds the popover by: a selector on `style` text is matched again at every inline style change. A menu key has no point, and its menu opens at its row. */
export function contextAt(e, find) {
  const open = () => {
    const [p, source] = find() ?? [];
    if (!p) {
      return;
    }
    if (e.clientX || e.clientY) {
      contextPoints.set(p, [e.clientX, e.clientY]);
    }
    try {
      p.showPopover({ source });
    } catch {}
    // One already open had no opening to place it, and moves to the point now; one whose opening was refused stays
    // where it was.
    const point = contextPoints.get(p);
    contextPoints.delete(p);
    if (point && openPopover(p)) {
      placeAtPoint(p, point);
    }
  }, ends = [
    "pointerup",
    "pointercancel",
    "mouseup"
  ], end = () => {
    for (const type of ends) {
      removeEventListener(type, end, true);
    }
    setTimeout(open);
  };
  if (!e.buttons) {
    return void setTimeout(open);
  }
  for (const type of ends) {
    addEventListener(type, end, true);
  }
}
// The dialogs `requestDialogExit` hears, each from its first opening; how many times each has opened, counted as its
// `open` attribute is added (by `showModal()`, `show()`, or a script setting the attribute, which fires no
// `beforetoggle`); that count for each `cancel` event as its dispatch began; and the tree roots (`document`, or a
// `ShadowRoot` a watched dialog moved into) whose capture `cancel` listener records it.
const dialogExitListeners = new WeakSet();
const dialogOpenings = new WeakMap();
const cancelOpenings = new WeakMap();
const cancelRoots = new WeakSet();
let openingWatch = null;
const isTreeRoot = (node) => node != null && (node === globalThis.document || node.nodeType === 9 || (node.nodeType === 11 && "host" in node));
function recordRootCancel(event) {
  if (dialogExitListeners.has(event.target)) cancelOpenings.set(event, openings(event.target));
}
function watchCancelRoot(root) {
  if (!isTreeRoot(root) || typeof root.addEventListener !== "function" || cancelRoots.has(root)) return;
  cancelRoots.add(root);
  root.addEventListener("cancel", recordRootCancel, true);
}
function countOpenings(records) {
  for (const r of records) {
    if (r.oldValue === null) {
      dialogOpenings.set(r.target, (dialogOpenings.get(r.target) ?? 0) + 1);
      watchCancelRoot(r.target.getRootNode());
    }
  }
}
function openings(dialog) {
  countOpenings(openingWatch.takeRecords());
  return dialogOpenings.get(dialog) ?? 0;
}
function watchDialogRoot(event) {
  watchCancelRoot(event.currentTarget.getRootNode());
}
function dispatchRoot(event) {
  for (const n of event.composedPath()) if (isTreeRoot(n)) return n;
  return null;
}
// When no watched root recorded this `cancel` (for instance, the dialog moved into a shadow root and `cancel` fired
// before its opening record or `beforetoggle` watched that root, a capture listener watched the root mid-dispatch, or
// the dialog is detached), record the opening on the dialog's capture path so `requestDialogExit` still matches it.
function recordDialogCancel(event) {
  const dialog = event.currentTarget;
  if (event.target !== dialog || cancelOpenings.has(event)) return;
  cancelOpenings.set(event, openings(dialog));
  watchCancelRoot(dispatchRoot(event));
}
function requestDialogExit(event) {
  const dialog = event.currentTarget;
  // A descendant's `cancel` (a file input's) asks nothing of the dialog. A listener before this one that closed the
  // dialog ended the opening the request was for, with its close watcher (HTML "close the dialog"), and the browser
  // leaves a reopened dialog open.
  if (event.target !== dialog || cancelOpenings.get(event) !== openings(dialog)) return;
  if (event.cancelable && !event.defaultPrevented && leaveDialog(dialog)) event.preventDefault();
}
/** Moves the authored exit's `cancel` listener behind the listeners `dialog` has, once a `cancel` action that can refuse
 * is bound. A dialog opened before that (a rendered page's, before adoption) hears the exit's listener first; moved, the
 * exit comes after the action, which keeps its own place among the page's listeners, so a refusal comes before the exit
 * starts, as on a dialog whose action was bound before it opened. */
export function moveDialogExitLast(dialog) {
  if (!dialogExitListeners.has(dialog)) return;
  dialog.removeEventListener("cancel", requestDialogExit);
  dialog.addEventListener("cancel", requestDialogExit);
}

function dialogCommand(event) {
  if (event.defaultPrevented || !event.cancelable) return;
  if (event.command === "close" && leaveDialog(event.currentTarget, event.source?.getAttribute("value") ?? undefined)) event.preventDefault();
  if (event.command === "show-modal" && closingDialogs.has(event.currentTarget)) clearDialogExit(event.currentTarget);
}

const authoredDialogObservers = new WeakMap();

/** A `dialog` whose runtime `role` became `"alertdialog"` with non-alert children keeps its authored box rather than alert styling. */
function markAuthoredAlertDialog(dialog) {
  const authored = dialog.getAttribute("role") === "alertdialog"
    && [...dialog.children].some((child) =>
      child.localName !== "button"
      && child.localName !== "input"
      && !child.hasAttribute("data-exact-text")
      && !child.hasAttribute("data-alertpart"));
  dialog.toggleAttribute("data-exact-authored-dialog", authored);
}

function unwatchAuthoredAlertDialog(dialog) {
  authoredDialogObservers.get(dialog)?.disconnect();
  authoredDialogObservers.delete(dialog);
  dialog.removeAttribute("data-exact-authored-dialog");
}

function watchAuthoredAlertDialog(dialog) {
  markAuthoredAlertDialog(dialog);
  if (authoredDialogObservers.has(dialog)) return;
  const observer = new MutationObserver(() => {
    if (dialog.open) markAuthoredAlertDialog(dialog);
    else unwatchAuthoredAlertDialog(dialog);
  });
  observer.observe(dialog, { attributes: true, attributeFilter: ["role"], childList: true });
  authoredDialogObservers.set(dialog, observer);
  dialog.addEventListener("close", () => unwatchAuthoredAlertDialog(dialog), { once: true });
}

// An `id` several live elements carry (HTML forbids it; a build refuses what it can see, LLP 1021) names the first in
// tree order, as `getElementById` takes it, and the journal says so, as on the native hosts.
function noteShared(method, id, say) {
  const carriers = [...document.querySelectorAll(`[id="${CSS.escape(id)}"]`)].filter(live).length;
  if (carriers > 1) say(`${method} "${id}": ${carriers} elements have that id; it names the first in tree order`);
}

let popoverOf;
const popoverMode = (el) => {
  if (popoverOf === undefined) popoverOf = Object.getOwnPropertyDescriptor(globalThis.HTMLElement?.prototype ?? {}, "popover")?.get ?? null;
  return popoverOf && el instanceof HTMLElement ? popoverOf.call(el) : el?.popover;
};

// A dialog stays in the top layer during its authored exit. Its native close then returns focus and fires the event.
export function modalCommand(element, id, method, say) {
  noteShared(method, id, say);
  if (element instanceof HTMLDialogElement) {
    if (method === "close") {
      if (!leaveDialog(element)) {
        element.close();
        syncDocumentScrollLock();
      }
    } else if (closingDialogs.has(element)) clearDialogExit(element);
    else if (!element.open) {
      watchAuthoredAlertDialog(element);
      // A dialog whose body is built when it is first needed (`defer`) shows once it is (host/web-js/document.js `lv`).
      const show = () => {
        if (!element.isConnected || element.open) return;
        element.showModal();
        syncDocumentScrollLock();
      };
      if (element.$deferred?.(show) ?? true) show();
    } else say(`showModal "${id}" ignored: dialog is already open`);
  } else if (popoverMode(element) != null && Element.prototype.getAttribute.call(element, "role") === "alertdialog") {
    if (method === "close") {
      element.hidePopover();
      syncDocumentScrollLock();
    } else if (!openPopover(element)) {
      element.showPopover();
      syncDocumentScrollLock();
    }
  } else if (method === "showModal") say(`showModal "${id}" refused: no dialog or alertdialog popover has that id`);
}

// HTML's methods and source, shared by both web targets (LLP 1021 §4).
export function popoverCommand(method, id, source, say) {
  noteShared(method, id, say);
  if (source != null) noteShared(`${method} source`, source, say);
  const pop = liveById(id), anchor = source == null ? null : liveById(source);
  if (!pop?.hasAttribute("popover")) {
    return say(`${method} "${id}" refused: no popover has that id`);
  }
  if (source != null && !anchor) {
    return say(`${method} "${id}" refused: no source has id "${source}"`);
  }
  // An opening held until its body's module arrives (document.js `lv`) shows it as far as the app is concerned, so hiding
  // or toggling it drops the hold; the platform's own hide of a popover it does not show does nothing.
  if ((method === "hidePopover" || method === "togglePopover") && pop.$hide?.()) {
    return;
  }
  if (method !== "hidePopover" && pop.hasAttribute("data-exact-anchor-inset")) warnAnchorInsets();
  try {
    pop[method](method === "hidePopover" || !anchor ? undefined : { source: anchor });
  } catch (e) {
    say(`${method} "${id}" refused: ${e.name}`);
  }
}
let supportsAnchorInsets;
function implicitAnchorWorks() {
  if (!globalThis.CSS?.supports?.("top", "anchor(bottom)") || !CSS.supports("position-anchor", "auto")
      || !CSS.supports("position-try-fallbacks", "flip-block") || !globalThis.HTMLElement?.prototype.showPopover
      || !document.body) return false;
  // CSS.supports can pass on a browser that ignores showPopover's source.
  const host = document.createElement("div");
  const shadow = host.attachShadow({ mode: "closed" });
  const source = document.createElement("div");
  const probe = document.createElement("div");
  source.style.cssText = "position:fixed;top:17px;height:1px;visibility:hidden";
  probe.style.cssText = "position:fixed;position-anchor:auto;inset:auto;top:anchor(bottom, 29px);margin:0;visibility:hidden";
  probe.popover = "manual";
  shadow.append(source, probe);
  document.body.append(host);
  try {
    probe.showPopover({ source });
    return Math.abs(probe.getBoundingClientRect().top - source.getBoundingClientRect().bottom) < 0.5;
  } catch (error) {
    if (!(error instanceof DOMException)) throw error;
    return false;
  } finally {
    host.remove();
  }
}

function warnAnchorInsets() {
  if (supportsAnchorInsets !== undefined) return;
  supportsAnchorInsets = implicitAnchorWorks();
  if (!supportsAnchorInsets) console.warn("popover-anchor-inset: this browser does not support implicit popover anchors with anchor() insets and flip-block");
}
/** LLP 1021 D2: a popover whose author wrote `left` or `top`, and no `position-area` (which CSS lets win, the insets then offsetting it in its cell), opens at that point, not at its invoker. Its insets are left on it as `--exact-inset-x`, `-y` while it is open (`auto` for an axis with none), marked `data-exact-inset-point` for the sheet to find, and again as they change; written away while it is open, or overruled by a `position-area`, `right` or `bottom`, they go, and its invoker places it again. They are for the page's sheet to place it by and to flip it the other way from the point where it does not fit, as a context menu at the pointer (neutral.css). Only where that sheet's `inset: auto` holds its other sides is a `left` or `top` the author's: the user agent's `inset: 0` writes all four, as does an author's `right` or `bottom`. */
function insetAt(p, open) {
  if (Element.prototype.hasAttribute.call(p, "data-exact-anchor-inset")) {
    warnAnchorInsets();
    return;
  }
  const style = inlineStyle(p);
  if (!open && style.getPropertyValue("--exact-context-x")) return;
  const set = (axis, v) => {
    if (style.getPropertyValue(`--exact-inset-${axis}`) !== v) {
      v ? style.setProperty(`--exact-inset-${axis}`, v) : style.removeProperty(`--exact-inset-${axis}`);
    }
    if (axis === "x") Element.prototype.toggleAttribute.call(p, "data-exact-inset-point", !!v);
  }, has = (v) => !!v && v !== "auto", area = style.getPropertyValue("position-area"), hasArea = !!area && area !== "none";
  /* open, an anchored box's computed insets are where it was placed, so its author's are read from its own style; closed, the computed ones are what was written, the sheet's `inset: auto` among them, unless its sheet lays it out before it opens: CSSOM resolves a positioned box's insets to used values (https://drafts.csswg.org/cssom/#resolved-values), so there a side counts when its own style writes it or `data-exact-inset` names it, which the build writes for the sides Contract gave an inset (a class holds them on the JS target) */
  const computed = getComputedStyle(p), rtl = computed.direction === "rtl";
  const logical = (side) => side === "left" ? (rtl ? ["insetInlineEnd", "inset-inline-end"] : ["insetInlineStart", "inset-inline-start"])
    : side === "right" ? (rtl ? ["insetInlineStart", "inset-inline-start"] : ["insetInlineEnd", "inset-inline-end"]) : null;
  const own = (side) => style[side] || (logical(side) ? style[logical(side)[0]] : "");
  if (open) {
    if (!p.exactInsetOn && !p.exactInsetAuthor) {
      return;
    }
    const left = own("left"), top = style.top, right = own("right"), bottom = style.bottom;
    const edge = !hasArea && (has(right) || has(bottom) || (p.exactInsetAuthor && !p.exactInsetInline));
    const on = !edge && !hasArea && (has(left) || has(top));
    set("x", on ? left || "auto" : "");
    set("y", on ? top || "auto" : "");
    Element.prototype.toggleAttribute.call(p, "data-exact-inset-author", edge);
    return;
  }
  const said = Element.prototype.getAttribute.call(p, "data-exact-inset")?.split(" ") ?? [];
  const written = (side) => own(side) || (said.includes(side) || (logical(side) && said.includes(logical(side)[1])) ? computed[side] : "auto");
  const { left, top, right, bottom } = computed.position !== "static" && Element.prototype.checkVisibility.call(p)
    ? { left: written("left"), top: written("top"), right: written("right"), bottom: written("bottom") } : computed;
  const uaZero = left === "0px" && top === "0px" && right === "0px" && bottom === "0px"
    && !has(own("left")) && !has(style.top) && !has(own("right")) && !has(style.bottom);
  p.exactInsetAuthor = !uaZero && (right !== "auto" || bottom !== "auto") && !hasArea;
  p.exactInsetInline = has(own("right")) || has(style.bottom);
  p.exactInsetOn = !uaZero && !p.exactInsetAuthor && !(left === "auto" && top === "auto") && !hasArea;
  set("x", p.exactInsetOn ? left : "");
  set("y", p.exactInsetOn ? top : "");
  Element.prototype.toggleAttribute.call(p, "data-exact-inset-author", p.exactInsetAuthor);
  p.exactInset ??= (EventTarget.prototype.addEventListener.call(p, "toggle", (t) => {
    if (t.newState === "closed") {
      p.exactInsetOn = false;
      p.exactInsetAuthor = false;
      p.exactInsetInline = false;
      set("x", "");
      set("y", "");
      Element.prototype.removeAttribute.call(p, "data-exact-inset-author");
    }
  }), new MutationObserver(() => {
    if (openPopover(p)) {
      insetAt(p, true);
    }
  }).observe(p, {
    attributes: true,
    attributeFilter: ["style"]
  }), true);
}
const popoverSources = new WeakMap();
/** What opened popover `pop` last (its `beforetoggle`'s source): a menu's invoker, for menu-rows.js. */ export const popoverSource = (pop) => popoverSources.get(pop) ?? null;
// As popover `pop` opens from `source`: an exit it still plays ends, and it is placed (`placePopovers`).
function placeOpening(pop, source) {
  reopenPopover(pop);
  const point = contextPoints.get(pop);
  if (point) {
    contextPoints.delete(pop);
    placeAtPoint(pop, point);
  }
  popoverSources.set(pop, source);
  Element.prototype.toggleAttribute.call(pop, "data-exact-chooser", !!(source && Element.prototype.checkVisibility.call(source)) && Element.prototype.getAttribute.call(pop, "role") === "alertdialog" && !Element.prototype.querySelector.call(pop, ":scope > [data-exact-text], input"));
  if (!inlineStyle(pop).getPropertyValue("--exact-context-x")) {
    const anchorY = source ? Element.prototype.getBoundingClientRect.call(source).bottom : 0;
    Element.prototype.toggleAttribute.call(pop, "data-exact-popover-lower", anchorY > innerHeight / 2);
  }
  insetAt(pop);
}
// The opening of each popover still playing its exit, until it is certain.
const leavingOpenings = new WeakMap();
// The last of a leaving popover's `beforetoggle` listeners as it opens, so that it places it once none refused it.
function placeWhenCertain(e) {
  const pop = e.currentTarget, opening = leavingOpenings.get(pop);
  if (opening?.event !== e) return;
  leavingOpenings.delete(pop);
  if (!e.defaultPrevented) placeOpening(pop, opening.source);
}
/** Keeps each popover's source as it opens, marks a chooser, places a popover opened at a point and plays a dismissed
 * popover's exit (dismissal.js), where `say` journals a browser that cannot. The wasm host's glue.js calls it, and a JS
 * target page whose plan has a dialog, a menu or a popover, or which has a page module (host/web-js/build.mjs): another
 * page has no popover in its root, and its bundle drops this (LLP 1047.002 D1). Once per page: a second call adds
 * nothing. */
let placing = false;
export function placePopovers(say = () => {}) {
  if (placing) return;
  placing = true;
  globalThis.document?.addEventListener?.("beforetoggle", (e) => {
    if (e.target.localName === "dialog") {
      if (e.newState === "open") {
        watchAuthoredAlertDialog(e.target);
        if (!dialogExitListeners.has(e.target)) {
          e.target.addEventListener("beforetoggle", watchDialogRoot, true);
          e.target.addEventListener("cancel", recordDialogCancel, true);
          e.target.addEventListener("cancel", requestDialogExit);
          dialogExitListeners.add(e.target);
          (openingWatch ??= new MutationObserver(countOpenings)).observe(e.target, { attributeFilter: ["open"], attributeOldValue: true });
          e.target.addEventListener("command", dialogCommand);
        }
      } else {
        unwatchAuthoredAlertDialog(e.target);
        if (closingDialogs.has(e.target)) clearDialogExit(e.target);
      }
    }
    if (Element.prototype.hasAttribute.call(e.target, "popover") && e.newState === "open") {
      const pop = e.target, source = e.source ?? null;
      if (!dismissing(pop)) {
        placeOpening(pop, source);
      } else {
        // Still playing its exit, it plays on until its opening is certain: its own listeners, which come before
        // `placeWhenCertain`, may refuse it. One that stops the event skips that too: the browser then opens it still
        // playing, and live, as the sheet holds it inert only while closed, and its `toggle` places it.
        leavingOpenings.set(pop, { event: e, source });
        EventTarget.prototype.removeEventListener.call(pop, "beforetoggle", placeWhenCertain);
        EventTarget.prototype.addEventListener.call(pop, "beforetoggle", placeWhenCertain);
      }
    } else if (Element.prototype.hasAttribute.call(e.target, "popover") && e.newState === "closed") {
      leavingOpenings.delete(e.target);
      if (dismissing(e.target) && openPopover(e.target)) reopenPopover(e.target);
      leavePopover(e.target, say);
      Element.prototype.removeAttribute.call(e.target, "data-exact-popover-lower");
    }
    // a chooser (LLP 1021) its invoker opened, the invoker still shown: neutral.css draws it there, as a menu
  }, true);
  // A leaving popover opened with its `beforetoggle` stopped (before `placeWhenCertain`, or in window capture before
  // document capture) is placed as its `toggle` comes, ahead of the window's other listeners (menu-rows.js is
  // installed after this), which then find it live and placed.
  globalThis.addEventListener?.("toggle", (e) => {
    const pop = e.target;
    if (!(pop instanceof Element) || !Element.prototype.hasAttribute.call(pop, "popover")) return;
    const opening = leavingOpenings.get(pop);
    leavingOpenings.delete(pop);
    if (!openPopover(pop)) return;
    if (dismissing(pop)) placeOpening(pop, opening?.source ?? e.source ?? null);
  }, true);
  watchCancelRoot(globalThis.document);
}
function popoverObservation(root) {
  const modal = [...root.querySelectorAll("dialog:modal")].sort((a, b) => (a.exactOpened ?? 0) - (b.exactOpened ?? 0)).at(-1);
  const alert = modal?.getAttribute("role") === "alertdialog";
  const pop = alert ? modal : (knowsPopoverOpen() ? [...root.querySelectorAll("[popover]:popover-open")] : []).at(-1), source = pop && popoverSources.get(pop);
  const id = (el) => globalThis.exact?.viewId?.(el) ?? Number(el.dataset.view);
  return pop ? {
    ...(alert ? { kind: "confirmation" } : {}),
    phase: "open",
    popover: id(pop),
    source: source ? id(source) : null
  } : null;
}
export { popoverObservation };

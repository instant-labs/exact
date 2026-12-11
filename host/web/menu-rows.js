// LLP 1021, exact2's menu rule (theme2 2026-10-21 19:47, 22:05): a popover a
// row of a menu (`role="menu"`) opens, other than the menu itself or a
// submenu (itself a menu), is opened as if by the menu's own invoker
// (`showPopover({ source })`): HTML would nest it in the menu, and the menu
// closing as its row is chosen would take it along. The menu's invoker is
// what opened it: the button, or the node a context menu opened on, as the
// menu's `beforetoggle` said (navigation.js `popoverSource`). A popover
// written inside the menu stays nested by where it is (HTML), whatever its
// source. It also closes a popover whose control left the screen, or that
// a document's move to another page leaves behind, marks the button that
// opened a popover while the popover is open, and gives a menu's rows the
// `menuitem` role (below). Loaded after the first paint
// (glue.js); the JS target's page imports it at boot when its plan has a
// dialog, a menu or a popover (host/web-js/build.mjs `dialogs.flag`). A page
// rendered ahead loads either when it activates, so a menu may already be
// open.
import { inertAncestor, knowsPopoverOpen, live, navigation, openPopover, popoverSource, routeInactive, menuItemSelector, menuRowFocusable, syncMenuItem } from "./navigation.js";

// Written false on the JS target when the plan has no menu, tablist or chooser (glue.mjs `stageHostGlue`, LLP 1047.002 D4.2).
const ROVING = true;

/** HTML's popover commands, and what each does. */
const POPOVER_COMMANDS = new Map([["show-popover", "show"], ["hide-popover", "hide"], ["toggle-popover", "toggle"]]);

/** The popover `row` invokes, as HTML resolves it, with what to do: by `commandfor` when it names an
 * element (a popover command on an HTML element; its `command` lowercased), else by `popovertarget`. None
 * for anything else (a dialog's command, a custom one, a button of a form that isn't `type="button"`),
 * which keeps HTML's own activation. Whether the target is a popover is read when it's acted on. */
function invoked(row) {
  if (row.form && row.getAttribute("type")?.toLowerCase() !== "button") return null;
  const commanded = document.getElementById(row.getAttribute("commandfor") || "");
  if (commanded) {
    const command = (row.getAttribute("command") ?? "").toLowerCase();
    const action = POPOVER_COMMANDS.get(command);
    return action && commanded instanceof HTMLElement ? { target: commanded, command, action } : null;
  }
  const target = document.getElementById(row.getAttribute("popovertarget") || "");
  const action = (row.getAttribute("popovertargetaction") ?? "").toLowerCase();
  return target?.hasAttribute("popover") ? { target, command: null, action: ["show", "hide"].includes(action) ? action : "toggle" } : null;
}

/** What opened `menu`, past any submenu: the button or node the outermost menu came from. */
function opener(menu) {
  let source = popoverSource(menu);
  for (let seen = new Set([menu]), outer; source && (outer = source.closest('[popover][role="menu"]')) && !seen.has(outer); seen.add(outer)) source = popoverSource(outer);
  return source;
}

/** Does what `row` invokes now (a popover's command, as at the click if it names none now), as HTML would,
 * but opens a popover that is no menu from its menu's own invoker. */
function act(row, menu, clicked) {
  if (!row.isConnected || row.matches(":disabled") || row.closest('[popover][role="menu"]') !== menu) return;
  const { target, command, action } = invoked(row) ?? clicked;
  try {
    // A command's event first, which its listeners may cancel (HTML's `command` event); whether the
    // target is a popover, and there, is read after it.
    if (command !== null && typeof CommandEvent === "function" && !target.dispatchEvent(new CommandEvent("command", { command, source: row, cancelable: true }))) return;
    if (!target.isConnected || !target.hasAttribute("popover")) return;
    const open = openPopover(target);
    if (action === "hide" || action === "toggle" && open) { if (open) target.hidePopover(); return; }
    if (open) return;
    const nested = target === menu || target.getAttribute("role") === "menu"; // a submenu, nested as HTML nests it
    const source = nested ? row : opener(menu);
    target.showPopover({ source: source?.isConnected ? source : undefined });
  } catch {}
}

function menuItems(scope) {
  if (Element.prototype.matches.call(scope, menuItemSelector)) syncMenuItem(scope);
  for (const el of Element.prototype.querySelectorAll.call(scope, menuItemSelector)) syncMenuItem(el);
}

/** Installs the rule on the document, once. */
function menuRows() {
  if (globalThis.exactMenuRows) return;
  globalThis.exactMenuRows = true;
  // Prototype accessors so `<form>` controls named after DOM properties cannot shadow them.
  const isConnectedOf = Object.getOwnPropertyDescriptor(Node.prototype, "isConnected")?.get;
  const nodeTypeOf = Object.getOwnPropertyDescriptor(Node.prototype, "nodeType")?.get;
  const popoverOf = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "popover")?.get;
  const connected = el => !!(el && (isConnectedOf ? isConnectedOf.call(el) : el.isConnected));
  const hasAttr = (el, name) => Element.prototype.hasAttribute.call(el, name);
  const removeAttr = (el, name) => Element.prototype.removeAttribute.call(el, name);
  const matches = (el, sel) => Element.prototype.matches.call(el, sel);
  const contains = (a, b) => Node.prototype.contains.call(a, b);
  const checkVis = (el, opts) => Element.prototype.checkVisibility.call(el, opts);
  const hidePop = el => HTMLElement.prototype.hidePopover.call(el);
  menuItems(document.documentElement);
  // What a commit adds or re-roles, as it lands: a row added to a menu, a box that becomes a menu, a link losing its `href`.
  const items = new MutationObserver(records => {
    for (const r of records) {
      if (r.type === "attributes") menuItems(r.target);
      else for (const n of r.addedNodes) if ((nodeTypeOf ? nodeTypeOf.call(n) : n.nodeType) === Node.ELEMENT_NODE && connected(n)) menuItems(n);
    }
    items.takeRecords();
  });
  items.observe(document.documentElement, { subtree: true, childList: true, attributeFilter: ["role", "href", "popover"] });
  addEventListener("click", e => {
    if (globalThis.exact?.strayClick?.(e)) return; // the input glue swallows it: a lift off the target the touch began on
    const row = e.target.closest?.("button[popovertarget], button[commandfor]");
    const menu = row?.closest('[popover][role="menu"]');
    // Only a row that opens a popover at the click: every other keeps HTML's own activation (a press
    // retargeting a row between a popover and anything else acts on what it named at the click).
    // And one that would close its popover (a hide, a toggle of an open one) nests nothing: HTML's too.
    const clicked = menu ? invoked(row) : null;
    if (!clicked || clicked.action === "hide" || clicked.action === "toggle" && openPopover(clicked.target)) return;
    // HTML would act on what the row names before its own press; this acts after it, on the popover it names then.
    e.preventDefault();
    setTimeout(() => act(row, menu, clicked));
  }, true);
  // An open popover belongs to the screen of the control that opened it (its `beforetoggle` source, navigation.js
  // `popoverSource`), as UIKit dismisses a menu with the screen that presented it: when that control leaves the page
  // or is no longer shown (its route popped, or switched away from), the popover closes. One whose own show hid that
  // control, by closing the popover that held it, stays open, as in HTML and on macOS (MenusMac.swift `showNow`).
  // HTML ties a popover's life to its own element only, so this is the one place that says it; while any is open,
  // each frame looks. A popover removed while open is dismissed there too, since HTML's removing steps hide it with no
  // `toggle`.
  // A page with no navigation root is a document (LLP 1115.000 D4.3), and a browser's load of another page shows no
  // open popover: when the page moves to another path, the popovers a light dismiss closes (`auto` and `hint`, a menu
  // among them) close, whatever opened them. A `manual` one is closed by its own controls alone, and a move to
  // another query or fragment of the page closes none.
  const opened = new Map(); // popover -> the control that opened it, null for one only its page closes
  const pages = new WeakMap(); // popover -> the page it opened on, or was first seen open on
  // The history entry's path, or null until the router has written an entry; a trailing slash names the same page.
  // A popover seen before then is on the page the browser was served, whose path is compared as the router writes
  // it: its canonical form escapes more than a browser's does (`|`, in WebKit).
  const path = url => url.split(/[?#]/)[0].replace(/(?!^)\/+$/, "");
  const served = location.pathname;
  const page = () => navigation.entry ? path(navigation.entry.url) : null;
  const dismissable = pop => { const mode = popoverOf ? popoverOf.call(pop) : pop.popover; return mode === "auto" || mode === "hint"; }; // a dialog's `popover` is null
  const left = (pop, at) => {
    const seen = pages.get(pop), was = seen === null ? path(navigation.canonical(served)) : seen;
    if (at === null) return false;
    pages.set(pop, at);
    return was !== at && was !== undefined && dismissable(pop) && !document.querySelector("[navigationBack]");
  };
  const focus = new WeakMap();
  // A menu a pointer opens shows no highlight until the pointer or a key moves it, as NSMenu and UIMenu (LLP 1115):
  // the row it focuses waits under the menu's `data-exact-quiet`, which holds the wash back (neutral.css) and has
  // the keys start from no row (input-glue.js, which lifts it as the pointer or a key shows the highlight); it also
  // goes when the focus moves or the menu closes. A focus its author set as the menu opened keeps its highlight.
  // Whether the keyboard opened it is the heuristic under `:focus-visible`: the last of a key and a pointer to go
  // down, a click the browser made with no pointer (assistive technology's: its `detail` is 0) counting as a key;
  // with none heard yet (a menu open before this loaded, below), the focused control's own `:focus-visible`.
  // Only a wash is held back, so a row the sheet does not wash (one with no button style, any row under forced
  // colors) never waits: its highlight is the browser's ring, which Firefox does not turn on for a key that moves
  // no focus.
  let focused = document.activeElement, keyboard;
  addEventListener("keydown", e => {
    keyboard = true;
    // A pointer-opened quiet menu has no highlighted row yet: Enter and Space choose nothing until a row is highlighted.
    if (!e.defaultPrevented && !e.isComposing && e.keyCode !== 229 && e.key !== "Process" && !e.metaKey && !e.ctrlKey && !e.altKey
        && (e.key === "Enter" || e.key === " ") && e.target instanceof Element) {
      const menu = Element.prototype.closest.call(e.target, '[popover][role="menu"][data-exact-quiet]');
      if (menu && contains(menu, e.target) && !matches(e.target, "input, textarea, select, [contenteditable]")) e.preventDefault();
    }
  }, true);
  addEventListener("pointerdown", () => { keyboard = false; }, true);
  addEventListener("click", e => { if (e.isTrusted && e.detail === 0) keyboard = true; }, true);
  const quietOpening = () => !(keyboard ?? document.activeElement?.matches(":focus-visible")) && !matchMedia("(forced-colors: active)").matches;
  addEventListener("focusin", e => {
    if (e.target === focused) return; // the window coming back focuses the same element again
    focused = e.target;
    for (const pop of opened.keys()) {
      removeAttr(pop, "data-exact-quiet");
      // If focus already left a closing menu (e.g. the browser returned it to the invoker),
      // do not restore it again later when `sweep` or `toggle` runs after an explicit `blur()`.
      const state = focus.get(pop);
      if (state?.restore && !contains(pop, e.target)) state.restore = false;
    }
  }, true);
  const usable = el => connected(el) && !matches(el, ":disabled")
    && Element.prototype.closest.call(el, '[aria-disabled="true"], [aria-disabled="false"]')?.getAttribute("aria-disabled") !== "true"
    && !inertAncestor(el) && checkVis(el, { visibilityProperty: true });
  const claimOf = pop => { const c = globalThis.exact?.menuArrow?.get(pop); return c && c.opened === pop.exactOpened ? c : null; };
  // Each popover being shown from a source still shown, until its show has opened it: what that show closes fires
  // its `beforetoggle` first. One whose show hid its source, by closing a popover holding it, is spared that loss
  // (`kept`).
  const showing = new Map(), spared = new WeakSet();
  addEventListener("beforetoggle", e => {
    const menu = e.target;
    if (e.newState === "open") {
      spared.delete(menu);
      const source = e.source;
      if (source && sourceShown(source, menu)) {
        showing.set(menu, source);
        setTimeout(() => { if (showing.get(menu) === source) showing.delete(menu); }); // a show its checks refused
      }
    } else {
      showing.delete(menu);
      for (const [pop, source] of showing) {
        if (openPopover(pop)) showing.delete(pop);
        else if (contains(menu, source)) { spared.add(pop); showing.delete(pop); }
      }
    }
    if (e.newState === "open" && dismissable(menu)) pages.set(menu, page()); // as it opens: its `toggle` can come after the page has moved
    if (!matches(menu, '[popover][role="menu"]')) return;
    if (e.newState === "open") {
      if (ROVING) globalThis.exact?.menuArrow?.delete(menu);
      focus.set(menu, { before: document.activeElement, source: e.source, quiet: quietOpening() });
    } else {
      const state = focus.get(menu);
      if (state) state.restore = contains(menu, document.activeElement);
    }
  }, true);
  const menuFocus = (menu, open) => {
    if (!open) {
      removeAttr(menu, "data-exact-quiet");
      if (ROVING) globalThis.exact?.menuArrow?.delete(menu);
    }
    const state = focus.get(menu);
    if (!state) return;
    const at = document.activeElement;
    if (open) {
      const claim = ROVING ? claimOf(menu) : null;
      if (ROVING) globalThis.exact?.menuArrow?.delete(menu);
      // An authored autofocus or focus handler owns the focus it set while the menu opened;
      // for an arrow opening, enter only while the original invoker still holds focus.
      if (ROVING && claim) {
        if (!claim.isTop() || at !== claim.invoker || contains(menu, at)) return;
        state.before = claim.invoker;
      } else if (contains(menu, at) || ![document.body, state.before, state.source].includes(at)) return;
      const items = Element.prototype.querySelectorAll.call(menu, 'button, a[href], [role^="menuitem"]');
      const eligible = el => Element.prototype.closest.call(el, '[role="menu"]') === menu && usable(el) && menuRowFocusable(el);
      const rev = ROVING && claim?.end === -1;
      let row = null;
      for (let i = rev ? items.length - 1 : 0; rev ? i >= 0 : i < items.length; i += rev ? -1 : 1) {
        const candidate = items[i];
        if (!eligible(candidate)) continue;
        candidate.focus({ preventScroll: true });
        if (document.activeElement !== at) { row = candidate; break; }
      }
      if (row) {
        if (ROVING && claim && document.activeElement === row) claim.reveal(menu, row);
        Element.prototype.toggleAttribute.call(menu, "data-exact-quiet", !(ROVING && claim) && state.quiet && document.activeElement === row && matches(row, "button[data-button-style]"));
      } else {
        state.tabindex = Element.prototype.getAttribute.call(menu, "tabindex");
        if (state.tabindex === null) menu.tabIndex = -1;
        menu.focus({ preventScroll: true });
      }
    } else {
      focus.delete(menu);
      if (state.tabindex === null) removeAttr(menu, "tabindex");
      // Light dismissal can already have focused another control; leave that focus where it landed.
      if (!state.restore || at !== document.body && !contains(menu, at)) return;
      for (const target of [state.source, state.before]) {
        if (!usable(target)) continue;
        target.focus({ preventScroll: true });
        // A context menu's source may be visible without being focusable.
        if (document.activeElement !== at) break;
      }
    }
  };
  // While its popover is open a button stays pressed (neutral.css reads the mark as it reads a press); not for a
  // context menu, which the Mac opens on a button without highlighting it. A popover hidden and shown again from
  // another button in one task fires a single `toggle`, open to open, which moves the mark; a button two open popovers
  // marked keeps it until both close.
  const marks = (pop, source) => matches(source, "button") && !hasAttr(pop, "data-exact-context-point");
  const forget = pop => {
    const source = opened.get(pop);
    opened.delete(pop);
    if (source && ![...opened].some(([p, s]) => s === source && marks(p, s))) removeAttr(source, "data-exact-open");
  };
  // An anchor-inset popover stays open while its source stays live in an active route
  // (authored `visibility: hidden`, `display: none`, or `inert` do not dismiss it);
  // ordinary popovers keep the existing visibility check, under which a source in a popover closed and still drawn
  // for its exit (navigation/dismissal.js) is hidden.
  const sourceShown = (source, pop) => {
    if (!hasAttr(pop, "data-exact-anchor-inset")) {
      const leaving = Element.prototype.closest.call(source, "[popover][data-exact-dismissing]:not(dialog)");
      return checkVis(source, { visibilityProperty: true }) && !(leaving && !openPopover(leaving));
    }
    return connected(source) && live(source) && !routeInactive(source);
  };
  // One spared the hiding its own show caused still closes when its source is removed or leaves its route, and
  // closes as any other once its source has shown again.
  const kept = (source, pop) => {
    if (sourceShown(source, pop)) { spared.delete(pop); return true; }
    return spared.has(pop) && connected(source) && live(source) && !routeInactive(source);
  };
  let sweeping = false;
  const sweep = () => {
    const at = page();
    for (const [pop, source] of opened) {
      if (!connected(pop) || !openPopover(pop)) {
        const state = focus.get(pop);
        // Removal resets activeElement to body before the sweep can read it.
        if (state) state.restore ??= contains(pop, focused);
        menuFocus(pop, false);
        forget(pop);
      } else if (source && !kept(source, pop) || left(pop, at)) {
        hidePop(pop); // its `toggle` forgets it
      }
    }
    sweeping = opened.size > 0;
    if (sweeping) requestAnimationFrame(sweep);
  };
  const toggled = (pop, open, source = popoverSource(pop)) => {
    menuFocus(pop, open);
    forget(pop);
    if (!open || !source && !focus.has(pop) && !dismissable(pop)) return;
    if (source && marks(pop, source)) source.setAttribute("data-exact-open", "");
    opened.set(pop, source);
    if (!sweeping) { sweeping = true; requestAnimationFrame(sweep); }
  };
  addEventListener("toggle", e => toggled(e.target, e.newState === "open"), true);
  // A page rendered ahead opens a popover before its runtime, and so this, has loaded (opening a menu starts the
  // runtime: capture.js, document-glue.js): its events went unheard. Its source is the focused control that names it,
  // and a menu takes the focus now if it is still where the menu opened.
  for (const pop of knowsPopoverOpen() ? document.querySelectorAll("[popover]:popover-open") : []) {
    const at = document.activeElement ?? document.body;
    const source = popoverSource(pop) ?? (pop.id && [Element.prototype.getAttribute.call(at, "popovertarget"), Element.prototype.getAttribute.call(at, "commandfor")].includes(pop.id) ? at : null);
    const claim = ROVING ? claimOf(pop) : null;
    pages.set(pop, page());
    // Wait for the browser's queued opening `toggle` so focusing a row that closes the menu never coalesces `closed->open`.
    if (ROVING && claim?.pending) {
      if (matches(pop, '[role="menu"]')) focus.set(pop, { before: contains(pop, at) ? claim.invoker : at, source, quiet: false });
      continue;
    }
    if (matches(pop, '[role="menu"]') && (ROVING && claim ? at === claim.invoker : at === document.body || at === source))
      focus.set(pop, { before: ROVING && claim ? claim.invoker : at, source, quiet: ROVING && claim ? false : quietOpening() });
    else if (ROVING) globalThis.exact?.menuArrow?.delete(pop);
    toggled(pop, true, source);
  }
  // Bridge menu arrow navigation before after-paint input-glue.js installs (`exact.strayClick`), so pressing
  // ArrowDown/ArrowUp/Home/End inside a menu that woke a rendered page moves focus immediately instead of dropping.
  if (ROVING) document.addEventListener("keydown", e => {
    if (globalThis.exact?.strayClick || e.defaultPrevented || e.isComposing || e.keyCode === 229 || e.key === "Process" || e.metaKey || e.ctrlKey || e.altKey) return;
    if (!/^(Arrow(Up|Down)|Home|End)$/.test(e.key)) return;
    const el = e.target, root = document.getElementById("exact-root");
    if (!(el instanceof Element) || !root || !contains(root, el) || matches(el, "input, textarea, select, [contenteditable]")) return;
    const menu = Element.prototype.closest.call(el, '[role="menu"]');
    if (!menu || !contains(root, menu)) return;
    const all = [...Element.prototype.querySelectorAll.call(menu, 'button, a[href], [role^="menuitem"]')].filter(n => Element.prototype.closest.call(n, '[role="menu"]') === menu);
    const ok = all.filter(n => usable(n) && menuRowFocusable(n));
    const quiet = hasAttr(menu, "data-exact-quiet");
    if (!quiet && !all.includes(el)) return;
    const step = e.key === "ArrowDown" ? 1 : e.key === "ArrowUp" ? -1 : 0;
    const rows = all.filter(n => n === el || ok.includes(n));
    const next = quiet ? ok.at(e.key === "ArrowDown" || e.key === "Home" ? 0 : -1)
      : step ? rows[(rows.indexOf(el) + step + rows.length) % rows.length]
      : e.key === "Home" ? ok[0] ?? el : ok.at(-1) ?? el;
    if (!next) return;
    e.preventDefault();
    if (next !== el) next.focus();
    if (document.activeElement === next) removeAttr(menu, "data-exact-quiet");
  });
}

(globalThis.exact ??= {}).menuRows = menuRows;

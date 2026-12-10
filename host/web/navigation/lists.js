// Prototype accessors so `<form>` controls named after DOM properties cannot shadow them in browser walks.
let hasEl, hasFn, getEl, getFn, matchEl, matchFn, childEl, childrenGet;
let parentElCtor, parentElGet, parentNodeCtor, parentNodeGet, nodeTypeCtor, nodeTypeGet;
export const hasAttr = (el, name) => {
  if (!el) return false;
  const E = globalThis.Element;
  if (E && el instanceof E) {
    if (hasEl !== E) { hasEl = E; hasFn = E.prototype?.hasAttribute ?? null; }
    if (hasFn) return hasFn.call(el, name);
  }
  return !!el.hasAttribute?.(name);
};
export const getAttr = (el, name) => {
  if (!el) return null;
  const E = globalThis.Element;
  if (E && el instanceof E) {
    if (getEl !== E) { getEl = E; getFn = E.prototype?.getAttribute ?? null; }
    if (getFn) return getFn.call(el, name);
  }
  return el.getAttribute?.(name) ?? null;
};
const matchesEl = (el, sel) => {
  if (!el) return false;
  const E = globalThis.Element;
  if (E && el instanceof E) {
    if (matchEl !== E) { matchEl = E; matchFn = E.prototype?.matches ?? null; }
    if (matchFn) return matchFn.call(el, sel);
  }
  return !!el.matches?.(sel);
};
const parentEl = (el) => {
  if (!el) return null;
  const N = globalThis.Node;
  if (N && el instanceof N) {
    if (parentElCtor !== N) { parentElCtor = N; parentElGet = N.prototype ? (Object.getOwnPropertyDescriptor(N.prototype, "parentElement")?.get ?? null) : null; }
    if (parentElGet) return parentElGet.call(el);
  }
  return el.parentElement ?? null;
};
export const childrenOf = (el) => {
  if (!el) return [];
  const E = globalThis.Element;
  if (E && el instanceof E) {
    if (childEl !== E) { childEl = E; childrenGet = E.prototype ? (Object.getOwnPropertyDescriptor(E.prototype, "children")?.get ?? null) : null; }
    if (childrenGet) return childrenGet.call(el);
  }
  return el.children ?? [];
};
const parentNodeOf = (el) => {
  if (!el) return null;
  const N = globalThis.Node;
  if (N && el instanceof N) {
    if (parentNodeCtor !== N) { parentNodeCtor = N; parentNodeGet = N.prototype ? (Object.getOwnPropertyDescriptor(N.prototype, "parentNode")?.get ?? null) : null; }
    if (parentNodeGet) return parentNodeGet.call(el);
  }
  return el.parentNode ?? null;
};
const nodeTypeOf = (el) => {
  if (!el) return 0;
  const N = globalThis.Node;
  if (N && el instanceof N) {
    if (nodeTypeCtor !== N) { nodeTypeCtor = N; nodeTypeGet = N.prototype ? (Object.getOwnPropertyDescriptor(N.prototype, "nodeType")?.get ?? null) : null; }
    if (nodeTypeGet) return nodeTypeGet.call(el);
  }
  return el.nodeType ?? 0;
};
// A view presence is taking out (presence-glue.js `exit`), or a removed popover playing the exit it began as it closed
// (dismissal.js), is no input of the projection: it keeps what the last projection wrote until it is removed.
// Attribute and parent walks also work in the server renderer's DOM.
export const leaving = (el) => hasAttr(el, "data-exiting");
/** Marks `el` leaving: it takes no input, no accessibility, no focus and no ids, so a view re-created with the same key
 * while it leaves is the only one with its names. The focus leaving it still names the ids it had (`exactExitId`). */
export function markLeaving(el) {
  el.setAttribute("data-exiting", "");
  el.setAttribute("aria-hidden", "true");
  el.inert = true;
  for (const n of [el, ...el.querySelectorAll("[id]")]) { n.exactExitId = n.id; n.removeAttribute("id"); }
  el.addEventListener("focusout", (event) => event.stopPropagation());
}
export const live = (el) => {
  for (let n = el; n; n = parentEl(n)) {
    if (leaving(n)) {
      return false;
    }
  }
  return true;
};
export const listRow = (el) => [...el.children].find((c) => !leaving(c));
export function viewChildren(el) {
  return [...el?.children ?? []].flatMap((c) => hasAttr(c, "data-exact-list-item") ? [listRow(c)].filter(Boolean) : [c]);
}
export const liveChildren = (el) => viewChildren(el).filter((child) => !leaving(child));
// Semantic list items keep the row's own element and contribute no layout box.
export function viewParent(el) {
  const p = parentEl(el);
  return hasAttr(p, "data-exact-list-item") ? parentEl(p) : p;
}
export const listOwner = (p) => p?.$listOwner ?? (p?.hasAttribute?.("data-exact-list") ? p : null);
const concreteRole = /^(?:alert|alertdialog|application|article|banner|blockquote|button|caption|cell|checkbox|code|columnheader|combobox|comment|complementary|contentinfo|definition|deletion|dialog|directory|doc-abstract|doc-acknowledgments|doc-afterword|doc-appendix|doc-backlink|doc-biblioentry|doc-bibliography|doc-biblioref|doc-chapter|doc-colophon|doc-conclusion|doc-cover|doc-credit|doc-credits|doc-dedication|doc-endnote|doc-endnotes|doc-epigraph|doc-epilogue|doc-errata|doc-example|doc-footnote|doc-foreword|doc-glossary|doc-glossref|doc-index|doc-introduction|doc-noteref|doc-notice|doc-pagebreak|doc-pagefooter|doc-pageheader|doc-pagelist|doc-part|doc-preface|doc-prologue|doc-pullquote|doc-qna|doc-subtitle|doc-tip|doc-toc|document|emphasis|feed|figure|form|generic|graphics-document|graphics-object|graphics-symbol|grid|gridcell|group|heading|image|img|insertion|link|list|listbox|listitem|log|main|mark|marquee|math|menu|menubar|menuitem|menuitemcheckbox|menuitemradio|meter|navigation|none|note|option|paragraph|presentation|progressbar|radio|radiogroup|region|row|rowgroup|rowheader|scrollbar|search|searchbox|sectionfooter|sectionheader|separator|slider|spinbutton|status|strong|subscript|suggestion|superscript|switch|tab|table|tablist|tabpanel|term|textbox|time|timer|toolbar|tooltip|tree|treegrid|treeitem)$/i, listRole = (el) => {
  const r = el.getAttribute("role");
  return r === "list" || r === "listitem" || r === "directory" ? r : r?.split(/[\t\n\f\r ]+/).find((r) => concreteRole.test(r))?.toLowerCase();
};
// Concrete roles from kernel/tables/schema.json; aria-roles.test.mjs holds them equal.
const listOwnerRole = (el) => !el || !el.hasAttribute("role") ? "list" : listRole(el);
function listItemRole(ownerRole, rowRole, fixed = false) {
  return !fixed && (ownerRole === "list" || ownerRole === "directory") && rowRole !== "listitem"
    ? "listitem" : "presentation";
}

export function listItem(el, owner) {
  const p = el.parentElement;
  owner ??= listOwner(p?.hasAttribute("data-exact-list-item") ? p.parentNode : p);
  const marker = el.localName === "dialog" || el.hasAttribute("popover") ? "layer" : "";
  const role = listItemRole(listOwnerRole(owner), listRole(el), el.$collectionFixed || p?.$collectionFixed);
  if (p?.hasAttribute("data-exact-list-item")) {
    if (p.getAttribute("data-exact-list-item") !== marker) {
      p.setAttribute("data-exact-list-item", marker);
    }
    if (p.getAttribute("role") !== role) {
      p.setAttribute("role", role);
    }
    return p;
  }
  const w = document.createElement("div");
  w.setAttribute("role", role);
  w.setAttribute("data-exact-list-item", marker);
  w.append(el);
  return w;
}

// kernel/src/props.rs `list_item_roles` holds the same table for the compiler and the prerender.
const itemRoles = new Map([
  ["list", ["listitem"]], ["directory", ["listitem"]], ["listbox", ["option"]],
  ["menu", ["menuitem", "menuitemcheckbox", "menuitemradio"]],
  ["menubar", ["menuitem", "menuitemcheckbox", "menuitemradio"]],
  ["grid", ["row"]], ["tablist", ["tab"]], ["radiogroup", ["radio"]], ["feed", ["article"]],
]);
// Menu rows without a role of their own take the role of the platform menu's items (LLP 1021).
export const menuItemSelector = "button, a[href], [data-exact-menuitem]";
const FOCUSABLE_MENU_NATIVE = 'button, a[href], area[href], input:not([type="hidden"]), select, textarea, details > summary:first-of-type, iframe, audio[controls], video[controls], [contenteditable]:not([contenteditable="false"])';
const TABINDEX = /^\s*[+-]?\d+/;
/** Whether a menu row can receive programmatic focus (HTML §6.6.3): natively focusable or carrying a valid integer `tabindex`. */
export const menuRowFocusable = (el) => {
  if (!el) return false;
  if (matchesEl(el, FOCUSABLE_MENU_NATIVE)) return true;
  const ti = getAttr(el, "tabindex");
  return ti !== null && TABINDEX.test(ti);
};
const isDisabled = (el) => hasAttr(el, "disabled") || (globalThis.Element && el instanceof Element && matchesEl(el, ":disabled"));
const rowFocusable = (el) => {
  const tag = el.localName;
  if (tag === "input" || tag === "button" || tag === "select" || tag === "textarea") {
    return !isDisabled(el) && (tag !== "input" || getAttr(el, "type")?.toLowerCase() !== "hidden");
  }
  const ce = getAttr(el, "contenteditable");
  if (ce !== null && ce.toLowerCase() !== "false") return true;
  const ti = getAttr(el, "tabindex");
  return ti !== null && TABINDEX.test(ti);
};
const menuItemMark = "data-exact-menuitem";
const nativeMenuItem = el => el.matches("button, a[href]");
function parentElementOf(node) {
  let parent = parentNodeOf(node) ?? node?.$parent;
  while (nodeTypeOf(parent) === 11) parent = parent.$parent;
  return nodeTypeOf(parent) === 1 ? parent : null;
}
function menuAncestor(el, wrapper, owner) {
  for (let parent = parentElementOf(el); parent; parent = parent === wrapper ? (owner ?? parentElementOf(parent)) : parentElementOf(parent)) {
    const role = getAttr(parent, "role");
    if (role === "menu") return true;
    if (role?.startsWith("menuitem") || matchesEl(parent, "[popover], dialog, button, a[href]")) break;
  }
  return false;
}

function writeMenuItemRole(el, wrapper, owner) {
  if (!el?.matches(menuItemSelector)) return;
  if (el.hasAttribute(menuItemMark) && el.getAttribute("role") !== "menuitem") el.removeAttribute(menuItemMark);
  const ours = el.hasAttribute(menuItemMark);
  if (!ours && el.hasAttribute("role")) return;
  const item = nativeMenuItem(el) && menuAncestor(el, wrapper, owner);
  if (item === ours) return;
  if (item) el.setAttribute("role", "menuitem");
  else el.removeAttribute("role");
  el.toggleAttribute(menuItemMark, item);
}

// An author's `role` is never the projection's, even where it is the same word: writing one takes the element from
// writeMenuItemRole and reorder grip projection, which would otherwise take it off when leaving a menu or grip.
export const authorRole = el => { el.removeAttribute(menuItemMark); delete el.$gripRole; };
// Whether the element's role is a host projection (`menuitem`, modal route `dialog`, or reorder grip `button`),
// which a role bound to none leaves in place.
export const projectedRole = el => el.hasAttribute(menuItemMark) || el.hasAttribute("data-exact-dialog") || !!el.$gripRole;

export function syncMenuItem(el) {
  const wrapper = virtualRowFor(el);
  const row = wrapper && listRow(wrapper);
  const id = getAttr(el, "id");
  if (wrapper?.$listPosition && (el === row || (id && getAttr(row, "swipeContent") === id))) {
    syncVirtualRow(wrapper);
  } else {
    writeMenuItemRole(el);
  }
}

// A page rendered at build carries the roles menu-rows.js gives on the live page, so a position written on a menu's
// plain button means what it says before that loads (the Rust renderer's host/web/src/roles.rs `menu_item`).
export function markMenuItems(root) {
  for (const el of root.getElementsByTagName("*")) if (el.localName === "button" || el.localName === "a") syncMenuItem(el);
}

export const virtualRowRoleAttr = name =>
  name === "role" || name === "id" || name === "swipeContent" || name === "type" || name === "href" || name === "popover" || name === "tabindex" || name === "disabled" || name === "contenteditable";

function rowRole(el) {
  if (!el) return;
  const authored = listRole(el);
  const implicit = el.localName === "input" && getAttr(el, "type")?.toLowerCase() === "radio" ? "radio"
    : el.localName === "article" ? "article" : undefined;
  // WAI-ARIA 1.2 §5.2.8.1: a focusable element ignores `none`/`presentation` and keeps its native role.
  if (authored === "none" || authored === "presentation") return implicit && rowFocusable(el) ? implicit : authored;
  return authored ?? implicit;
}

function containingVirtualRow(el) {
  for (let node = el; node; node = parentEl(node)) {
    if (hasAttr(node, "data-listitemkey")) return node;
  }
}

function swipeContents(wrapper, row) {
  const name = getAttr(row, "swipeContent");
  if (!name) return [];
  const found = [];
  for (const content of row.getElementsByTagName("*")) {
    if (getAttr(content, "id") === name && containingVirtualRow(content) === wrapper && live(content)) found.push(content);
  }
  return found;
}

function roleBearer(wrapper, ownerRole, wrapperRole, row, swipe) {
  if (wrapperRole === "listitem") return wrapper;
  const roles = itemRoles.get(ownerRole);
  if (roles?.includes(rowRole(row))) return row;
  return roles?.includes(rowRole(swipe)) ? swipe : null;
}

export function virtualRowFor(el) {
  const wrapper = containingVirtualRow(el);
  if (!wrapper || el === wrapper) return wrapper;
  const row = listRow(wrapper);
  if (el === row || row?.hasAttribute("swipeContent")) return wrapper;
}

const positionAttrs = ["aria-posinset", "aria-setsize"];
// Adoption may change a role before the live row publishes its position.
const renderedPosition = "data-exact-list-position";
export function adoptVirtualRowPosition(el) {
  if (!el.hasAttribute(renderedPosition)) return;
  if (!globalThis.__exactRender) el.removeAttribute(renderedPosition);
  const wrapper = containingVirtualRow(el);
  if (wrapper) {
    wrapper.$listRoleBearer = el;
    el.$listRoleOwner = wrapper;
  }
}

function clearVirtualRowBearer(wrapper) {
  const previous = wrapper.$listRoleBearer;
  if (!previous) return;
  wrapper.$listRoleBearer = null;
  if (previous.$listRoleOwner === wrapper) {
    previous.$listRoleOwner = null;
    for (const attr of positionAttrs) previous.removeAttribute(attr);
    if (globalThis.__exactRender) previous.removeAttribute(renderedPosition);
    if (!wrapper.contains(previous)) writeMenuItemRole(previous);
  }
}

export function syncVirtualRow(wrapper, owner = parentElementOf(wrapper)) {
  const position = wrapper.$listPosition;
  if (!position || !owner || leaving(wrapper)) {
    if (wrapper.$listRoleBearer && (!leaving(wrapper) || !wrapper.contains(wrapper.$listRoleBearer))) {
      clearVirtualRowBearer(wrapper);
    }
    return;
  }
  const ownerRole = listOwnerRole(owner), row = listRow(wrapper);
  const role = listItemRole(ownerRole, row && listRole(row));
  if (wrapper.getAttribute("role") !== role) wrapper.setAttribute("role", role);
  const swipes = swipeContents(wrapper, row);
  writeMenuItemRole(row, wrapper, owner);
  for (const content of swipes) writeMenuItemRole(content, wrapper, owner);
  const bearer = position[0] == null || position[1] == null ? null : roleBearer(wrapper, ownerRole, role, row, swipes[0] ?? null);
  const previous = wrapper.$listRoleBearer;
  if (previous !== bearer) {
    clearVirtualRowBearer(wrapper);
    if (bearer) {
      if (bearer.$listRoleOwner && bearer.$listRoleOwner !== wrapper && bearer.$listRoleOwner.$listRoleBearer === bearer) {
        bearer.$listRoleOwner.$listRoleBearer = null;
      }
      wrapper.$listRoleBearer = bearer;
      bearer.$listRoleOwner = wrapper;
      if (globalThis.__exactRender) bearer.setAttribute(renderedPosition, "");
    }
  }
  if (bearer) {
    if (bearer.getAttribute("aria-posinset") !== String(position[0])) bearer.setAttribute("aria-posinset", position[0]);
    if (bearer.getAttribute("aria-setsize") !== String(position[1])) bearer.setAttribute("aria-setsize", position[1]);
  }
}
export function syncVirtualRowsFor(el, name, lists) {
  if (name !== undefined && !virtualRowRoleAttr(name)) return;
  const wrapper = virtualRowFor(el);
  if (wrapper) syncVirtualRow(wrapper);
  const ancestorAttr = name === "role" || name === "popover" || name === "href";
  if (lists && ancestorAttr) {
    for (const list of lists.values()) if (el.contains(list.el)) {
      for (const { wrapper } of list.mounted) syncVirtualRow(wrapper, list.el);
    }
  } else if (ancestorAttr && el.$list) {
    for (const { wrapper } of el.$list.mounted) syncVirtualRow(wrapper, el);
  }
}
export function watchVirtualLists(frag, lists) {
  if (!lists?.size) return null;
  const held = [];
  for (const list of lists.values()) if (frag.contains(list.el)) held.push(list);
  return held.length ? () => {
    for (const list of held) for (const { wrapper } of list.mounted) syncVirtualRow(wrapper, list.el);
  } : null;
}
// The marker keeps top-layer rows out of the modal card’s body count.
export function syncListItemRoles(el) {
  if (el.parentElement?.hasAttribute("data-exact-list-item")) {
    listItem(el);
  }
  if (el.hasAttribute("data-exact-list")) {
    // A leaving wrapper (dismissal.js `dismissalLeaves`) keeps what it had: its row is leaving too.
    for (const w of el.children) {
      if (w.hasAttribute("data-exact-list-item") && !leaving(w)) {
        listItem(listRow(w), el);
      }
    }
  }
}
export function unwrapListItem(el) {
  if (!el?.hasAttribute?.("data-exact-list-item")) {
    return el;
  }
  const child = listRow(el);
  el.before(...el.childNodes);
  el.remove();
  return child;
}

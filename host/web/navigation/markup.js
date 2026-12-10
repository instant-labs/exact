import { authoredHref, leavesApp, linkHref, navigableURL, writeLinkHref } from "./urls.js";

function linkTarget(link, href) {
  const external = leavesApp(href);
  if (external === link.hasAttribute("target")) return;
  if (external) {
    link.target = "_blank";
    link.rel = "external noopener";
  } else {
    link.removeAttribute("target");
    link.removeAttribute("rel");
  }
}

// LLP 1045 D4: a list marker ends at the paragraph indent, like an outside HTML list marker.
export function renderMarkup(el, json, adopting = false) {
  let pieces;
  try {
    pieces = json == null ? [] : JSON.parse(json);
  } catch {
    pieces = [];
  }
  // Atom pills need activation even when an empty label left no server placeholder.
  if (adopting && !pieces.some(piece => piece[6])) {
    // A built page can be served under a different scheme from the one it was rendered for.
    for (const link of el.querySelectorAll("a[href]")) {
      const href = authoredHref(link);
      writeLinkHref(link, href);
      linkTarget(link, link.hasAttribute("href") ? authoredHref(link) : null);
    }
    return false;
  }
  // Build the pieces off the page and insert them once: WebKit checks the look's `:has()` rules again on each
  // insertion into the page
  const content = document.createDocumentFragment();
  let box = content, start = true, markerIndent = null;
  const paragraph = (indent) => {
    if (start) {
      start = false;
      box = content;
      if (indent > 0) {
        box = document.createElement("span");
        box.setAttribute("data-exact-mk-p", "");
        box.style.paddingLeft = `${indent}px`;
        content.appendChild(box);
      }
    }
    return box;
  };
  for (const [text, scale, weight, flags, href, indent = 0, atom] of pieces) {
    if (flags & 128) {
      content.appendChild(document.createTextNode(text));
      continue;
    }
    if (atom && globalThis.exact?.atoms?.readerAtom) {
      paragraph(indent).appendChild(globalThis.exact.atoms.readerAtom(el, text, atom, scale, weight, flags));
      continue;
    }
    // an inline atom's pill (LLP 1045.000 D6, atoms.js); until atoms.js is here, its label
    const destination = flags & 8 && href ? navigableURL(href) : null;
    const make = () => {
      const span = document.createElement(destination ? "a" : "span");
      if (scale !== 1) {
        span.style.fontSize = `${scale}em`;
      }
      if (weight) {
        span.style.fontWeight = weight;
      }
      if (flags & 1) {
        span.setAttribute("data-exact-mk-i", "");
      }
      if (flags & 2) {
        span.setAttribute("data-exact-mk-code", "");
      }
      if (flags & 4) {
        span.setAttribute("data-exact-mk-s", "");
      }
      if (flags & 16) {
        span.setAttribute("data-exact-mk-dim", "");
      }
      if (destination) {
        const written = linkHref(href);
        writeLinkHref(span, href, written);
        linkTarget(span, written);
      }
      return paragraph(indent).appendChild(span);
    };
    if (flags & 32) {
      const marker = make();
      marker.setAttribute("data-exact-mk-hang", "");
      marker.textContent = text;
      if (box === content) markerIndent = "-40px";
      else {
        box.removeAttribute("data-exact-mk-p");
        box.setAttribute("data-exact-mk-p-hang", "");
      }
      continue;
    }
    // Newlines are `<br>`s: the node's own white-space row still applies to the rest.
    let span = null;
    text.split("\n").forEach((line, i) => {
      if (i) {
        (span ??= make()).appendChild(document.createElement("br"));
        start = true;
        span = null;
      }
      if (line) {
        (span ??= make()).appendChild(document.createTextNode(line));
      }
    });
  }
  if (markerIndent) el.style.textIndent = markerIndent;
  el.replaceChildren(content);
  return true;
}

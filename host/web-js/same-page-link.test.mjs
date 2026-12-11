import { afterAll, expect, test } from 'bun:test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { copyTree } from './glue.mjs';

// A link to the page shown, pressed in an open auto popover, closes it (router.js's click, document.js
// `closeAutoPopoversAt`), as the browser's load of the page would and as a move to another page does: the router moves
// in place, and nothing else closes the popover. The runtime as the build stages it (touch-hover.test.mjs), in a page of
// fake elements. `bun test ./host/web-js/same-page-link.test.mjs`.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');
await import(join(staged, 'web-js', 'rt.js'));
const { closeAutoPopoversAt } = await import(join(staged, 'web-js', 'document.js'));

const saved = Object.getOwnPropertyDescriptor(globalThis, 'document');
afterAll(() => (saved ? Object.defineProperty(globalThis, 'document', saved) : delete globalThis.document));

/** A page of nested elements: each `{ popover, open }` or a plain box, the first the outermost; the last is the link. */
function page(...levels) {
  const nodes = [];
  for (const [i, level] of levels.entries()) {
    const n = {
      ...level,
      parentElement: nodes[i - 1] ?? null,
      getAttribute: (k) => (k === 'popover' ? n.popover ?? null : null),
      matches: (sel) => sel === ':popover-open' && n.open === true,
      closest(sel) {
        for (let e = this; e; e = e.parentElement) if (e.matches(sel)) return e;
        return null;
      },
      hidePopover() {
        n.open = false;
      },
    };
    nodes.push(n);
  }
  globalThis.document = { querySelectorAll: () => nodes.filter((n) => n.open) };
  return nodes;
}

test('a link in an open auto popover closes it', () => {
  const [card, link] = page({ popover: 'auto', open: true }, {});
  expect(closeAutoPopoversAt(link)).toBe(true);
  expect(card.open).toBe(false);
});

test('a link in a manual popover inside an open auto one closes the auto one and leaves the manual one', () => {
  const [menu, panel, link] = page({ popover: '', open: true }, { popover: 'manual', open: true }, {});
  expect(closeAutoPopoversAt(link)).toBe(true);
  expect([menu.open, panel.open]).toEqual([false, true]);
});

test('a link in no open auto popover closes nothing', () => {
  const [panel, link] = page({ popover: 'manual', open: true }, {});
  expect(closeAutoPopoversAt(link)).toBe(false);
  expect(panel.open).toBe(true);
  const [shut, inside] = page({ popover: 'auto', open: false }, {});
  expect(closeAutoPopoversAt(inside)).toBe(false);
  expect(shut.open).toBe(false);
});

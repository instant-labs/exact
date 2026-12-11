import { test, expect } from 'bun:test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { copyTree } from './glue.mjs';

// The runtime as the build stages it (deferred-view.test.mjs): host/web-js with the web host's modules beside it.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');
const { onHover, hoverStep: step } = await import(join(staged, 'web-js', 'rt.js'));

// A `hover` binding's listeners (events.js `onHover`), and what its action heard: `bun test ./host/web-js/hover-step.test.mjs`.
const bound = () => {
  const listeners = {}, heard = [], node = {};
  onHover(node, 'hover', (over) => heard.push(over), (type, g) => (listeners[type] = g));
  const send = (type, pointerType, target = node) => listeners[type]({ type, pointerType, target });
  return { send, heard };
};

test("a finger's enter and leave around its tap are no hover", () => {
  const { send, heard } = bound();
  send('pointerenter', 'touch');
  send('pointerleave', 'touch');
  expect(heard).toEqual([]);
});

// The hover is unknown until its first edge, so a pointer that rested on the node before the runtime ran and leaves it
// with no enter heard ends the hover, once; and an SVG `<use>` instance's shadow copy is no edge of the node.
test('a first leave is heard with no enter before it, and an event at another target is none', () => {
  const { send, heard } = bound();
  send('pointerenter', 'mouse', {});
  send('pointerleave', 'mouse');
  send('pointerleave', 'mouse');
  expect(heard).toEqual([false]);
});

test('a mouse and a pen hover', () => {
  const { send, heard } = bound();
  send('pointerenter', 'mouse');
  send('pointerleave', 'mouse');
  send('pointerenter', 'pen');
  send('pointerleave', 'pen');
  expect(heard).toEqual([true, false, true, false]);
});

// A span is the pointer's that crossed onto the popover (events.js `hoverStep`, whose other rows are in
// hover-span.test.mjs): a second hovering pointer, a pen beside a mouse, leaving the popover or moving outside it ends
// nothing, nor moves the span onto another popover the node shows; the first pointer's crossing onto one keeps it.
test("another pointer's leave or move is nothing to a span", () => {
  const tip = { id: 'tip' }, mouse = 1, pen = 2;
  const spanned = step({ phase: 'on' }, { type: 'leave', popover: tip, pointer: mouse });
  expect(spanned).toEqual({ state: { phase: 'spanned', popover: tip, pointer: mouse }, effect: null });
  for (const home of [false, true])
    expect(step(spanned.state, { type: 'popoverLeave', home, pointer: pen })).toEqual({ state: spanned.state, effect: null });
  expect(step(spanned.state, { type: 'popoverLeave', home: false, pointer: mouse })).toEqual({ state: { phase: 'out' }, effect: false });
  expect(step(spanned.state, { type: 'popoverLeave', home: true, pointer: mouse })).toEqual({ state: { phase: 'on' }, effect: null });
  expect(step(spanned.state, { type: 'popoverClosed' })).toEqual({ state: { phase: 'out' }, effect: false });
  const other = { id: 'other-tip' };
  expect(step(spanned.state, { type: 'popoverLeave', home: false, popover: other, pointer: pen })).toEqual({ state: spanned.state, effect: null });
  expect(step(spanned.state, { type: 'popoverLeave', home: false, popover: other, pointer: mouse })).toEqual({
    state: { phase: 'spanned', popover: other, pointer: mouse },
    effect: null,
  });
});

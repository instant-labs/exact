import { expect, test } from 'bun:test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { copyTree } from './glue.mjs';

// A textarea's `key` action that calls `preventDefault()` on a bare Enter keeps the line break from the field, and a
// Shift+Enter it lets through breaks the line (docs/contract-grammar.md "Claiming a key": a chat composer's
// `textarea value=draft input=write key=compose`). The handler (events.js `onKey`) holds the keydown while the action
// runs, and the command (commands.js `preventDefault`) cancels that event, a textarea's as an input's; no capture-phase
// listener of the page's is needed. The runtime as the build stages it (touch-hover.test.mjs).
// `bun test ./host/web-js/textarea-enter.test.mjs`.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');
await import(join(staged, 'web-js', 'rt.js'));
const { onKey } = await import(join(staged, 'web-js', 'events.js'));
const { preventDefault } = await import(join(staged, 'web-js', 'commands.js'));

/** A textarea whose `key` handler is `compose`: Enter without Shift sends, and claims the key. */
const sent = [];
const textarea = { localName: 'textarea', listeners: {} };
onKey(textarea, 'key', (key, [, shiftKey, , , , , , isComposing]) => {
  if (key === 'Enter' && !shiftKey && !isComposing) {
    sent.push('draft');
    preventDefault()();
  }
}, (type, f) => (textarea.listeners[type] = f));

/** The browser's keydown at the textarea: whether its default (the line break) still happens. */
const press = (key, init = {}) => {
  const ev = { type: 'keydown', key, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, code: '', repeat: false, isComposing: false, ...init, defaultPrevented: false, preventDefault() { this.defaultPrevented = true; } };
  textarea.listeners.keydown(ev);
  return !ev.defaultPrevented;
};

test("a bare Enter runs the action and breaks no line", () => {
  expect(press('Enter')).toBe(false);
  expect(sent).toEqual(['draft']);
});

test('Shift+Enter, an input method composing and any other key keep their default', () => {
  sent.length = 0;
  expect(press('Enter', { shiftKey: true })).toBe(true);
  expect(press('Enter', { isComposing: true })).toBe(true);
  expect(press('Enter', { keyCode: 229 })).toBe(true);
  expect(press('a')).toBe(true);
  expect(sent).toEqual([]);
});

import { afterAll, expect, test } from 'bun:test';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { copyTree } from './glue.mjs';

// `saveFile(id, text=…, suggestedName=…, download=true)` (files.js): the browser's download, under the suggested name,
// with no save picker even where the browser has one; without it, a browser with the picker asks the person where.
// The runtime as the build stages it (touch-hover.test.mjs), in a page of fake elements. The arguments are the lowered
// command's: `(id, none, suggestedName, text, startIn, download)`. `bun test ./host/web-js/save-download.test.mjs`.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');

const saved = ['document', 'requestAnimationFrame', 'showSaveFilePicker'].map((k) => [k, Object.getOwnPropertyDescriptor(globalThis, k)]);
afterAll(() => {
  for (const [k, d] of saved) d ? Object.defineProperty(globalThis, k, d) : delete globalThis[k];
});
/** What the page did: each download's name, each picker's options, each event at the button. */
let did;
/** Resolved when the save lands: a download's click, or the picker's file closing. */
let landed;
const button = { id: 'export', isConnected: true, parentElement: null, getAttribute: () => null, hasAttribute: () => false, dispatchEvent: (ev) => did.events.push(ev.type) };
globalThis.requestAnimationFrame = () => 0;
globalThis.document = {
  getElementById: (id) => (id === 'export' ? button : null),
  contains: () => true,
  querySelectorAll: () => [],
  createElement: () => ({ click() { did.downloads.push(this.download); landed(); } }),
};
const { Hosts } = await import(join(staged, 'web-js', 'rt.js'));
await import(join(staged, 'web-js', 'files.js'));

/** `saveFile` with `args` in a browser that has the save picker; what the page did once the save landed. */
async function save(...args) {
  did = { downloads: [], pickers: [], events: [] };
  const done = new Promise((r) => (landed = r));
  globalThis.showSaveFilePicker = async (options) => {
    did.pickers.push(options);
    return { name: options.suggestedName, createWritable: async () => ({ write: async () => {}, close: async () => landed() }) };
  };
  Hosts.saveFile(...args);
  await done;
  return did;
}

test('download=true downloads under the suggested name and never asks for the save picker', async () => {
  const did = await save('export', null, 'names.csv', 'a,b', null, true);
  expect(did.downloads).toEqual(['names.csv']);
  expect(did.pickers).toEqual([]);
});

test('without download=, a browser with the save picker asks where to save', async () => {
  const did = await save('export', null, 'names.csv', 'a,b');
  expect(did.pickers).toEqual([{ suggestedName: 'names.csv' }]);
  expect(did.downloads).toEqual([]);
});

test('download=false is the picker, as no download= is', async () => {
  expect((await save('export', null, 'names.csv', 'a,b', null, false)).pickers).toEqual([{ suggestedName: 'names.csv' }]);
});

test('a download= that is no bool is refused before anything is asked', () => {
  did = { downloads: [], pickers: [], events: [] };
  globalThis.showSaveFilePicker = async () => { throw new Error('no picker for a refusal'); };
  Hosts.saveFile('export', null, 'names.csv', 'a,b', null, 'yes');
  expect(did).toEqual({ downloads: [], pickers: [], events: [] });
});

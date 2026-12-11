import { expect, test } from 'bun:test';
import { chunkPreparation, STREAM_CHUNKS, warmChunks } from './glue.mjs';

// What a page's entry prepares as it starts, by app.json's `host.web.prepareChunks` (glue.mjs, build.mjs's
// `prepareChunks` and main.js): `bun test ./host/web-js/chunk-preparation.test.mjs`. Under "all" the entry prepares
// upstream's build splits (content-names.mjs `deferredChunks`, which upstream's tests cover); under "used" none.

test('by default the entry prepares the build splits, and warms nothing more', () => {
  const mode = chunkPreparation({});
  expect(mode).toBe('all');
  expect(chunkPreparation(undefined)).toBe('all');
  expect(warmChunks(mode, true)).toEqual([]);
});

test('"used" warms the stream\'s chunks only for a page whose sources stream', () => {
  const mode = chunkPreparation({ prepareChunks: 'used' });
  expect(mode).toBe('used');
  expect(warmChunks(mode, true)).toEqual(STREAM_CHUNKS);
  expect(warmChunks(mode, false)).toEqual([]);
});

test('another value fails the build by name', () => {
  expect(() => chunkPreparation({ prepareChunks: 'none' })).toThrow('app.json host.web.prepareChunks: "none" is "all" or "used"');
  expect(() => chunkPreparation({ prepareChunks: true })).toThrow('is "all" or "used"');
});

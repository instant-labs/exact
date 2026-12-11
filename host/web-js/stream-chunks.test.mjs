import { expect, test } from 'bun:test';
import { readdirSync, readFileSync } from 'node:fs';
import { STREAM_CHUNKS } from './glue.mjs';

// A page whose sources stream fetches the stream's chunks together once idle after its first render (build.mjs), so a
// first stream waits on no code. A module ts-stream.js imports statically that the runtime also loads with `import()` is
// a chunk of its own, which the browser asks for only once ts-stream.js has arrived: on a phone, a second round trip
// after the reader's first search (ts-body-from.js, 562 ms). Every such module is fetched beside it:
// `bun test ./host/web-js/stream-chunks.test.mjs`.
const here = new URL('./', import.meta.url), web = new URL('../web/', import.meta.url);
const code = (dir, f) => readFileSync(new URL(f, dir), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '').replace(/(^|[^:'"`])\/\/[^\n]*/g, '$1');
const runtime = [here, web].flatMap((dir) => readdirSync(dir).filter((f) => f.endsWith('.js')).map((f) => code(dir, f)));
const loadedLazily = new Set(runtime.flatMap((text) => [...text.matchAll(/\bimport\(\s*['"](\.\/[\w.-]+\.js)['"]\s*\)/g)].map((m) => m[1])));
const staticImports = [...code(here, 'ts-stream.js').matchAll(/^import\b[^'"]*?from\s*['"](\.\/[\w.-]+\.js)['"]/gm)].map((m) => m[1]);

test("the stream's chunks are ts-stream.js and every chunk it imports statically", () => {
  expect(staticImports).toContain('./ts-body-from.js');
  expect(STREAM_CHUNKS[0]).toBe('./ts-stream.js');
  expect(new Set(STREAM_CHUNKS.slice(1))).toEqual(new Set(staticImports.filter((f) => loadedLazily.has(f))));
});

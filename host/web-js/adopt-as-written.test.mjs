import { afterAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { copyTree } from './glue.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';

// Adopting a served page writes no row the page shows as the runtime would (tree.js `css`, `shows`), in Chromium and
// WebKit: a row the kernel clears with `inherit`, or `color` with `currentcolor`, which the renderer writes as `unset`
// where the node table lists no text for the binding (a bound `font-weight` or `line-height`, or a binding that reads
// state). A row whose `unset` is not its value is still written: another row's `currentcolor`, or another colour.
// `//third_party/exact:web_browser_test` runs it in the pinned browsers; by hand,
// `EXACT_FEEDBACK=0 bun test ./host/web-js/adopt-as-written.test.mjs`.

// The runtime as the build stages it (hover-span.test.mjs): host/web-js with the web host's modules beside it.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
writeFileSync(join(staged, 'web-js', 'names.js'), 'export default [[], [], []];\nexport const types = [[], [], []];\nexport const sourceTypes = {};\n');
writeFileSync(join(staged, 'index.html'), '<!doctype html><div id="exact-root"></div>');
afterAll(() => rmSync(staged, { recursive: true, force: true }));

// What `body` gives back, run in a page of `engine` that serves the staged runtime.
async function evaluate(engine, body) {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    const type = path.endsWith('.js') ? 'text/javascript' : 'text/html';
    return new Response(Bun.file(join(staged, path === '/' ? 'index.html' : path.slice(1))), { headers: { 'content-type': type } });
  } });
  let browser;
  try {
    browser = await suiteBrowser(engine);
    const page = await browser.newPage();
    await page.goto(server.url.href);
    return await page.evaluate(body);
  } finally { await browser?.close(); server.stop(true); }
}

for (const engine of ['chromium', 'webkit']) {
  test(`${engine}: adoption keeps a row served as unset that the binding clears`, async () => {
    const rows = await evaluate(engine, async () => {
      const rt = await import('/web-js/rt.js');
      // Rows the renderer wrote as `unset`, each adopted as the binding's first value.
      const e = document.createElement('span'), rows = [];
      e.style.cssText = 'color: unset; font-weight: unset; line-height: unset; background-color: unset';
      const set = e.style.setProperty, remove = e.style.removeProperty;
      e.style.setProperty = function (...args) { rows.push(args[0]); return set.apply(this, args); };
      e.style.removeProperty = function (...args) { rows.push(args[0]); return remove.apply(this, args); };
      rt.css(e, 'color', '', 'currentcolor', true);
      rt.css(e, 'font-weight', '', 'inherit', true);
      rt.css(e, 'line-height', '', 'inherit', true);
      rt.css(e, 'background-color', '', 'currentcolor', true);
      rt.css(e, 'color', '', 'rgb(1, 2, 3)', true);
      return rows;
    });
    expect(rows).toEqual(['background-color', 'color']);
  }, 60000);

  test(`${engine}: clearing the last inline style property removes the empty style attribute`, async () => {
    const attr = await evaluate(engine, async () => {
      const rt = await import('/web-js/rt.js');
      const e = document.createElement('section');
      rt.css(e, 'color', '', 'rgb(1, 2, 3)', false);
      rt.css(e, 'color', '', null, false);
      return e.getAttribute('style');
    });
    expect(attr).toBeNull();
  }, 60000);
}

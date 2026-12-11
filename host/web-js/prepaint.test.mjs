import { expect, test } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';

// Work owed before the next paint (host/web/prepaint.js `beforePaint`) runs in that frame's layout step, whatever owed
// it: a task, a frame callback, or another resize observer's callback (a list's rows measured, collection-glue.js). The
// last is delivered in a later round of the same step, and runs there, with no "loop completed with undelivered
// notifications" error and no frame's delay; so is work owed after this module's own delivery, from a microtask its
// work queued.
const PREPAINT = readFileSync(resolve(import.meta.dir, '../web/prepaint.js'), 'utf8');
const PAGE = `<!doctype html><div id="box" style="width:10px;height:10px"><div><div><div><div id="row" style="width:5px;height:5px"></div></div></div></div></div>
<script type="module">
import { beforePaint } from '/prepaint.js';
const log = globalThis.log = [];
addEventListener('error', (e) => log.push('error: ' + e.message));
// Another observer, deep in the page, whose callback owes work, as a list's commit does.
const row = document.getElementById('row');
let armed = false;
new ResizeObserver(() => {
  if (!armed) return;
  armed = false;
  beforePaint(() => log.push('owed work ran'));
  requestAnimationFrame(() => log.push('next frame'));
}).observe(row);
globalThis.resizeRow = () => { armed = true; row.style.width = '7px'; };
// From a task the frame to come runs its callbacks first, then its layout step: its next frame's callbacks come after.
globalThis.fromTask = () => { beforePaint(() => log.push('owed work ran')); requestAnimationFrame(() => requestAnimationFrame(() => log.push('next frame'))); };
// Work its own owed work leaves for later in the same frame, as a commit run from it does in a microtask.
globalThis.fromOwnFlush = () => {
  beforePaint(() => queueMicrotask(() => beforePaint(() => { log.push('owed work ran'); requestAnimationFrame(() => log.push('next frame')); })));
};
globalThis.fromFrame = () => requestAnimationFrame(() => { beforePaint(() => log.push('owed work ran')); requestAnimationFrame(() => log.push('next frame')); });
</script>`;

const engines = ['chromium', 'webkit'];

for (const name of engines) {
  test(`${name}: owed work runs before the next frame, owed from a task, a frame callback or another observer`, async () => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
      const path = new URL(request.url).pathname;
      return path === '/prepaint.js'
        ? new Response(PREPAINT, { headers: { 'content-type': 'text/javascript' } })
        : new Response(PAGE, { headers: { 'content-type': 'text/html' } });
    } });
    const browser = await suiteBrowser(name);
    try {
      const page = await browser.newPage();
      await page.goto(server.url.href);
      await page.waitForFunction(() => globalThis.resizeRow);
      const results = [];
      for (const owe of ['fromTask', 'fromFrame', 'resizeRow', 'fromOwnFlush']) {
        await page.evaluate(() => { globalThis.log.length = 0; });
        await page.evaluate((owe) => globalThis[owe](), owe);
        await page.waitForFunction(() => globalThis.log.includes('next frame'));
        await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
        results.push({ owe, log: await page.evaluate(() => globalThis.log) });
      }
      expect(results).toEqual(['fromTask', 'fromFrame', 'resizeRow', 'fromOwnFlush'].map((owe) => ({ owe, log: ['owed work ran', 'next frame'] })));
    } finally { await browser.close(); server.stop(true); }
  }, 60000);
}

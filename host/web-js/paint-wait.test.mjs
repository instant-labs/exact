import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';

// `wait=paint` (timer-waits.js `requestPaint`): a firing due runs in a task after the next frame, and on the wall clock
// nothing else runs it (clock.js `advance`), not an event's catch-up, so work an app puts after its paint is never pulled
// into a key's handler. An app that draws what a key typed one task behind it (`follow`), in Chromium and WebKit. The
// page's clock is moved by the test (`__skew`), so a firing is long overdue with no wait.
// `//third_party/exact:web_browser_test` runs it in the pinned browsers; by hand,
// `EXACT_FEEDBACK=0 bun test ./host/web-js/paint-wait.test.mjs`.
const SOURCE = `routes nav
  home "/" render=build activate=eager

component Root
  state typed = ""
  state drawn = ""
  state noted = 0
  state follows = 0
  state hushed = false
  action keyed(key: string)
    typed = \`\${typed}\${key}\`
  action follow
    drawn = typed
    follows = follows + 1
  action note
    noted = noted + 1
  action hush
    hushed = true
  task follows when drawn != typed
    after(1, follow, wait=paint)
  // A precise timer each key arms, due at the next key's catch-up.
  task notes when typed != "" and !hushed key=typed
    after(1, note)
  // A slow one each key arms, as a search's settle timer.
  task slowNotes when typed != "" key=typed
    after(300, note)
  view
    column key=keyed testId="root"
      // The capture script starts the runtime at the first paint, which a page of empty lines never has.
      text "Typed, then drawn"
      text typed testId="typed"
      text drawn testId="drawn"
      text \`\${noted}\` testId="noted"
      text \`\${follows}\` testId="follows"
      button "Hush" press=hush testId="hush"
`;

const root = resolve(import.meta.dir, '../..');
let dir, dist;
beforeAll(async () => {
  mkdirSync(resolve(root, 'target'), { recursive: true });
  dir = mkdtempSync(resolve(root, 'target/paint-wait-'));
  dist = resolve(dir, 'dist');
  writeFileSync(resolve(dir, 'app.contract'), SOURCE);
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Paint Wait Test', app: { id: 'test.paint-wait', name: 'Paint Wait Test' }, host: { web: {} } }));
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'paint-wait-test', '--out', dist, '--render', 'js'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe' });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
}, 1_800_000);
afterAll(() => rmSync(dir, { recursive: true, force: true }));

for (const engine of ['chromium', 'webkit']) test(`${engine}: a paint wait runs after the key's paint, never in a key's handler`, async () => {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const path = new URL(request.url).pathname;
    return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
  } });
  let browser;
  try {
    // Only the loopback server: no other host resolves, and any other request is refused.
    browser = await suiteBrowser(engine, engine === 'chromium' ? { args: ['--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1'] } : {});
    const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
    await page.route('**/*', (route) => (new URL(route.request().url()).hostname === '127.0.0.1' ? route.continue() : route.abort()));
    await page.addInitScript(() => {
      const now = performance.now.bind(performance);
      globalThis.__skew = 0;
      performance.now = () => now() + globalThis.__skew;
      // A page the test hides: the timer waits read `document.hidden` and hear `visibilitychange`.
      globalThis.__hidden = false;
      Object.defineProperty(document, 'hidden', { configurable: true, get: () => globalThis.__hidden });
    });
    await page.goto(server.url.href, { waitUntil: 'load' });
    // Until the runtime has started, `exact.ready` is the capture script's load of it.
    await page.waitForFunction(() => globalThis.exact?.ready === true);
    await page.evaluate(() => {
      const text = (id) => document.querySelector(`[data-testid="${id}"]`).textContent.trim();
      const key = (k) => document.querySelector('[data-testid="root"]').dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
      // What happened, in order: frames, the test's own steps, and each text the drawn line showed.
      const log = (globalThis.__log = []);
      new MutationObserver(() => log.push(`drawn:${text('drawn')}`)).observe(document.querySelector('[data-testid="drawn"]'), { childList: true, subtree: true, characterData: true });
      Object.assign(globalThis, { __text: text, __key: key });
    });
    const run = (f) => page.evaluate(f);
    // A key, then, with the clock 150 ms on, another key in the same task: its handler's catch-up runs the precise timer
    // the first key armed and leaves the paint wait, which as a precise `after` would have run there, drawing "a" inside
    // the second key.
    expect(await run(() => {
      __key('a');
      globalThis.__skew += 150;
      __key('b');
      return [__text('typed'), __text('noted'), __text('drawn')];
    })).toEqual(['ab', '1', '']);
    await page.waitForFunction(() => __text('drawn') === 'ab');
    // The key commits and paints, and the firing runs in a task after that frame.
    await run(() => {
      __log.length = 0;
      __key('c');
      requestAnimationFrame(() => __log.push('frame'));
    });
    await page.waitForFunction(() => __text('drawn') === 'abc');
    expect(await run(() => __log)).toEqual(['frame', 'drawn:abc']);
    // A key committed between each frame and the firing's task does not hold it: a reader typing a key every frame sees
    // the drawing while they type, not once they stop. The typing goes on, a key a frame, until the drawing comes (the
    // firing's own commit), or for 60 frames, which a firing that waited for the typing to stop would reach.
    await run(() => {
      __log.length = 0;
      __key('d');
      let frames = 0;
      const frame = () => {
        __log.push(`frame ${++frames}`);
        if (__log.some((step) => step.startsWith('drawn:'))) return __log.push('stopped: drawn');
        if (frames === 60) return __log.push('stopped: 60 frames');
        const between = new MessageChannel();
        between.port1.onmessage = () => {
          between.port1.close();
          __key('e');
          requestAnimationFrame(frame);
        };
        between.port2.postMessage(0);
      };
      requestAnimationFrame(frame);
    });
    await page.waitForFunction(() => __log.some((step) => step.startsWith('stopped:')));
    await page.waitForFunction(() => __text('drawn') === __text('typed'));
    expect((await run(() => __log)).find((step) => step.startsWith('stopped:'))).toBe('stopped: drawn');
    // A firing overdue before its first check, whose wake a later input's `drive` cleared while arming a slow timer: its
    // wake comes again at once, asks for a frame, and the firing runs in the task after it, so it is drawn by the second
    // frame and three tasks on, not when the slow timer's own wake comes.
    const settle = () => run(() => new Promise((settled) => requestAnimationFrame(() => requestAnimationFrame(() => {
      const hop = new MessageChannel();
      let hops = 3;
      hop.port1.onmessage = () => (--hops ? hop.port2.postMessage(0) : (hop.port1.close(), settled()));
      hop.port2.postMessage(0);
    }))));
    // First what the last case asked for, so no check is left to come.
    await settle();
    await run(() => {
      // Only the slow timer then wakes `drive`.
      document.querySelector('[data-testid="hush"]').click();
      __key('p');
      globalThis.__skew += 5;
      __key('q');
    });
    await settle();
    expect(await run(() => __text('drawn') === __text('typed') && __text('typed').endsWith('pq'))).toBe(true);
    // A hidden page paints no frame: a firing due while it is hidden runs in a task of its own without one, once, and
    // showing the page again runs it no more.
    const before = Number(await run(() => __text('follows')));
    await run(() => {
      globalThis.__hidden = true;
      document.dispatchEvent(new Event('visibilitychange'));
      __key('h');
    });
    await page.waitForFunction(() => __text('drawn') === __text('typed'), null, { timeout: 5000 });
    expect(Number(await run(() => __text('follows')))).toBe(before + 1);
    await run(() => new Promise((shown) => {
      globalThis.__hidden = false;
      document.dispatchEvent(new Event('visibilitychange'));
      requestAnimationFrame(() => requestAnimationFrame(() => {
        const after = new MessageChannel();
        after.port1.onmessage = () => { after.port1.close(); shown(); };
        after.port2.postMessage(0);
      }));
    }));
    expect(Number(await run(() => __text('follows')))).toBe(before + 1);
    // Hidden again, a firing already due when an input event notices the page's state (a replayed `pointerup`) runs in a
    // task after that event: not inside its dispatch, nor in the microtasks after it.
    const [noticed, during, after] = await run(async () => {
      globalThis.__hidden = true;
      document.dispatchEvent(new Event('visibilitychange'));
      __key('i');
      globalThis.__skew += 5;
      const was = Number(__text('follows'));
      document.querySelector('[data-testid="root"]').dispatchEvent(new PointerEvent('pointerup', { bubbles: true }));
      const dispatched = Number(__text('follows'));
      // A microtask checkpoint, and every microtask queued meanwhile, before the next task.
      for (let turn = 0; turn < 20; turn++) await null;
      return [was, dispatched, Number(__text('follows'))];
    });
    expect([during, after]).toEqual([noticed, noticed]);
    await page.waitForFunction(() => __text('drawn') === __text('typed'), null, { timeout: 5000 });
    expect(Number(await run(() => __text('follows')))).toBe(noticed + 1);
  } finally { await browser?.close(); server.stop(true); }
}, 120000);

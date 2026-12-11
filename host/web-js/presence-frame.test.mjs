import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';

// The layout step's order differs by engine (WebKit's resize observer delivery among them): each case runs in both.
const ENGINES = ['chromium', 'webkit'];

// A layout transition plays a view back from where it was last painted (presence-glue.js). The page's layout is read
// before a frame's batches and after them, in the frame's layout step, however many batches the frame holds: the
// view moves from its painted place whether its batches ran in one task, in several, or in a frame callback, and the
// reads do not grow with the number of batches.
const SOURCE = `routes nav
  home "/" render=build

component Root
  state n = 0
  action step()
    n = n + 1
  view
    column align-items="flex-start"
      button "Step" press=step testId="step"
      view testId="box" width=20 height=20 margin-left=(n * 100) background-color="red" -exact-layout-transition="1000ms linear"
`;

let dir, dist;
beforeAll(async () => {
  const root = resolve(import.meta.dir, '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  dir = mkdtempSync(resolve(root, 'target/presence-frame-'));
  dist = resolve(dir, 'dist');
  writeFileSync(resolve(dir, 'app.contract'), SOURCE);
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Presence Frame Test', app: { id: 'test.presence-frame', name: 'Presence Frame Test' }, host: { web: {} } }));
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'presence-frame-test', '--out', dist, '--render', 'js'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe' });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
}, 1_800_000);
afterAll(() => rmSync(dir, { recursive: true, force: true }));

const served = () => Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
  const path = new URL(request.url).pathname;
  return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))));
} });

// A page whose box has moved once (the first press loads the runtime and presence), each layout read of it counted,
// and helpers that press in one task, in a frame callback, and read where the box is painted.
async function open(browser, url) {
  const page = await browser.newPage();
  await page.addInitScript(() => {
    const rect = Element.prototype.getBoundingClientRect;
    globalThis.__rects = 0;
    Element.prototype.getBoundingClientRect = function () { globalThis.__rects++; return rect.call(this); };
  });
  await page.goto(url);
  const box = () => page.evaluate(() => document.querySelector('[data-testid="box"]').getBoundingClientRect().x);
  const origin = await box();
  await page.locator('[data-testid="step"]').click();
  // The first move ends 100 px on; presence loads after the runtime's first paint.
  await page.waitForFunction(x => Math.abs(document.querySelector('[data-testid="box"]').getBoundingClientRect().x - x - 100) < 0.5, origin, { timeout: 10000 });
  await page.waitForFunction(() => globalThis.exact?.presenceLive, null, { timeout: 10000 });
  return { page, box, origin };
}
const frames = (page, n) => page.evaluate(n => new Promise(r => { const go = k => k ? requestAnimationFrame(() => go(k - 1)) : r(); go(n); }), n);

for (const engine of ENGINES) test(`${engine}: a frame of many batches reads the layout as often as a frame of one`, async () => {
  const server = served();
  let browser;
  try {
    browser = await suiteBrowser(engine);
    const { page } = await open(browser, server.url.href);
    const presses = n => page.evaluate(n => {
      const before = globalThis.__rects, step = document.querySelector('[data-testid="step"]');
      for (let i = 0; i < n; i++) step.click();
      return new Promise(r => requestAnimationFrame(() => requestAnimationFrame(() => r(globalThis.__rects - before))));
    }, n);
    await frames(page, 2);
    const one = await presses(1);
    await page.waitForTimeout(1200);
    const three = await presses(3);
    expect(one).toBeGreaterThan(0);
    expect(three).toBe(one);
  } finally { await browser?.close(); server.stop(true); }
}, 60000);

for (const engine of ENGINES) test(`${engine}: a box moved by batches in one task, or by a press in a frame callback, moves from where it was painted`, async () => {
  const server = served();
  let browser;
  try {
    browser = await suiteBrowser(engine);
    const { page, box, origin } = await open(browser, server.url.href);
    // Two presses in one task: from 100 to 300, starting at 100.
    const painted = await page.evaluate(() => new Promise(r => {
      const step = document.querySelector('[data-testid="step"]');
      step.click(); step.click();
      // Read in the frame after the one the presses paint in, a frame into the move.
      requestAnimationFrame(() => requestAnimationFrame(() => r(document.querySelector('[data-testid="box"]').getBoundingClientRect().x)));
    }));
    expect(painted - origin).toBeGreaterThanOrEqual(100);
    expect(painted - origin).toBeLessThan(140);
    await page.waitForFunction(x => Math.abs(document.querySelector('[data-testid="box"]').getBoundingClientRect().x - x - 300) < 0.5, origin, { timeout: 5000 });
    // A press inside a frame callback, as a coalesced pointer move commits: from 300 to 400, starting at 300 in the
    // frame it paints.
    const next = await page.evaluate(() => new Promise(r => requestAnimationFrame(() => {
      document.querySelector('[data-testid="step"]').click();
      requestAnimationFrame(() => r(document.querySelector('[data-testid="box"]').getBoundingClientRect().x));
    })));
    expect(next - origin).toBeGreaterThanOrEqual(300);
    expect(next - origin).toBeLessThan(340);
    await page.waitForFunction(x => Math.abs(document.querySelector('[data-testid="box"]').getBoundingClientRect().x - x - 400) < 0.5, origin, { timeout: 5000 });
    expect(Math.round((await box()) - origin)).toBe(400);
  } finally { await browser?.close(); server.stop(true); }
}, 60000);

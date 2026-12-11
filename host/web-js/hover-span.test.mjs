import { afterAll, beforeAll, expect, test } from 'bun:test';
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { copyTree } from './glue.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';

// A node's `hover` spans the popovers it shows (events.js `hoverStep`, `onHover`): the pointer on an open popover whose
// source is the node is on the node. The step's table (a second pointer's rows are in touch-hover.test.mjs, which runs
// with no browser), then the binding in Chromium and WebKit, where a trigger's
// hover holds as the pointer crosses onto the tip it shows, and a popover shown without a source ends it as before.
// `//third_party/exact:web_browser_test` runs it in the pinned browsers; by hand,
// `EXACT_FEEDBACK=0 bun test ./host/web-js/hover-span.test.mjs`.

// The runtime as the build stages it (touch-hover.test.mjs): host/web-js with the web host's modules beside it.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');
const { hoverStep: step } = await import(join(staged, 'web-js', 'rt.js'));

const tip = { id: 'tip' };
const OUT = { phase: 'out' }, ON = { phase: 'on' }, SPANNED = { phase: 'spanned', popover: tip };

test('the pointer reaching the node is a hover, once', () => {
  expect(step(OUT, { type: 'enter' })).toEqual({ state: ON, effect: true });
  expect(step(ON, { type: 'enter' })).toEqual({ state: ON, effect: null });
  expect(step(SPANNED, { type: 'enter' })).toEqual({ state: ON, effect: null });
});

test('a leave onto a popover the node shows holds the hover over it', () => {
  expect(step(ON, { type: 'leave', popover: tip })).toEqual({ state: SPANNED, effect: null });
});

test('the pointer leaving that popover for anywhere but the node ends the hover', () => {
  expect(step(SPANNED, { type: 'popoverLeave', home: false })).toEqual({ state: OUT, effect: false });
});

test('the pointer crossing from that popover onto another the node shows keeps the hover over it', () => {
  const other = { id: 'other-tip' };
  expect(step(SPANNED, { type: 'popoverLeave', home: false, popover: other })).toEqual({
    state: { phase: 'spanned', popover: other },
    effect: null,
  });
});

test('the pointer back on the node from the popover keeps the hover, with nothing heard', () => {
  const back = step(SPANNED, { type: 'popoverLeave', home: true });
  expect(back).toEqual({ state: ON, effect: null });
  expect(step(back.state, { type: 'enter' })).toEqual({ state: ON, effect: null });
});

test('the popover closing under the pointer ends the hover', () => {
  expect(step(SPANNED, { type: 'popoverClosed' })).toEqual({ state: OUT, effect: false });
});

test('a leave onto anything else ends the hover at once', () => {
  expect(step(ON, { type: 'leave', popover: null })).toEqual({ state: OUT, effect: false });
});

test('a node whose enter was never heard hears no leave', () => {
  expect(step(OUT, { type: 'leave', popover: tip })).toEqual({ state: OUT, effect: null });
  expect(step(OUT, { type: 'leave', popover: null })).toEqual({ state: OUT, effect: null });
});

test("a popover's leave or close is nothing to a node it does not span", () => {
  for (const state of [OUT, ON]) {
    expect(step(state, { type: 'popoverLeave', home: false })).toEqual({ state, effect: null });
    expect(step(state, { type: 'popoverClosed' })).toEqual({ state, effect: null });
  }
});

test('a node that left the page while spanned lets the popover go, and hears nothing', () => {
  expect(step(SPANNED, { type: 'gone' })).toEqual({ state: OUT, effect: null });
});

// Three triggers, each showing its tip as the pointer reaches it and writing down what its hover heard: one against
// itself as the source, one with none, and one against itself whose tip a press inside it removes from the page.
// Each tip is placed below its trigger, so a move goes straight from one to the other.
const SOURCE = `routes nav
  home "/" render=build activate=eager

component Root
  state spanHeard = ""
  state plainHeard = ""
  state dropHeard = ""
  state dropShown = true
  action spanOver(on: bool)
    spanHeard = \`\${spanHeard} \${on ? "in" : "out"}\`
    if on
      showPopover("span-tip", source="span-trigger")
  action plainOver(on: bool)
    plainHeard = \`\${plainHeard} \${on ? "in" : "out"}\`
    if on
      showPopover("plain-tip")
  action dropOver(on: bool)
    dropHeard = \`\${dropHeard} \${on ? "in" : "out"}\`
    if on
      showPopover("drop-tip", source="drop-trigger")
  action drop()
    dropShown = false
  view
    column position="relative" width="800px" height="600px"
      button "Span" id="span-trigger" hover=spanOver testId="span-trigger" position="absolute" top="0px" left="0px" width="100px" height="40px"
      button "Plain" id="plain-trigger" hover=plainOver testId="plain-trigger" position="absolute" top="0px" left="200px" width="100px" height="40px"
      button "Drop" id="drop-trigger" hover=dropOver testId="drop-trigger" position="absolute" top="0px" left="400px" width="100px" height="40px"
      column position="absolute" top="300px" left="0px"
        text spanHeard testId="span-heard"
        text plainHeard testId="plain-heard"
        text dropHeard testId="drop-heard"
      column id="span-tip" popover="manual" testId="span-tip" top="60px" left="0px" width="100px" height="100px" margin=0
        text "Span tip"
      column id="plain-tip" popover="manual" testId="plain-tip" top="60px" left="200px" width="100px" height="100px" margin=0
        text "Plain tip"
      if dropShown
        column id="drop-tip" popover="manual" testId="drop-tip" top="60px" left="400px" width="100px" height="100px" margin=0
          button "Remove" press=drop testId="drop-remove" width="100px" height="100px"
`;

let dir, dist;
beforeAll(async () => {
  const root = resolve(import.meta.dir, '../..');
  mkdirSync(resolve(root, 'target'), { recursive: true });
  dir = mkdtempSync(resolve(root, 'target/hover-span-'));
  dist = resolve(dir, 'dist');
  writeFileSync(resolve(dir, 'app.contract'), SOURCE);
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'Hover Span Test', app: { id: 'test.hover-span', name: 'Hover Span Test' }, host: { web: {} } }));
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'hover-span-test', '--out', dist, '--render', 'js'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe' });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
}, 1_800_000);
afterAll(() => {
  rmSync(dir, { recursive: true, force: true });
  rmSync(staged, { recursive: true, force: true });
});

for (const engine of ['chromium', 'webkit']) test(`${engine}: a trigger's hover holds over the tip it shows, and not over one shown without it or once it leaves the page`, async () => {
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
    await page.goto(server.url.href, { waitUntil: 'load' });
    // A rendered page's runtime starts after its first paint (capture.js), which Chromium may report after `load`, and
    // its boot waits for the page's sheet: `exact.ready` can be unset, or settle as the entry loads, before the boot.
    // So the first move waits for the boot's own mark (mount.js `bootMs`), else it lands before the runtime and the
    // reading two frames on can come before the boot replays it.
    await page.locator('#exact-root[data-boot-ms]').waitFor({ state: 'attached' });
    // What each trigger's hover has heard once the pointer is at (x, y) and the page has drawn it.
    const at = async (x, y) => {
      await page.mouse.move(x, y);
      await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
      return page.evaluate(() => Object.fromEntries(['span', 'plain', 'drop'].map((t) => [t, document.querySelector(`[data-testid="${t}-heard"]`).textContent.trim()])));
    };
    expect(await at(50, 20)).toEqual({ span: 'in', plain: '', drop: '' });
    expect(await page.getByTestId('span-tip').evaluate((e) => e.matches(':popover-open'))).toBe(true);
    // onto the tip, back onto the trigger, onto the tip again, then away: one hover throughout, ended once
    expect(await at(50, 110)).toEqual({ span: 'in', plain: '', drop: '' });
    expect(await at(50, 20)).toEqual({ span: 'in', plain: '', drop: '' });
    expect(await at(50, 110)).toEqual({ span: 'in', plain: '', drop: '' });
    expect(await at(500, 400)).toEqual({ span: 'in out', plain: '', drop: '' });
    // A tip shown without a source is not its trigger's: the hover ends as the pointer crosses onto it.
    expect(await at(250, 20)).toEqual({ span: 'in out', plain: 'in', drop: '' });
    expect(await page.getByTestId('plain-tip').evaluate((e) => e.matches(':popover-open'))).toBe(true);
    expect(await at(250, 110)).toEqual({ span: 'in out', plain: 'in out', drop: '' });
    expect(await page.evaluate(() => !!document.elementFromPoint(250, 110)?.closest('[data-testid="plain-tip"]'))).toBe(true);
    expect(await at(500, 400)).toEqual({ span: 'in out', plain: 'in out', drop: '' });
    // A tip removed under the pointer sends no leave: the pointer's next move ends the hover, once.
    expect(await at(450, 20)).toEqual({ span: 'in out', plain: 'in out', drop: 'in' });
    expect(await at(450, 110)).toEqual({ span: 'in out', plain: 'in out', drop: 'in' });
    await page.mouse.down();
    await page.mouse.up();
    await page.getByTestId('drop-tip').waitFor({ state: 'detached' });
    expect(await at(452, 112)).toEqual({ span: 'in out', plain: 'in out', drop: 'in out' });
    expect(await at(500, 400)).toEqual({ span: 'in out', plain: 'in out', drop: 'in out' });
  } finally { await browser?.close(); server.stop(true); }
}, 120000);

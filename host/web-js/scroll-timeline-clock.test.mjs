import { expect, test } from 'bun:test';
import { readdirSync, readFileSync } from 'node:fs';
import { relative, resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';

// Only an animation on a `DocumentTimeline` follows a clock: the agent's clock (`holdEarly` in build.mjs,
// `animationClock` in host/web/navigation/motion.js), a served row's adoption (list.js) and the frame sampler
// (host/web/frames.js) leave every other one alone, one with no timeline included. WebKit gives a scroll-driven
// animation on `::before` or `::after`, whose named timeline a `timeline-scope` ancestor shares, no timeline (`null`)
// while it runs, and throws a TypeError when a time in milliseconds is written to it. Upstream's 5f45b3629 fixed the same
// readers for a missing or duplicate named `scroll-timeline` in Chromium, and its test (host/web/tests/clocks.test.mjs)
// covers Chromium's missing or duplicate timelines, so this keeps WebKit's case covered.
// `//third_party/exact:web_browser_test` runs it in Chromium and WebKit.
const WEB_DIR = resolve(import.meta.dir, '../web');
const BUILD_SRC = readFileSync(resolve(import.meta.dir, 'build.mjs'), 'utf8');
const HOLD_EARLY_LINE = BUILD_SRC.match(/After\.push\((?:globalThis\.)?exact\.holdEarly = \(\) => \{[^\n]+\}\);/)?.[0];

const PAGE = `<!doctype html><html lang="en"><meta charset="utf-8"><style>
[data-look="scroll-fades"] { position: relative; timeline-scope: --scroll-fades; width: 300px; }
[data-look="scroll-fades"] > :first-child { overflow-x: auto; scroll-timeline: --scroll-fades inline; }
[data-look="scroll-fades"]::before, [data-look="scroll-fades"]::after { content: ""; position: absolute; inset-block: 0; width: 2rem; opacity: 0; }
@keyframes scroll-fade-start { from { opacity: 0 } to { opacity: 1 } }
@keyframes scroll-fade-end { from { opacity: 1 } to { opacity: 0 } }
@keyframes spin { from { opacity: 0 } to { opacity: 1 } }
@supports (animation-timeline: scroll()) {
  [data-look="scroll-fades"]::before { animation: scroll-fade-start linear both; animation-timeline: --scroll-fades; animation-range: 0 2rem; }
  [data-look="scroll-fades"]::after { animation: scroll-fade-end linear both; animation-timeline: --scroll-fades; animation-range: calc(100% - 2rem) 100%; }
}
#spinner { width: 16px; height: 16px; animation: spin 1s linear infinite; }
</style>
<div data-look="scroll-fades"><div><div style="width:800px;height:32px">chips</div></div></div>
<div id="spinner"></div>
<script type="module">
  import { animationClock } from '/navigation/motion.js';
  window.__runCheck = (holdEarlyBody) => {
    const After = [];
    const clock = { now: 0 };
    const early = (globalThis.exact = { early: new WeakMap() }).early;
    new Function('After', 'early', 'clock', holdEarlyBody)(After, early, clock);
    After[0]();
    let now = 0;
    const anim = animationClock(() => now, () => 0, () => {}, (a) => early.get(a));
    anim.register(0);
    now = 250;
    anim.seek(250, false);
    const spin = document.getElementById('spinner').getAnimations()[0];
    const fades = document.getAnimations().filter((a) => a.animationName?.startsWith('scroll-fade'));
    return {
      spinPlayState: spin.playState,
      spinTime: spin.currentTime,
      spinRuns: anim.runs(spin),
      fadeCount: fades.length,
      fadeRuns: fades.map((a) => anim.runs(a)),
      fadeStates: fades.map((a) => a.playState),
    };
  };
  window.__ready = true;
</script>`;

for (const engine of ['chromium', 'webkit']) test(`${engine}: scroll-driven animations on ::before/::after with timeline-scope do not crash holdEarly or animationClock`, async () => {
  expect(HOLD_EARLY_LINE).toBeTruthy();
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(request) {
    const p = new URL(request.url).pathname;
    if (p === '/') return new Response(PAGE, { headers: { 'content-type': 'text/html' } });
    // motion.js and the modules it imports, which reach outside navigation/ (routes.js reads ../agent-parameters.js).
    if (p.endsWith('.js')) return new Response(Bun.file(resolve(WEB_DIR, p.slice(1))), { headers: { 'content-type': 'text/javascript' } });
    return new Response('', { status: 404 });
  } });
  let browser;
  try {
    browser = await suiteBrowser(engine, engine === 'chromium' ? { args: ['--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1'] } : {});
    const page = await browser.newPage({ viewport: { width: 1280, height: 800 } });
    await page.route('**/*', (route) => (new URL(route.request().url()).hostname === '127.0.0.1' ? route.continue() : route.abort()));
    await page.goto(server.url.href, { waitUntil: 'load' });
    await page.waitForFunction(() => window.__ready === true);
    const res = await page.evaluate((body) => window.__runCheck(body), HOLD_EARLY_LINE);
    expect(res).toEqual({
      spinPlayState: 'paused',
      spinTime: 250,
      spinRuns: true,
      fadeCount: 2,
      fadeRuns: [false, false],
      fadeStates: ['running', 'running'],
    });
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 60_000);

// The two readers the page above does not run, a served row's adoption and the frame sampler, and any later one: no host
// script takes an animation without a timeline for one on the document's clock, in any spelling of `!a.timeline`. A
// negated test of the timeline's kind (`!(a.timeline instanceof DocumentTimeline)`, motion.js) reads no missing timeline.
test('no host script reads a missing timeline as the document clock', () => {
  const host = resolve(import.meta.dir, '..');
  const scripts = ['web', 'web/navigation', 'web/wasm', 'web-js', 'web-js/conformance'].flatMap((dir) =>
    readdirSync(resolve(host, dir)).filter((f) => /\.m?js$/.test(f) && !f.endsWith('.test.mjs')).map((f) => resolve(host, dir, f)));
  const sources = scripts.map((f) => [relative(host, f), readFileSync(f, 'utf8')]);
  expect(sources.filter(([, src]) => /\.timeline\b/.test(src)).map(([f]) => f)).toEqual(expect.arrayContaining(
    ['web/frames.js', 'web/navigation/motion.js', 'web-js/build.mjs', 'web-js/list.js', 'web-js/timer-waits.js']));
  const missingAsClock = sources.flatMap(([f, src]) =>
    src.split('\n').flatMap((line, i) => (/!\s*\(?\s*[\w$]+\.timeline\b(?!\s*instanceof\b)/.test(line) ? [`${f}:${i + 1}`] : [])));
  expect(missingAsClock).toEqual([]);
});

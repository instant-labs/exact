import { beforeAll, describe, expect, test } from 'bun:test';
import { mkdtempSync, readFileSync, rmSync, writeFileSync, mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { createServer } from 'node:http';
import { pathToFileURL } from 'node:url';
import { drivable } from '../../scripts/coverage.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { decodePng } from '../../scripts/png.mjs';
import { generationOf, withGenerationBase } from '../web/generations.mjs';
import { buildFileCards, serveBuildTree } from '../web/serve.mjs';
import { writeLinkHref } from '../web/navigation/urls.js';
import { createDocument } from './dom.js';
import { renderedPages, warmRustRenderer } from './rendered-pages.mjs';
import { canonical, documentPath } from './route-pattern.js';
mkdirSync(resolve(import.meta.dir, '../../target'), { recursive: true });

let rustWarmed;
const warmRust = () => (rustWarmed ??= warmRustRenderer());
const rustTest = (name, fn, timeout) => describe('rust renderer', () => {
  beforeAll(warmRust, 1_800_000);
  test(name, fn, timeout);
});

const source = `routes nav
  home "/" render=build activate=interaction
  docs "/docs" render=build activate=interaction
  start "/docs/guide/start" render=build activate=interaction
  idle "/idle" render=build activate=idle
  live "/live" render=client
  notfound render=build activate=interaction

component App
  state count = 0
  action add
    count = count + 1
  view
    main
      text \`At \${top(nav).name}\`
      if top(nav).name != "notfound"
        button press=add
          text \`Count \${count}\`
`;

// A page's checkpoint element names its path (`data-path`), and the capture script starts the runtime at once where the
// browser's path is another (LLP 1048.000 D6): a static host's `404.html`, or another page, served at a client route
// draws that route with no act, whatever the page's policy and with no control on it. At its own path, with a trailing
// or repeated slash, a query or a base, a page waits, and its first press loads the runtime from the asset base and is
// replayed. On a path whose characters the engines escape differently, the script still agrees with the runtime's
// comparison (page-checkpoint.js `read`).
rustTest('a rendered page waits at its own path and starts at once when served at another path', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  if (!engines.length) return;
  const drive = async (renderer, base, dist, pages, odd) => {
    const entry = base + JSON.parse(readFileSync(resolve(dist, 'routes.json'), 'utf8')).files['app.js'];
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const { pathname, search } = new URL(req.url);
      const row = pathname.startsWith(base + 'odd/') ? pages.get(odd) : pages.get(pathname + search);
      if (row) return new Response(row[0], { headers: { 'Content-Type': 'text/html' } });
      const file = pathname.startsWith(base) && Bun.file(resolve(dist, pathname.slice(base.length)));
      return file && await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    } });
    try {
      for (const engine of engines) {
        const browser = await suiteBrowser(engine);
        try {
          const page = await browser.newPage();
          await page.addInitScript(() => {
            // The capture script asks for an idle callback, for the page module, as soon as it has decided whether to
            // start the runtime: a page with no runtime once that callback has run is waiting. An `idle` page's own
            // start is withheld (`?from=idle`), so only its path can have started it.
            const idle = self.requestIdleCallback ?? self.setTimeout;
            self.requestIdleCallback = callback => location.search === '?from=idle' ? 0 : idle.call(self, (...args) => {
              callback(...args);
              self.captureDecided = true;
            });
          });
          const requests = [];
          page.on('request', req => requests.push(new URL(req.url()).pathname));
          for (const [target, [, name, starts]] of pages) {
            const at = `${renderer}/${engine} ${target}`;
            requests.length = 0;
            await page.goto(server.url.origin + target);
            await page.getByText(`At ${name}`, { exact: true }).waitFor({ timeout: 5000 });
            if (starts) {
              expect(await page.evaluate(() => !!self.exact.ready), at).toBe(true);
              continue;
            }
            await page.waitForFunction(() => self.captureDecided, null, { timeout: 5000 });
            const [waiting, pathname, path] = await page.evaluate(() => [self.exact.ready === undefined, location.pathname,
              document.querySelector('script[type="application/vnd.exact.checkpoint"]').dataset.path]);
            expect(path, at).toBe(documentPath(canonical(pathname)));
            expect([waiting, requests.includes(entry)], at).toEqual([true, false]);
            if (name === 'notfound') {
              expect(await page.getByRole('button').count(), at).toBe(0);
            } else {
              await page.getByRole('button', { name: 'Count 0' }).click();
              await page.getByRole('button', { name: 'Count 1' }).waitFor({ timeout: 5000 });
            }
          }
        } finally { await browser.close(); }
      }
    } finally { server.stop(true); }
  };
  for (const renderer of ['js', 'rust']) await renderedPages(source, async (_, html, dist) => {
    const home = html(''), docs = html('docs'), start = html('docs/guide/start');
    const notfound = readFileSync(resolve(dist, '404.html'), 'utf8');
    await drive(renderer, '/', dist, new Map([
      ['/live', [notfound, 'live', true]],
      ['/live?from=index', [home, 'live', true]],
      ['/live?from=idle', [html('idle'), 'live', true]],
      ['/live/', [home, 'notfound', true]],
      ['/nowhere', [docs, 'notfound', true]],
      ['/', [home, 'home']],
      ['/docs', [docs, 'docs']],
      ['/docs/', [docs, 'docs']],
      ['/docs//?topic=paths', [docs, 'docs']],
      ['/docs/guide/start', [start, 'start']],
      ['/docs/guide/start/', [start, 'start']],
      ['/404.html', [notfound, 'notfound']],
    ]));
  }, {}, {}, renderer);
  const base = '/site/';
  const { renderer } = await import('./render.mjs');
  await renderedPages(source.replace('notfound render=build', 'notfound render=request'), async (_, html, dist) => {
    const home = html(''), docs = html('docs'), start = html('docs/guide/start');
    const odd = '/site/odd/a|b^c/{d}&amp;"<>`-é [%2f%ff]';
    const missing = await renderer(dist)(odd);
    expect(missing.status).toBe(404);
    await drive('js', base, dist, new Map([
      ['/site/live', [home, 'live', true]],
      ['/site', [home, 'home']],
      ['/site/', [home, 'home']],
      ['/site/docs', [docs, 'docs']],
      ['/site/docs/', [docs, 'docs']],
      ['/site/docs/guide/start', [start, 'start']],
      ['/site/docs/guide/start/', [start, 'start']],
      [odd, [missing.html, 'notfound']],
    ]), odd);
  }, {}, { host: { web: { base } } });
}, 300_000);

// A served page draws its symbols with no script (LLP 1048.000 §1): the page's sheet holds their rule and each one's
// style its mask, at the weight, direction and fit the document's tree says. The runtime's pass draws them from computed
// style when the reader first acts, and finds nothing to change: in a button too, whose weight is its rule's (the
// shell's, and in a menu the look's), and under a bound text style, whose weight is the style's.
test('a page that waits for its reader draws its symbols before they act, as its runtime then draws them', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  await renderedPages(`routes nav
  home "/" render=build activate=interaction

component App
  state count = 0
  state body = false
  action add
    count = count + 1
  view
    column
      column width=160 background-color="white" color="rgb(200, 0, 0)" font-size=40 font-weight=700 testId="symbols"
        image "symbol:star"
        row direction="rtl"
          image "symbol:forward-chevron"
        image "symbol:close" width=16 height=12 object-fit="cover" object-position="left top"
        image "symbol:play-fill"
        image "symbol:star" width=100 height=60 object-fit="none"
        image "symbol:star" width=100 height=60 object-fit="scale-down"
        button press=add aria-label="Add"
          image "symbol:star"
        column role="menu"
          button press=add aria-label="More"
            image "symbol:star"
        column font=(body ? "-exact-body" : "-exact-headline") font-weight=(body ? 700 : none)
          image "symbol:add"
        image "symbol:"
      button press=add
        text \`Count \${count}\`
`, async (_, html, dist) => {
    const entry = '/' + JSON.parse(readFileSync(resolve(dist, 'routes.json'), 'utf8')).files['app.js'];
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
      const { pathname } = new URL(req.url);
      if (pathname === '/') return new Response(html(''), { headers: { 'Content-Type': 'text/html' } });
      return new Response(Bun.file(resolve(dist, pathname.slice(1))));
    } });
    try {
      for (const engine of engines) {
        const browser = await suiteBrowser(engine);
        try {
          const page = await browser.newPage({ deviceScaleFactor: 1 });
          const requests = [];
          page.on('request', req => requests.push(new URL(req.url()).pathname));
          await page.goto(server.url.href);
          await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
          const symbols = page.getByTestId('symbols'), clip = await symbols.boundingBox();
          const read = () => symbols.locator('img').evaluateAll(images => images.map(el => {
            const { x, y, width, height } = el.getBoundingClientRect();
            const cs = getComputedStyle(el);
            const { backgroundColor, maskImage, maskSize, maskPosition } = cs;
            return { x, y, width, height, backgroundColor, maskImage, maskSize, maskPosition,
              mask: cs.getPropertyValue('--exact-symbol-mask').trim() };
          }));
          // Each picture's pixels, a row of [r, g, b] each.
          const pixels = async images => {
            const shot = decodePng(await page.screenshot({ clip }));
            return images.map(({ x, y, width, height }) => {
              const out = [], [left, top, right, bottom] = [x - clip.x, y - clip.y, x - clip.x + width, y - clip.y + height].map(Math.round);
              for (let row = top; row < bottom; row++) for (let col = left; col < right; col++) {
                const at = (row * shot.width + col) * 4;
                out.push([...shot.data.subarray(at, at + 3)]);
              }
              return out;
            });
          };
          const served = await read(), drawn = await pixels(served);
          expect(served.slice(0, 6).map(({ width, height }) => [width, height]), engine)
            .toEqual([[48, 48], [48, 48], [16, 12], [48, 48], [100, 60], [100, 60]]);
          expect(served.at(-1).width, engine).toBe(40);
          expect([served[0].maskSize, served[0].maskPosition, served[2].maskSize, served[2].maskPosition, served[4].maskSize], engine)
            .toEqual(['100% 100%', '50% 50%', 'cover', '0% 0%', 'auto']);
          for (const [i, { mask, maskImage, backgroundColor }] of served.entries()) {
            const ink = drawn[i].filter(([r, g, b]) => r >= 200 && r <= 220 && g === b && g < 90).length;
            if (i === served.length - 1) {
              // No path, so no mask: the rule's own draws nothing, where none at all would fill the box with the ink.
              expect([mask, maskImage.startsWith('linear-gradient('), drawn[i].every(([r, g, b]) => r === 255 && g === 255 && b === 255)], engine).toEqual(['', true, true]);
              continue;
            }
            expect(maskImage, engine).toStartWith('url("data:image/svg+xml,');
            // A shape, not its box filled or left empty: in the page's colour, or in a button (6 and 7) in the button's
            // own, over the button's ground.
            const shape = [6, 7].includes(i) ? drawn[i].some(p => p.some((c, k) => c !== drawn[i][0][k])) : backgroundColor === 'rgb(200, 0, 0)' && ink > 0 && ink < drawn[i].length;
            expect(shape, `${engine}, symbol ${i}`).toBe(true);
          }
          expect([await page.evaluate(() => !!self.exact?.ready), requests.includes(entry)], engine).toEqual([false, false]);
          await page.getByRole('button', { name: 'Count 0' }).click();
          await page.getByRole('button', { name: 'Count 1' }).waitFor({ timeout: 5000 });
          await page.waitForFunction(() => self.exact?.ready && [...document.querySelectorAll('img')]
            .every(el => el.style.getPropertyValue('--exact-symbol-fit')), null, { timeout: 5000 });
          await page.evaluate(() => new Promise(done => requestAnimationFrame(() => requestAnimationFrame(done))));
          const adopted = await read(), redrawn = await pixels(adopted);
          const box = images => images.map(({ x, y, width, height }) => [x, y, width, height]);
          expect(box(adopted), engine).toEqual(box(served));
          // The pass leaves every pixel as it was, and each mask's text but in a button, whose symbol the look sizes
          // (the same drawing at another natural size), and for no path, where it writes an empty one.
          const changed = redrawn.map((after, i) => after.filter((p, at) => p.some((c, k) => c !== drawn[i][at][k])).length);
          expect(changed, engine).toEqual(served.map(() => 0));
          const texts = images => [0, 1, 2, 3, 4, 5, 8].map(i => images[i].mask);
          expect(texts(adopted), engine).toEqual(texts(served));
          expect(requests, engine).toContain(entry);
        } finally { await browser.close(); }
      }
    } finally { server.stop(true); }
  });
}, 120000);

const withShortcuts = `routes nav
  home "/" render=build activate=interaction

component App
  state count = 0
  state draft = ""
  action add
    count = count + 1
  action edit(value: string)
    draft = value
  view
    column
      button press=add aria-keyshortcuts="Meta+Shift+O" testId="open"
        text \`Count \${count}\`
      button "Add" press=add aria-keyshortcuts="j" testId="add"
      button "More shortcuts" press=add aria-keyshortcuts="Meta+B Shift+1 Alt+c Control++ Escape"
      input type="text" testId="field"
      input type="checkbox" testId="check"
      input type="email" testId="email"
      input value=draft change=edit testId="draft"
      text \`Edited \${draft}\` testId="edited"
`;

function serveShortcutPage(html, dist, intercept = () => {}) {
  expect(html).toContain('data-activate="interaction"');
  return Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
    const { pathname } = new URL(req.url);
    return await intercept(pathname) ?? (pathname === '/'
      ? new Response(html, { headers: { 'Content-Type': 'text/html' } })
      : new Response(Bun.file(resolve(dist, pathname.slice(1)))));
  } });
}

async function shortcutInputReady(page) {
  await page.waitForFunction(() => globalThis.__exactPressFeedback, null, { timeout: 5000 });
  await page.evaluate(() => globalThis.__exactPressFeedback());
}

rustTest('a declared shortcut pressed first wakes the page and presses its button once', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  for (const renderer of ['js', 'rust']) await renderedPages(withShortcuts, async (_, html, dist) => {
    const server = serveShortcutPage(html(''), dist);
    try {
      for (const engine of engines) {
        const browser = await suiteBrowser(engine);
        try {
          const page = await browser.newPage();
          await page.addInitScript(() => addEventListener('keydown', event => {
            globalThis.keyPrevented = event.defaultPrevented;
          }));
          const field = page.getByTestId('field'), count = page.getByTestId('open');
          const sleeping = () => page.evaluate(() => !self.exact.ready);
          const bodyFocused = () => page.evaluate(() => document.activeElement === document.body);
          await page.goto(server.url.href);
          for (const key of ['Meta+Shift+P', 'o', 'ArrowDown']) {
            await page.keyboard.press(key);
            expect(await sleeping(), `${renderer}/${engine}: ${key}`).toBe(true);
          }
          await field.press('j');
          expect(await sleeping(), `${renderer}/${engine}: typing in the field`).toBe(true);
          expect(await field.inputValue()).toBe('j');
          await field.blur();
          expect(await bodyFocused()).toBe(true);
          await page.keyboard.press('Meta+Shift+O');
          expect(await page.evaluate(() => globalThis.keyPrevented)).toBe(true);
          await page.getByText('Count 1', { exact: true }).waitFor({ timeout: 5000 });
          await page.evaluate(() => globalThis.__exactPressFeedback());
          expect(await count.textContent()).toBe('Count 1');
          await page.keyboard.press('Meta+Shift+O');
          await page.getByText('Count 2', { exact: true }).waitFor({ timeout: 5000 });

          await page.goto(server.url.href);
          expect(await bodyFocused()).toBe(true);
          await page.keyboard.press('j');
          expect(await page.evaluate(() => globalThis.keyPrevented)).toBe(true);
          await page.getByText('Count 1', { exact: true }).waitFor({ timeout: 5000 });
        } finally { await browser.close(); }
      }
    } finally { server.stop(true); }
  }, {}, {}, renderer);
}, 300_000);

test('the capture script wakes the page for every key the shortcut rule acts on', async () => {
  const engines = await drivable(['chromium']);
  if (!engines.length) return;
  const fixture = withShortcuts.replace('  action add\n', `  state rowCount = 0
  action pressRow
    rowCount = rowCount + 1
  action add
`) + `      input type="number" testId="number"
      button "Hidden shortcut" display="none" press=add aria-keyshortcuts="Meta+C"
      button "Invisible shortcut" visibility="hidden" press=add aria-keyshortcuts="Control+A"
      button "Early cancellation" press=add aria-keyshortcuts="k"
      button "Late cancellation" press=add aria-keyshortcuts="l"
      button "Browser shortcuts" press=add aria-keyshortcuts="F5 Alt+ArrowLeft"
      button "Lowercase key name" press=add aria-keyshortcuts="Control+backspace"
      button "Enter shortcut" press=add aria-keyshortcuts="Enter" testId="enter"
      button "Space shortcut" press=add aria-keyshortcuts="Space" testId="space"
      button "Other button" press=add testId="other"
      button "Modified Enter shortcut" press=add aria-keyshortcuts="Meta+Enter"
      row press=pressRow testId="row"
        text \`Row presses \${rowCount}\` testId="row-count"
        box tabindex=0 testId="row-child"
          text "Focusable child"
`;
  const rows = [
    // Focus, keydown, whether the awake rule takes it, whether it is prevented while asleep, and expected replay.
    [null, { key: 'O', code: 'KeyO', metaKey: true, shiftKey: true }, true, true],
    [null, { key: 'o', code: 'KeyO', metaKey: true }, false, false],
    [null, { key: 'o', code: 'KeyO' }, false, false],
    [null, { key: 'j', code: 'KeyJ' }, true, true],
    ['field', { key: 'j', code: 'KeyJ' }, false, false],
    ['email', { key: 'j', code: 'KeyJ' }, false, false],
    ['number', { key: 'j', code: 'KeyJ' }, false, false],
    ['check', { key: 'j', code: 'KeyJ' }, true, true],
    ['field', { key: 'b', code: 'KeyB', metaKey: true }, true, true],
    [null, { key: '!', code: 'Digit1', shiftKey: true }, true, false],
    [null, { key: 'ç', code: 'KeyC', altKey: true }, true, false],
    [null, { key: 'Dead', code: 'KeyC', altKey: true }, true, false],
    [null, { key: '+', code: 'NumpadAdd', ctrlKey: true }, true, true],
    ['field', { key: 'Escape', code: 'Escape' }, true, false],
    [null, { key: 'ArrowDown', code: 'ArrowDown' }, false, false],
    [null, { key: 'j', code: 'KeyJ', isComposing: true }, false, false],
    [null, { key: 'O', code: 'KeyO', metaKey: true, shiftKey: true, keyCode: 229 }, false, false],
    [null, { code: 'KeyJ' }, false, false],
    [null, { key: 'ㅠ', code: 'KeyB', metaKey: true }, true, false],
    [null, { key: 'ф', code: 'KeyA', metaKey: true }, false, false, { wake: 'maybe' }],
    [null, { key: 'c', code: 'KeyC', metaKey: true }, false, false, { wake: 'wakes' }],
    ['field', { key: 'a', code: 'KeyA', ctrlKey: true }, false, false, { wake: 'wakes' }],
    [null, { key: 'k', code: 'KeyK' }, false, true],
    [null, { key: 'l', code: 'KeyL' }, true, true],
    [null, { key: 'F5', code: 'F5' }, true, true],
    [null, { key: 'ArrowLeft', code: 'ArrowLeft', altKey: true }, true, true],
    ['field', { key: 'Backspace', code: 'Backspace', ctrlKey: true }, false, false],
    ['row', { key: 'Enter', code: 'Enter', metaKey: true }, true, true],
    ['row-child', 'Enter', true, false, { clicked: 'enter' }],
    ['row', { key: 'Enter', code: 'Enter', repeat: true }, false, false, { wake: 'maybe' }],
    ['enter', 'Enter', true, false],
    ['space', 'Space', true, false],
    ['other', 'Enter', false, false, { wake: 'wakes' }],
  ];
  const dispatch = (page, focus, init) => page.evaluate(([focus, { keyCode, ...init }]) => {
    if (focus) document.querySelector(`[data-testid="${focus}"]`).focus();
    else document.activeElement.blur();
    const event = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, composed: true, ...init });
    if (keyCode !== undefined) Object.defineProperty(event, 'keyCode', { value: keyCode });
    self.clickedButtons = [];
    document.activeElement.dispatchEvent(event);
    return { woke: !!self.exact.ready, prevented: event.defaultPrevented, alreadyPrevented: self.keyAlreadyPrevented,
      cancelledLate: self.lastKeyCancelledLate === event, clickedButtons: self.clickedButtons };
  }, [focus, init]);
  const press = async (page, focus, key) => {
    await page.getByTestId(focus).focus();
    await page.evaluate(() => { self.clickedButtons = []; });
    await page.keyboard.press(key);
    return page.evaluate(() => ({ woke: !!self.exact.ready, prevented: self.lastKey.defaultPrevented,
      alreadyPrevented: self.keyAlreadyPrevented, clickedButtons: self.clickedButtons }));
  };
  await renderedPages(fixture, async (_, html, dist) => {
    const server = serveShortcutPage(html(''), dist);
    const browser = await suiteBrowser('chromium');
    try {
      const cold = await browser.newPage(), live = await browser.newPage();
      for (const page of [cold, live]) await page.addInitScript(() => {
        addEventListener('keydown', event => {
          if (event.key === 'k') event.preventDefault();
          self.keyAlreadyPrevented = event.defaultPrevented;
          self.lastKey = event;
        }, true);
        document.addEventListener('DOMContentLoaded', () => {
          document.body.addEventListener('keydown', event => {
            if (event.key !== 'l') return;
            event.preventDefault();
            self.lastKeyCancelledLate = event;
          });
        }, { once: true });
        addEventListener('click', event => {
          const button = event.target.closest('button');
          if (button) self.clickedButtons?.push(button.dataset.testid);
        }, true);
      });
      await live.goto(server.url.href);
      await live.getByTestId('open').click();
      await shortcutInputReady(live);
      for (const [focus, init, expected, coldPrevented, { wake, count, rowCount = 0, clicked = focus } = {}] of rows) {
        await cold.goto(server.url.href);
        const realKey = typeof init === 'string';
        const send = realKey ? press : dispatch;
        const { woke, prevented, cancelledLate } = await send(cold, focus, init);
        const { prevented: livePrevented, alreadyPrevented, cancelledLate: liveCancelledLate, clickedButtons } = await send(live, focus, init);
        const ruleTookKey = livePrevented && !alreadyPrevented && !liveCancelledLate;
        const row = JSON.stringify([focus ?? 'body', init]);
        expect(ruleTookKey, row).toBe(expected);
        expect(prevented, row).toBe(coldPrevented);
        if (init.key === 'l') expect(cancelledLate, row).toBe(true);
        if (alreadyPrevented) expect(clickedButtons, row).toEqual([]);
        if (ruleTookKey || wake === 'wakes') expect(woke, row).toBe(true);
        if (!wake) expect(woke, row).toBe(ruleTookKey);
        if (woke) await shortcutInputReady(cold);
        expect(await cold.getByTestId('open').textContent(), row).toBe(`Count ${count ?? Number(ruleTookKey || realKey)}`);
        expect(await cold.getByTestId('row-count').textContent(), row).toBe(`Row presses ${rowCount}`);
        if (realKey) expect(await cold.evaluate(() => [...new Set(self.clickedButtons)]), row).toEqual(rowCount ? [] : [clicked]);
      }
    } finally { await browser.close(); server.stop(true); }
  });
}, 120_000);

rustTest('after a failed load only the next act runs and the earlier edit is kept', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  if (!engines.length) return;
  const fixture = withShortcuts.replace('  action add\n', `  state retryCount = 0
  action retry
    retryCount = retryCount + 1
  action add
`) + `      button press=retry aria-keyshortcuts="Meta+Shift+P" testId="retry"
        text \`Retry count \${retryCount}\`
`;
  for (const renderer of ['js', 'rust']) await renderedPages(fixture, async (_, html, dist) => {
    const document = html('');
    const checkpoint = /(<script type="application\/vnd.exact.checkpoint"[^>]*?)>([\s\S]*?)<\/script>/.exec(document);
    const [, tag, answers] = checkpoint;
    const entry = new URL(/data-entry="([^"]+)"/.exec(tag)[1], 'http://localhost').pathname;
    const answerPath = '/answer.json';
    const htmlWithNamedAnswers = document.replace(checkpoint[0], tag + ` data-src="${answerPath}"></script>`);
    for (const engine of engines) {
      const browser = await suiteBrowser(engine);
      const fail = Promise.withResolvers();
      let entries = 0, checkpoints = 0;
      const server = serveShortcutPage(htmlWithNamedAnswers, dist, async path => {
        const headers = { 'Cache-Control': 'no-store' };
        if (path === answerPath) {
          checkpoints++;
          return new Response(answers, { headers });
        }
        if (path !== entry || ++entries !== 1) return;
        await fail.promise;
        return new Response(null, { status: 404, headers });
      });
      try {
        const page = await browser.newPage();
        const open = page.getByTestId('open'), draft = page.getByTestId('draft');
        const pressAndWaitForRequests = press => Promise.all([
          ...[entry, answerPath].map(path => page.waitForRequest(req => new URL(req.url()).pathname === path, { timeout: 5000 })),
          press(),
        ]);
        await page.goto(server.url.href);
        await pressAndWaitForRequests(() => page.keyboard.press('Meta+Shift+O'));
        await open.click();
        await draft.fill('kept');
        await draft.blur();
        const failure = page.waitForEvent('pageerror', { timeout: 5000 });
        fail.resolve();
        await failure;
        await page.waitForFunction(() => !self.exact.ready && !self.exact.answers, null, { timeout: 5000 });
        expect([entries, checkpoints], `${renderer}/${engine}`).toEqual([1, 1]);

        expect(await page.evaluate(() => document.activeElement === document.body)).toBe(true);
        await pressAndWaitForRequests(() => page.keyboard.press('Meta+Shift+P'));
        await page.getByText('Retry count 1', { exact: true }).waitFor({ timeout: 5000 });
        await shortcutInputReady(page);
        expect(await open.textContent()).toBe('Count 0');
        expect(await page.getByTestId('retry').textContent()).toBe('Retry count 1');
        expect(await page.getByTestId('edited').textContent()).toBe('Edited kept');
        expect([entries, checkpoints], `${renderer}/${engine}`).toEqual([2, 2]);
      } finally { fail.resolve(); await browser.close(); server.stop(true); }
    }
  }, {}, {}, renderer);
}, 300_000);

test('a shortcut pressed before the checkpoint arrives wakes the page when it is parsed', async () => {
  const engines = await drivable(['chromium']);
  if (!engines.length) return;
  await renderedPages(withShortcuts, async (_, html, dist) => {
    const document = html('');
    const checkpoint = '<script type="application/vnd.exact.checkpoint"';
    const at = document.indexOf(checkpoint);
    expect(at).toBeGreaterThan(0);
    const release = Promise.withResolvers();
    const encoder = new TextEncoder();
    const server = serveShortcutPage(document, dist, path => {
      if (path !== '/') return;
      return new Response(new ReadableStream({
        async start(stream) {
          stream.enqueue(encoder.encode(document.slice(0, at)));
          await release.promise;
          stream.enqueue(encoder.encode(document.slice(at)));
          stream.close();
        },
      }), { headers: { 'Content-Type': 'text/html' } });
    });
    const browser = await suiteBrowser('chromium');
    try {
      const page = await browser.newPage();
      const open = page.getByTestId('open');
      await page.goto(server.url.href, { waitUntil: 'commit' });
      await open.waitFor({ state: 'attached', timeout: 5000 });
      expect(await page.evaluate(() => [
        document.readyState,
        !!document.querySelector('script[type="application/vnd.exact.checkpoint"]'),
        typeof self.exact?.keys,
      ])).toEqual(['loading', false, 'function']);
      await page.keyboard.press('Meta+Shift+O');
      expect(await page.evaluate(() => !!self.exact.ready)).toBe(false);
      release.resolve();
      await page.getByText('Count 1', { exact: true }).waitFor({ timeout: 5000 });
      await shortcutInputReady(page);
      expect(await open.textContent()).toBe('Count 1');
    } finally { release.resolve(); await browser.close(); server.stop(true); }
  });
}, 120_000);

test('shortcut replay checks the event and its target and uses each key once', async () => {
  const engines = await drivable(['chromium']);
  if (!engines.length) return;
  await renderedPages(withShortcuts, async (_, html, dist) => {
    const server = serveShortcutPage(html(''), dist);
    const browser = await suiteBrowser('chromium');
    try {
      const page = await browser.newPage();
      await page.addInitScript(() => addEventListener('keydown', event => { self.typedKey = event; }, { once: true }));
      await page.goto(server.url.href);
      const field = page.getByTestId('field'), open = page.getByTestId('open');
      await field.focus();
      await page.keyboard.press('j');
      expect(await field.inputValue()).toBe('j');
      expect(await field.evaluate(field => self.typedKey.isTrusted && self.typedKey.target === field)).toBe(true);
      await field.blur();
      await page.evaluate(() => {
        self.clicks = [];
        for (const button of document.querySelectorAll('[data-testid="open"], [data-testid="add"]')) {
          // The ordinary click uses the element's DOM method. The input click dispatches an event directly.
          let inClick = false;
          button.click = () => {
            inClick = true;
            try { HTMLElement.prototype.click.call(button); } finally { inClick = false; }
          };
          button.addEventListener('click', event => self.clicks.push([button.dataset.testid, inClick, event.isTrusted]));
        }
        const chord = { key: 'O', code: 'KeyO', metaKey: true, shiftKey: true, ctrlKey: false, altKey: false };
        const keys = self.exact.keys;
        self.exact.keys = () => {
          const kept = keys();
          return [
            ...kept,
            [{ ...chord, isTrusted: true }, [document.body]],
            [self.typedKey, [document.body]],
            kept.find(([event]) => event.isTrusted),
          ];
        };
        // Capture both shortcuts in the same turn, before boot takes the keys.
        addEventListener('keydown', () => {
          document.body.dispatchEvent(new KeyboardEvent('keydown', { ...chord, bubbles: true, cancelable: true }));
        }, { once: true });
      });
      await page.keyboard.press('j');
      await shortcutInputReady(page);
      expect(await open.textContent()).toBe('Count 2');
      expect(await page.evaluate(() => self.clicks)).toEqual([['add', false, false], ['open', true, false]]);
    } finally { await browser.close(); server.stop(true); }
  });
}, 120_000);

const pageLinks = `routes nav
  home "/" render=build activate=interaction
  about "/about" render=build activate=interaction
  idle "/idle" render=build activate=idle
  other "/other" render=build activate=interaction
  odd "/odd/a|b" render=build activate=interaction

component App
  action goOther
    nav = go(nav, "/other#sec")
  action follow(url: string)
    nav = go(nav, url)
  view
    main navigationKey=\`\${top(nav).id}\` navigate=follow
      for e in stack(nav) key=e.id
        column navigationKey=\`\${e.id}\`
          row position="sticky" top=0 background-color="white" gap=12 padding=8
            link href="#help" testId="frag"
              text "Help"
            link href="?tab=b" testId="query"
              text "Tab B"
            link href=" #help" testId="space-frag"
              text "Space help"
            button press=goOther testId="go-other"
              text "Go Other"
          column height=2000
          text "Help section" id="help" testId="help"
          column height=1000
          text "Other section" id="sec"
`;

// LLP 1007 §4 and 1048.007 D1: a fragment click stays in the waiting document
// even when the file base or the build's address differs from the reader's URL.
test('a rendered page refreshes fragment and query links at parse before its runtime runs', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  if (!engines.length) return;
  const genId = 'a'.repeat(32);
  const deployments = [
    { name: 'root', base: '/', generation: false },
    { name: 'mount', base: '/app/', generation: false },
    { name: 'generation', base: '/', generation: true },
  ];
  for (const { name, base, generation } of deployments) {
    const prefix = base.slice(0, -1), assetPrefix = generation ? `${base}.exact/gen/${genId}/` : base;
    await renderedPages(pageLinks, async (_, html, dist) => {
      const pageOf = route => {
        const raw = html(route);
        return generation ? withGenerationBase(raw, genId, base) : raw;
      };
      const entryFile = JSON.parse(readFileSync(resolve(dist, 'routes.json'), 'utf8')).files['app.js'];
      writeFileSync(resolve(dist, '.exact-build.json'), JSON.stringify({ exactBuild: 1, target: 'js', files: buildFileCards(dist) }));
      let docHits = 0, holdEntry = null, holdDefer = null, holdBlock = null;
      const server = Bun.serve({ hostname: '127.0.0.1', port: 0, idleTimeout: 0, async fetch(req) {
        const { pathname, searchParams } = new URL(req.url);
        if (pathname === '/defer.js') {
          if (holdDefer) await holdDefer;
          return new Response('self.deferRan = true;', { headers: { 'Content-Type': 'text/javascript' } });
        }
        if (pathname === '/block.js') {
          if (holdBlock) await holdBlock;
          return new Response('self.blockRan = true;', { headers: { 'Content-Type': 'text/javascript' } });
        }
        if (pathname === assetPrefix + entryFile && holdEntry) await holdEntry;
        if (pathname === prefix || pathname === base) { docHits++; return new Response(pageOf(''), { headers: { 'Content-Type': 'text/html' } }); }
        if (pathname === prefix + '/about' || pathname === prefix + '/about/') {
          docHits++;
          let body = pageOf('about');
          if (searchParams.has('defer')) body = body.replace('<div id="exact-root"', '<script defer src="/defer.js"></script><div id="exact-root"');
          if (searchParams.has('block')) body = body.replace('<script type="application/vnd.exact.checkpoint"', '<a id="late-block" href="/about#late" data-exact-href="#late">Late</a><script src="/block.js"></script><script type="application/vnd.exact.checkpoint"');
          if (searchParams.has('strip')) body = body.replaceAll(`${prefix}/about#help`, `${prefix}/about?strip=1#help`).replace('<div id="exact-root"', `<script>history.replaceState(null,"","${prefix}/about");</script><div id="exact-root"`);
          return new Response(body, { headers: { 'Content-Type': 'text/html' } });
        }
        if (pathname === prefix + '/idle' || pathname === prefix + '/idle/') { docHits++; return new Response(pageOf('idle'), { headers: { 'Content-Type': 'text/html' } }); }
        if (pathname === prefix + '/odd/a%7Cb' || pathname === prefix + '/odd/a|b') { docHits++; return new Response(pageOf('odd/a%7Cb'), { headers: { 'Content-Type': 'text/html' } }); }
        if (pathname.startsWith(assetPrefix)) {
          const file = Bun.file(resolve(dist, pathname.slice(assetPrefix.length)));
          if (await file.exists()) return new Response(file);
        }
        return new Response(null, { status: 404 });
      } });
      try {
        for (const engine of engines) {
          const browser = await suiteBrowser(engine);
          try {
            // One-sidedness: at the rendered address with an empty query, capture.js writes no href attribute.
            const spyPage = await browser.newPage();
            await spyPage.addInitScript(() => {
              self.hrefWrites = [];
              const orig = Element.prototype.setAttribute;
              Element.prototype.setAttribute = function (k, v) {
                if (k === 'href' && this.localName === 'a' && this.hasAttribute('data-exact-href')) self.hrefWrites.push([this.dataset.testid, v]);
                return orig.call(this, k, v);
              };
            });
            for (const rendered of base === '/' ? ['/about'] : ['/app/about', '/app/']) {
              await spyPage.goto(server.url.origin + rendered, { waitUntil: 'domcontentloaded' });
              const [writes, fragHref, queryHref] = await spyPage.evaluate(() => [
                self.hrefWrites,
                document.querySelector('[data-testid="frag"]').getAttribute('href'),
                document.querySelector('[data-testid="query"]').getAttribute('href'),
              ]);
              expect(writes, `${name}/${engine} ${rendered}`).toEqual([]);
              expect([fragHref, queryHref], `${name}/${engine} ${rendered}`).toEqual([rendered + '#help', rendered + '?tab=b']);
            }
            if (base === '/app/') {
              // Slashless mount root serves home rendered at /app/; capture.js refreshes /app/#help to /app#help.
              await spyPage.goto(server.url.origin + '/app', { waitUntil: 'domcontentloaded' });
              const [fragHref, queryHref] = await spyPage.evaluate(() => [
                document.querySelector('[data-testid="frag"]').getAttribute('href'),
                document.querySelector('[data-testid="query"]').getAttribute('href'),
              ]);
              expect([fragHref, queryHref], `${name}/${engine} /app`).toEqual(['/app#help', '/app?tab=b']);
            }
            await spyPage.close();

            // Before the runtime loads (`activate=idle` with app.js held) and on a waiting page (`activate=interaction`):
            // at `/about?utm=x`, `/about/`, and `/about?`, clicking `#help`
            // loads no document, does not wake a waiting page, sets `:target`, and Back restores the address.
            const cases = [
              { url: `${prefix}/idle?utm=x`, path: `${prefix}/idle`, query: '?utm=x', idle: true },
              { url: `${prefix}/idle/`, path: `${prefix}/idle/`, query: '', idle: true },
              { url: `${prefix}/about?utm=x`, path: `${prefix}/about`, query: '?utm=x', idle: false },
              { url: `${prefix}/about/`, path: `${prefix}/about/`, query: '', idle: false },
              { url: `${prefix}/about?`, path: `${prefix}/about`, query: '?', idle: false },
            ];
            for (const c of cases) {
              const at = `${name}/${engine} ${c.url}`;
              let releaseEntry;
              holdEntry = c.idle ? new Promise(r => { releaseEntry = r; }) : null;
              const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
              try {
                const entryAsked = [];
                page.on('request', req => { if (new URL(req.url()).pathname === assetPrefix + entryFile) entryAsked.push(req.url()); });
                docHits = 0;
                await page.goto(server.url.origin + c.url, { waitUntil: 'domcontentloaded' });
                const pathQuery = c.path + c.query;
                const read = await page.evaluate(() => {
                  const get = id => { const a = document.querySelector(`[data-testid="${id}"]`); return [a.getAttribute('href'), a.href]; };
                  return { ready: self.exact?.ready === true, frag: get('frag'), query: get('query'), space: get('space-frag') };
                });
                expect(read.ready, at).toBe(false);
                expect(read.frag, at).toEqual([pathQuery + '#help', server.url.origin + pathQuery + '#help']);
                expect(read.query, at).toEqual([c.path + '?tab=b', server.url.origin + c.path + '?tab=b']);
                expect(read.space, at).toEqual([pathQuery + '#help', server.url.origin + pathQuery + '#help']);
                const hitsBefore = docHits;
                await page.evaluate(() => { self.sameDoc = true; });
                await page.getByTestId('frag').click();
                await page.waitForFunction(() => location.hash === '#help', null, { timeout: 5000 });
                const afterClick = await page.evaluate(() => ({
                  sameDoc: self.sameDoc === true,
                  ready: self.exact?.ready === true,
                  target: document.querySelector('#help')?.matches(':target') === true,
                  url: location.href,
                }));
                expect(afterClick, at).toEqual({
                  sameDoc: true,
                  ready: false,
                  target: true,
                  url: server.url.origin + pathQuery + '#help',
                });
                expect(docHits, at).toBe(hitsBefore);
                if (!c.idle) expect(entryAsked, at).toEqual([]);
                await page.goBack();
                await page.waitForFunction(() => location.hash === '', null, { timeout: 5000 });
                expect(await page.evaluate(() => [self.sameDoc === true, location.href]), at).toEqual([true, server.url.origin + pathQuery]);
              } finally {
                holdEntry = null;
                releaseEntry?.();
                await page.close();
              }
            }

            if (name !== 'generation') {
              const site = createServer((req, res) => serveBuildTree(dist, req, res));
              await new Promise(resolve => site.listen(0, '127.0.0.1', resolve));
              const address = `http://127.0.0.1:${site.address().port}${prefix}/about?utm=x`;
              const noJs = await browser.newPage({ javaScriptEnabled: false, viewport: { width: 800, height: 600 } });
              const documents = [];
              noJs.on('request', req => { if (req.isNavigationRequest()) documents.push(req.url()); });
              try {
                await noJs.goto(address);
                expect(await noJs.getByTestId('frag').getAttribute('href')).toBe(`${prefix}/about?utm=x#help`);
                expect(await noJs.getByTestId('query').getAttribute('href')).toBe(`${prefix}/about?tab=b`);
                const fileRoot = `${base}.exact/gen/${generationOf(dist)}/`;
                expect(await noJs.locator('base').getAttribute('href')).toBe(fileRoot);
                const pinned = await fetch(new URL(fileRoot + entryFile, address));
                expect(pinned.ok && await pinned.text() === readFileSync(resolve(dist, entryFile), 'utf8')).toBe(true);
                await noJs.getByTestId('frag').click();
                await noJs.waitForURL(address + '#help', { timeout: 5000 });
                expect(documents).toEqual([address]);
                expect(await noJs.evaluate(() => document.querySelector('#help')?.matches(':target'))).toBe(true);
              } finally { await noJs.close(); site.close(); }
            }

            if (name === 'root') {
              // Refresh at `interactive` before deferred head scripts run.
              let releaseDefer;
              holdDefer = new Promise(r => { releaseDefer = r; });
              const defPage = await browser.newPage({ viewport: { width: 800, height: 600 } });
              try {
                docHits = 0;
                await defPage.goto(server.url.origin + '/about?defer=1&utm=x', { waitUntil: 'commit' });
                await defPage.waitForFunction(() => document.readyState === 'interactive' && !!document.querySelector('[data-testid="frag"]'), null, { timeout: 5000 });
                expect(await defPage.getByTestId('frag').getAttribute('href'), `${engine} interactive before defer`).toBe('/about?defer=1&utm=x#help');
                await defPage.evaluate(() => { self.sameDoc = true; });
                await defPage.getByTestId('frag').click();
                await defPage.waitForFunction(() => location.hash === '#help', null, { timeout: 5000 });
                expect(await defPage.evaluate(() => [self.sameDoc, location.pathname + location.search + location.hash, document.readyState, !!self.deferRan]), `${engine} defer click`)
                  .toEqual([true, '/about?defer=1&utm=x#help', 'interactive', false]);
                expect(docHits, `${engine} defer docHits`).toBe(1);
                releaseDefer();
                await defPage.waitForLoadState('load');
              } finally { holdDefer = null; releaseDefer?.(); await defPage.close(); }

              // While the HTML parser is still `loading` (blocked on a later synchronous script), native link actions
              // such as middle-clicking (`auxclick`), right-clicking (`contextmenu`), and focusing a visible link still
              // open or read the current page's query-preserving address.
              let releaseBlock;
              holdBlock = new Promise(r => { releaseBlock = r; });
              const blkPage = await browser.newPage({ viewport: { width: 800, height: 600 } });
              try {
                await blkPage.goto(server.url.origin + '/about?block=1&utm=x', { waitUntil: 'commit' });
                await blkPage.locator('#late-block').waitFor({ state: 'attached', timeout: 5000 });
                expect(await blkPage.evaluate(() => [document.readyState, !!self.blockRan]), `${engine} blocked parser loading`).toEqual(['loading', false]);
                // WebKit opens a link in a new tab on Cmd-click rather than middle-click, and holds
                // rAF (Playwright's stability check) while a parser-blocking script in `<body>` is pending.
                const openTab = engine === 'webkit' ? { modifiers: ['ControlOrMeta'], force: true } : { button: 'middle' };
                const [auxTab] = await Promise.all([
                  blkPage.context().waitForEvent('page'),
                  blkPage.getByTestId('frag').click(openTab),
                ]);
                try {
                  await auxTab.waitForLoadState('commit');
                  expect(new URL(auxTab.url()).pathname + new URL(auxTab.url()).search + new URL(auxTab.url()).hash, `${engine} loading middle-click`)
                    .toBe('/about?block=1&utm=x#help');
                } finally { await auxTab.close(); }
                // Even for an anchor appended after first paint while still `loading`, `auxclick`, `contextmenu`, and `focusin` refresh it.
                const lateActions = await blkPage.evaluate(() => {
                  const make = (id, ev) => {
                    const a = document.createElement('a');
                    a.id = id;
                    a.setAttribute('href', '/about#late');
                    a.setAttribute('data-exact-href', '#late');
                    a.textContent = id;
                    document.body.appendChild(a);
                    ev(a);
                    return a.getAttribute('href');
                  };
                  return [
                    document.readyState,
                    make('late-ctx', a => a.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true }))),
                    make('late-aux', a => a.dispatchEvent(new MouseEvent('auxclick', { bubbles: true, cancelable: true, button: 1 }))),
                    make('late-foc', a => a.focus()),
                  ];
                });
                expect(lateActions, `${engine} post-paint loading actions`).toEqual([
                  'loading',
                  '/about?block=1&utm=x#late',
                  '/about?block=1&utm=x#late',
                  '/about?block=1&utm=x#late',
                ]);
                // Clicking a focusable element inside an open shadow root wrapped by a post-paint `#help` link
                // while parsing is paused still resolves along `composedPath()` and stays in the same document.
                docHits = 0;
                await blkPage.evaluate(() => {
                  self.sameDoc = true;
                  if (!customElements.get('exact-link-child')) customElements.define('exact-link-child', class extends HTMLElement {
                    constructor() { super(); this.attachShadow({ mode: 'open' }).innerHTML = '<span id="inner" tabindex="0">Shadow Help</span>'; }
                  });
                  const a = document.createElement('a');
                  a.id = 'late-shadow';
                  a.setAttribute('href', '/about#help');
                  a.setAttribute('data-exact-href', '#help');
                  a.appendChild(document.createElement('exact-link-child'));
                  document.getElementById('exact-root').prepend(a);
                });
                await blkPage.locator('#late-shadow exact-link-child >> #inner').click(engine === 'webkit' ? { force: true } : undefined);
                await blkPage.waitForFunction(() => location.hash === '#help', null, { timeout: 5000 });
                expect(await blkPage.evaluate(() => [self.sameDoc, document.readyState, location.pathname + location.search + location.hash]), `${engine} post-paint loading shadow click`)
                  .toEqual([true, 'loading', '/about?block=1&utm=x#help']);
                expect(docHits, `${engine} shadow click loads no second document`).toBe(0);
                releaseBlock();
                await blkPage.waitForLoadState('load');
              } finally { holdBlock = null; releaseBlock?.(); await blkPage.close(); }

              // Head script stripping a server-rendered query, waiting-page replaceState/pushState/popstate, and percent-encoded paths (`/odd/a%7Cb`).
              const dyn = await browser.newPage({ viewport: { width: 800, height: 600 } });
              try {
                await dyn.goto(server.url.origin + '/about?strip=1', { waitUntil: 'domcontentloaded' });
                expect(await dyn.getByTestId('frag').getAttribute('href'), `${engine} head-stripped query`).toBe('/about#help');
                await dyn.goto(server.url.origin + '/about?utm=x', { waitUntil: 'domcontentloaded' });
                await dyn.evaluate(() => history.replaceState(null, '', '/about'));
                expect(await dyn.getByTestId('frag').getAttribute('href'), `${engine} waiting replaceState`).toBe('/about#help');
                await dyn.evaluate(() => history.pushState(null, '', '/about?step=2'));
                expect(await dyn.getByTestId('frag').getAttribute('href'), `${engine} waiting pushState`).toBe('/about?step=2#help');
                await dyn.goBack();
                await dyn.waitForFunction(() => location.search === '', null, { timeout: 5000 });
                expect(await dyn.getByTestId('frag').getAttribute('href'), `${engine} waiting popstate`).toBe('/about#help');
                await dyn.evaluate(() => {
                  const link = document.querySelector('[data-testid="frag"]');
                  link.remove();
                  history.replaceState(null, '', '/about?next=1');
                  document.getElementById('exact-root').append(link);
                  self.sameDoc = true;
                  link.click();
                });
                await dyn.waitForFunction(() => location.search === '?next=1' && location.hash === '#help', null, { timeout: 5000 });
                expect(await dyn.evaluate(() => self.sameDoc), `${engine} reinserted fragment link`).toBe(true);
                docHits = 0;
                await dyn.goto(server.url.origin + '/odd/a%7Cb', { waitUntil: 'domcontentloaded' });
                expect(await dyn.getByTestId('frag').getAttribute('href'), `${engine} encoded path href`).toBe('/odd/a%7Cb#help');
                await dyn.evaluate(() => { self.sameDoc = true; });
                await dyn.getByTestId('frag').click();
                await dyn.waitForFunction(() => location.hash === '#help', null, { timeout: 5000 });
                expect([await dyn.evaluate(() => self.sameDoc === true), docHits], `${engine} encoded path same-doc`).toEqual([true, 1]);
              } finally { await dyn.close(); }
            }
          } finally { await browser.close(); }
        }
      } finally { server.stop(true); }
    }, {}, base === '/' ? {} : { host: { web: { base } } });
  }
}, 300_000);

// Cross-check capture.js's inline link rule against runtime `writeLinkHref` (host/web/navigation/urls.js) on edge
// cases: paths beginning `//`, empty queries, non-`/` pathnames (`about:srcdoc`), opaque origins, whitespace, non-HTML
// SVG anchors, and non-page references.
test('capture.js matches writeLinkHref on double-slash paths, srcdoc, opaque origins and non-HTML anchors', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  if (!engines.length) return;
  const captureSource = readFileSync(resolve(import.meta.dir, 'capture.js'), 'utf8');
  const runtimeResult = (loc, authored) => {
    const prev = Object.getOwnPropertyDescriptor(globalThis, 'location');
    Object.defineProperty(globalThis, 'location', { configurable: true, value: typeof loc === 'string' ? new URL(loc) : loc });
    try {
      const a = createDocument().createElement('a');
      writeLinkHref(a, authored, authored);
      return a.getAttribute('href');
    } finally {
      if (prev) Object.defineProperty(globalThis, 'location', prev);
      else delete globalThis.location;
    }
  };
  const body = `<!doctype html><meta charset="utf-8"><base href="/"><script>${captureSource}</script>
    <a id="frag" href="/about#help" data-exact-href="#help">Frag</a>
    <a id="query" href="/about?tab=b" data-exact-href="?tab=b">Query</a>
    <a id="ws" href="/about#help" data-exact-href=" &#9;#he&#10;lp&#13; ">WS</a>
    <a id="other" href="/old" data-exact-href="/other">Other</a>
    <svg><a id="svg" href="#old" data-exact-href="#help"></a></svg>
    <script type="application/vnd.exact.checkpoint" data-path="/about" data-activate="interaction" data-entry="app.js">{}</script>`;
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, fetch(req) {
    const { pathname } = new URL(req.url);
    if (pathname === '/urls.js') return new Response(Bun.file(resolve(import.meta.dir, '../web/navigation/urls.js')), {
      headers: { 'Access-Control-Allow-Origin': '*' },
    });
    if (pathname === '/host') {
      return new Response(`<!doctype html>
        <iframe id="srcdoc"></iframe>
        <iframe id="opaque" sandbox="allow-scripts" src="/about?utm=x"></iframe>`, { headers: { 'Content-Type': 'text/html' } });
    }
    return new Response(body, { headers: { 'Content-Type': 'text/html' } });
  } });
  try {
    for (const engine of engines) {
      const browser = await suiteBrowser(engine);
      try {
        const page = await browser.newPage();
        for (const path of ['//about?utm=x', '//about/', '/about?']) {
          const full = server.url.origin + path;
          await page.goto(full, { waitUntil: 'domcontentloaded' });
          const got = await page.evaluate(() => ({
            frag: document.getElementById('frag').getAttribute('href'),
            query: document.getElementById('query').getAttribute('href'),
            ws: document.getElementById('ws').getAttribute('href'),
            other: document.getElementById('other').getAttribute('href'),
            svg: document.getElementById('svg').getAttribute('href'),
          }));
          expect(got, `${engine} ${path}`).toEqual({
            frag: runtimeResult(full, '#help'),
            query: runtimeResult(full, '?tab=b'),
            ws: runtimeResult(full, ' \t#he\nlp\r '),
            other: '/old',
            svg: '#old',
          });
        }
        // Non-`/` pathname (`about:srcdoc`) and opaque `location.origin` (`file://`): keep authored verbatim;
        // a sandboxed HTTP iframe still has an HTTP `location.origin` and resolves against its path and query.
        await page.goto(server.url.origin + '/host');
        await page.evaluate(html => { document.getElementById('srcdoc').srcdoc = html; }, body);
        await page.waitForFunction(() => document.getElementById('srcdoc').contentDocument?.getElementById('ws')?.getAttribute('href') === ' \t#he\nlp\r ', null, { timeout: 5000 });
        const srcdocGot = await page.evaluate(() => {
          const doc = document.getElementById('srcdoc').contentDocument;
          return [doc.getElementById('frag').getAttribute('href'), doc.getElementById('ws').getAttribute('href'), doc.getElementById('svg').getAttribute('href')];
        });
        expect(srcdocGot, `${engine} srcdoc`).toEqual([runtimeResult('about:srcdoc', '#help'), runtimeResult('about:srcdoc', ' \t#he\nlp\r '), '#old']);
        const opaqueFrame = page.frames().find(f => f.url().endsWith('/about?utm=x'));
        await opaqueFrame.waitForLoadState('domcontentloaded');
        expect([
          await opaqueFrame.locator('#frag').getAttribute('href'),
          await opaqueFrame.locator('#ws').getAttribute('href'),
          await opaqueFrame.locator('#svg').getAttribute('href'),
        ], `${engine} sandboxed http`).toEqual([runtimeResult(server.url.origin + '/about?utm=x', '#help'), runtimeResult(server.url.origin + '/about?utm=x', ' \t#he\nlp\r '), '#old']);
        await opaqueFrame.evaluate(() => history.replaceState(null, '', '/about?updated=1'));
        expect(await opaqueFrame.locator('#frag').getAttribute('href'), `${engine} sandboxed history`)
          .toBe('/about?updated=1#help');
        await opaqueFrame.evaluate(async () => {
          self.exact.taps();
          const { writeLinkHref } = await import('/urls.js');
          writeLinkHref(document.querySelector('#frag'), '#help');
          history.replaceState(null, '', '/about?live=1');
        });
        expect(await opaqueFrame.locator('#frag').getAttribute('href'), `${engine} sandboxed runtime history`)
          .toBe('/about?live=1#help');
        const fileDir = mkdtempSync(resolve(import.meta.dir, '../../target/capture-file-'));
        try {
          const filePath = resolve(fileDir, 'about.html');
          writeFileSync(filePath, body);
          const fileUrl = pathToFileURL(filePath).href;
          await page.goto(fileUrl, { waitUntil: 'domcontentloaded' });
          const fileGot = await page.evaluate(() => ({
            loc: { pathname: location.pathname, search: location.search, href: location.href, origin: location.origin },
            frag: document.getElementById('frag').getAttribute('href'),
            ws: document.getElementById('ws').getAttribute('href'),
            svg: document.getElementById('svg').getAttribute('href'),
          }));
          expect([fileGot.loc.pathname.startsWith('/'), fileGot.frag, fileGot.ws, fileGot.svg], `${engine} file:// (${fileGot.loc.origin})`)
            .toEqual([true, runtimeResult(fileGot.loc, '#help'), runtimeResult(fileGot.loc, ' \t#he\nlp\r '), '#old']);
        } finally { rmSync(fileDir, { recursive: true, force: true }); }
        // `data:` document: opaque `location.origin === "null"` in every engine.
        await page.goto(`data:text/html;charset=utf-8,${encodeURIComponent(body)}`, { waitUntil: 'domcontentloaded' });
        const dataGot = await page.evaluate(() => ({
          loc: { pathname: location.pathname, search: location.search, href: location.href, origin: location.origin },
          frag: document.getElementById('frag').getAttribute('href'),
          ws: document.getElementById('ws').getAttribute('href'),
          svg: document.getElementById('svg').getAttribute('href'),
        }));
        expect([dataGot.loc.origin, dataGot.frag, dataGot.ws, dataGot.svg], `${engine} data:`)
          .toEqual(['null', runtimeResult(dataGot.loc, '#help'), runtimeResult(dataGot.loc, ' \t#he\nlp\r '), '#old']);
        await page.close();
      } finally { await browser.close(); }
    }
  } finally { server.stop(true); }
}, 120_000);

test('wasm capture keeps native link actions current during parsing and preserves opaque URLs', async () => {
  const capture = readFileSync(resolve(import.meta.dir, '../web/capture.js'), 'utf8');
  const glue = readFileSync(resolve(import.meta.dir, '../web/document-glue.js'), 'utf8');
  const start = `<!doctype html><base href="/"><script>${capture}</script>`;
  const content = `<div id="exact-root"><a id="fragment" href="/about#help" data-exact-href="#help">Help</a>
    <a id="query" href="/about?tab=b" data-exact-href="?tab=b">Tab</a><p id="help">Help section</p></div>`;
  const srcdoc = start + content + `<script type="application/vnd.exact.checkpoint" data-activate="interaction">{}</script>
    <script type="module" src="/document-glue.js"></script>`;
  for (const engine of await drivable(['chromium', 'firefox', 'webkit'])) {
    const browser = await suiteBrowser(engine);
    const parser = Promise.withResolvers();
    const finish = Promise.withResolvers();
    let visits = 0;
    const site = Bun.serve({ hostname: '127.0.0.1', port: 0, idleTimeout: 0, async fetch(req) {
      const url = new URL(req.url);
      if (url.pathname === '/document-glue.js') return new Response(glue, { headers: { 'Content-Type': 'text/javascript' } });
      if (url.pathname === '/parser.js') { await parser.promise; return new Response(''); }
      if (url.pathname === '/finish.js') { await finish.promise; return new Response(''); }
      if (url.pathname !== '/about') return new Response(null, { status: 404 });
      const page = ++visits === 1 ? start + `<script>new PerformanceObserver(() => self.painted = true)
        .observe({type:"paint",buffered:true})</script><p>Reading</p><script src="/parser.js"></script>`
        + content + '<script src="/finish.js"></script>' : start + content;
      return new Response(page, { headers: { 'Content-Type': 'text/html' } });
    } });
    try {
      const page = await browser.newPage();
      await page.addInitScript(() => {
        Object.defineProperty(window, 'navigation', { value: undefined });
        Object.preventExtensions(history);
      });
      const address = site.url.origin + '/about?utm=x';
      await page.goto(address, { waitUntil: 'commit' });
      // WebKit holds first paint while a parser-blocking script in `<body>` is pending.
      if (engine === 'webkit') await page.locator('p').waitFor({ state: 'attached' });
      else await page.waitForFunction(() => self.painted);
      parser.resolve();
      const fragment = page.locator('#fragment');
      await fragment.waitFor();
      expect(await fragment.getAttribute('href'), engine).toBe('/about#help');
      const middleAddress = await fragment.evaluate(link => {
        let href;
        link.addEventListener('auxclick', event => { href = link.href; event.preventDefault(); }, { once: true });
        link.dispatchEvent(new MouseEvent('auxclick', { bubbles: true, cancelable: true, button: 1 }));
        return href;
      });
      expect(middleAddress, engine).toBe(address + '#help');
      await fragment.evaluate(link => link.addEventListener('click', () => history.replaceState(null, '', '/about?utm=x&step=2')));
      await fragment.click(engine === 'webkit' ? { force: true } : undefined);
      await page.waitForURL(address + '&step=2#help', { waitUntil: 'commit' });
      expect(visits, engine).toBe(1);
      finish.resolve();
      await page.evaluate(html => { const frame = document.createElement('iframe'); frame.srcdoc = html; document.body.append(frame); }, srcdoc);
      await page.waitForFunction(() => document.querySelector('iframe').contentWindow.exact?.documentPage);
      expect(await page.frameLocator('iframe').locator('#query').getAttribute('href'), engine).toBe('?tab=b');
    } finally { parser.resolve(); finish.resolve(); await browser.close(); site.stop(true); }
  }
}, 60_000);

// A head script or page module that wraps `history.pushState`/`history.replaceState` after `capture.js` keeps
// capture's inner wrapper in the chain after `exact.taps()` hands off: post-handoff calls must forward straight to
// the saved browser method without touching cleared capture state or re-running `capture.js`'s link refresh.
test('head scripts keep history dispatch and property ownership before and after handoff', async () => {
  const engines = await drivable(['chromium', 'firefox', 'webkit']);
  if (!engines.length) return;
  await renderedPages(pageLinks, async (_, html, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const { pathname, searchParams } = new URL(req.url);
      if (pathname === '/about') {
        const body = html('about').replace('<div id="exact-root"', `<script>
          self.wrapCalls = []; self.wrapErrors = []; self.capFns = {};
          const owner = ${searchParams.has("prototype")} ? History.prototype : history;
          for (const k of ['pushState', 'replaceState']) {
            const orig = owner[k];
            self.capFns[k] = orig;
            owner[k] = function (...a) {
              try { const r = orig.apply(this, a); self.wrapCalls.push([k, location.pathname + location.search]); return r; }
              catch (e) { self.wrapErrors.push([k, String(e)]); throw e; }
            };
          }
          Object.preventExtensions(history);
        </script><div id="exact-root"`);
        return new Response(body, { headers: { 'Content-Type': 'text/html' } });
      }
      const file = Bun.file(resolve(dist, pathname.slice(1)));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    } });
    try {
      for (const engine of engines) {
        const browser = await suiteBrowser(engine);
        try {
          for (const [noNav, prototype] of [[false, false], [true, false], [false, true], [true, true]]) {
            const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
            if (noNav) await page.addInitScript(() => Object.defineProperty(window, 'navigation', { value: undefined, configurable: true }));
            await page.goto(server.url.origin + (prototype ? '/about?prototype=1' : '/about'));
            await page.evaluate(() => history.replaceState(null, '', '/about?pre=1'));
            expect(await page.getByTestId('frag').getAttribute('href'), `${engine} noNav=${noNav} pre-wake href`).toBe('/about?pre=1#help');
            const ownMethods = () => page.evaluate(() => ['pushState', 'replaceState'].map(method => Object.hasOwn(history, method)));
            expect(await ownMethods()).toEqual([!prototype, !prototype]);
            // Wake via in-app navigation (`go("/other#sec")`): router boot replaceState and navigation pushState succeed.
            await page.getByTestId('go-other').click();
            await page.waitForFunction(() => location.pathname === '/other' && location.hash === '#sec' && !!self.exact?.ready, null, { timeout: 5000 });
            await page.evaluate(() => new Promise(ok => requestAnimationFrame(() => requestAnimationFrame(ok))));
            const afterWake = await page.evaluate(() => ({
              path: location.pathname,
              hash: location.hash,
              errors: self.wrapErrors,
              calls: self.wrapCalls,
            }));
            expect(afterWake.errors, `${engine} noNav=${noNav} zero wrapper errors`).toEqual([]);
            expect([afterWake.path, afterWake.hash], `${engine} noNav=${noNav} real history navigation`).toEqual(['/other', '#sec']);
            expect(afterWake.calls.filter(([k, p]) => k === 'replaceState' && p === '/about?pre=1').length, `${engine} noNav=${noNav} router boot replaceState ran`).toBeGreaterThanOrEqual(2);
            expect(afterWake.calls.some(([k, p]) => k === 'pushState' && p === '/other'), `${engine} noNav=${noNav} navigation pushState ran`).toBe(true);
            await page.evaluate(() => history.pushState(history.state, '', '/other?wrapped=1'));
            expect(await page.evaluate(() => self.wrapCalls.at(-1))).toEqual(['pushState', '/other?wrapped=1']);
            expect(await ownMethods()).toEqual([!prototype, !prototype]);
            // A retained capture wrapper still forwards after handoff. Only the live
            // Navigation API listener can see a call through the retained reference.
            const afterHandoff = await page.evaluate(() => {
              let scans = 0;
              const qsa = Document.prototype.querySelectorAll;
              document.querySelectorAll = function (sel) {
                if (sel === 'a[data-exact-href]') scans++;
                return qsa.call(this, sel);
              };
              const a = document.createElement('a');
              a.setAttribute('data-exact-href', '#help');
              a.setAttribute('href', '/sentinel#help');
              document.body.appendChild(a);
              try {
                self.capFns.replaceState.call(history, null, '', '/other?after=1');
                self.capFns.pushState.call(history, null, '', '/other?after=2');
                return [!!self.navigation, scans, a.getAttribute('href'), location.pathname + location.search, self.wrapErrors];
              } finally { document.querySelectorAll = qsa; }
            });
            const [hasNav, ...got] = afterHandoff;
            expect(got, `${engine} noNav=${noNav} post-handoff link scans`).toEqual([
              hasNav ? 2 : 0,
              hasNav ? '/other?after=2#help' : '/sentinel#help',
              '/other?after=2',
              [],
            ]);
            await page.close();
          }
        } finally { await browser.close(); }
      }
    } finally { server.stop(true); }
  });
}, 120_000);

const withModule = `shape Reading
  n: number

routes nav
  wait "/" render=build activate=interaction
  idle "/idle" render=build activate=idle

component App
  state count = 0
  state words = ""
  resource reading = read(count) as shape Reading else empty()
  action add
    count = count + 1
  action write(value: string)
    words = value
  view
    column
      button press=add
        text \`Count \${count}\`
      row press=add testId="card"
        text "Add from a card"
      button "Again" press=add testId="again"
      input value=words input=write testId="words" aria-label="Words"
      text \`Read \${reading.n}\`
      text \`Wrote \${words}\`
`;
const files = {
  // Each answer watches the topic the page module announces.
  'app.ts': `import type { Answer } from './app.contract.d.ts';
export const grants = '';
let n = 0;
export const answer: Answer = (_source, _args, _store, _storage, native) => {
  if (native?.available) native.watch('reading');
  return { n: ++n };
};
`,
  'modules/web/index.js': `globalThis.loaded = performance.now();
// A listener the module adds as it loads, before \`connect\`: it clicks a second button as it hears a copy.
if (globalThis.clicksAgain) addEventListener('click', event => event.isTrusted || event.target.dataset.testid === 'again' || document.querySelector('[data-testid=again]').click(), true);
export function connect({ changed, agent, now, replayed }) {
  if (globalThis.refuse) { globalThis.refuse = 0; globalThis.refused = (globalThis.refused ?? 0) + 1; throw new Error('refused'); }
  globalThis.connected = (globalThis.connected ?? 0) + 1;
  globalThis.agent = agent;
  globalThis.announce = changed;
  globalThis.now = now;
  if (globalThis.early) changed('reading');
  globalThis.replayed = replayed;
  // Each click and edit the module hears: whether it is the runtime's copy of one it heard, and whether such a copy
  // is being dispatched.
  for (const type of ['click', 'input']) addEventListener(type, event => (globalThis.heard ??= []).push(\`\${type} \${replayed(event)} \${replayed()}\`), true);
}
`,
};

// LLP 1067 D5: the page module is the app's own code beside the page, so a page that waits for its reader connects it
// without its runtime.
test('a rendered page connects its page module once after first paint, and its runtime takes that connection', async () => {
  const engines = await drivable(['chromium', 'webkit']);
  await renderedPages(withModule, async (_, html, dist) => {
    const asked = [];
    // `fail`: how many answers for the module are a 500. `held`: what a request waits for, the module's (`module`) or
    // the plan's sheet's (`sheet`), with `arrived` called as the request comes.
    let fail = 0, held = {};
    const hold = name => { let release, arrived; const came = new Promise(r => { arrived = r; }); held[name] = { arrived, until: new Promise(r => { release = r; }) }; return { came, release }; };
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const { pathname, search } = new URL(req.url);
      if (pathname === '/' || pathname === '/idle') return new Response(html(pathname.slice(1)), { headers: { 'Content-Type': 'text/html' } });
      if (pathname.endsWith('.js')) asked.push(pathname + search);
      const waits = held[pathname === '/modules/index.js' ? 'module' : /^\/style-.*\.css$/.test(pathname) ? 'sheet' : ''];
      if (waits) { waits.arrived(); await waits.until; }
      if (pathname === '/modules/index.js' && fail-- > 0) return new Response(null, { status: 500 });
      const file = Bun.file(resolve(dist, pathname.slice(1)));
      return await file.exists() ? new Response(file, { headers: { 'Cache-Control': 'no-store' } }) : new Response(null, { status: 404 });
    } });
    const press = async page => {
      await page.getByRole('button', { name: 'Count 0' }).click();
      await page.getByRole('button', { name: 'Count 1' }).waitFor({ timeout: 5000 });
    };
    try {
      for (const engine of engines) {
        const browser = await suiteBrowser(engine);
        try {
          for (const path of ['/', '/idle']) {
            const page = await browser.newPage();
            asked.length = 0;
            await page.goto(new URL(path, server.url).href);
            await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
            const painted = await page.evaluate(() => Math.min(...performance.getEntriesByType('paint').map(e => e.startTime)) <= globalThis.loaded);
            // The page that waits has asked for no script but the module.
            if (path === '/') expect([engine, asked, await page.evaluate(() => !!self.exact.ready)]).toEqual([engine, ['/modules/index.js'], false]);
            // Until the runtime has a clock the module's is the time since navigation, then it is the page's.
            if (path === '/') expect([engine, await page.evaluate(() => { const from = performance.now(), now = globalThis.now(); return from <= now && now <= performance.now(); })]).toEqual([engine, true]);
            await press(page);
            expect([engine, path, await page.evaluate(() => globalThis.now() === self.exact.clock.now)]).toEqual([engine, path, true]);
            // The module heard the reader's press, then the runtime's copy of it, which alone is `replayed()`.
            if (path === '/') expect([engine, await page.evaluate(() => [globalThis.heard, globalThis.replayed()])]).toEqual([engine, [['click false false', 'click true true'], false]]);
            // The connection made before the runtime loaded reaches it: the answer that watched the topic is asked again.
            await page.evaluate(() => globalThis.announce('reading'));
            await page.getByText('Read 2').waitFor({ timeout: 5000 });
            expect([engine, path, painted, await page.evaluate(() => globalThis.connected), asked.filter(p => p.startsWith('/modules/'))])
              .toEqual([engine, path, true, 1, ['/modules/index.js']]);
            await page.close();
          }
          {
            const page = await browser.newPage();
            const heard = async shown => { await page.getByText(shown).waitFor({ timeout: 5000 }); return [engine, shown, await page.evaluate(() => globalThis.heard)]; };
            // Enter on a pressable that is no button is kept as a press, and the module heard a key: the copy is the
            // first click it hears.
            await page.goto(server.url.href);
            await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
            await page.getByTestId('card').press('Enter');
            expect(await heard('Count 1')).toEqual([engine, 'Count 1', ['click false false']]);
            // A click that a listener makes as it hears a copy is no copy, though it comes while one is dispatched.
            await page.goto(server.url.href);
            await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
            await page.evaluate(() => addEventListener('click', event => event.isTrusted || event.target.dataset.testid === 'again' || document.querySelector('[data-testid=again]').click(), true));
            await page.getByRole('button', { name: 'Count 0' }).click();
            expect(await heard('Count 2')).toEqual([engine, 'Count 2', ['click false false', 'click true true', 'click false true']]);
            // The same from a listener added before the module connected, which hears the copy first: the click it
            // makes is heard before the copy, and is no copy.
            const before = await browser.newPage();
            await before.addInitScript(() => { globalThis.clicksAgain = true; });
            await before.goto(server.url.href);
            await before.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
            await before.getByRole('button', { name: 'Count 0' }).click();
            await before.getByText('Count 2').waitFor({ timeout: 5000 });
            expect([engine, await before.evaluate(() => globalThis.heard)]).toEqual([engine, ['click false false', 'click false true', 'click true true']]);
            await before.close();
            // An edit is copied as the event the module heard. The runtime waits for its sheet while the reader types.
            let sheet = hold('sheet');
            await page.goto(server.url.href);
            await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
            await page.getByTestId('words').pressSequentially('ab');
            await sheet.came;
            held = {};
            sheet.release();
            expect(await heard('Wrote ab')).toEqual([engine, 'Wrote ab', ['input false false', 'input false false', 'input true true']]);
            // A press made before the module connected reaches it only as the copy, which is then no replay.
            const module = hold('module');
            sheet = hold('sheet');
            await page.goto(server.url.href);
            await page.getByRole('button', { name: 'Count 0' }).click();
            await sheet.came;
            delete held.module;
            module.release();
            await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
            held = {};
            sheet.release();
            expect(await heard('Count 1')).toEqual([engine, 'Count 1', ['click false false']]);
            await page.close();
          }
          const page = await browser.newPage();
          // Under the agent the runtime connects it, with the driver's clock.
          await page.goto(new URL('/?agent', server.url).href);
          await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
          expect([engine, await page.evaluate(() => [globalThis.agent, globalThis.replayed()])]).toEqual([engine, [true, false]]);
          // A module that did not load is the runtime's to load, from the URL its retry asks.
          asked.length = 0;
          fail = 1;
          await page.goto(server.url.href);
          await page.waitForFunction(() => self.exact.nativeAttempt === 1, null, { timeout: 5000 });
          await press(page);
          await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
          expect([engine, asked.filter(p => p.startsWith('/modules/'))]).toEqual([engine, ['/modules/index.js', '/modules/index.js?exact-native-retry=1']]);
          // The reader presses while the page's own load of the module is out. The runtime waits for that load, and
          // when it has failed loads the module itself, from the URL its retry asks.
          asked.length = 0;
          fail = 1;
          const module = hold('module');
          await page.goto(server.url.href);
          await module.came;
          await page.evaluate(() => {
            const load = self.exact.nativeLoad, then = load.then.bind(load);
            load.then = (...handlers) => { self.waited = true; return then(...handlers); };
          });
          await press(page);
          await page.waitForFunction(() => self.waited, null, { timeout: 5000 });
          held = {};
          module.release();
          await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
          expect([engine, asked.filter(p => p.startsWith('/modules/'))]).toEqual([engine, ['/modules/index.js', '/modules/index.js?exact-native-retry=1']]);
          // A topic the module announced before the runtime loaded reaches the runtime before its first render, where
          // no answer watches it. The answer asked afterwards reads the module as it is then, and is not asked again
          // for that topic: the next announcement gives its second answer.
          const sheet = hold('sheet');
          await page.addInitScript(() => { globalThis.early = true; });
          await page.goto(server.url.href);
          await page.waitForFunction(() => self.exact.nativeTopics?.size === 1, null, { timeout: 5000 });
          await page.getByRole('button', { name: 'Count 0' }).click();
          await sheet.came;
          await page.waitForFunction(() => self.exact.nativeChanged && !self.exact.nativeTopics.size, null, { timeout: 5000 });
          // The runtime tells the topic in a task of its own, queued before this one.
          await page.evaluate(() => new Promise(done => setTimeout(done)));
          held = {};
          sheet.release();
          await page.getByRole('button', { name: 'Count 1' }).waitFor({ timeout: 5000 });
          await page.getByText('Read 1').waitFor({ timeout: 5000 });
          await page.evaluate(() => globalThis.announce('reading'));
          await page.getByText('Read 2').waitFor({ timeout: 5000 });
          // A module whose `connect` threw is the runtime's to load afresh, as one that did not load is: the instance
          // that refused is not connected a second time.
          asked.length = 0;
          await page.addInitScript(() => { globalThis.refuse = 1; });
          await page.goto(server.url.href);
          await page.waitForFunction(() => self.exact.nativeAttempt === 1, null, { timeout: 5000 });
          await press(page);
          await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
          expect([engine, await page.evaluate(() => globalThis.refused), asked.filter(p => p.startsWith('/modules/'))])
            .toEqual([engine, 1, ['/modules/index.js', '/modules/index.js?exact-native-retry=1']]);
        } finally { await browser.close(); }
      }
    } finally { server.stop(true); }
  }, files);
}, 120000);

// A page starts at the browser's first paint entry (Paint Timing, https://w3c.github.io/paint-timing/). A browser records
// none for a page that draws nothing, and WebKit none while a page's text and images are below the fold of a scroller
// inside it. Such a page starts after `load`.
test('a page the browser records no paint entry for starts after load', async () => {
  const engines = await drivable(['chromium', 'webkit']);
  await renderedPages(`routes nav
  idle "/" render=build activate=idle
  wait "/wait" render=build activate=interaction

component App
  view
    column height=100
`, async (_, html, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const { pathname } = new URL(req.url);
      if (pathname === '/' || pathname === '/wait') return new Response(html(pathname.slice(1)), { headers: { 'Content-Type': 'text/html' } });
      const file = Bun.file(resolve(dist, pathname.slice(1)));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    } });
    try {
      for (const engine of engines) {
        const browser = await suiteBrowser(engine);
        try {
          // The idle page runs its runtime. The page that waits for its reader connects its page module without one.
          for (const [path, started] of [['/', () => self.exact.ready === true], ['/wait', () => globalThis.connected === 1]]) {
            const page = await browser.newPage();
            await page.addInitScript(() => addEventListener('load', () => { globalThis.atLoad = [!!self.exact.ready, !!self.exact.nativeLoad]; }));
            await page.goto(new URL(path, server.url).href);
            await page.waitForFunction(started, null, { timeout: 5000 });
            expect([engine, path, await page.evaluate(() => [performance.getEntriesByType('paint').length, globalThis.atLoad, self.exact.ready === true])])
              .toEqual([engine, path, [0, [false, false], path === '/']]);
            await page.close();
          }
        } finally { await browser.close(); }
      }
    } finally { server.stop(true); }
  }, { 'modules/web/index.js': files['modules/web/index.js'] });
}, 120000);

test('an app with no app.ts connects its page module on a rendered page, a shell and under the agent', async () => {
  await renderedPages(`routes nav
  home "/" render=build activate=interaction
  shell "/shell"

component App
  state count = 0
  action add
    count = count + 1
  view
    button press=add
      text \`Count \${count}\`
`, async (_, html, dist) => {
    const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
      const { pathname } = new URL(req.url);
      if (pathname === '/') return new Response(html(''), { headers: { 'Content-Type': 'text/html' } });
      const file = Bun.file(resolve(dist, pathname === '/shell' ? 'shell.html' : pathname.slice(1)));
      return await file.exists() ? new Response(file) : new Response(null, { status: 404 });
    } });
    const browser = await suiteBrowser('chromium');
    try {
      for (const [path, agent] of [['/', false], ['/shell', false], ['/?agent', true]]) {
        const page = await browser.newPage();
        await page.goto(new URL(path, server.url).href);
        await page.waitForFunction(() => globalThis.connected === 1, null, { timeout: 5000 });
        await page.getByRole('button', { name: 'Count 0' }).click();
        await page.getByRole('button', { name: 'Count 1' }).waitFor({ timeout: 5000 });
        expect([path, await page.evaluate(() => [globalThis.connected, globalThis.agent])]).toEqual([path, [1, agent]]);
        await page.close();
      }
    } finally { await browser.close(); server.stop(true); }
  }, { 'modules/web/index.js': files['modules/web/index.js'] });
}, 120000);

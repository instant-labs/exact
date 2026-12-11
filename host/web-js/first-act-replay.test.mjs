import { afterAll, beforeAll, expect, test } from 'bun:test';
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';

// A page whose handlers are all ones the capture script replays waits for the reader (`activate="interaction"`):
// the reader's first act of any kind on a node with a handler starts the runtime, and the runtime replays it once it
// has adopted the page (runner/src/activation.rs `REPLAYED`, capture.js, mount.js). The server holds the runtime until
// the test has acted, so each act always comes first: `EXACT_FEEDBACK=0 bun test ./host/web-js/first-act-replay.test.mjs`.
const SOURCE = `routes nav
  home "/" render=build

component Root
  state heard = ""
  state query = ""
  state sent = ""
  action keyed(key: string)
    heard = \`\${heard} key:\${key}\`
  action hovered(on: bool)
    if on
      heard = \`\${heard} hover\`
  action focused
    heard = \`\${heard} focus\`
  action blurred
    heard = \`\${heard} blur\`
  action typed(v: string)
    query = v
  action send
    sent = query
  action down(e: PointerEvent)
    heard = \`\${heard} down\`
  action moved(e: PointerEvent)
    heard = \`\${heard} move\`
  action up(e: PointerEvent)
    heard = \`\${heard} up\`
  view
    column key=keyed padding="40px"
      view hover=hovered testId="hover" width="200px" height="40px"
        text "Hover"
      input type="search" value=query input=typed submit=send focus=focused blur=blurred aria-label="Search" testId="box"
      view pointerdown=down pointermove=moved pointerup=up testId="pad" width="200px" height="100px"
        text "Pad"
      text heard testId="heard"
      text sent testId="sent"
`;

let dir, dist, entry;
beforeAll(async () => {
  const root = resolve(import.meta.dir, '../..');
  dir = mkdtempSync(resolve(root, 'target/first-act-replay-'));
  dist = resolve(dir, 'dist');
  writeFileSync(resolve(dir, 'app.contract'), SOURCE);
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: 'First Act Replay Test', app: { id: 'test.first-act-replay', name: 'First Act Replay Test' }, host: { web: {} } }));
  const build = Bun.spawn([process.execPath, 'host/web-js/build.mjs', 'first-act-replay-test', '--out', dist, '--render', 'js'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe' });
  const [status, stdout, stderr] = await Promise.all([build.exited, new Response(build.stdout).text(), new Response(build.stderr).text()]);
  expect({ status, error: status ? stdout + stderr : '' }).toEqual({ status: 0, error: '' });
  // The runtime's entry, by the name the build makes from its bytes (content-names.mjs), as the page names it.
  entry = new URL(readFileSync(resolve(dist, 'index.html'), 'utf8').match(/data-entry="([^"]+)"/)[1], 'http://127.0.0.1/').pathname;
  expect(existsSync(resolve(dist, entry.slice(1)))).toBe(true);
}, 1_800_000);
afterAll(() => rmSync(dir, { recursive: true, force: true }));

test('a page whose handlers are keys, focus moves, a hover, a submit and a pointer waits for the reader', () => {
  expect(readFileSync(resolve(dist, 'index.html'), 'utf8')).toContain('data-activate="interaction"');
});

// Each act the reader makes before the runtime runs, and what the app must have heard once it is up.
const ACTS = [
  ['a hover the pointer stays on', async (page) => { await page.getByTestId('hover').hover(); }, (heard) => expect(heard).toContain('hover')],
  ['a hover that left before the runtime came', async (page) => {
    await page.getByTestId('hover').hover();
    await page.mouse.move(700, 700);
  }, (heard) => expect(heard).not.toContain('hover')],
  ['a key with nothing focused', async (page) => { await page.keyboard.press('Escape'); }, (heard) => expect(heard).toBe('key:Escape')],
  ['a focus that stays', async (page) => { await page.getByTestId('box').focus(); }, (heard, page) => {
    expect(heard).toBe('focus');
    return page.evaluate(() => document.activeElement?.dataset.testid).then((id) => expect(id).toBe('box'));
  }],
  ['typing in a field the focus stays on', async (page) => {
    await page.getByTestId('box').focus();
    await page.getByTestId('box').pressSequentially('ab');
  }, async (heard, page) => {
    expect(heard).toBe('focus key:a key:b');
    expect(await page.getByTestId('box').inputValue()).toBe('ab');
  }],
  // The focus left the field before the runtime came: neither its arrival nor its blur is replayed, only the keys.
  ['typing, an Enter and a blur', async (page) => {
    await page.getByTestId('box').focus();
    await page.getByTestId('box').pressSequentially('ab');
    await page.keyboard.press('Enter');
    await page.getByTestId('box').blur();
  }, async (heard, page) => {
    expect(heard).toBe('key:a key:b key:Enter');
    expect(await page.getByTestId('box').inputValue()).toBe('ab');
    await page.waitForFunction(() => document.querySelector('[data-testid="sent"]').textContent === 'ab', null, { timeout: 10000 });
  }],
  ['a pointer moved over a node', async (page) => {
    const pad = await page.getByTestId('pad').boundingBox();
    await page.mouse.move(pad.x + 20, pad.y + 20);
  }, (heard) => expect(heard).toBe('move')],
  ['a press let go before the runtime came', async (page) => {
    const pad = await page.getByTestId('pad').boundingBox();
    await page.mouse.move(pad.x + 20, pad.y + 20);
    await page.mouse.down();
    await page.mouse.up();
  }, (heard) => expect(heard).toBe('move down up')],
  ['a press still held when the runtime came, let go after', async (page) => {
    const pad = await page.getByTestId('pad').boundingBox();
    await page.mouse.move(pad.x + 20, pad.y + 20);
    await page.mouse.down();
  }, async (heard, page) => {
    expect(heard).toBe('move down');
    // The replayed down holds the pointer, so the moves and the up after it are heard as a drag's.
    const pad = await page.getByTestId('pad').boundingBox();
    await page.mouse.move(pad.x + 400, pad.y + 20);
    await page.mouse.up();
    await page.waitForFunction(() => / up$/.test(document.querySelector('[data-testid="heard"]').textContent), null, { timeout: 10000 });
    expect((await page.getByTestId('heard').textContent()).trim()).toMatch(/^move down( move)+ up$/);
  }],
];

for (const engine of ['chromium', 'webkit']) test(`${engine}: each first act, made while the runtime is held, is replayed once it is up`, async () => {
  // The runtime's gate: shut for each page, open once its act is made (and for a request that comes after).
  let release, gate;
  const shut = () => { gate = new Promise((r) => { release = r; }); };
  shut();
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, idleTimeout: 0, async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === entry) await gate;
    // Never from the cache: each page asks for its runtime again, so the server holds each.
    return new Response(Bun.file(resolve(dist, path === '/' ? 'index.html' : path.slice(1))), { headers: { 'cache-control': 'no-store' } });
  } });
  let browser;
  try {
    // Only the loopback server: no other host resolves, and any other request is refused.
    browser = await suiteBrowser(engine, engine === 'chromium' ? { args: ['--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1'] } : {});
    const page = await browser.newPage();
    await page.route('**/*', (route) => (new URL(route.request().url()).hostname === '127.0.0.1' ? route.continue() : route.abort()));
    for (const [name, act, heard] of ACTS) {
      // The pointer starts off every node with a handler (Chromium enters a loaded page at its corner, which the
      // column's padding keeps clear), so nothing wakes the page as it loads under the pointer.
      await page.mouse.move(700, 700);
      shut();
      await page.goto(server.url.href, { waitUntil: 'load' });
      expect(await page.evaluate(() => !!globalThis.exact?.ready)).toBe(false);
      await act(page);
      expect({ name, started: await page.evaluate(() => !!globalThis.exact?.ready) }).toEqual({ name, started: true });
      // The act came while the runtime was held: nothing has booted yet.
      expect({ name, booted: await page.evaluate(() => document.getElementById('exact-root').dataset.bootMs ?? null) }).toEqual({ name, booted: null });
      release();
      await page.evaluate(() => globalThis.exact.ready).catch((error) => { throw new Error(`${name}: ${error.message}`); });
      // The capture script's `exact.ready` settles once the entry has loaded, and the boot waits for the page's sheet
      // after that: the replay has run only once the boot has marked the page (mount.js `bootMs`).
      await page.locator('#exact-root[data-boot-ms]').waitFor({ state: 'attached' });
      // A replayed move is heard on the next frame (pointer.js); every other act at once.
      await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
      try {
        await heard((await page.getByTestId('heard').textContent()).trim(), page);
      } catch (error) {
        error.message = `${name}: ${error.message}`;
        throw error;
      }
    }
  } finally { release(); await browser?.close(); server.stop(true); }
}, 120000);

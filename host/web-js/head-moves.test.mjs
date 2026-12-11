import { afterAll, beforeAll, expect, test } from 'bun:test';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';

// The page's `<head>` across in-page moves when a server wrote the head, in Chromium and WebKit:
// `EXACT_FEEDBACK=0 bun test ./host/web-js/head-moves.test.mjs`.
//
// The runtime keeps the tags a render marked (`data-exact-head`) as those of the view at the page's address
// (head-tags.js, document.js `keepTags`). The head the page was served with stands for its address: its title, while
// the view names the title it named as the runtime started (none included), and the tags a server wrote in place of the
// render's, while the view names all it then named. A move elsewhere gives the page the head a render of the view it
// moves to has, each tag once, and Back the served head again, where it was. `og:url` is the head's `url`, else its
// canonical, else the address, and `languages` its alternate links.
const APP = `routes nav
  home "/" render=build activate=idle
  list "/list" render=build activate=idle
  bare "/bare" render=build activate=idle

component App
  view
    column padding="40px"
      if top(nav).name == "home"
        head title="Home" description="The home page" robots="noindex" canonical="https://example.com/" image="https://example.com/home.png"
      if top(nav).name == "list"
        head title="List" description="The list" canonical="https://example.com/list" image="https://example.com/list.png"
      text \`\${top(nav).name}\` testId="shown"
      link href="/" testId="home"
        text "Home"
      link href="/list" testId="list"
        text "List"
      link href="/bare" testId="bare"
        text "Bare"
`;
// The app and each page's head as both renderers write it (head-render.json, which src/emit.rs's
// `the_render_hosts_head_is_the_fixtures` holds the render host to).
const FIXTURE = JSON.parse(readFileSync(resolve(import.meta.dir, 'head-render.json'), 'utf8'));
const NAME = FIXTURE.name;
// A head a server wrote for `/list` in place of the render's, which differs from its view's in every field and carries
// an image's details no render writes, as a site's own head writer may.
const OTHER_HEAD = '<title>Other</title><meta name="description" content="Other words"><meta name="robots" content="noindex"><link rel="canonical" href="https://example.com/other"><meta property="og:title" content="Other"><meta property="og:description" content="Other words"><meta property="og:url" content="https://example.com/other?x"><meta property="og:site_name" content="Head Moves Test"><meta property="og:locale" content="en_US"><meta property="og:determiner" content="the"><meta property="og:image" content="https://example.com/other.png"><meta property="og:image:width" content="600"><meta property="og:type" content="website"><meta name="twitter:card" content="summary_large_image"><meta name="twitter:title" content="Other"><meta name="twitter:image" content="https://example.com/other.png"><link rel="alternate" hreflang="fr" href="https://example.com/fr">';
// What a server removes of a render's head to write its own: the title and each tag the render marked.
const RENDERED = /<title>[^<]*<\/title>|<(?:meta|link) [^>]*data-exact-head>/g;

const root = resolve(import.meta.dir, '../..');
const built = {};
async function build(id, source) {
  mkdirSync(resolve(root, 'target'), { recursive: true });
  const dir = mkdtempSync(resolve(root, `target/head-moves-${id}-`)), dist = resolve(dir, 'dist');
  built[id] = { dir, dist };
  writeFileSync(resolve(dir, 'app.contract'), source);
  writeFileSync(resolve(dir, 'app.json'), JSON.stringify({ name: NAME, app: { id: `test.head-moves-${id}`, name: NAME }, host: { web: {} } }));
  const run = Bun.spawn([process.execPath, 'host/web-js/build.mjs', `head-moves-${id}`, '--out', dist, '--render', 'js'], { cwd: root, env: { ...process.env, EXACT_APP_DIR: dir }, stdout: 'pipe', stderr: 'pipe' });
  const [status, stdout, stderr] = await Promise.all([run.exited, new Response(run.stdout).text(), new Response(run.stderr).text()]);
  expect({ id, status, error: status ? stdout + stderr : '' }).toEqual({ id, status: 0, error: '' });
}
beforeAll(() => Promise.all([build('app', APP), build('fixture', FIXTURE.app)]), 1_800_000);
afterAll(() => { for (const { dir } of Object.values(built)) rmSync(dir, { recursive: true, force: true }); });

/** A page's file in `dist`: a route's own document, else the shell. */
const pageFile = (dist, at) => [at, `${at}/index.html`].map((p) => resolve(dist, p)).find((p) => p !== dist && existsSync(p) && statSync(p).isFile()) ?? resolve(dist, 'index.html');
/** A render's page at `path` in the build `id`, as the build wrote it. */
const rendered = (path, id = 'app') => readFileSync(pageFile(built[id].dist, path.slice(1).split('?')[0]), 'utf8');
/** A document's root, through the app's column. */
const rootOf = (html) => html.slice(html.indexOf('<div id="exact-root"'), html.indexOf('</div>', html.lastIndexOf('data-testid="bare"')) + 6);
const after = (html, tags) => html.replace(/(<base [^>]*>)/, `$1${tags}`);

/** What the test server sends at `at` with `query` in place of a render's page, where it sends another: `/list?other`
 * with a head of the server's own in place of the render's, `?refuse` with `/bare`'s root, which the runtime refuses to
 * adopt and builds afresh over, and `/bare?titled` with a title of the server's. */
function served(dist, at, query) {
  if (dist !== built.app.dist) return null;
  const html = readFileSync(pageFile(dist, at), 'utf8');
  if (at === 'list' && (query.has('other') || query.has('refuse'))) {
    const own = query.has('other') ? after(html.replace(RENDERED, ''), OTHER_HEAD) : html;
    return query.has('refuse') ? own.replace(rootOf(own), rootOf(rendered('/bare'))) : own;
  }
  if (at === 'bare' && query.has('titled')) return html.replace(/<title>[^<]*<\/title>/, '<title>Served bare</title>');
  return null;
}

/** The page under test in `engine`, from a loopback server of `dist`. Only the loopback server resolves, and the page
 * throws nothing uncaught meanwhile. */
async function open(engine, dist, path, run) {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, idleTimeout: 0, fetch(request) {
    const url = new URL(request.url), at = url.pathname.slice(1), html = served(dist, at, url.searchParams);
    return html === null ? new Response(Bun.file(pageFile(dist, at))) : new Response(html, { headers: { 'content-type': 'text/html; charset=utf-8' } });
  } });
  let browser;
  try {
    browser = await suiteBrowser(engine, engine === 'chromium' ? { args: ['--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE localhost, EXCLUDE 127.0.0.1'] } : {});
    const page = await browser.newPage(), errors = [];
    page.on('pageerror', (error) => errors.push(error.message));
    await page.route('**/*', (route) => (new URL(route.request().url()).hostname === '127.0.0.1' ? route.continue() : route.abort()));
    await page.goto(new URL(path, server.url).href, { waitUntil: 'load' });
    await page.waitForFunction(() => globalThis.exact?.ready, null, { timeout: 10000 });
    await page.evaluate(() => globalThis.exact.ready);
    await run(page);
    expect(errors).toEqual([]);
  } finally { await browser?.close(); server.stop(true); }
}

// Every tag of the head a crawler and a share sheet read, as its attributes, in the head's order, with the titles, so
// two heads compare tag for tag and in order, and a tag written twice shows twice.
const READ = `(doc) => ({
  title: [...doc.querySelectorAll('title')].map((t) => t.textContent),
  tags: [...doc.head.querySelectorAll('meta[name="description"],meta[name="robots"],meta[property^="og:"],meta[name^="twitter:"],link[rel="canonical"],link[rel="alternate"][hreflang]')]
    .map((el) => el.localName + [...el.attributes].map((a) => ' ' + a.name + '=' + a.value).sort().join('')),
})`;
const live = (page) => page.evaluate((read) => (0, eval)(read)(document), READ);
const parsed = (page, html) => page.evaluate(([read, text]) => (0, eval)(read)(new DOMParser().parseFromString(text, 'text/html')), [READ, html]);
/** The head the server sends at the page's address. */
const servedHead = (page) => page.evaluate(async (read) => (0, eval)(read)(new DOMParser().parseFromString(await (await fetch(location.href)).text(), 'text/html')), READ);
/** A head with its tags in any order. */
const sorted = (head) => ({ ...head, tags: [...head.tags].sort() });

/** The page at `path` with the head `want` (any order where `order` is false), once it has it, else after five seconds
 * whatever it has. */
async function reaching(page, path, want, order = false) {
  const shape = (h) => (order ? h : sorted(h));
  await page.waitForFunction(([read, p, w, o]) => {
    const h = (0, eval)(read)(document), s = o ? h : { ...h, tags: [...h.tags].sort() };
    return location.pathname + location.search === p && JSON.stringify(s) === JSON.stringify(w);
  }, [READ, path, shape(want), order], { timeout: 5000 }).catch(() => {});
  const url = new URL(page.url());
  return { path: url.pathname + url.search, head: shape(await live(page)) };
}
const step = async (page, path, want, order = false) => expect(await reaching(page, path, want, order)).toEqual({ path, head: order ? want : sorted(want) });

/** The head's tags a crawler and a share sheet read, in order, as a page's HTML has them. */
const crawled = (html) => html.slice(0, html.indexOf('<div id="exact-root"')).match(/<meta (?:name="(?:description|robots|twitter:[^"]*)"|property="og:[^"]*")[^>]*>|<link rel="(?:canonical|alternate)"[^>]*>/g) ?? [];

test('the JS render writes each page\'s head as the render host does (head-render.json)', () => {
  for (const [path, tags] of Object.entries(FIXTURE.pages)) expect({ path, tags: crawled(rendered(path, 'fixture')) }).toEqual({ path, tags });
});

test('the wasm host\'s document glue gives a head\'s share URL and other languages as head-tags.js does', async () => {
  const { headTags } = await import('./head-tags.js');
  const glue = readFileSync(resolve(root, 'host/web/document-glue.js'), 'utf8'), at = glue.indexOf('function headTags(');
  const twin = new Function(`${glue.slice(at, glue.indexOf('\n}\n', at) + 3)}\nreturn headTags;`)();
  for (const head of [
    { canonical: '/list', url: '/list?q=a', languages: 'en /list\tde https://example.com/de/list\nDE /at fr javascript:alert(1) nl' },
    { canonical: '/list', languages: ' ' },
    { url: 'javascript:alert(1)', languages: 'de' },
  ]) expect(twin(head, 'List', 'App', '/list?q=a', 'https://example.com')).toEqual(headTags(head, 'List', 'App', '/list?q=a', 'https://example.com', null));
  expect(headTags({ canonical: '/list', url: '/list?q=a', languages: 'en /list de /de DE /at nl' }, 'List', 'App', '/list', 'https://example.com', null).filter(([key, name]) => key === 'hreflang' || name === 'og:url'))
    .toEqual([['property', 'og:url', 'https://example.com/list?q=a'], ['hreflang', 'en', 'https://example.com/list'], ['hreflang', 'de', 'https://example.com/de']]);
});

const engineTest = await engineTests(['chromium', 'webkit']);
for (const engine of ['chromium', 'webkit']) {
  engineTest[engine](`${engine}: a move writes the next view's share URL and other languages, and removes those it does not name`, () => open(engine, built.fixture.dist, '/', async (page) => {
    const render = (path) => parsed(page, rendered(path, 'fixture'));
    for (const [id, path] of [['list', '/list'], ['plain', '/plain'], ['bare', '/bare'], ['home', '/']]) {
      await page.getByTestId(id).click();
      await step(page, path, await render(path));
    }
    await page.goBack();
    await step(page, '/bare', await render('/bare'));
  }), 120000);

  engineTest[engine](`${engine}: once the runtime has started, the head is the one the page was served`, () => open(engine, built.app.dist, '/', async (page) => {
    expect(await live(page)).toEqual(await parsed(page, rendered('/')));
  }), 120000);

  engineTest[engine](`${engine}: a head a server wrote in place of the render's stands at its address, gives way to the view's elsewhere, each tag once, and comes back on Back`, () => open(engine, built.app.dist, '/list?other', async (page) => {
    const sent = await servedHead(page);
    expect(sent.title).toEqual(['Other']);
    expect(await live(page)).toEqual(sent);
    // Elsewhere, a render's head: the server's tags leave (including og:locale, which native head manages), while an
    // unmanaged tag (og:determiner) that no render writes stays.
    await page.getByTestId('bare').click();
    const bare = await parsed(page, rendered('/bare'));
    await step(page, '/bare', { ...bare, tags: [...bare.tags, 'meta content=the property=og:determiner'] });
    await page.getByTestId('home').click();
    const home = await parsed(page, rendered('/'));
    await step(page, '/', { ...home, tags: [...home.tags, 'meta content=the property=og:determiner'] });
    await page.goBack();
    await page.goBack();
    await step(page, '/list?other', sent, true);
  }), 120000);

  engineTest[engine](`${engine}: where its view names no title, the page keeps the title it was served at its address`, () => open(engine, built.app.dist, '/bare?titled', async (page) => {
    const title = () => page.evaluate(() => document.title);
    expect(await title()).toBe('Served bare');
    await page.getByTestId('list').click();
    await page.waitForFunction(() => document.title === 'List', null, { timeout: 5000 }).catch(() => {});
    expect(await title()).toBe('List');
    await page.goBack();
    await page.waitForFunction(() => document.title === 'Served bare', null, { timeout: 5000 }).catch(() => {});
    expect(await title()).toBe('Served bare');
  }), 120000);

  engineTest[engine](`${engine}: a refused adoption under a head of the server's own leaves that head as served`, () => open(engine, built.app.dist, '/list?refuse&other', async (page) => {
    expect(await page.getByTestId('shown').textContent()).toBe('list');
    const sent = await servedHead(page);
    expect(sent.title).toEqual(['Other']);
    await step(page, '/list?refuse&other', sent, true);
  }), 120000);
}

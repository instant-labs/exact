import { test, expect } from 'bun:test';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { glueDeclarations } from '../web/tests/glue-fixture.mjs';
import { headTags } from './head-tags.js';
import { mountedHref } from './route-pattern.js';
import { renderedPages } from './rendered-pages.mjs';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { engineTests } from '../../scripts/coverage.mjs';

const engineTest = await engineTests(['chromium']);

// Every case of head_cases.tsv, which page.rs `head_tags` reads too (host/web/tests/it/page.rs): a render and a
// moved page give one head, whichever renderer and runtime made them.
const field = text => text === '-' ? undefined : text === '""' ? '' : text;
const cases = readFileSync(new URL('../web/src/head_cases.tsv', import.meta.url), 'utf8').split('\n')
  .filter(line => line && !line.startsWith('#')).map(line => line.split('\t'));
const said = (rule, [title, description, robots, canonical, image, name, origin, base, location]) =>
  rule({ description: field(description), robots: field(robots), canonical: field(canonical), image: field(image) }, field(title), name, location,
    field(origin) ?? null, base === '/' ? null : url => mountedHref(url, base)).map(tag => `${tag[1]}=${tag[2]}`);

test('a head gives the tags of the shared cases, in a render\'s order', () => {
  for (const row of cases) expect(said(headTags, row), row.join(' | ')).toEqual(row.slice(9));
});

test('the wasm host\'s document glue gives the same tags where the app has no mount', () => {
  const twin = new Function(`${glueDeclarations(readFileSync(new URL('../web/document-glue.js', import.meta.url), 'utf8'), ['headTags'])}\nreturn headTags;`)();
  const unmounted = cases.filter(row => row[7] === '/');
  expect(unmounted.length).toBeGreaterThan(0);
  for (const row of unmounted) expect(said(twin, row), row.join(' | ')).toEqual(row.slice(9));
});

// A head a server rewrote may keep the mark on the view's tags and not their order. `documentHead` is the twin of
// document.js `writeTags`, which the moved page below covers.
engineTest.chromium('the wasm host\'s document glue finds the served tags by name, in whatever order a server left them', async () => {
  const glue = glueDeclarations(readFileSync(new URL('../web/document-glue.js', import.meta.url), 'utf8'), ['headTags', 'documentHead']);
  const fields = { description: 'd', canonical: '/c', image: '/i.png' }, origin = 'https://heads.example';
  const tag = ([key, name, v]) => key === 'rel' ? `<link rel="canonical" href="${v}" data-exact-head>` : `<meta ${key}="${name}" content="${v}" data-exact-head>`;
  const [description, canonical, ...rest] = headTags(fields, 'T', 'App', '/c', origin, null).map(tag);
  const browser = await suiteBrowser();
  try {
    const page = await browser.newPage();
    await page.setContent(`<!doctype html><head><title>T</title><meta name="viewport" content="width=device-width">${[...rest, canonical, description].join('')}</head>`);
    const written = await page.evaluate(([glue, fields, origin]) => {
      const head = new Function('headSaid', 'ORIGIN', `${glue}\nreturn documentHead;`)(fields, origin);
      const names = () => [...document.head.querySelectorAll('[data-exact-head]')].map(e => e.getAttribute('property') ?? e.getAttribute('name') ?? e.rel);
      const served = names(), observer = new MutationObserver(() => {});
      observer.observe(document.head, { subtree: true, childList: true, attributes: true });
      const writes = () => observer.takeRecords().map(r => r.type === 'attributes' ? `${r.target.getAttribute('property') ?? r.target.name}=${r.target.content}` : r.type);
      head(['T', 'App', '/c']);
      const same = writes();
      head(['Other', 'App', '/c']);
      return { same, retitled: writes(), reordered: names().join() !== served.join() };
    }, [glue, fields, origin]);
    expect(written).toEqual({ same: [], retitled: ['og:title=Other', 'twitter:title=Other'], reordered: false });
  } finally { await browser.close(); }
});

test('each tag names its attribute: a property for Open Graph, a name otherwise, and the canonical link\'s rel', () => {
  const tags = headTags({ description: 'd', robots: 'noindex', canonical: '/c', image: '/i.png' }, 'T', 'App', '/c', 'https://example.com', null);
  expect(tags.map(([key, name]) => `${key} ${name}`)).toEqual(['name description', 'name robots', 'rel canonical', 'property og:type', 'property og:site_name',
    'property og:title', 'property og:description', 'property og:url', 'property og:image', 'name twitter:card', 'name twitter:title', 'name twitter:description',
    'name twitter:image']);
});

test('headTags emits og:locale and gates og:image:* on non-empty crawlable image', () => {
  const twin = new Function(`${glueDeclarations(readFileSync(new URL('../web/document-glue.js', import.meta.url), 'utf8'), ['headTags'])}\nreturn headTags;`)();
  const withImage = {
    locale: 'en_US',
    image: '/og.png',
    imageType: 'image/png',
    imageWidth: '1200',
    imageHeight: '630',
  };
  const expected = [
    ['property', 'og:type', 'website'],
    ['property', 'og:site_name', 'App'],
    ['property', 'og:locale', 'en_US'],
    ['property', 'og:title', 'Home'],
    ['property', 'og:url', 'https://example.com/'],
    ['property', 'og:image', 'https://example.com/og.png'],
    ['property', 'og:image:type', 'image/png'],
    ['property', 'og:image:width', '1200'],
    ['property', 'og:image:height', '630'],
    ['name', 'twitter:card', 'summary_large_image'],
    ['name', 'twitter:title', 'Home'],
    ['name', 'twitter:image', 'https://example.com/og.png'],
  ];
  expect(headTags(withImage, 'Home', 'App', '/', 'https://example.com', null)).toEqual(expected);
  expect(twin(withImage, 'Home', 'App', '/', 'https://example.com')).toEqual(expected);

  // Without an image (or with a non-crawlable image), og:image:* are omitted while og:locale stays.
  for (const image of [undefined, '', 'javascript:alert(1)']) {
    const head = { ...withImage, image };
    const jsTags = headTags(head, 'Home', 'App', '/', 'https://example.com', null);
    const glueTags = twin(head, 'Home', 'App', '/', 'https://example.com');
    expect(jsTags).toEqual(glueTags);
    expect(jsTags.some(([k, n, v]) => k === 'property' && n === 'og:locale' && v === 'en_US')).toBe(true);
    expect(jsTags.every(([, n]) => !n.startsWith('og:image:'))).toBe(true);
  }
});

// A page moved to another view, against a render of that view.
const MOVES = `routes nav
  home "/" render=build activate=idle
  settings "/settings" render=build activate=idle
  plain "/plain" render=build activate=idle

component App
  view
    column
      if top(nav).name == "home"
        head title="Home" description="The home page" robots="noindex" canonical="/" image="/home.png"
        link href="/settings" testId="settings"
          text "Settings"
      if top(nav).name == "settings"
        link href="/plain" testId="plain"
          text "Plain"
      if top(nav).name == "plain"
        text "Plain"
`;
// What a crawler or a share sheet reads of a view, wherever the tags came from.
const VIEW_TAGS = 'meta[name="description"], meta[name="robots"], link[rel="canonical"], meta[property^="og:"], meta[name^="twitter:"]';
const viewTags = selector => [...document.head.querySelectorAll(selector)].map(e => [e.getAttribute('property') ?? e.getAttribute('name') ?? e.rel, e.getAttribute('content') ?? e.getAttribute('href')]);
// A page with a server's own robots tag, which no view's head sets.
const served = html => html.replace('<title>', '<meta name="robots" content="noarchive"><title>');
// A server that rewrote the head and kept the marks: the view's canonical link after the view's last tag.
const CANONICAL = /<link rel="canonical"[^>]*>/, LAST = /<meta name="twitter:image"[^>]*>/;
const reordered = html => html.replace(CANONICAL, '').replace(LAST, last => last + CANONICAL.exec(html)[0]);

engineTest.chromium('a moved page\'s head is the head a render of its view has, and a server\'s tags stay', () => renderedPages(MOVES, async (_, html, dist) => {
  const server = Bun.serve({ hostname: '127.0.0.1', port: 0, async fetch(req) {
    const path = new URL(req.url).pathname, page = !/\.\w+$/.test(path);
    const file = Bun.file(resolve(dist, page ? `.${path}/index.html` : path.slice(1)));
    if (!page) return new Response(file);
    const html = served(await file.text());
    return new Response(new URL(req.url).search === '?reordered' ? reordered(html) : html, { headers: { 'content-type': 'text/html; charset=utf-8' } });
  } });
  const browser = await suiteBrowser();
  try {
    // Each view's tags as its render wrote them, with the server's.
    const parser = await browser.newPage({ javaScriptEnabled: false });
    const rendered = {};
    for (const path of ['', 'settings', 'plain']) {
      await parser.setContent(served(html(path)));
      rendered[path] = await parser.evaluate(viewTags, VIEW_TAGS);
    }
    expect(rendered['']).toEqual([['robots', 'noarchive'], ['description', 'The home page'], ['robots', 'noindex'], ['canonical', 'https://heads.example/'], ['og:type', 'website'],
      ['og:site_name', 'Head Render Test'], ['og:title', 'Home'], ['og:description', 'The home page'], ['og:url', 'https://heads.example/'],
      ['og:image', 'https://heads.example/home.png'], ['twitter:card', 'summary_large_image'], ['twitter:title', 'Home'],
      ['twitter:description', 'The home page'], ['twitter:image', 'https://heads.example/home.png']]);
    expect(rendered.settings).toEqual([['robots', 'noarchive'], ['og:type', 'website'], ['og:site_name', 'Head Render Test'], ['og:title', 'Head Render Test'],
      ['og:url', 'https://heads.example/settings'], ['twitter:card', 'summary'], ['twitter:title', 'Head Render Test']]);

    const page = await browser.newPage();
    // Every change to the head's view tags once the parser has written them.
    await page.addInitScript(selector => {
      globalThis.headWrites = 0;
      const view = node => node.nodeType === 1 && node.matches(selector);
      new MutationObserver(records => {
        for (const r of records) {
          if (document.readyState === 'loading' && r.type === 'childList' && !r.removedNodes.length) continue;
          if (view(r.target) || [...r.addedNodes, ...r.removedNodes].some(view)) headWrites++;
        }
      }).observe(document, { subtree: true, childList: true, attributes: true });
    }, VIEW_TAGS);
    const at = async path => {
      await page.waitForFunction(path => location.pathname === path && globalThis.exact?.journal, path, { timeout: 10000 });
      await page.waitForFunction(want => document.head.querySelector('meta[property="og:url"]')?.content === want, `https://heads.example${path}`, { timeout: 10000 });
      return page.evaluate(viewTags, VIEW_TAGS);
    };
    await page.goto(server.url.href);
    await page.waitForFunction(() => globalThis.exact?.journal?.some(l => l.endsWith('adopted the document')), null, { timeout: 10000 });
    expect(await at('/')).toEqual(rendered['']);
    expect(await page.evaluate(() => headWrites)).toBe(0);

    await page.click('[data-testid="settings"]');
    expect(await at('/settings')).toEqual(rendered.settings);
    // Between two views with no head, the address alone moves.
    await page.click('[data-testid="plain"]');
    expect(await at('/plain')).toEqual(rendered.plain);
    await page.goBack();
    expect(await at('/settings')).toEqual(rendered.settings);
    await page.goBack();
    expect(await at('/')).toEqual(rendered['']);
    // The app's own tag (`host.web.head`) is no view's either.
    expect(await page.evaluate(() => document.head.querySelector('meta[name="google-site-verification"]')?.content)).toBe('kept');

    // The view's tags are found by name, so a head whose tags a server reordered is not written either.
    await page.goto(new URL('/?reordered', server.url).href);
    await page.waitForFunction(() => globalThis.exact?.journal?.some(l => l.endsWith('adopted the document')), null, { timeout: 10000 });
    const canonical = rendered[''].find(([name]) => name === 'canonical');
    expect(await at('/')).toEqual([...rendered[''].filter(tag => tag !== canonical), canonical]);
    expect(await page.evaluate(() => headWrites)).toBe(0);
    await page.click('[data-testid="settings"]');
    expect(await at('/settings')).toEqual(rendered.settings);
  } finally { await browser.close(); server.stop(true); }
}, {}, { app: { id: 'test.heads', name: 'Head Render Test', origin: 'https://heads.example' },
  host: { web: { head: [{ meta: { name: 'google-site-verification', content: 'kept' } }] } } }), 180000);

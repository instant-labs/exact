import assert from 'node:assert/strict';
import { after, test } from 'node:test';
import { cpSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';

const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'static-subtree-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
cpSync(join(here, '../web'), join(staged, 'web'), { recursive: true, filter: sources });
cpSync(join(here, '../web'), join(staged, 'web-js'), { recursive: true, filter: sources });
cpSync(here, join(staged, 'web-js'), { recursive: true, filter: sources });
writeFileSync(join(staged, 'web-js', 'names.js'), 'export const sourceTypes = {};\n');

const { createDocument } = await import(join(staged, 'web-js', 'dom.js'));
const { sig, W, commit, inflight, usePaint } = await import(join(staged, 'web-js', 'rt.js'));
const { h, st, Mismatch } = await import(join(staged, 'web-js', 'tree.js'));
const { mount, when, sl, documents, adoptRow } = await import(join(staged, 'web-js', 'mount.js'));

const savedDoc = Object.getOwnPropertyDescriptor(globalThis, 'document');
const savedNow = performance.now.bind(performance);
after(() => {
  performance.now = savedNow;
  usePaint(undefined);
  if (savedDoc) Object.defineProperty(globalThis, 'document', savedDoc);
  else delete globalThis.document;
  rmSync(staged, { recursive: true, force: true });
});

function installMockDocuments(doc) {
  globalThis.document = doc;
  documents({
    read: () => ({ kept: new Map() }),
    early: () => null,
    hear: () => {},
    keep: () => null,
  });
}

test('st() adopts served subtree in O(1) without touching descendants and notifies Paint.wait', () => {
  const doc = createDocument();
  installMockDocuments(doc);
  const root = doc.getElementById('exact-root');
  const outer = doc.createElement('div');
  const hero = doc.createElement('section');
  hero.setAttribute('class', 'c1');
  hero.setAttribute('data-testid', 'hero');
  const title = doc.createElement('h2');
  title.append(doc.createTextNode('Welcome'));
  const desc = doc.createElement('p');
  desc.append(doc.createTextNode('Fast & safe'));
  const badge = doc.createElement('span');
  badge.append(doc.createTextNode('v3'));
  hero.append(title, desc, badge);
  const tail = doc.createElement('div');
  tail.setAttribute('data-testid', 'tail');
  tail.append(doc.createTextNode('after'));
  outer.append(hero, tail);
  root.append(outer);

  // Guard hero's descendants so any walk into hero's children during adoption fails immediately.
  let walkedChildren = 0;
  Object.defineProperty(hero, 'firstChild', {
    configurable: true,
    get() {
      walkedChildren++;
      return this.childNodes[0] ?? null;
    },
  });

  const waited = [];
  usePaint({
    wait(el) { waited.push(el); },
    list() {},
    facts() {},
    flush() {},
  });

  const heroHtml =
    '<section class="c1" data-testid="hero"><h2>Welcome</h2><p>Fast &amp; safe</p><span>v3</span></section>';
  let adoptedHero = null;
  let adoptedTail = null;
  mount((r) => {
    const o = h(r, 'div', 0, 0, 0);
    adoptedHero = st(o, 's_adopt_o1', heroHtml, 0);
    adoptedTail = h(o, 'div', 0, { 'data-testid': 'tail' }, 'after');
  });

  usePaint(undefined);
  assert.equal(adoptedHero, hero, 'st() must return the served root element in place');
  assert.equal(adoptedTail, tail, 'sibling after st() must adopt cleanly via advanced cursor');
  assert.equal(walkedChildren, 0, 'st() must skip descendants in O(1) without reading hero.firstChild');
  assert.equal(waited.includes(hero), true, 'st() must call Paint.wait(e) on adopted root');
});

test('st() with cacheable=1 detaches on unmount and reuses the exact cached DOM node on remount', () => {
  const doc = createDocument();
  installMockDocuments(doc);
  const root = doc.getElementById('exact-root');
  const wrapper = doc.createElement('div');
  const hero = doc.createElement('section');
  hero.setAttribute('class', 'c1');
  hero.setAttribute('data-testid', 'landing');
  const h2 = doc.createElement('h2');
  h2.append(doc.createTextNode('Landing'));
  const p = doc.createElement('p');
  p.append(doc.createTextNode('Body'));
  const span = doc.createElement('span');
  span.append(doc.createTextNode('Note'));
  hero.append(h2, p, span);

  wrapper.append(doc.createComment('a0'), hero, doc.createComment('/a'));
  root.append(wrapper);

  const show = sig(true);
  const heroHtml =
    '<section class="c1" data-testid="landing"><h2>Landing</h2><p>Body</p><span>Note</span></section>';
  const mounted = [];

  mount((r) => {
    const w = h(r, 'div', 0, 0, 0);
    when(w, () => show(), (p2) => {
      mounted.push(st(p2, 's_cache_toggle', heroHtml, 1));
    }, (p2) => {
      h(p2, 'div', 0, { 'data-testid': 'results' }, 'Searching');
    });
  });

  assert.equal(mounted.length, 1);
  assert.equal(mounted[0], hero, 'initial adoption must keep served landing element');
  assert.equal(hero.parentNode, wrapper);

  // Unmount landing arm -> detaches & caches hero.
  commit(() => W(show, false));
  assert.equal(hero.parentNode, null, 'unmounting cacheable st() must detach hero from DOM');
  assert.match(doc.rootHTML(), /data-testid="results"/);

  // Remount landing arm -> reattaches the exact cached node in O(1).
  commit(() => W(show, true));
  assert.equal(mounted.length, 2);
  assert.equal(mounted[1], hero, 'remounting cacheable st() must reuse the exact detached DOM node');
  assert.equal(hero.parentNode, wrapper);
  assert.equal(hero.childNodes.length, 3);
  assert.equal(hero.childNodes[0].textContent, 'Landing');
});

test('st() fresh client render builds DOM identical to h() including classes, attrs, and escaped text', () => {
  const doc = createDocument();
  globalThis.document = doc;
  documents({
    read: () => ({ kept: null }),
    early: () => null,
    hear: () => {},
    keep: () => null,
  });

  const html =
    '<section class="c1" data-testid="fresh" data-exact-flag><h2 class="c2">A &amp; &lt;B&gt;</h2><p>Line &quot;1&quot;</p><span>Tail</span></section>';

  const viaSt = doc.createElement('div');
  st(viaSt, 's_fresh_equiv', html, 0);

  const viaH = doc.createElement('div');
  const sec = h(viaH, 'section', 1, { 'data-testid': 'fresh', 'data-exact-flag': '' }, 0);
  h(sec, 'h2', 2, 0, 'A & <B>');
  h(sec, 'p', 0, 0, 'Line "1"');
  h(sec, 'span', 0, 0, 'Tail');

  assert.equal(viaSt.html(), viaH.html(), 'fresh st() fallback must produce byte-identical HTML to h()');
});

test('st() throws Mismatch on boundary comment, missing element, or tag mismatch during adoption', () => {
  const doc = createDocument();
  installMockDocuments(doc);

  // 1. Boundary comment before expected element
  const p1 = doc.createElement('div');
  p1.append(doc.createComment('/a'));
  let caught1 = null;
  adoptRow(p1, () => {
    try {
      st(p1, 's_mm_1', '<section><span>1</span><span>2</span><span>3</span></section>', 0);
    } catch (e) {
      caught1 = e;
      throw e;
    }
  });
  assert.ok(caught1 instanceof Mismatch, `expected Mismatch on boundary comment, got ${caught1}`);

  // 2. Missing element
  const p2 = doc.createElement('div');
  let caught2 = null;
  adoptRow(p2, () => {
    try {
      st(p2, 's_mm_2', '<section><span>1</span><span>2</span><span>3</span></section>', 0);
    } catch (e) {
      caught2 = e;
      throw e;
    }
  });
  assert.ok(caught2 instanceof Mismatch, `expected Mismatch on missing element, got ${caught2}`);

  // 3. Wrong tag
  const p3 = doc.createElement('div');
  p3.append(doc.createElement('article'));
  let caught3 = null;
  adoptRow(p3, () => {
    try {
      st(p3, 's_mm_3', '<section><span>1</span><span>2</span><span>3</span></section>', 0);
    } catch (e) {
      caught3 = e;
      throw e;
    }
  });
  assert.ok(caught3 instanceof Mismatch, `expected Mismatch on wrong tag, got ${caught3}`);
});

test('writers.mjs registers st in PLAN_HELPERS, exempts helper markup writes, and scans st() literals', () => {
  const writersSrc = readFileSync(join(here, 'writers.mjs'), 'utf8');
  assert.match(writersSrc, /'tree\.js':\s*new Set\(\[[^\]]*'st'/);
  assert.match(writersSrc, /if\s*\(!shadow\s*&&\s*!inHelper\(node\)\)\s*open\.tags\s*=\s*open\.attributes\s*=\s*true/);
  assert.match(writersSrc, /if\s*\(name\s*===\s*'st'\)/);
});

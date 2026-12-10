import { afterAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createDocument } from './dom.js';
import { stageRuntime } from '../web/tests/stand-ins.mjs';

const staged = mkdtempSync(join(tmpdir(), 'overlap-adopt-'));
const RUNTIME = [
  'rt.js', 'clock.js', 'resources.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js',
  'yield.js', 'read-mask.js', 'served-keys.js', 'strings.js', 'elements.js', 'shape.js',
  'overlay.js', 'held.js', 'roster.js', 'budget.js', 'rows.js', 'router.js', 'route-pattern.js',
  'schedule.js', 'rt-link.js',
];
stageRuntime(staged, RUNTIME);

const { sig, W, commit, journal, inflight, effect, addBit } = await import(join(staged, 'rt.js'));
const { h } = await import(join(staged, 'tree.js'));
const { mount, when, each, sl, documents, rowsWait, overlaps } = await import(join(staged, 'mount.js'));

const savedDoc = Object.getOwnPropertyDescriptor(globalThis, 'document');
const savedNow = performance.now.bind(performance);
afterAll(() => {
  performance.now = savedNow;
  if (savedDoc) Object.defineProperty(globalThis, 'document', savedDoc);
  else delete globalThis.document;
  rmSync(staged, { recursive: true, force: true });
});

const waitSlices = () =>
  new Promise((resolve, reject) => {
    const deadline = savedNow() + 2000;
    const check = () => {
      if (inflight.n === 0) return resolve();
      if (savedNow() > deadline) return reject(new Error(`timed out waiting for lazy slices (inflight=${inflight.n})`));
      setTimeout(check, 2);
    };
    setTimeout(check, 2);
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

test('overlaps handles zero, opaque, single-word SMI, and multi-word (>31 bit) masks', () => {
  expect(overlaps(0, -1)).toBe(false);
  expect(overlaps(-1, 0)).toBe(false);
  expect(overlaps(-1, 1)).toBe(true);
  expect(overlaps(1, -1)).toBe(true);
  expect(overlaps(1 << 0, 1 << 1)).toBe(false);
  expect(overlaps((1 << 0) | (1 << 5), 1 << 5)).toBe(true);
  const b0 = addBit(0, 0);
  const b31 = addBit(0, 31);
  const b62 = addBit(0, 62);
  expect(overlaps(b31, b0)).toBe(false);
  expect(overlaps(b31, b31)).toBe(true);
  expect(overlaps(b62, b31)).toBe(false);
  expect(overlaps(addBit(addBit(0, 3), 62), b62)).toBe(true);
});

test('disjoint post-boot commit leaves waiting arm lazy until its slice runs', async () => {
  const doc = createDocument();
  installMockDocuments(doc);
  const root = doc.getElementById('exact-root');
  root.append(doc.createComment('a0'));
  const lead = doc.createElement('div');
  lead.append(doc.createTextNode('lead'));
  root.append(lead, doc.createComment('/a'));

  root.append(doc.createComment('a0'));
  const box = doc.createElement('section');
  const label = doc.createElement('span');
  label.append(doc.createTextNode('hello'));
  box.append(label);
  root.append(box, doc.createComment('/a'));

  const query = sig('');
  query.n.bit = 0;
  const landing = sig('hello');
  landing.n.bit = 1;

  let now = 100;
  performance.now = () => now;
  journal.length = 0;
  let landingBuilt = 0;

  mount((r) => {
    when(r, () => true, (p) => {
      now = 120;
      const d = h(p, 'div');
      effect(() => { d.textContent = query() || 'lead'; });
    }, 0, 0, [1 << 0]);
    when(r, () => true, (p) => {
      landingBuilt++;
      const sec = h(p, 'section');
      const sp = h(sec, 'span');
      effect(() => { sp.textContent = landing(); });
    }, 0, 0, [1 << 1]);
  });

  expect(rowsWait()).toBe(true);
  expect(landingBuilt).toBe(0);

  // Disjoint write to `query` (bit 0) must NOT flush the waiting arm reading `landing` (bit 1).
  const ok = commit(() => { W(query, 'domains'); }, 'input');
  expect(ok).toBe(true);
  expect(landingBuilt).toBe(0);
  expect(rowsWait()).toBe(true);
  expect(lead.childNodes[0].data).toBe('domains');

  await waitSlices();
  expect(landingBuilt).toBe(1);
  expect(rowsWait()).toBe(false);
  expect(box.parentNode).toBe(root);
  expect(journal.filter((l) => l.includes('built afresh'))).toEqual([]);
});

test('overlapping commit flushes overlapping arm before writes while keeping disjoint nested sl lazy', async () => {
  const doc = createDocument();
  installMockDocuments(doc);
  const root = doc.getElementById('exact-root');

  root.append(doc.createComment('a0'));
  const lead = doc.createElement('div');
  lead.append(doc.createTextNode('lead'));
  root.append(lead, doc.createComment('/a'));

  root.append(doc.createComment('a0'));
  const header = doc.createElement('header');
  header.append(doc.createTextNode('header'));
  root.append(header);
  root.append(doc.createComment('a1'), doc.createComment('/a'));
  const aside = doc.createElement('aside');
  const asideText = doc.createElement('span');
  asideText.append(doc.createTextNode('idle'));
  aside.append(asideText);
  root.append(aside, doc.createComment('/a'));

  const flag = sig(false);
  flag.n.bit = 0;
  const side = sig('idle');
  side.n.bit = 1;

  let now = 200;
  performance.now = () => now;
  journal.length = 0;
  let asideBuilt = 0;

  mount((r) => {
    when(r, () => true, (p) => {
      now = 225;
      h(p, 'div', null, null, 'lead');
    }, 0, 0, [0]);
    when(r, () => true, (p) => {
      h(p, 'header', null, null, 'header');
      when(p, () => flag(), (p2) => {
        h(p2, 'div', null, { 'data-testid': 'banner' }, 'banner');
      }, 0, 0, [0, 0]);
      sl(p, (p2) => {
        asideBuilt++;
        const a = h(p2, 'aside');
        const sp = h(a, 'span');
        effect(() => { sp.textContent = side(); });
      }, 1 << 1);
    }, 0, 0, [(1 << 0) | (1 << 1)]);
  });

  expect(rowsWait()).toBe(true);
  expect(asideBuilt).toBe(0);

  // Overlapping write to `flag` (bit 0) flushes the outer arm at flag=false BEFORE applying flag=true,
  // preserving `header` and leaving the disjoint inner `sl` (bit 1) lazy.
  const ok = commit(() => { W(flag, true); }, 'toggle');
  expect(ok).toBe(true);
  expect(header.parentNode).toBe(root);
  expect(asideBuilt).toBe(0);
  expect(rowsWait()).toBe(true);
  const banner = root.getElementsByTagName('*').find((e) => e.getAttribute('data-testid') === 'banner');
  expect(banner?.childNodes[0]?.data).toBe('banner');
  expect(journal.filter((l) => l.includes('built afresh'))).toEqual([]);

  await waitSlices();
  expect(asideBuilt).toBe(1);
  expect(rowsWait()).toBe(false);
  expect(aside.parentNode).toBe(root);
  expect(journal.filter((l) => l.includes('built afresh'))).toEqual([]);
});

test('refused overlapping commit rolls back cleanly after adopting waiting arm at pre-commit state', async () => {
  const doc = createDocument();
  installMockDocuments(doc);
  const root = doc.getElementById('exact-root');

  root.append(doc.createComment('a0'));
  const lead = doc.createElement('div');
  lead.append(doc.createTextNode('lead'));
  root.append(lead, doc.createComment('/a'));

  root.append(doc.createComment('a0'));
  const box = doc.createElement('div');
  const val = doc.createElement('span');
  val.append(doc.createTextNode('1'));
  box.append(val);
  root.append(box, doc.createComment('/a'));

  const count = sig(1, 'n');
  count.n.bit = 0;

  let now = 300;
  performance.now = () => now;
  journal.length = 0;

  mount((r) => {
    when(r, () => true, (p) => {
      now = 325;
      h(p, 'div', null, null, 'lead');
    }, 0, 0, [0]);
    when(r, () => true, (p) => {
      const b = h(p, 'div');
      const sp = h(b, 'span');
      effect(() => { sp.textContent = String(count()); });
    }, 0, 0, [1 << 0]);
  });

  expect(rowsWait()).toBe(true);

  // Refused commit: type check rejects string for numeric slot `count`.
  const refused = commit(() => { W(count, 'bad'); }, 'bad-write');
  expect(refused).toBe(false);
  expect(count()).toBe(1);
  expect(box.parentNode).toBe(root);
  expect(val.childNodes[0].data).toBe('1');
  expect(journal.filter((l) => l.includes('built afresh'))).toEqual([]);

  await waitSlices();
  // Subsequent valid commit updates the already-adopted arm cleanly.
  expect(commit(() => { W(count, 42); }, 'good-write')).toBe(true);
  expect(val.childNodes[0].data).toBe('42');
});

test('region-local recovery (#3068) preserves sibling elements and input drafts on external DOM mutation', () => {
  const doc = createDocument();
  installMockDocuments(doc);
  const root = doc.getElementById('exact-root');

  // Sibling input holding a live draft and focus outside the mutated regions.
  const draft = doc.createElement('input');
  draft.setAttribute('data-testid', 'draft');
  draft.value = 'keep-me';
  draft.selectionStart = 2;
  draft.selectionEnd = 5;
  doc.activeElement = draft;
  root.append(draft);

  // Corrupted `when` arm: served `a1` while client wants `a0`.
  root.append(doc.createComment('a1'));
  const staleArm = doc.createElement('span');
  staleArm.append(doc.createTextNode('stale-arm'));
  root.append(staleArm, doc.createComment('/a'));

  // Corrupted `each` list: served header `e wrong` while client has `['x', 'y']`.
  const listWrap = doc.createElement('div');
  listWrap.setAttribute('data-testid', 'list');
  listWrap.append(doc.createComment('e wrong'));
  const rogue = doc.createElement('p');
  rogue.append(doc.createTextNode('extension-injected'));
  listWrap.append(rogue, doc.createComment('/e'));
  root.append(listWrap);

  const items = sig(['x', 'y']);
  let now = 400;
  performance.now = () => now;
  journal.length = 0;

  mount((r) => {
    h(r, 'input', null, { 'data-testid': 'draft' });
    when(r, () => true, (p) => {
      h(p, 'span', null, { 'data-testid': 'fresh-arm' }, 'fresh-arm');
    }, 0, 0, [0]);
    const lw = h(r, 'div', null, { 'data-testid': 'list' });
    each(lw, () => items(), (x) => x(), (p, x) => {
      const s = h(p, 'span');
      effect(() => { s.textContent = x(); });
    }, true);
  });

  // Untouched sibling input preserved its identity, draft, selection, and focus.
  const liveDraft = root.getElementsByTagName('*').find((e) => e.getAttribute('data-testid') === 'draft');
  expect(liveDraft).toBe(draft);
  expect(draft.parentNode).toBe(root);
  expect(draft.value).toBe('keep-me');
  expect(draft.selectionStart).toBe(2);
  expect(draft.selectionEnd).toBe(5);
  expect(doc.activeElement).toBe(draft);

  // Mismatched `when` arm and `each` list both recovered locally without detaching siblings.
  expect(staleArm.parentNode).toBe(null);
  expect(rogue.parentNode).toBe(null);
  const freshArm = root.getElementsByTagName('*').find((e) => e.getAttribute('data-testid') === 'fresh-arm');
  expect(freshArm?.childNodes[0]?.data).toBe('fresh-arm');
  expect(listWrap.getElementsByTagName('span').map((s) => s.childNodes[0]?.data)).toEqual(['x', 'y']);
  expect(journal.some((l) => l.includes('when: an arm built afresh'))).toBe(true);
  expect(journal.some((l) => l.includes('each: a list built afresh'))).toBe(true);
});

test('disjoint commit leaves waiting each rows lazy while overlapping commit flushes them before write', async () => {
  const doc = createDocument();
  installMockDocuments(doc);
  const root = doc.getElementById('exact-root');

  const lead = doc.createElement('div');
  lead.append(doc.createTextNode('lead'));
  root.append(lead);

  const listWrap = doc.createElement('ul');
  listWrap.append(doc.createComment('e s1:a s1:b'));
  const liA = doc.createElement('li');
  liA.append(doc.createTextNode('a:v0'));
  const liB = doc.createElement('li');
  liB.append(doc.createTextNode('b:v0'));
  listWrap.append(liA, liB, doc.createComment('/e'));
  root.append(listWrap);

  const sibling = sig('lead');
  sibling.n.bit = 0;
  const tag = sig('v0');
  tag.n.bit = 1;
  const items = sig(['a', 'b']);
  items.n.bit = 2;

  let now = 500;
  performance.now = () => now;
  journal.length = 0;
  let builtRows = 0;

  mount((r) => {
    const d = h(r, 'div');
    effect(() => { d.textContent = sibling(); });
    const ul = h(r, 'ul');
    each(ul, () => items(), (x) => x(), (p, x) => {
      builtRows++;
      if (builtRows === 1) now = 525;
      const li = h(p, 'li');
      effect(() => { li.textContent = `${x()}:${tag()}`; });
    }, true, undefined, undefined, false, (1 << 1) | (1 << 2));
  });

  // Row 0 adopted synchronously to establish single-element shape; row 1 waits lazily.
  expect(builtRows).toBe(1);
  expect(rowsWait()).toBe(true);

  // Disjoint write to `sibling` (bit 0) must leave waiting row `b` lazy.
  expect(commit(() => { W(sibling, 'updated'); }, 'sibling')).toBe(true);
  expect(builtRows).toBe(1);
  expect(rowsWait()).toBe(true);
  expect(lead.childNodes[0].data).toBe('updated');

  // Overlapping write to `tag` (bit 1) adopts waiting row `b` at pre-commit state then updates it.
  expect(commit(() => { W(tag, 'v1'); }, 'tag')).toBe(true);
  expect(builtRows).toBe(2);
  expect(liA.childNodes[0].data).toBe('a:v1');
  expect(liB.childNodes[0].data).toBe('b:v1');
  expect(liB.parentNode).toBe(listWrap);
  expect(journal.filter((l) => l.includes('built afresh'))).toEqual([]);

  await waitSlices();
  expect(rowsWait()).toBe(false);
});

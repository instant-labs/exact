import { afterAll, expect, test } from 'bun:test';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createDocument } from './dom.js';
import { stageRuntime } from '../web/tests/stand-ins.mjs';

// When sliced adoption (#2652) queues a waiting `when` arm into `Lazy` and a post-boot commit mutates state read
// by a nested `when` or `each` inside that arm before its slice runs, overlap-guarded flushing reconciles those nested
// regions without tearing down the outer arm. A same-epoch mismatch in a nested `each` inside a waiting slice recovers
// the mismatched list locally (`each: a list built afresh`, #3068) while preserving untouched siblings.
const staged = mkdtempSync(join(tmpdir(), 'stale-slice-'));
const RUNTIME = [
  'rt.js', 'clock.js', 'resources.js', 'tree.js', 'events.js', 'pieces.js', 'mount.js',
  'yield.js', 'read-mask.js', 'served-keys.js', 'strings.js', 'elements.js', 'shape.js',
  'overlay.js', 'held.js', 'roster.js', 'budget.js', 'rows.js', 'router.js', 'route-pattern.js',
  'schedule.js', 'rt-link.js',
];
stageRuntime(staged, RUNTIME);

const { sig, W, commit, journal, inflight, effect } = await import(join(staged, 'rt.js'));
const { h } = await import(join(staged, 'tree.js'));
const { mount, when, each, documents } = await import(join(staged, 'mount.js'));
const { servedKeyText } = await import(join(staged, 'served-keys.js'));

const savedDoc = Object.getOwnPropertyDescriptor(globalThis, 'document');
const savedNow = performance.now.bind(performance);
afterAll(() => {
  performance.now = savedNow;
  if (savedDoc) Object.defineProperty(globalThis, 'document', savedDoc);
  else delete globalThis.document;
  rmSync(staged, { recursive: true, force: true });
});

function buildServed(doc, { listMarker = 'e', placeholders = ['0', '1'] } = {}) {
  const root = doc.getElementById('exact-root');
  // First arm (adopted synchronously during boot so AdoptArms > 0 before the second arm).
  root.append(doc.createComment('a0'));
  const lead = doc.createElement('div');
  lead.setAttribute('data-testid', 'lead');
  lead.append(doc.createTextNode('lead'));
  root.append(lead, doc.createComment('/a'));
  // Second arm (deferred into Lazy once performance.now() crosses ADOPT_MS): holds a header sibling, a nested `when`
  // initially false (`a1`), a nested `each` initially empty (`e`), and a placeholder `each`.
  root.append(doc.createComment('a0'));
  const header = doc.createElement('div');
  header.setAttribute('data-testid', 'header');
  header.append(doc.createTextNode('header'));
  root.append(header);
  root.append(doc.createComment('a1'), doc.createComment('/a'));
  const listWrap = doc.createElement('div');
  listWrap.setAttribute('data-testid', 'list');
  listWrap.append(doc.createComment(listMarker), doc.createComment('/e'));
  listWrap.append(doc.createComment(placeholders.length ? `e ${placeholders.map((p) => servedKeyText(p, 0)).join(' ')}` : 'e'));
  for (const p of placeholders) {
    const ph = doc.createElement('span');
    ph.append(doc.createTextNode(`ph-${p}`));
    listWrap.append(ph);
  }
  listWrap.append(doc.createComment('/e'));
  root.append(listWrap, doc.createComment('/a'));
  return { root, header, listWrap };
}

function makeView(flag, items, placeholders, onLead) {
  return (root) => {
    when(
      root,
      () => true,
      (p) => {
        onLead?.();
        h(p, 'div', null, { 'data-testid': 'lead' }, 'lead');
      },
    );
    when(
      root,
      () => true,
      (p) => {
        h(p, 'div', null, { 'data-testid': 'header' }, 'header');
        when(
          p,
          () => flag(),
          (p2) => {
            h(p2, 'div', null, { 'data-testid': 'banner' }, 'banner');
          },
        );
        const listWrap = h(p, 'div', null, { 'data-testid': 'list' });
        each(
          listWrap,
          () => items(),
          (item) => item(),
          (p3, item) => {
            const s = h(p3, 'span');
            effect(() => { s.textContent = item(); });
          },
          true,
        );
        each(
          listWrap,
          () => placeholders(),
          (item) => item(),
          (p3, item) => {
            const s = h(p3, 'span');
            effect(() => { s.textContent = `ph-${item()}`; });
          },
          true,
        );
      },
    );
  };
}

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

test('post-boot commit before slice reconciles nested when and each locally without detaching siblings', async () => {
  const doc = createDocument();
  globalThis.document = doc;
  documents({
    read: () => ({ kept: new Map() }),
    early: () => null,
    hear: () => {},
    keep: () => null,
  });
  const { root, header: servedHeader } = buildServed(doc);
  const flag = sig(false);
  const items = sig([]);
  const placeholders = sig(['0', '1']);
  let now = 100;
  performance.now = () => now;
  journal.length = 0;

  mount(makeView(flag, items, placeholders, () => { now = 125; }));
  expect(inflight.n).toBe(1);

  // Post-boot commit lands before slice() runs: mutates nested when (false -> true) and both nested lists.
  commit(() => {
    W(flag, true);
    W(items, ['x', 'y']);
    W(placeholders, ['1']);
  }, 'reply');

  await waitSlices();

  const liveHeader = root.getElementsByTagName('*').find((e) => e.getAttribute('data-testid') === 'header');
  expect(liveHeader).toBe(servedHeader);
  expect(servedHeader.parentNode).toBe(root);
  expect(journal.filter((line) => line.includes('built afresh'))).toEqual([]);

  const liveBanner = root.getElementsByTagName('*').find((e) => e.getAttribute('data-testid') === 'banner');
  expect(liveBanner?.childNodes[0]?.data).toBe('banner');
  const listWrap = root.getElementsByTagName('*').find((e) => e.getAttribute('data-testid') === 'list');
  expect(listWrap.getElementsByTagName('span').map((s) => s.childNodes[0]?.data)).toEqual(['x', 'y', 'ph-1']);

  // Live reactive updates continue to work on the reconciled nested regions.
  commit(() => {
    W(flag, false);
    W(items, ['z']);
    W(placeholders, []);
  }, 'update');
  expect(root.getElementsByTagName('*').find((e) => e.getAttribute('data-testid') === 'banner')).toBeUndefined();
  expect(listWrap.getElementsByTagName('span').map((s) => s.childNodes[0]?.data)).toEqual(['z']);
});

test('same-epoch mismatch inside a waiting slice recovers the nested list locally without detaching siblings', async () => {
  const doc = createDocument();
  globalThis.document = doc;
  documents({
    read: () => ({ kept: new Map() }),
    early: () => null,
    hear: () => {},
    keep: () => null,
  });
  const { root, header: servedHeader } = buildServed(doc, { listMarker: 'e wrong' });
  const flag = sig(false);
  const items = sig([]);
  const placeholders = sig(['0', '1']);
  let now = 200;
  performance.now = () => now;
  journal.length = 0;

  mount(makeView(flag, items, placeholders, () => { now = 225; }));
  expect(inflight.n).toBe(1);

  // No post-boot commit: mismatched served list recovers locally (#3068) while preserving siblings.
  await waitSlices();

  expect(journal.some((line) => line.includes("each: a list built afresh: adoption: a list's document does not match its items"))).toBe(true);
  const liveHeader = root.getElementsByTagName('*').find((e) => e.getAttribute('data-testid') === 'header');
  expect(liveHeader).toBe(servedHeader);
  expect(servedHeader.parentNode).toBe(root);
});

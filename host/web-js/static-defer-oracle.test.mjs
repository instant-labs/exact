// Real-browser oracle for O(1) static subtree adoption (`st`) and budgeted post-boot `defer="shown"` slicing (`lv` + `sl`),
// with a planted-defect detection self-test modeled on host/android/reference/oracle.mjs.
//
// Runs in real Chromium (`suiteBrowser('chromium')`) with real `MutationObserver`, real DOM node identity (`===`),
// and real `scheduler.postTask` slice scheduling. Every baseline check must pass and every planted defect must be caught.
import { expect, test } from 'bun:test';
import { existsSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';

const root = resolve(import.meta.dir, '../..');
const SLICE_MS = 8;

async function withChromiumFixture(run) {
  let browser;
  let server;
  try {
    server = Bun.serve({
      hostname: '127.0.0.1',
      port: 0,
      fetch(request) {
        const path = new URL(request.url).pathname;
        if (path === '/favicon.ico') return new Response(null, { status: 204 });
        if (path === '/app.css') return new Response('');
        if (path === '/') {
          return new Response(
            '<!doctype html><html><head><title>Static & Defer Oracle</title></head><body><div id="exact-root"></div></body></html>',
            { headers: { 'content-type': 'text/html' } },
          );
        }
        if (path.endsWith('/names.js')) {
          return new Response(
            'export default [[], [], []]; export const types = [[], [], []]; export const sourceTypes = {};',
            { headers: { 'content-type': 'text/javascript' } },
          );
        }
        const local = path.startsWith('/host/') ? resolve(root, '.' + path) : resolve(root, 'host', path.slice(1));
        const file = existsSync(local) ? local : resolve(root, 'host/web-js', path.split('/').pop());
        const actual = existsSync(file) ? file : resolve(root, 'host/web', path.split('/').pop());
        return new Response(hostFixtureFile(actual), {
          headers: { 'content-type': path.endsWith('.css') ? 'text/css' : 'text/javascript' },
        });
      },
    });
    browser = await suiteBrowser('chromium');
    const page = await browser.newPage();
    const errors = [];
    page.on('pageerror', err => errors.push(err.message));
    page.on('console', msg => {
      if (msg.type() === 'error') errors.push(msg.text());
    });
    await page.goto(server.url.href);
    await run(page, server.url.href, errors);
    expect(errors).toEqual([]);
  } finally {
    await browser?.close();
    server?.stop(true);
  }
}

/** Measure `st()` adoption invariants in real Chromium; `plantDefect` injects a known defect for self-testing. */
async function measureStaticOracle(page, url, { plantDefect = null } = {}) {
  await page.goto(url);
  return page.evaluate(async defect => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const rootEl = document.getElementById('exact-root');
    const heroHtml = [
      '<section data-testid="hero">',
      '<h2>Heading</h2>',
      '<p>Static copy</p>',
      '<ul><li>One</li><li>Two</li><li>Three</li></ul>',
      '</section>',
    ].join('');
    rootEl.innerHTML = `<div>${heroHtml}<div data-testid="tail">after</div></div>`;
    const servedHero = rootEl.querySelector('[data-testid="hero"]');
    const servedTail = rootEl.querySelector('[data-testid="tail"]');
    const servedDescendants = [...servedHero.querySelectorAll('*')];
    rt.checkpoint().kept = new Map();

    // Instrument `hero.firstChild` on the real DOM node to verify O(1) adoption never traverses descendants.
    const origFirstChild = Object.getOwnPropertyDescriptor(Node.prototype, 'firstChild').get;
    let walkedFirstChild = 0;
    Object.defineProperty(servedHero, 'firstChild', {
      configurable: true,
      get() {
        walkedFirstChild++;
        return origFirstChild.call(this);
      },
    });

    const descendantMutations = [];
    const mo = new MutationObserver(records => {
      for (const rec of records) {
        if (servedHero.contains(rec.target) && (rec.target !== servedHero || rec.type === 'childList')) {
          descendantMutations.push({ type: rec.type, target: rec.target.nodeName });
        }
      }
    });
    mo.observe(servedHero, { childList: true, attributes: true, characterData: true, subtree: true });

    let adoptedHero = null;
    let adoptedTail = null;
    try {
      rt.mount(r => {
        const wrap = rt.h(r, 'div', 0, 0, 0);
        adoptedHero = rt.st(wrap, 's_oracle_hero', heroHtml, 0);
        if (defect === 'defect-static-child-mutation') {
          const p = adoptedHero.querySelector('p');
          p.textContent = 'Mutated during adoption';
        }
        adoptedTail = rt.h(wrap, 'div', 0, { 'data-testid': 'tail' }, 'after');
      });
      // Drain any queued MutationObserver records synchronously.
      for (const rec of mo.takeRecords()) {
        if (servedHero.contains(rec.target) && (rec.target !== servedHero || rec.type === 'childList')) {
          descendantMutations.push({ type: rec.type, target: rec.target.nodeName });
        }
      }
      const afterDescendants = [...servedHero.querySelectorAll('*')];
      const descendantIdentity =
        afterDescendants.length === servedDescendants.length &&
        servedDescendants.every((node, i) => node === afterDescendants[i] && node.isConnected);
      return {
        rootIdentity: adoptedHero === servedHero,
        siblingIdentity: adoptedTail === servedTail,
        descendantCount: servedDescendants.length,
        descendantIdentity,
        descendantMutations: descendantMutations.length,
        walkedFirstChild,
      };
    } finally {
      mo.disconnect();
      delete servedHero.firstChild;
    }
  }, plantDefect);
}

/** Measure cacheable `st(..., 1)` detach/reattach DOM identity in real Chromium. */
async function measureStaticCacheReuse(page, url) {
  await page.goto(url);
  return page.evaluate(async () => {
    await import('/host/web-js/page-checkpoint.js');
    const rt = await import('/host/web-js/rt.js');
    const rootEl = document.getElementById('exact-root');
    const heroHtml = '<section data-testid="cached-hero"><h2>Cached</h2><p>Body</p><span>Badge</span></section>';
    rootEl.innerHTML = `<div><!--a0-->${heroHtml}<!--/a--></div>`;
    const servedHero = rootEl.querySelector('[data-testid="cached-hero"]');
    const servedDescendants = [...servedHero.querySelectorAll('*')];
    rt.checkpoint().kept = new Map();

    const show = rt.sig(true);
    const mounted = [];
    rt.mount(r => {
      const wrap = rt.h(r, 'div', 0, 0, 0);
      rt.when(
        wrap,
        () => show(),
        p => {
          mounted.push(rt.st(p, 's_oracle_cached', heroHtml, 1));
        },
        p => {
          rt.h(p, 'div', 0, { 'data-testid': 'alt' }, 'Alternate');
        },
      );
    });

    rt.commit(() => rt.W(show, false));
    const detachedWhileHidden = !servedHero.isConnected && !!rootEl.querySelector('[data-testid="alt"]');

    rt.commit(() => rt.W(show, true));
    const remountedDescendants = [...servedHero.querySelectorAll('*')];
    return {
      initialIdentity: mounted[0] === servedHero,
      detachedWhileHidden,
      remountIdentity: mounted[1] === servedHero && servedHero.isConnected,
      descendantsPreserved:
        remountedDescendants.length === servedDescendants.length &&
        servedDescendants.every((node, i) => node === remountedDescendants[i]),
    };
  });
}

/** Measure budgeted post-boot `defer="shown"` slicing in real Chromium; `plantDefect` injects an unsliced overrun. */
async function measureDeferredOracle(page, url, { plantDefect = null } = {}) {
  await page.goto(url);
  return page.evaluate(
    async ({ defect, sliceMs }) => {
      await import('/host/web-js/page-checkpoint.js');
      const rt = await import('/host/web-js/rt.js');
      const rootEl = document.getElementById('exact-root');
      const staticHtml = '<article data-testid="defer-static"><h3>Static</h3><p>One</p><p>Two</p></article>';
      rootEl.innerHTML = [
        '<div>',
        '<section data-testid="defer-host">',
        '<div data-testid="unit-0"><span>u0</span></div>',
        '<div data-testid="unit-1"><span>u1</span></div>',
        '<div data-testid="unit-2"><span>u2</span></div>',
        '<div data-testid="unit-3"><span>u3</span></div>',
        staticHtml,
        '</section>',
        '</div>',
      ].join('');
      const host = rootEl.querySelector('[data-testid="defer-host"]');
      const servedUnits = [0, 1, 2, 3].map(i => host.querySelector(`[data-testid="unit-${i}"]`));
      const servedStatic = host.querySelector('[data-testid="defer-static"]');
      const servedStaticKids = [...servedStatic.querySelectorAll('*')];
      rt.checkpoint().kept = new Map();

      const origFirstChild = Object.getOwnPropertyDescriptor(Node.prototype, 'firstChild').get;
      let walkedStaticFirstChild = 0;
      Object.defineProperty(servedStatic, 'firstChild', {
        configurable: true,
        get() {
          walkedStaticFirstChild++;
          return origFirstChild.call(this);
        },
      });

      const mutations = [];
      const mo = new MutationObserver(recs => mutations.push(...recs));
      mo.observe(host, { childList: true, attributes: true, characterData: true, subtree: true });

      const slices = [];
      const origNow = performance.now.bind(performance);
      const origScheduler = Object.getOwnPropertyDescriptor(globalThis, 'scheduler');
      let nowMs = 1000;
      performance.now = () => nowMs;
      Object.defineProperty(globalThis, 'scheduler', {
        value: {
          postTask(f) {
            return new Promise(ok => slices.push(() => ok(f())));
          },
        },
        configurable: true,
      });

      let resolveMod;
      const modPromise = new Promise(r => {
        resolveMod = r;
      });

      const adoptedOrder = [];
      const adoptedUnitEls = [];
      let adoptedStaticEl = null;

      try {
        rt.mount(r => {
          const wrap = rt.h(r, 'div', 0, 0, 0);
          const sec = rt.h(wrap, 'section', 0, { 'data-testid': 'defer-host' }, 0);
          rt.lv(
            sec,
            'shown',
            mod => mod.mount(sec),
            77,
            () => modPromise,
          );
        });

        const openStartMs = nowMs;
        resolveMod({
          mount(p) {
            const adoptUnit = i => p2 => {
              const el = rt.h(p2, 'div', 0, { 'data-testid': `unit-${i}` }, 0);
              rt.h(el, 'span', 0, 0, `u${i}`);
              adoptedOrder.push(i);
              adoptedUnitEls[i] = el;
              nowMs += sliceMs + 4; // 12ms > 8ms SLICE_MS
            };
            for (let i = 0; i < 4; i++) {
              if (defect === 'defect-unsliced-defer') {
                // Planted defect: adopt every deferred unit eagerly in one task without `sl()` yielding.
                adoptUnit(i)(p);
              } else {
                rt.sl(p, adoptUnit(i));
              }
            }
            adoptedStaticEl = rt.st(p, 's_defer_oracle_static', staticHtml, 0);
          },
        });

        // Drain microtasks so `openViews()` completes before any posted slice task executes.
        for (let i = 0; i < 12; i++) await Promise.resolve();
        const syncUnitsInOpenViews = adoptedOrder.length;
        const syncDurationMs = nowMs - openStartMs;
        const inflightBeforeSlices = rt.inflight.n;
        const queuedAfterOpen = slices.length;

        let sliceCount = 0;
        const unitsPerSlice = [];
        while (slices.length && sliceCount < 32) {
          const before = adoptedOrder.length;
          slices.shift()();
          unitsPerSlice.push(adoptedOrder.length - before);
          sliceCount++;
        }

        const totalMutations = mutations.length + mo.takeRecords().length;
        const afterStaticKids = [...servedStatic.querySelectorAll('*')];
        return {
          totalUnits: 4,
          syncUnitsInOpenViews,
          syncDurationMs,
          inflightBeforeSlices,
          queuedAfterOpen,
          sliceCount,
          maxUnitsPerYieldedSlice: unitsPerSlice.length ? Math.max(...unitsPerSlice) : 0,
          inflightAfterDrain: rt.inflight.n,
          rowsWaitAfterDrain: rt.rowsWait(),
          adoptedOrder,
          unitIdentitiesPreserved: servedUnits.every((u, i) => adoptedUnitEls[i] === u && u.isConnected),
          staticIdentityPreserved:
            adoptedStaticEl === servedStatic &&
            afterStaticKids.length === servedStaticKids.length &&
            servedStaticKids.every((node, i) => node === afterStaticKids[i]),
          walkedStaticFirstChild,
          totalMutations,
        };
      } finally {
        mo.disconnect();
        delete servedStatic.firstChild;
        performance.now = origNow;
        if (origScheduler) Object.defineProperty(globalThis, 'scheduler', origScheduler);
        else delete globalThis.scheduler;
      }
    },
    { defect: plantDefect, sliceMs: SLICE_MS },
  );
}

/** Verdict function for the static-subtree oracle. */
function evaluateStaticVerdict(m) {
  const failures = [];
  if (!m.rootIdentity) failures.push('static root DOM identity (===) lost');
  if (!m.siblingIdentity) failures.push('following sibling DOM identity (===) lost');
  if (!m.descendantIdentity) failures.push('static descendant DOM identity (===) lost');
  if (m.descendantMutations !== 0) {
    failures.push(`expected 0 descendant DOM mutations, observed ${m.descendantMutations}`);
  }
  if (m.walkedFirstChild !== 0) {
    failures.push(`expected O(1) root adoption (0 firstChild walks), observed ${m.walkedFirstChild}`);
  }
  return { ok: failures.length === 0, failures };
}

/** Verdict function for the budgeted `defer="shown"` slicing oracle. */
function evaluateDeferredVerdict(m) {
  const failures = [];
  if (m.syncUnitsInOpenViews >= m.totalUnits) {
    failures.push(
      `unsliced post-boot adoption overrun: ran ${m.syncUnitsInOpenViews}/${m.totalUnits} units synchronously (${m.syncDurationMs}ms > ${SLICE_MS}ms) with ${m.sliceCount} slices`,
    );
  }
  if (m.sliceCount < 2) {
    failures.push(`expected budgeted slicing across >= 2 post-boot tasks, observed ${m.sliceCount}`);
  }
  if (m.inflightBeforeSlices < 1) {
    failures.push(`expected inflight.n >= 1 while deferred slices wait, observed ${m.inflightBeforeSlices}`);
  }
  if (m.inflightAfterDrain !== 0 || m.rowsWaitAfterDrain) {
    failures.push(`deferred slices leaked inflight=${m.inflightAfterDrain} rowsWait=${m.rowsWaitAfterDrain}`);
  }
  if (!m.unitIdentitiesPreserved) failures.push('deferred unit DOM identity (===) lost');
  if (!m.staticIdentityPreserved) failures.push('nested static subtree DOM identity (===) lost');
  if (m.walkedStaticFirstChild !== 0) {
    failures.push(`nested st() walked descendants (${m.walkedStaticFirstChild} reads of firstChild)`);
  }
  if (m.totalMutations !== 0) {
    failures.push(`expected 0 DOM mutations during deferred adoption, observed ${m.totalMutations}`);
  }
  return { ok: failures.length === 0, failures };
}

test('real-browser oracle: static subtree O(1) adoption, defer="shown" slicing, and planted-defect self-test', () =>
  withChromiumFixture(async (page, url) => {
    const baselineStatic = await measureStaticOracle(page, url);
    const baselineStaticVerdict = evaluateStaticVerdict(baselineStatic);

    const cacheReuse = await measureStaticCacheReuse(page, url);
    expect(cacheReuse).toEqual({
      initialIdentity: true,
      detachedWhileHidden: true,
      remountIdentity: true,
      descendantsPreserved: true,
    });

    const baselineDefer = await measureDeferredOracle(page, url);
    const baselineDeferVerdict = evaluateDeferredVerdict(baselineDefer);

    const defectStatic = await measureStaticOracle(page, url, { plantDefect: 'defect-static-child-mutation' });
    const defectStaticVerdict = evaluateStaticVerdict(defectStatic);

    const defectDefer = await measureDeferredOracle(page, url, { plantDefect: 'defect-unsliced-defer' });
    const defectDeferVerdict = evaluateDeferredVerdict(defectDefer);

    // Detection matrix modeled on host/android/reference/oracle.mjs:
    // baselines must pass (`expect: 'pass'`), and every planted defect must be caught (`expect: 'fail'`).
    const detection = [
      {
        kind: 'baseline',
        name: 'static-subtree-o1-adoption',
        expect: 'pass',
        caught: !baselineStaticVerdict.ok,
        ok: baselineStaticVerdict.ok,
        verdict: baselineStaticVerdict,
      },
      {
        kind: 'baseline',
        name: 'defer-shown-budgeted-slicing',
        expect: 'pass',
        caught: !baselineDeferVerdict.ok,
        ok: baselineDeferVerdict.ok,
        verdict: baselineDeferVerdict,
      },
      {
        kind: 'defect',
        name: 'defect-static-child-mutation',
        expect: 'fail',
        caught: !defectStaticVerdict.ok,
        ok: !defectStaticVerdict.ok,
        verdict: defectStaticVerdict,
      },
      {
        kind: 'defect',
        name: 'defect-unsliced-defer',
        expect: 'fail',
        caught: !defectDeferVerdict.ok,
        ok: !defectDeferVerdict.ok,
        verdict: defectDeferVerdict,
      },
    ];

    const missed = detection.filter(d => !d.ok);
    expect(missed).toEqual([]);

    // Explicit sanity checks on key measurements.
    expect(baselineStatic.descendantMutations).toBe(0);
    expect(baselineStatic.walkedFirstChild).toBe(0);
    expect(baselineStatic.rootIdentity).toBe(true);
    expect(baselineStatic.descendantIdentity).toBe(true);

    expect(baselineDefer.syncUnitsInOpenViews).toBe(1);
    expect(baselineDefer.sliceCount).toBe(3);
    expect(baselineDefer.maxUnitsPerYieldedSlice).toBe(1);
    expect(baselineDefer.totalMutations).toBe(0);
    expect(baselineDefer.walkedStaticFirstChild).toBe(0);
    expect(baselineDefer.adoptedOrder).toEqual([0, 1, 2, 3]);

    expect(defectStatic.descendantMutations).toBeGreaterThan(0);
    expect(defectDefer.sliceCount).toBe(0);
    expect(defectDefer.syncUnitsInOpenViews).toBe(4);
  }),
  60_000,
);

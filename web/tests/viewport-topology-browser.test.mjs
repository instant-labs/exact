import {afterAll, beforeAll, expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';

const fields = ['devicePosture', 'horizontalViewportSegments', 'verticalViewportSegments'];
const flat = ['continuous', '1', '1'];
let out, browser, server, publication, release;
beforeAll(async () => {
  out = mkdtempSync(join(tmpdir(), 'exact-topology-'));
  const child = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test', 'viewport',
    'viewport_topology'], {
    env: {...process.env, EXACT_VIEWPORT_TOPOLOGY_OUTPUT: out}, stdout: 'inherit', stderr: 'inherit',
  });
  expect(await child.exited).toBe(0);
  browser = await cdpBrowser({args: ['--disable-features=BackForwardCache', '--host-resolver-rules=MAP localhost 127.0.0.1']});
  server = Bun.serve({hostname: '127.0.0.1', port: 0, async fetch(req) {
    const path = new URL(req.url).pathname;
    if (path === '/retired') {
      publication.recordRetirement?.(await req.json());
      return new Response();
    }
    if (path === '/park') return new Response('Parked', {headers: {'content-type': 'text/html'}});
    if (path === '/away') await publication.loadingAway?.();
    const html = path === '/away' ? publication.away : publication.html;
    const headers = {'content-type': 'text/html', 'cache-control': publication.cache ? 'max-age=0' : 'no-store'};
    if (!publication.pause) return new Response(html, {headers});
    const at = html.lastIndexOf('<script>');
    if (at < 0) throw Error('activation script is absent');
    return new Response(new ReadableStream({start(controller) {
      const bytes = new TextEncoder();
      controller.enqueue(bytes.encode(html.slice(0, at)));
      release = () => { controller.enqueue(bytes.encode(html.slice(at))); controller.close(); release = undefined; };
    }, cancel() { release = undefined; }}), {headers});
  }});
}, 120_000);
afterAll(async () => {
  server?.stop(true);
  await browser?.close();
  if (out) rmSync(out, {recursive: true, force: true});
});

function once(source, anchor, replacement) {
  if (source.split(anchor).length !== 2) throw Error('seed anchor must match once: ' + anchor);
  return source.replace(anchor, replacement);
}

function activationSeed(html, anchor, replacement) {
  const at = html.lastIndexOf('<script>');
  if (at < 0) throw Error('activation script is absent');
  return html.slice(0, at) + once(html.slice(at), anchor, replacement);
}

// Chrome 156 applies the documented displayFeature parameter on device metrics.
// Its standalone display-feature override leaves the media queries at 1 × 1.
function metrics(send, axis, width = 390) {
  return send('Emulation.setDeviceMetricsOverride', {
    width, height: 844, deviceScaleFactor: 1, mobile: true,
    ...(axis && {displayFeature: {orientation: axis, offset: 180, maskLength: 10}}),
  });
}
const posture = (send, type) => send('Emulation.setDevicePostureOverride', {posture: {type}});
async function setFacts(send, [type, columns, rows]) {
  await posture(send, type);
  await metrics(send, columns === '2' ? 'vertical' : rows === '2' ? 'horizontal' : undefined);
}
const frames = e => e('new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))');
const marks = (e, names = fields) => e(`${JSON.stringify(names)}.map(id => document.querySelector('[data-testid="'+id+'"]')?.textContent)`);
const rowMarks = (e, names, retained) => retained ? e(`Array.from(document.querySelectorAll('[data-testid="row"]'),
  row => ${JSON.stringify(names)}.map(id => row.querySelector('[data-testid="'+id+'"]')?.textContent ?? null))`) : marks(e, names);
const oracle = e => e(`[readNativePosture(), ...['horizontal','vertical'].map(axis =>
  String([1,2,3].find(n => nativeMedia('('+axis+'-viewport-segments: '+n+')').matches)))]`);
const visibility = e => e('getComputedStyle(document.querySelector(\'[data-testid="marker"]\')).visibility');

const probe = `
globalThis.readings = {turns:0, deliveries:0, frames:0, samples:0, rowVisits:0, bindings:0, writes:[], errors:[], listeners:[], pageShows:new Set(), postureReads:0, segmentReads:0, marks:0};
const posture = navigator.devicePosture, postureProto = Object.getPrototypeOf(posture);
const postureType = Object.getOwnPropertyDescriptor(postureProto, 'type');
globalThis.readNativePosture = () => nativeMedia('(device-posture: folded)').matches ? 'folded' : 'continuous';
Object.defineProperty(postureProto, 'type', {...postureType, get() {
  readings.postureReads++; return postureType.get.call(this);
}});
const viewportProto = Object.getPrototypeOf(window.viewport);
const segments = Object.getOwnPropertyDescriptor(viewportProto, 'segments');
Object.defineProperty(viewportProto, 'segments', {...segments, get() {
  readings.segmentReads++; return segments.get.call(this);
}});
globalThis.nativeMedia = matchMedia.bind(window);
addEventListener('error', e => readings.errors.push(e.message));
const add = EventTarget.prototype.addEventListener, remove = EventTarget.prototype.removeEventListener;
const watched = (target, type) => type === 'change' && (
  target === posture ? 'posture' :
  target.media?.includes('device-posture') ? 'posture' :
  target.media?.includes('horizontal-viewport-segments') ? 'horizontal' :
  target.media?.includes('vertical-viewport-segments') ? 'vertical' : null);
EventTarget.prototype.addEventListener = function(type, callback, ...rest) {
  if (this === window && type === 'pageshow' && callback.name === 'platformPageShow') readings.pageShows.add(callback);
  const kind = watched(this, type);
  if (kind) readings.listeners.push({target:this, callback, kind, live:true});
  return add.call(this, type, callback, ...rest);
};
EventTarget.prototype.removeEventListener = function(type, callback, ...rest) {
  if (this === window && type === 'pageshow') readings.pageShows.delete(callback);
  for (const row of readings.listeners) if (type === 'change' && row.target === this && row.callback === callback) row.live = false;
  return remove.call(this, type, callback, ...rest);
};
const record = node => {
  if (node.isConnected && document.body?.contains(node)) {
    readings.writes.push((node.nodeType === 1 ? node : node.parentElement)?.closest('[data-testid]')?.dataset.testid ?? 'other');
  }
};
for (const [proto, key] of [[CharacterData.prototype,'data'], [Node.prototype,'textContent']]) {
  const d = Object.getOwnPropertyDescriptor(proto, key);
  Object.defineProperty(proto, key, {...d, set(value) {record(this);return d.set.call(this,value);}});
}
for (const [proto, key] of [[Node.prototype,'insertBefore'], [Element.prototype,'remove']]) {
  const call = proto[key];
  // The first change around a list marks where its range begins and ends.
  proto[key] = function(...args) {if (args[0]?.nodeType === 8) readings.marks++; else record(this);return call.apply(this,args);};
}
globalThis.raf = requestAnimationFrame;
globalThis.held = null;
let frameId = 0;
globalThis.requestAnimationFrame = callback => {
  if (!held) return raf(callback);
  held.set(--frameId, callback);
  return frameId;
};
const cancel = cancelAnimationFrame;
globalThis.cancelAnimationFrame = id => id < 0 ? held?.delete(id) : cancel(id);
`;

function count(html, caseName) {
  if (caseName.startsWith('comparison-')) {
    html = activationSeed(html, 'function platformDeliver(entry,reply){',
      'function platformDeliver(entry,reply){readings.deliveredRows+=reply.values.length;readings.recipients.push(...reply.values.map(([row])=>platformRows.indexOf(row)));');
    if (caseName.includes('-mixed-')) {
      html = once(html, 'function kept(id,key,inputs,compute,site){',
        "function kept(id,key,inputs,compute,site){const evaluate=compute;compute=(...args)=>{if(String(id).startsWith('binding:'))readings.bindings++;return evaluate(...args);};");
      html = once(html, 'rows.flatMap(v=>{', 'rows.flatMap(v=>{readings.rowVisits++;');
    } else {
      html = once(html, 'const value=compute();bindingCache.set(identity,{inputs,value});',
        "if(String(id).startsWith('binding:'))readings.bindings++;const value=compute();bindingCache.set(identity,{inputs,value});");
    }
  }
  html = once(html, 'function turn(body){', 'function turn(body){readings.turns++;');
  html = once(html, 'function platformSample(first=false){', 'function platformSample(first=false){readings.frames++;');
  html = once(html, 'function platformDeliver(entry,reply){', 'function platformDeliver(entry,reply){readings.deliveries++;');
  html = once(html, 'function platformRead(row){', 'function platformRead(row){readings.samples++;');
  if (caseName.startsWith('fold-')) {
    html = once(html, 'rows.flatMap(v=>{', 'rows.flatMap(v=>{readings.rowVisits++;');
    html = once(html, 'function kept(id,key,inputs,compute,site){',
      "function kept(id,key,inputs,compute,site){const evaluate=compute;compute=(...args)=>{if(id.startsWith('binding:'))readings.bindings++;return evaluate(...args);};");
  }
  return html;
}

async function page(caseName, check, options = {}) {
  const {seed = html => html, two = false, modes = ['release', 'dev'], beforeActivate, inject = '',
    host = browser, cold, cache = false, paint} = options;
  for (const mode of modes) {
    const name = `${caseName}-${mode}-${two ? 2 : 1}`;
    publication = {pause: true, cache, html: count(seed(readFileSync(join(out, name + '.html'), 'utf8')), caseName)};
    if (two) publication.away = count(readFileSync(join(out, name + '-away.html'), 'utf8'), caseName);
    const {targetId, sessionId} = await host.page();
    const send = (method, params = {}) => host.cdp.send(method, params, sessionId);
    const evaluate = async expression => {
      const response = await send('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true});
      if (response.exceptionDetails) throw Error(JSON.stringify(response.exceptionDetails));
      return response.result.value;
    };
    try {
      await send('Page.enable');
      const comparisonProbe = caseName.startsWith('comparison-')
        ? 'Object.assign(readings,{deliveredRows:0,recipients:[]});' : '';
      await send('Page.addScriptToEvaluateOnNewDocument', {source: probe + comparisonProbe + inject});
      await metrics(send);
      if (cold) await setFacts(send, cold);
      await send('Page.navigate', {url: server.url.href});
      await fixtureReady({evaluate}, name, '!!document.querySelector(\'[data-testid="marker"]\')');
      expect(await evaluate('document.readyState')).toBe('loading');
      const selection = await marks(evaluate);
      if (!caseName.startsWith('comparison-')) {
        expect(await marks(evaluate, ['width', 'marker'])).toEqual([
          caseName === 'posture-only' ? null : '390', 'function platformTopologyChanged(){platformChanged();}',
        ]);
      }
      expect(selection).toEqual(fields.map((_, i) => {
        const selected = {'posture': [0], 'posture-only': [0], 'horizontal': [1], 'vertical': [2],
          'width': [], 'compare': [], 'gated-topology': [], 'gated-topology-derived': []}[caseName] ??
          (caseName.startsWith('comparison-') ? [] : undefined);
        return !selected || selected.includes(i) ? flat[i] : null;
      }));
      if (paint !== false) {
        expect(await visibility(evaluate)).toBe(paint ?? (cold?.some((fact, i) => fact !== flat[i]) ? 'hidden' : 'visible'));
      }
      const activated = beforeActivate ? await beforeActivate(evaluate, send, selection) : cold ?? selection;
      publication.pause = false;
      release();
      await fixtureReady({evaluate}, name, 'document.readyState === "complete"');
      await frames(evaluate);
      expect(await marks(evaluate)).toEqual(activated);
      await check({evaluate, send, name, mode});
      expect(await evaluate('readings.errors')).toEqual([]);
    } finally {
      release?.();
      await host.cdp.send('Target.closeTarget', {targetId});
    }
  }
}

const listeners = e => e('Array.from(new Set(readings.listeners.filter(r=>r.live).map(r=>r.kind))).sort()');
async function selected(caseName, options) {
  await page(caseName, async ({evaluate: e, send}) => {
    const expected = caseName === 'width' ? [] : [caseName === 'posture-only' ? 'posture' : caseName];
    const selected = await listeners(e);
    await posture(send, 'folded');
    await metrics(send, caseName === 'vertical' ? 'horizontal' : 'vertical');
    await frames(e);
    const changed = await oracle(e);
    const i = {posture: 0, 'posture-only': 0, horizontal: 1, vertical: 2}[caseName];
    if (i !== undefined) {
      expect(changed[i]).toBe(i === 0 ? 'folded' : '2');
      if ((await marks(e))[i] !== changed[i]) throw Error(caseName + ' did not deliver the browser value');
    }
    if (selected.join() !== expected.join()) throw Error('listener selection: ' + selected.join());
    if (caseName === 'width') expect(await e('readings.turns')).toBe(1);
    if (caseName === 'posture-only') {
      const before = await getWork(e);
      await e("dispatchEvent(new Event('resize'))");
      await frames(e);
      expect(await getWork(e)).toEqual(before);
    }
  }, options);
}

const getWork = e => e('({...readings,writes:readings.writes.length,listeners:undefined,pageShows:undefined,errors:undefined,recipients:undefined})');
const delta = (before, after) => Object.fromEntries(Object.keys(after).map(key => [key, after[key] - before[key]]));
async function cost(options) {
  for (const [caseName, rows] of [['fold-eight', 8], ['fold-sixty-four', 64]]) {
    for (const two of [false, true]) await page(caseName, async ({evaluate: e, send, name}) => {
      expect(await e('document.querySelectorAll(\'[data-testid="row"]\').length')).toBe(rows);
      const change = async (act, axes, value, label) => {
        const before = await getWork(e), at = performance.now();
        await act();
        await frames(e);
        expect(await oracle(e)).toEqual(value);
        expect(await marks(e)).toEqual(value);
        const after = await getWork(e);
        const work = delta(before, after);
        const writes = await e(`readings.writes.slice(${before.writes})`);
        if (work.turns !== Number(axes.length > 0)) throw Error(label + ': unexpected turn count ' + work.turns);
        expect(work.deliveries).toBe(Number(axes.length > 0));
        const maxSamples = label === 'scroll' || label === 'idle' ? 0 : 1;
        if (work.frames > maxSamples) throw Error(label + ': unexpected platform frame count ' + work.frames);
        if (work.samples > maxSamples) throw Error(label + ': unexpected platform sample count ' + work.samples);
        expect(work.rowVisits).toBe(0);
        expect(work.bindings).toBe(axes.length);
        if (!axes.length) {
          expect(work.postureReads).toBe(0);
          expect(work.segmentReads).toBe(0);
        } else {
          if (work.postureReads !== Number(axes.includes(0))) {
            throw Error(label + ': expected one posture read per dirty frame or none, got ' + work.postureReads);
          }
          expect(work.segmentReads).toBeLessThanOrEqual(axes.filter(i => i !== 0).length);
        }
        expect(writes.sort()).toEqual(axes.map(i => fields[i]).sort());
        console.info('TOPOLOGY_WORK=' + JSON.stringify({name, label, rows, ...work, writes, ms:performance.now()-at}));
      };
      await change(() => posture(send, 'folded'), [0], ['folded', '1', '1'], 'posture');
      await change(() => metrics(send, 'vertical'), [1], ['folded', '2', '1'], 'columns');
      await change(() => metrics(send, 'horizontal'), [1, 2], ['folded', '1', '2'], 'rows');
      await change(() => e("dispatchEvent(new Event('resize'))"), [], ['folded', '1', '2'], 'unchanged resize');
      await change(() => e("dispatchEvent(new Event('scroll'))"), [], ['folded', '1', '2'], 'scroll');
      await change(() => frames(e), [], ['folded', '1', '2'], 'idle');
      await change(async () => {
        await e('held=new Map()');
        await posture(send, 'continuous');
        await framesThroughNative(e);
        await posture(send, 'folded');
        await posture(send, 'continuous');
        await metrics(send);
        await framesThroughNative(e);
        await e('const pending=held;held=null;for(const run of pending.values())raf(run)');
      }, [0, 2], flat, 'coalesced');
      expect(await e('readings.marks')).toBe(2);
    }, {...options, two});
  }
}
const framesThroughNative = e => e('new Promise(resolve => raf(() => raf(resolve)))');

test('observes the browser separately for each used fact', async () => {
  for (const item of ['posture', 'posture-only', 'horizontal', 'vertical', 'width']) await selected(item);
}, 45_000);

test('topology turns touch only changed texts at 8 and 64 rows', () => cost(), 60_000);

test('posture sampling refuses a native read on every notification', async () => {
  const changed = 'const update = () => { dirty = true; changed(); };';
  const seed = html => activationSeed(html, changed, 'const update = () => { refresh(); changed(); };');
  for (const mode of ['release', 'dev']) {
    await expect(cost({seed, modes: [mode]})).rejects.toThrow(/coalesced: expected one posture read per dirty frame or none, got [2-9]/);
  }
}, 20_000);

test('scroll sampling is refused by the zero-work assertion', async () => {
  const seed = html => once(html, "addEventListener('resize',platformChanged);",
    "addEventListener('resize',platformChanged);addEventListener('scroll',platformChanged);");
  const reason = 'scroll: unexpected platform frame count 1';
  for (const mode of ['release', 'dev']) {
    await expect(cost({seed, modes: [mode]})).rejects.toThrow(reason);
    console.info('TOPOLOGY_SEED_REFUSED=' + JSON.stringify({mode, reason}));
  }
}, 25_000);

test('missing posture delivery, wrong axis, unselected listener and redundant resize are refused', async () => {
  for (const mode of ['release', 'dev']) {
    const modes = [mode];
    const seeds = [
      ['posture', html => once(html, ';function platformTopologyChanged(){', ';function platformTopologyChanged(){return;'),
        'posture did not deliver the browser value'],
      ['horizontal', html => once(html, "watchViewportSegments('horizontal',platformTopologyChanged)", "watchViewportSegments('vertical',platformTopologyChanged)"),
        'horizontal did not deliver the browser value'],
      ['width', html => once(html, "addEventListener('resize',platformChanged);",
        "addEventListener('resize',platformChanged);matchMedia('(device-posture: folded)').addEventListener('change',platformChanged);"),
        'listener selection: posture'],
    ];
    for (const [item, seed, reason] of seeds) {
      await expect(selected(item, {seed, modes})).rejects.toThrow(reason);
      console.info('TOPOLOGY_SEED_REFUSED=' + JSON.stringify({mode, reason}));
    }
    const seed = html => {
      html = once(html, 'if(!first&&equal(facts,platformFacts))return;', '');
      html = once(html, 'if(first||values.length)complete(', 'if(true)complete(');
      return once(html, 'if(!reply.values.length&&!reply.first)return', 'if(false)return');
    };
    const reason = 'unchanged resize: unexpected turn count';
    await expect(cost({seed, modes})).rejects.toThrow(reason);
    console.info('TOPOLOGY_SEED_REFUSED=' + JSON.stringify({mode, reason}));
  }
}, 45_000);

test('media-only and undivided browsers settle through the same carrier', async () => {
  const hideApis = `
    Object.defineProperty(navigator,'devicePosture',{value:undefined});
    Object.defineProperty(window,'viewport',{value:undefined});
  `;
  for (const hasMedia of [true, false]) {
    const hideMedia = hasMedia ? '' : `
      globalThis.matchMedia = query => nativeMedia(/device-posture|viewport-segments/.test(query) ? '(unknown-exact-viewport)' : query);
    `;
    await page('fold-eight', async ({evaluate: e, send}) => {
      const before = await getWork(e);
      await posture(send, 'folded');
      await frames(e);
      expect(await oracle(e)).toEqual(['folded', '1', '1']);
      expect(await marks(e)).toEqual(hasMedia ? ['folded', '1', '1'] : flat);
      await metrics(send, 'vertical');
      await frames(e);
      expect(await oracle(e)).toEqual(['folded', '2', '1']);
      expect(await marks(e)).toEqual(hasMedia ? ['folded', '2', '1'] : flat);
      await metrics(send, 'horizontal');
      await frames(e);
      expect(await oracle(e)).toEqual(['folded', '1', '2']);
      expect(await marks(e)).toEqual(hasMedia ? ['folded', '1', '2'] : flat);
      await metrics(send);
      await frames(e);
      expect(await oracle(e)).toEqual(['folded', '1', '1']);
      expect(await marks(e)).toEqual(hasMedia ? ['folded', '1', '1'] : flat);
      expect((await getWork(e)).turns - before.turns).toBe(hasMedia ? 4 : 0);
    }, {inject: hideApis + hideMedia});
  }
}, 30_000);

const noSegmentMedia = `
  globalThis.matchMedia = query => nativeMedia(query.includes('viewport-segments') ? '(unknown-exact-viewport)' : query);
`;
async function rectangleAcceptance(options = {}) {
  const inject = noSegmentMedia + `
    globalThis.rectangles = null;
    Object.defineProperty(window,'viewport',{value:{get segments(){return rectangles;}}});
  `;
  await page('horizontal', async ({evaluate: e}) => {
    for (const [rectangles, expected] of [[[ {x:0,y:0}, {x:190,y:0} ], '2'], [null, '1']]) {
      await e(`rectangles=${JSON.stringify(rectangles)};dispatchEvent(new Event('resize'))`);
      await frames(e);
      const [actual] = await marks(e, [fields[1]]);
      if (actual !== expected) throw Error('rectangle-only resize left the count at ' + actual + ', expected ' + expected);
    }
  }, {...options, inject});
}
test('a rectangle-only browser observes the first fold and return from null', () => rectangleAcceptance(), 25_000);

// Chromium's emulation accepts one hinge. Exercise larger counts through
// the same MediaQueryList interface as the real one- and two-segment cases.
const threeSegmentMedia = `
  Object.defineProperty(window,'viewport',{value:undefined});
  const counts = {horizontal:1, vertical:1};
  const queries = [];
  globalThis.matchMedia = query => {
    const match = /^\\((horizontal|vertical)-viewport-segments\\s*(:|>=)\\s*(\\d+)\\)$/.exec(query);
    if (!match) return nativeMedia(query);
    const [, axis, op, value] = match;
    const list = Object.assign(new EventTarget(), {media:query});
    Object.defineProperty(list, 'matches', {get: () => op === ':' ? counts[axis] === Number(value) : counts[axis] >= Number(value)});
    queries.push(list);
    return list;
  };
  globalThis.setSegments = (horizontal, vertical) => {
    const before = queries.map(list => list.matches);
    Object.assign(counts, {horizontal, vertical});
    queries.slice().forEach((list, i) => {
      if (list.matches !== before[i]) list.dispatchEvent(new Event('change'));
    });
  };
`;
async function mediaCountAcceptance(options = {}) {
  await page('fold-eight', async ({evaluate: e}) => {
    for (const axes of [[2,1], [3,1], [1,2], [1,3], [1,1]]) {
      await e(`setSegments(${axes})`);
      await frames(e);
      const actual = (await marks(e)).slice(1);
      if (actual.join() !== axes.join()) throw Error('media-only counts ' + actual.join() + ', expected ' + axes.join());
    }
  }, {...options, inject: threeSegmentMedia});
}
test('media-only delivery distinguishes two and three on both axes and returns to one', () => mediaCountAcceptance(), 25_000);

const settled = e => e(`(() => {
  const style = document.querySelector('[data-testid=topology-style]');
  const panes = Array.from(document.querySelectorAll('[data-testid=pane]'), pane => [pane.textContent, getComputedStyle(pane).display]);
  return [panes, style.textContent, getComputedStyle(style).color];
})()`);
const expectedPaint = facts => [[[facts[0] === 'folded' ? 'Folded pane' : 'Flat pane', 'block']],
  'Topology style', facts[1] === '2' ? 'rgb(255, 0, 0)' : 'rgb(0, 0, 255)'];
async function presentationAcceptance(options = {}) {
  await page('presentation', async ({evaluate: live, send, mode}) => {
    for (const facts of [['folded', '2', '1'], ['folded', '1', '2'], flat]) {
      await setFacts(send, facts);
      await frames(live);
      expect(await oracle(live)).toEqual(facts);
      expect(await marks(live)).toEqual(facts);
      const observed = await settled(live);
      await page('presentation', async ({evaluate: cold}) => {
        const rebuilt = await settled(cold);
        if (JSON.stringify(observed) !== JSON.stringify(rebuilt)) {
          throw Error('live pane or style differs from cold publication: ' + JSON.stringify({facts, observed, rebuilt}));
        }
        expect(rebuilt).toEqual(expectedPaint(facts));
      }, {cold: facts, modes: [mode]});
    }
  }, {
    ...options,
    beforeActivate: async (e, _send, baked) => {
      expect(await settled(e)).toEqual(expectedPaint(flat));
      return baked;
    },
  });
}
test('a live topology pane and style match fresh publications including the return to flat', () => presentationAcceptance(), 30_000);

async function unchangedComparison(options = {}) {
  const {paint = true, delivery = true, ...pageOptions} = options;
  const twoColumns = async (e, send) => {
    await metrics(send, 'vertical');
    await frames(e);
    expect(await oracle(e)).toEqual(['continuous', '2', '1']);
    expect(await marks(e, ['comparison'])).toEqual(['Below three']);
  };
  await page('compare', async ({evaluate: e, send}) => {
    if (!delivery) return;
    const before = await getWork(e);
    await twoColumns(e, send);
    const work = delta(before, await getWork(e));
    if (work.turns || work.deliveries || work.bindings || work.writes) {
      throw Error('one to two columns delivered an unchanged comparison: ' + JSON.stringify(work));
    }
  }, {...pageOptions, beforeActivate: paint ? async (e, send, baked) => {
    await twoColumns(e, send);
    if (await visibility(e) !== 'visible') throw Error('one and two columns paint the same comparison but the guard hid it');
    return baked;
  } : undefined});
}

test('one and two columns show the same comparison before activation', () => unchangedComparison({delivery: false}));
test('one and two columns deliver no unchanged comparison', () => unchangedComparison({paint: false}));

const comparisonCases = () => JSON.parse(readFileSync(join(out, 'comparisons.json'), 'utf8'));
async function compareTopology(entry, options = {}) {
  const {name, axis, before, after, whole, retained} = entry;
  const changed = [...flat];
  changed[axis] = axis === 0 ? 'folded' : '2';
  const ids = whole.flatMap((raw, i) => raw ? [`answer${i}`, `whole${i}`] : [`answer${i}`]);
  const values = (answer, fact) => whole.flatMap(raw => [
    answer ? 'yes' : 'no', ...(raw ? [fact] : []),
  ]);
  const baked = values(before, flat[axis]), next = values(after, changed[axis]);
  const changedRows = whole.filter(raw => raw || before !== after).length;
  const recipients = whole.flatMap((raw, index) => raw || before !== after ? [index] : []);
  const copies = retained || 1;
  const rowsOf = values => retained ? Array.from({length: retained}, () => values) : values;
  const renders = copies * whole.reduce((sum, raw) => sum + (raw ? 2 : Number(before !== after)), 0);
  const writes = copies * ids.filter((_, i) => baked[i] !== next[i]).length;
  const drive = async (e, send, facts) => {
    await setFacts(send, facts);
    await frames(e);
    expect(await oracle(e)).toEqual(facts);
  };
  await page(name, async ({evaluate: e, send, mode}) => {
    expect(await rowMarks(e, ids, retained), `${name} each retained component must bind its viewport answers`).toEqual(rowsOf(baked));
    expect(await e('document.querySelectorAll(\'[data-testid="row"]\').length')).toBe(retained);
    const sweep = async (facts, expected) => {
      const start = await getWork(e), at = performance.now();
      await e('readings.recipients.length=0');
      await drive(e, send, facts);
      const work = delta(start, await getWork(e));
      if (work.turns !== Number(changedRows > 0) || work.deliveries !== Number(changedRows > 0) ||
          work.deliveredRows !== changedRows) {
        throw Error(`${name} delivered ${work.deliveredRows} rows in ${work.turns} turns, expected ${changedRows} rows`);
      }
      expect(await e('readings.recipients'), `${name} declaration recipients`).toEqual(recipients);
      expect(work.frames).toBe(1);
      expect(work.samples).toBe(whole.length);
      expect(work.rowVisits).toBe(changedRows ? retained : 0);
      expect(work.postureReads).toBe(Number(axis === 0));
      expect(work.segmentReads).toBe(Number(axis !== 0));
      if (work.bindings !== renders) {
        throw Error(`${name} evaluated ${work.bindings} bindings, expected ${renders}`);
      }
      expect(work.writes).toBe(writes);
      expect(await rowMarks(e, ids, retained)).toEqual(rowsOf(expected));
      if (retained) console.info('TOPOLOGY_COMPARISON_WORK=' + JSON.stringify({name, mode, retained, recipients, ...work, ms:performance.now()-at}));
    };
    await sweep(changed, next);
    if (retained) await sweep(flat, baked);
  }, {...options, beforeActivate: async (e, send, initial) => {
    const answers = await rowMarks(e, ids, retained);
    if (JSON.stringify(answers) !== JSON.stringify(rowsOf(baked))) {
      throw Error(`${name} each retained component must bind its viewport answers`);
    }
    await drive(e, send, changed);
    const visible = await visibility(e) === 'visible';
    if (visible !== (changedRows === 0)) throw Error(`${name} guard disagrees with the comparison answers`);
    if (visible) expect(await rowMarks(e, ids, retained)).toEqual(rowsOf(next));
    await drive(e, send, flat);
    expect(await visibility(e)).toBe('visible');
    return initial;
  }});
  if (!options.seed && (retained || name === 'comparison-1-Lt-3-one')) {
    await page(name, async ({evaluate: e}) => {
      expect(await rowMarks(e, ids, retained)).toEqual(rowsOf(next));
    }, {...options, cold: changed, paint: changedRows ? 'hidden' : 'visible',
      beforeActivate: async (e, _send, initial) => {
        expect(await oracle(e)).toEqual(changed);
        expect(await rowMarks(e, ids, retained)).toEqual(rowsOf(baked));
        return initial;
      },
    });
  }
}

for (const [axis, field] of fields.entries()) {
  test(`constant comparisons of ${field} match the runner's answers`, async () => {
    const cases = comparisonCases().filter(c => c.axis === axis && !c.retained);
    expect(cases.length).toBe(96);
    const failures = [];
    for (const entry of cases) {
      try {
        await compareTopology(entry);
      } catch (error) {
        failures.push(`${entry.name}: ${error.message}`);
      }
    }
    expect(failures).toEqual([]);
  }, 120_000);
}

test('four declarations deliver only changed keys in 8 and 64 retained components', async () => {
  const cases = comparisonCases().filter(c => c.retained);
  expect(cases.length).toBe(4);
  for (const entry of cases) await compareTopology(entry);
}, 30_000);

test('topology comparison checks refuse wrong keys and unrelated binding work in both modes', async () => {
  const cases = comparisonCases();
  const key = (from, to) => html => activationSeed(html, `JSON.stringify([${from}])`, `JSON.stringify([${to}])`);
  for (const mode of ['release', 'dev']) {
    for (const [suffix, seed, reason] of [
      ['3-one', html => once(html, 'if((v[0]<3)!==true)document.head.append(guard)',
        'if(v[0]!==1)document.head.append(guard)'), 'guard disagrees with the comparison answers'],
      ['3-one', key('v[0]<3', 'v[0]'), 'delivered 1 rows in 1 turns, expected 0 rows'],
      ['2-one', key('v[0]<2', ''), 'delivered 0 rows in 0 turns, expected 1 rows'],
      ['3-whole', key('v[0]', 'v[0]<3'), 'delivered 0 rows in 0 turns, expected 1 rows'],
      ['3-mixed-eight', html => activationSeed(html, 'continue;if(first||row.platform.key(value)',
        'continue;platformLatest.set(index,value);if(first||row.platform.key(value)'),
      'evaluated 48 bindings, expected 32'],
    ]) {
      const entry = cases.find(c => c.name === `comparison-1-Lt-${suffix}`);
      await expect(compareTopology(entry, {seed, modes: [mode]})).rejects.toThrow(reason);
      console.info('TOPOLOGY_COMPARISON_SEED_REFUSED=' + JSON.stringify({mode, name: entry.name, reason}));
    }
  }
}, 30_000);

const folded = ['folded', '1', '1'];
async function gatedPaint(name, coldStart, options = {}) {
  await page(name, async ({evaluate: e}) => {
    expect(await marks(e, ['width', 'measured']), name).toEqual(['390', '390']);
    expect(await visibility(e)).toBe('visible');
  }, {...options, cold: coldStart ? folded : undefined, paint: false, beforeActivate: async (e, send, baked) => {
    expect(await marks(e, ['width', 'measured'])).toEqual(['390', '0']);
    if (!coldStart) {
      expect(await visibility(e)).toBe('visible');
      await posture(send, 'folded');
      await frames(e);
    }
    expect(await oracle(e)).toEqual(folded);
    if (await visibility(e) !== 'hidden') throw Error('a folded browser exposed the dormant measured width before activation');
    return baked;
  }});
}

for (const mode of ['release', 'dev']) {
  test(`a viewport resource gate prevents dormant first paint in ${mode}`, async () => {
    for (const name of ['gated-topology', 'gated-topology-derived']) {
      for (const cold of [false, true]) {
        await gatedPaint(name, cold, {modes: [mode]});
      }
    }
  });
}

test('omitting a reachable resource gate fails the paused first-paint check in both modes', async () => {
  const seed = html => once(html, '||(v[1]==="folded")!==false', '');
  const reason = 'a folded browser exposed the dormant measured width before activation';
  for (const mode of ['release', 'dev']) {
    await expect(gatedPaint('gated-topology', true, {seed, modes: [mode]})).rejects.toThrow(reason);
    console.info('TOPOLOGY_GATE_SEED_REFUSED=' + JSON.stringify({mode, reason}));
  }
});

async function restoreAcceptance(options = {}) {
  const host = await cdpBrowser({needs: ['bfcache']});
  const combined = ['folded', '2', '1'];
  const cases = [
    {name: 'fold-eight', facts: combined, reads: [0, 1, 2]},
    {name: 'fold-sixty-four', two: true, facts: combined, reads: [0, 1, 2]},
    {name: 'posture-only', facts: ['folded', '1', '1'], reads: [0]},
    {name: 'horizontal', facts: ['continuous', '2', '1'], reads: [1]},
    {name: 'vertical', facts: ['continuous', '1', '2'], reads: [2]},
  ];
  try {
    for (const {name: caseName, two, facts, reads} of cases) await page(caseName, async ({evaluate: e, send, name}) => {
      const token = await e(`globalThis.cacheDocument=crypto.randomUUID();globalThis.cacheRestored=false;
        addEventListener('pageshow', event => {if(event.persisted)cacheRestored=true;});
        for(const row of readings.listeners.filter(row=>row.live)) remove.call(row.target,'change',row.callback);
        cacheDocument`);
      const history = await send('Page.getNavigationHistory');
      const before = await getWork(e), at = performance.now();
      await send('Page.navigate', {url: new URL('/park', server.url).href});
      await fixtureReady({evaluate: e}, name + ' parked', 'location.pathname === "/park" && document.readyState === "complete"');
      await setFacts(send, facts);
      await send('Page.navigateToHistoryEntry', {entryId: history.entries[history.currentIndex].id});
      await fixtureReady({evaluate: e}, name + ' restored', 'location.pathname === "/" && document.readyState === "complete"');
      await frames(e);
      expect(await e('[cacheDocument,cacheRestored]')).toEqual([token, true]);
      expect(await oracle(e)).toEqual(facts);
      const actual = await marks(e);
      const expected = facts.map((fact, i) => reads.includes(i) ? fact : null);
      if (actual.join() !== expected.join()) {
        const native = await e('postureType.get.call(posture)');
        throw Error('persisted pageshow kept stale viewport facts: ' + actual.join() + ' (native posture ' + native + ')');
      }
      const work = delta(before, await getWork(e));
      const writes = reads.filter(i => facts[i] !== flat[i]).length;
      const postureReads = Number(reads.includes(0));
      expect(work).toEqual({turns:1, deliveries:1, frames:1, samples:1, rowVisits:0,
        bindings: caseName.startsWith('fold-') ? writes : 0, writes, postureReads, segmentReads: reads.length - postureReads});
      console.info('TOPOLOGY_RESTORE_WORK=' + JSON.stringify({name, ...work, ms:performance.now()-at}));
    }, {...options, two, cache: true, host});
  } finally {
    await host.close();
  }
}
test('restoring the same cached document refreshes posture and segments', () => restoreAcceptance(), 30_000);

test('rectangle, restore, exact counts and live paint checks reject their seeded defects', async () => {
  const seeds = [
    [rectangleAcceptance, html => activationSeed(html,
      "window.viewport != null && 'segments' in window.viewport", 'rectangles() != null'),
      'rectangle-only resize left the count at 1, expected 2'],
    [restoreAcceptance, html => activationSeed(html,
      'platformDevicePosture.refresh();', ''),
      'persisted pageshow kept stale viewport facts: continuous,2,1'],
    [mediaCountAcceptance, html => activationSeed(html, 'return low;', 'return Math.min(2, low);'),
      'media-only counts 2,1, expected 3,1'],
    [presentationAcceptance, html => activationSeed(html, 'style:kept("binding:17",k,[resources[0].value?.[2]],j9)',
      'style:kept("binding:17",k,[],j9)'), 'live pane or style differs from cold publication'],
    [presentationAcceptance, html => activationSeed(html,
      '...((resources[0].value[1]==="folded")?j13(k):j14(k))', '...j14(k)'),
      'live pane or style differs from cold publication'],
  ];
  for (const mode of ['release', 'dev']) for (const [check, seed, reason] of seeds) {
    await expect(check({seed, modes: [mode]})).rejects.toThrow(reason);
    console.info('TOPOLOGY_SEED_REFUSED=' + JSON.stringify({mode, reason}));
  }
}, 30_000);

async function guardAcceptance(options) {
  const beforeActivate = async (e, send, baked) => {
    await posture(send, 'folded');
    await metrics(send, 'vertical');
    await frames(e);
    expect(await marks(e)).toEqual(baked);
    if (await e('getComputedStyle(document.querySelector(\'[data-testid="marker"]\')).visibility') !== 'hidden') {
      throw Error('different topology stayed visible before activation');
    }
    return ['folded', '2', '1'];
  };
  const check = async ({evaluate: e}) => {
    expect(await e('getComputedStyle(document.querySelector(\'[data-testid="marker"]\')).visibility')).toBe('visible');
    expect(await e('document.querySelectorAll("style[data-exact-viewport-pending]").length')).toBe(0);
    expect(await e('readings.listeners.filter(r=>r.live).length')).toBe(3);
  };
  await page('fold-eight', check, {...options, beforeActivate});
}
test('the first paint guard compares baked topology until activation', () => guardAcceptance(), 25_000);

async function refusalAcceptance(options = {}) {
  const seed = html => once(options.seed ? options.seed(html) : html, 'platformFirst();', `platformFirst();
    window.acceptedRecord = () => JSON.stringify([snapshot(), platformEntry.sequence]);
    window.platformVerdict = () => verdict;`);
  await page('refused', async ({evaluate: e, send}) => {
    const snapshot = await e('acceptedRecord()');
    const before = await getWork(e);
    await posture(send, 'folded');
    await frames(e);
    expect(await oracle(e)).toEqual(['folded', '1', '1']);
    expect(await e('platformVerdict()')).toBe('CommitRefused');
    if (await e('acceptedRecord()') !== snapshot) throw Error('refused observation changed the accepted record');
    expect(await marks(e)).toEqual(flat);
    expect(await marks(e, ['ratio', 'witness'])).toEqual(['50', 'Kept']);
    expect((await getWork(e)).turns - before.turns).toBe(1);
    expect((await getWork(e)).writes - before.writes).toBe(0);
    await e("document.querySelector('[data-testid=abort]').click()");
    expect(await e('platformVerdict()')).toBe('CommitRefused');
    expect(await e('acceptedRecord()')).toEqual(snapshot);
    expect(await marks(e, ['ratio', 'witness'])).toEqual(['50', 'Kept']);
    await e("document.querySelector('[data-testid=fix]').click()");
    expect(await e('platformVerdict()')).toBe('Accepted');
    expect(await marks(e)).toEqual(['folded', '1', '1']);
  }, {...options, seed});
}
test('a refused browser observation and an aborted action preserve the accepted record', () => refusalAcceptance(), 25_000);

async function navigationAcceptance(options) {
  await page('fold-eight', async ({evaluate: e, send, name}) => {
    const away = new URL('/away', server.url);
    away.hostname = 'localhost';
    const requested = Promise.withResolvers(), respond = Promise.withResolvers(), retired = Promise.withResolvers();
    publication.loadingAway = () => {requested.resolve(); return respond.promise;};
    publication.recordRetirement = retired.resolve;
    await e(`held=new Map();
      addEventListener('pagehide', event => {
        navigator.sendBeacon('/retired', JSON.stringify({
          persisted: event.persisted,
          turns: readings.turns,
          listeners: readings.listeners.filter(row => row.live).length,
          pageShows: readings.pageShows.size,
          frames: held.size
        }));
      });`);
    await metrics(send, 'vertical');
    await framesThroughNative(e);
    expect(await oracle(e)).toEqual(['continuous', '2', '1']);
    expect(await marks(e)).toEqual(flat);
    expect(await e('held.size')).toBe(1);
    await e(`void location.assign(${JSON.stringify(away.href)})`);
    try {
      await requested.promise;
      await posture(send, 'folded');
    } finally {
      respond.resolve();
    }
    await fixtureReady({evaluate: e}, name + ' away',
      'location.pathname === "/away" && document.readyState === "complete"');
    await frames(e);
    expect(await marks(e)).toEqual(['folded', '2', '1']);
    const ended = await retired.promise;
    if (ended.frames) throw Error('a retired document kept its pending frame');
    expect(ended).toEqual({persisted:false, turns:1, listeners:0, pageShows:0, frames:0});
  }, {...options, two: true});
}
test('a change during navigation reaches the destination and the retired document loses its subscription', () => navigationAcceptance(), 30_000);

test('pre-activation, rollback and retirement checks reject seeded defects', async () => {
  const seeds = [
    [guardAcceptance, html => once(html, 'document.head.append(guard);', 'guard.remove();'),
      'different topology stayed visible before activation'],
    [refusalAcceptance, html => once(html, 'putBack(saved);prepared=view();',
      'putBack(saved);resources[platformRows[0]].platform.sequence++;prepared=view();'),
      'refused observation changed the accepted record'],
    [navigationAcceptance, html => once(html, 'if(platformFrame!==null)cancelAnimationFrame(platformFrame);', ''),
      'a retired document kept its pending frame'],
  ];
  for (const mode of ['release', 'dev']) for (const [check, seed, reason] of seeds) {
    await expect(check({seed, modes: [mode]})).rejects.toThrow(reason);
    console.info('TOPOLOGY_SEED_REFUSED=' + JSON.stringify({mode, reason}));
  }
}, 30_000);

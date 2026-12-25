import {afterAll, beforeAll, expect, test} from 'bun:test';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {cdpBrowser} from '../../tools/browser/launch.mjs';
import {fixtureReady} from './support/browser.mjs';
import {inlineDevelopment} from './support/route-scripts.mjs';

const modes = ['release', 'dev'];
const sizes = [1, 8, 64];
const fields = [
  'width', 'height', 'pointer', 'devicePosture', 'horizontalViewportSegments', 'verticalViewportSegments',
];
let out, browser, server;
const documents = new Map();
const sources = new Map();
const pauses = new Map();

function once(source, anchor, replacement) {
  expect(source.split(anchor).length, anchor).toBe(2);
  return source.replace(anchor, replacement);
}

const probe = `
const nativeMedia = matchMedia.bind(window);
const nativeSize = Object.getOwnPropertyDescriptor(window, 'innerWidth');
const width = nativeSize.get.bind(window);
const nativeHeight = Object.getOwnPropertyDescriptor(window, 'innerHeight');
const height = nativeHeight.get.bind(window);
const nativeFrame = requestAnimationFrame.bind(window);
const zero = () => ({samples:0,width:0,delivered:0,recipients:[],bindings:0,writes:0});
let reading = zero(), retired = [], errors = [], listeners = [];
const retiredKeys = new Set(), evaluated = new Map();
let useBaked = false, retireOnTurn = false;
let retained = new Map();
const fold = navigator.devicePosture;
const add = EventTarget.prototype.addEventListener, remove = EventTarget.prototype.removeEventListener;
const kind = (target, type) => {
  if (target === window && type === 'resize') return 'size';
  if (type === 'exact-retire') return 'document';
  if (type !== 'change') return null;
  if (target === fold || target.media?.includes('device-posture')) return 'posture';
  return target.media?.match(/(horizontal|vertical)-viewport-segments/)?.[1] ?? null;
};
EventTarget.prototype.addEventListener = function(type, fn, ...args) {
  const name = kind(this, type);
  if (name) listeners.push({target:this, type, fn, name});
  return add.call(this, type, fn, ...args);
};
EventTarget.prototype.removeEventListener = function(type, fn, ...args) {
  listeners = listeners.filter(row => row.target !== this || row.fn !== fn || row.type !== type);
  return remove.call(this, type, fn, ...args);
};
addEventListener('error', event => errors.push(event.message));
Object.defineProperty(window, 'innerWidth', {...nativeSize,get() {reading.width++;return width();}});
Object.defineProperty(window, 'innerHeight', {...nativeHeight,get() {reading.height=(reading.height??0)+1;return height();}});
const facts = () => [
  width(), height(),
  ['fine','coarse','none'].find(p => nativeMedia('(pointer: '+p+')').matches),
  fold.type,
  ...['horizontal','vertical'].map(axis => [1,2].find(n => nativeMedia('('+axis+'-viewport-segments: '+n+')').matches)),
].map(String);
const values = () => [...document.querySelectorAll('[data-testid^="fact:"]')]
  .map(node => [node.dataset.testid,node.textContent]);
const snap = () => JSON.stringify(values());
const copies = () => [...document.querySelectorAll('[data-testid^="fact:"]')];
const shape = (arrival = false) => {
  const root = document.querySelector('[data-testid="copies"]');
  // Each publication ranks shared classes by the bytes saved in that document.
  const rules = [...document.styleSheets].flatMap(sheet => [...sheet.cssRules]);
  const attribute = a => {
    if (a.name !== 'class') return [a.name,a.value];
    const matches = rules.filter(rule => rule.selectorText === '.' + a.value);
    if (matches.length !== 1) throw Error('Expected one declaration block for ' + a.value);
    return [a.name,matches[0].style.cssText];
  };
  const read = node => node.nodeType === 3 ? node.data : [
    node.localName,
    [...node.attributes].filter(a =>
      !['data-k','data-site'].includes(a.name) &&
      !(arrival && node === root && a.name === 'tabindex' && a.value === '-1')
    ).map(attribute).sort(),
    [...node.childNodes].filter(n=>n.nodeType!==8).map(read),
  ];
  return JSON.stringify(read(root));
};
const isOracle = () => {
  const measured = facts(), fields = ${JSON.stringify(fields)};
  return values().every(([id,value]) => value === measured[fields.indexOf(id.split(':')[2])]);
};
const record = node => {
  const owner = node.nodeType === 1 ? node : node.parentElement;
  if (retired.some(item => owner === item || item.contains(owner))) reading.retired = (reading.retired||0)+1;
  if (owner?.isConnected && owner.dataset.testid?.startsWith('fact:')) reading.writes++;
};
for (const [proto,key] of [[Node.prototype,'textContent'],[CharacterData.prototype,'data']]) {
  const property = Object.getOwnPropertyDescriptor(proto,key);
  Object.defineProperty(proto,key,{...property,set(value) {record(this);return property.set.call(this,value);}});
}
`;

const measures = html => {
  html = once(html, 'function platformSample(first=false){', 'function platformSample(first=false){reading.samples++;');
  const delivery = "if(!reply.values.length&&!reply.first)return 'Accepted';";
  html = once(html, delivery, delivery +
    'reading.delivered++;reading.recipients.push(...reply.values.map(([i])=>platformRows.indexOf(i)));');
  return html;
};
function bindingProbe(html, observe = '') {
  const head = html.match(/function kept\(id,key,inputs,compute(?:,site)?\)\{/g);
  expect(head?.length).toBe(1);
  return once(html, head[0], head[0] +
    `const computeBinding=compute;compute=(...args)=>{const value=computeBinding(...args);if(id.startsWith('binding:')){reading.bindings++;${observe}}return value;};`);
}

const retirementProbe = html => bindingProbe(measures(html), `
  (reading.bindingKeys??=[]).push(key);
  if(!evaluated.has(key))evaluated.set(key,new Map());
  evaluated.get(key).set(id,{value,run:()=>compute(...args)});`);

beforeAll(async () => {
  out = mkdtempSync(join(tmpdir(), 'exact-vp-copies-'));
  const process = Bun.spawn(['cargo', 'test', '-q', '-p', 'exact-static-web', '--test',
    'viewport_copies', '--', '--nocapture'], {
    env: {...Bun.env, EXACT_VIEWPORT_COPIES_OUTPUT: out}, stdout: 'inherit', stderr: 'inherit',
  });
  expect(await process.exited).toBe(0);
  for (const file of new Bun.Glob('*/**/index.html').scanSync({cwd: out})) {
    const [name, ...parts] = file.split('/');
    const route = '/' + parts.slice(0, -1).join('/');
    if (!documents.has(name)) documents.set(name, new Map());
    documents.get(name).set(route, join(out, file));
  }
  browser = await cdpBrowser({needs: ["perf"], args: ['--disable-features=BackForwardCache']});
  server = Bun.serve({hostname: '127.0.0.1', port: 0, fetch(request) {
    const url = new URL(request.url);
    const name = url.searchParams.get('fixture');
    const file = documents.get(name)?.get(url.pathname);
    if (!file) return new Response('Unknown fixture document', {status: 404});
    const html = (url.pathname === '/' ? sources.get(name) : undefined) ?? readFileSync(file, 'utf8');
    const headers = {'content-type': 'text/html', 'cache-control': 'no-store'};
    if (!url.searchParams.has('pause')) return new Response(html, {headers});
    const at = html.lastIndexOf('<script>');
    expect(at).toBeGreaterThan(0);
    return new Response(new ReadableStream({
      start(controller) {
        const encoder = new TextEncoder();
        controller.enqueue(encoder.encode(html.slice(0, at)));
        pauses.set(name, () => { controller.enqueue(encoder.encode(html.slice(at))); controller.close(); });
      },
      cancel() { pauses.delete(name); },
    }), {headers});
  }});
}, 120_000);

afterAll(async () => {
  server?.stop(true);
  await browser?.close();
  if (out) rmSync(out, {recursive: true, force: true});
});

async function facts(send, posture = 'continuous', axis, width = 390, height = 844) {
  await send('Emulation.setDeviceMetricsOverride', {
    width, height, deviceScaleFactor: 1, mobile: true,
    ...(axis && {displayFeature: {orientation: axis, offset: 180, maskLength: 10}}),
  });
  await send('Emulation.setDevicePostureOverride', {posture: {type: posture}});
}
const frames = e => e('new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))');
const click = (e, id) => e(`document.querySelector('[data-testid="'+${JSON.stringify(id)}+'"]').click()`);
const active = (e, kind) => e(`listeners.filter(row=>row.name===${JSON.stringify(kind)}).length`);
const oracle = async (e, count) => {
  expect(await e('errors')).toEqual([]);
  expect(await e('values().length')).toBe(count);
  expect(await e('isOracle()'), JSON.stringify(await e('[values().slice(0,9),facts()]'))).toBe(true);
};

async function page(name, run, options = {}) {
  const key = options.fixture ?? name;
  if (options.transform) {
    const html = readFileSync(documents.get(key).get('/'), 'utf8');
    sources.set(key, options.transform(inlineDevelopment(join(out, key), html)));
  }
  const {targetId, sessionId} = await browser.page();
  const send = (method, params = {}) => browser.cdp.send(method, params, sessionId);
  const e = async expression => {
    const result = await send('Runtime.evaluate', {expression, awaitPromise: true, returnByValue: true});
    if (result.exceptionDetails) throw Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  const url = new URL(options.route ?? '/', server.url);
  url.searchParams.set('fixture', key);
  if (options.pause) url.searchParams.set('pause', '1');
  try {
    await send('Page.enable');
    await send('Page.addScriptToEvaluateOnNewDocument', {source: probe});
    await facts(send, ...options.cold ?? []);
    if (options.touch) await send('Emulation.setTouchEmulationEnabled', {enabled:true});
    await send('Page.navigate', {url: url.href});
    await fixtureReady({evaluate:e}, name, options.pause ?
      '!!document.querySelector(\'[data-testid="ready"]\')' : 'document.readyState==="complete"');
    if (options.pause) {
      expect(await e('document.readyState')).toBe('loading');
      await options.pause(e, send);
      pauses.get(key)();
      pauses.delete(key);
      await fixtureReady({evaluate:e}, name, 'document.readyState==="complete"');
    }
    await frames(e);
    return await run(e, send);
  } finally {
    await browser.cdp.send('Target.closeTarget', {targetId});
    sources.delete(key);
  }
}

test('fixture server accepts generated routes and refuses unlisted documents', async () => {
  expect(server.hostname).toBe('127.0.0.1');
  for (const [fixture, route, status] of [
    ['routed-release', '/detail', 200],
    ['top-0-release', '/unpublished', 404],
    ['unpublished', '/', 404],
  ]) {
    const url = new URL(route, server.url);
    url.searchParams.set('fixture', fixture);
    const response = await fetch(url);
    expect(response.status, `${fixture} ${route} is limited to generated documents`).toBe(status);
    await response.text();
  }
});

for (const mode of modes) {
  for (const [index, field] of fields.entries()) {
    for (const name of [`top-${index}`, `once-${index}`,
      ...sizes.flatMap(n => [`keyed-${index}-${n}`, `both-${index}-${n}`])]) {
      const size = Number(name.split('-')[2] ?? 1);
      const count = name.startsWith('both') ? 2 * size + 1 : size;
      test(`${name} ${field} renders current browser facts in ${mode}`, () => page(`${name}-${mode}`, async (e, send) => {
        await oracle(e, count);
        const pointer = field === 'pointer' && await e('facts()[2]');
        if (pointer) await send('Emulation.setTouchEmulationEnabled', {enabled:true});
        await facts(send, 'folded', 'vertical', 480, 880);
        await frames(e);
        await oracle(e, count);
        if (pointer) expect(await e('facts()[2]')).not.toBe(pointer);
        if (pointer) await send('Emulation.setTouchEmulationEnabled', {enabled:false});
        expect(await e(`values().some(([id])=>id.includes(${JSON.stringify(':' + field + ':')}))`)).toBe(true);
        await facts(send, 'continuous', 'horizontal', 520, 910);
        await frames(e);
        await oracle(e, count);
      }));
    }
  }
}

async function widthWork(e, send, copies) {
  const started = performance.now();
  await e('reading=zero();null');
  await facts(send, 'continuous', undefined, 470);
  await frames(e);
  const recorded = await e('reading');
  console.log('VIEWPORT COPY WIDTH', copies, JSON.stringify(recorded), Math.round(performance.now()-started), 'ms');
  expect(recorded.width, 'one width read per frame').toBe(1);
  expect(recorded.samples, 'one sample per frame').toBe(1);
  expect(recorded.delivered, 'one delivery per frame').toBe(1);
  expect(recorded.recipients, 'width must deliver only to the width row').toEqual([0]);
  expect(recorded.bindings, 'width must not evaluate posture bindings').toBeLessThanOrEqual(copies);
  expect(recorded.writes).toBe(copies);
  await oracle(e, 2 * copies);
  expect(await active(e, 'posture')).toBe(1);
}

test('coalesced width changes work only on the copies that read width', async () => {
  for (const mode of modes) for (const size of [8,64]) {
    await page(`disjoint-${size}-${mode}`, async (e, send) => {
      await widthWork(e, send, size);
      await e("reading=zero();dispatchEvent(new Event('scroll'));null");
      await frames(e);
      expect(await e('reading')).toEqual(await e('zero()'));
      await e("dispatchEvent(new Event('resize'));dispatchEvent(new Event('resize'));null");
      await frames(e);
      expect(await e('reading')).toEqual({samples:1,width:1,delivered:0,recipients:[],bindings:0,writes:0});
    }, {transform: html => bindingProbe(measures(html))});
  }
});

function rowWork(html, declarations, single = false) {
  const read = 'function platformRead(row){';
  const key = /key:v=>([^\n]+?),valid:v=>/g;
  expect([...html.matchAll(key)].length).toBe(declarations);
  const observed = single ? html : once(html, read, read + 'reading.projections=(reading.projections??0)+1;');
  return measures(observed.replace(key, 'key:v=>(reading.keys=(reading.keys??0)+1,$1),valid:v=>'));
}

async function unchangedResize(e, size) {
  const started = performance.now();
  await e(`reading=zero();dispatchEvent(new Event('resize'));dispatchEvent(new Event('resize'));null`);
  await frames(e);
  const work = await e('reading');
  console.info('VIEWPORT UNCHANGED RESIZE', size, JSON.stringify(work), (performance.now()-started).toFixed(2), 'ms');
  expect(work.samples).toBe(1);
  expect(work.width).toBe(1);
  expect([work.projections ?? 0, work.keys ?? 0], 'unchanged resize projected rows or evaluated row keys').toEqual([0, 0]);
  expect(work.delivered).toBe(0);
}

test('unchanged resize projects no viewport rows and evaluates no keys', async () => {
  const failures = [];
  for (const mode of modes) for (const size of sizes) {
    try {
      await page(`unchanged-${size}-${mode}`, e => unchangedResize(e, size), {transform: html => rowWork(html, size)});
    } catch (error) {
      failures.push(`${mode} ${size}: ${error.message}`);
    }
  }
  expect(failures).toEqual([]);
});

test('a lone size sample skips validation and key evaluation when unchanged', async () => {
  for (const mode of modes) {
    const before = 'if(!first&&equal(value,platformLatest.get(index)))return;';
    const transform = html => once(rowWork(html, 1, true), before,
      before + 'reading.projections=(reading.projections??0)+1;');
    await page(`unchanged-width-${mode}`, e => unchangedResize(e, 1), {transform});
  }
});

test('unchanged resize rejects projections even if the delivered values stay equal', async () => {
  for (const mode of modes) {
    const earlyReturn = 'if(!first&&equal(facts,platformFacts))return;';
    const seeAllRows = html => rowWork(once(html, earlyReturn, ''), 8);
    await expect(page(`unchanged-8-${mode}`, e => unchangedResize(e, 8), {transform: seeAllRows}))
      .rejects.toThrow('unchanged resize projected rows or evaluated row keys');
  }
});

async function widthDimension(mode, transform) {
  await page(`width-with-height-${mode}`, async (e, send) => {
    await oracle(e, 1);
    expect(await e('reading.height??0'), 'initial sample read the unused height').toBe(0);
    await e('reading=zero();null');
    await facts(send, 'continuous', undefined, 470, 910);
    await frames(e);
    await oracle(e, 1);
    expect(await e('[reading.width,reading.height??0]'), 'resize sample must read only width').toEqual([1,0]);
  }, {transform});
}

test('a lone keyed declaration reads only the displayed viewport dimension', async () => {
  for (const mode of modes) await widthDimension(mode);
});

test('an unread height getter is rejected even when its value is discarded', async () => {
  for (const mode of modes) {
    const seed = html => once(html, 'read:()=>[Math.round(innerWidth),844.0]',
      'read:()=>[Math.round(innerWidth),(innerHeight,844.0)]');
    await expect(widthDimension(mode, seed)).rejects.toThrow('initial sample read the unused height');
  }
});

async function explicitRefresh(mode, multiple, transform) {
  await page(`explicit-refresh${multiple ? '-copies' : ''}-${mode}`, async (e, send) => {
    const shown = () => e('document.querySelector(\'[data-testid="window"]\').textContent');
    await e('globalThis.pending=[];requestAnimationFrame=run=>pending.push(run);null');
    await facts(send, 'continuous', undefined, 470);
    await click(e, 'refresh');
    expect(await shown()).toBe('470');
    await facts(send);
    await e('nativeFrame(()=>{for(const run of pending.splice(0))run()});null');
    await e('new Promise(resolve=>nativeFrame(()=>nativeFrame(resolve)))');
    expect(await shown(), 'width stayed stale after explicit refresh and resize round trip').toBe('390');
    expect(await e('errors')).toEqual([]);
  }, {transform});
}

test('explicit viewport refresh keeps the next frame current after a width round trip', async () => {
  for (const mode of modes) for (const multiple of [false, true]) await explicitRefresh(mode, multiple);
});

test('the viewport refresh round trip refuses a key left behind by an explicit refresh', async () => {
  for (const mode of modes) {
    const oldKey = '(row.platform.gateFrom===platformLatest.get(index)?row.platform.gateKey:platformAttempted.get(index))';
    const seed = html => once(html, oldKey, 'platformAttempted.get(index)');
    await expect(explicitRefresh(mode, false, seed)).rejects.toThrow('width stayed stale after explicit refresh');
  }
});

test('a refused viewport refresh leaves the displayed values and the next equal frame intact', async () => {
  for (const mode of modes) await page(`explicit-refresh-refused-${mode}`, async (e, send) => {
    const values = () => e(`['window','other','witness'].map(id=>document.querySelector('[data-testid="'+id+'"]').textContent)`);
    await e('globalThis.pending=[];requestAnimationFrame=run=>pending.push(run);null');
    await facts(send, 'continuous', undefined, 470);
    await click(e, 'refuse');
    expect(await e('document.body.refreshVerdict()')).toBe('CommitRefused');
    expect(await values()).toEqual(['390','390','100']);
    await facts(send);
    await e('reading=zero();nativeFrame(()=>{for(const run of pending.splice(0))run()});null');
    await e('new Promise(resolve=>nativeFrame(()=>nativeFrame(resolve)))');
    expect(await e('reading.projections??0'), 'a refused refresh cannot dirty an unchanged frame').toBe(0);
    expect(await values()).toEqual(['390','390','100']);
    expect(await e('errors')).toEqual([]);
  }, {transform: html => once(rowWork(html, 2), 'platformFirst();', 'platformFirst();r.refreshVerdict=()=>verdict;')});
});

test('single-route and tabbed scrolling documents retain the same work bound', async () => {
  for (const mode of modes) for (const size of [8,64]) for (const layout of ['one-route','tabs-scroll']) {
    await page(`${layout}-${size}-${mode}`, async (e, send) => {
      await widthWork(e, send, size);
      if (layout === 'tabs-scroll') {
        await e('reading=zero();null');
        await click(e, 'next');
        await oracle(e, 2*size+1);
        expect(await e('[location.pathname,reading.samples,reading.width,reading.delivered]')).toEqual(['/detail',0,0,0]);
      }
    }, {transform: html => bindingProbe(measures(html))});
  }
}, 15_000);

test('overlapping viewport rows share one sample even when every copy reads the changed width', async () => {
  for (const mode of modes) for (const size of [8,64]) {
    await page(`overlap-${size}-${mode}`, async (e, send) => {
      await e('reading=zero();null');
      await facts(send, 'continuous', undefined, 470);
      await frames(e);
      await oracle(e, 6*size+3);
      expect(await e('reading.samples')).toBe(1);
      expect(await e('reading.width'), 'one width read per frame across overlapping rows').toBe(1);
      expect(await e('reading.delivered')).toBe(1);
      expect(await e('reading.bindings')).toBeLessThanOrEqual(2*size+1);
      expect(await e('reading.writes')).toBe(2*size+1);
      for (const kind of ['size','posture','horizontal','vertical']) expect(await active(e, kind)).toBe(1);
    }, {transform: html => bindingProbe(measures(html))});
  }
});

async function identicalWork(e, send, field, size) {
  async function change(move, recipient, label) {
    const start = performance.now();
    await e('reading=zero();null');
    await move();
    await frames(e);
    const work = await e('reading');
    console.log('VIEWPORT IDENTICAL SHAPES', field, size, label, JSON.stringify(work),
      (performance.now() - start).toFixed(2), 'ms');
    expect(work.samples, label).toBe(1);
    expect(work.recipients, label + ' must reach only the row reading it').toEqual([recipient]);
    expect(work.delivered, label).toBe(1);
    expect(work.bindings, label + ' must evaluate only bindings of its recipient').toBe(size);
    expect(work.writes, label + ' must write only bindings of its recipient').toBe(size);
    await oracle(e, 2 * size);
  }
  await oracle(e, 2 * size);
  const width = field === 0 ? 470 : 390, height = field === 1 ? 910 : 844;
  const move = field === 2
    ? () => send('Emulation.setTouchEmulationEnabled', {enabled: true})
    : () => facts(send, 'continuous', undefined, width, height);
  await change(move, 0, fields[field]);
  await change(() => facts(send, 'continuous', 'vertical', width, height), 1, 'segments');
}

test('identical declared shapes use only the facts each row reads at 8 and 64 copies', async () => {
  const failures = [];
  for (const mode of modes) for (const size of [8, 64]) for (const field of [0, 1, 2]) {
    try {
      await page(`identical-${field}-${size}-${mode}`, (e, send) => identicalWork(e, send, field, size),
        {transform: html => bindingProbe(measures(html))});
    } catch (error) {
      failures.push(`${mode} ${size} ${fields[field]}: ${error.message}`);
    }
  }
  expect(failures).toEqual([]);
}, 20_000);

async function membership(e, send, size, seed, compare = async () => {}) {
  const ids = new Set(Array.from({length:size}, (_, i) => i));
  const remember = () => e('retained=new Map(copies().map(node=>[node.dataset.testid,node]));null');
  const checkKeys = async () => {
    await oracle(e, 2 * ids.size);
    expect(await e('values().map(([id])=>id.split(":").at(-1))')).toEqual([...ids].flatMap(id => [String(id), String(id)]));
    expect(await e('copies().every(node=>!retained.has(node.dataset.testid)||retained.get(node.dataset.testid)===node)'),
      'surviving keys keep their nodes').toBe(true);
  };
  for (const [step, id] of [...new Set([0, Math.floor(size / 2), size - 1])].entries()) {
    await e(`retired.push(...[...document.querySelectorAll('[data-testid^="fact:"]')]
      .filter(node=>node.dataset.testid.endsWith(':'+${id})));null`);
    await e(String.raw`for(const node of retired)retiredKeys.add((node._k??node.dataset.k).replace(/^n\d+/,''));null`);
    if (seed === 'close') await e('retireOnTurn=true;null');
    await remember();
    await click(e, 'drop:' + id);
    ids.delete(id);
    await checkKeys();
    expect(await active(e, 'posture'), 'other copies still need the posture reader').toBe(1);
    await compare(e, `cold-${size}-drop-${step}`, ids.size);
  }
  await e('reading=zero();null');
  await facts(send, 'folded', 'vertical', 480);
  await frames(e);
  expect(await e('errors')).toEqual([]);
  expect(await e('reading.retired ?? 0'), 'retired copies receive no writes').toBe(0);
  expect(await e('(reading.bindingKeys??[]).filter(key=>retiredKeys.has(key))'),
    'a retired instance evaluated a viewport binding').toEqual([]);
  await oracle(e, 2 * ids.size);
  await click(e, 'clear');
  await oracle(e, 0);
  expect(await active(e, 'posture')).toBe(1);
  await facts(send, 'folded', 'vertical', 490);
  await frames(e);
  await oracle(e, 0);
  ids.clear();
  await compare(e, 'cold-empty', 0, ['folded','vertical',490]);
  await e(`reading=zero();useBaked=${seed === 'baked'};null`);
  await click(e, 'add');
  expect(await e('snap()'), 'new copy reads the current viewport on its first turn')
    .toBe(JSON.stringify([['fact:Left:width:99','490'], ['fact:Right:devicePosture:99','folded']]));
  expect(await e('[reading.samples,reading.width,reading.delivered]')).toEqual([0,0,0]);
  ids.add(99);
  await checkKeys();
  await compare(e, 'cold-single', 1, ['folded','vertical',490]);
  await remember();
  await click(e, 'add');
  ids.add(100);
  await checkKeys();
  await compare(e, 'cold-pair', 2, ['folded','vertical',490]);
}

async function compareMembership(mode, size, seed) {
  await page(`disjoint-${size}-${mode}`, (e, send) => membership(e, send, size, undefined,
    async (live, name, count, cold) => {
      const shape = await page(`${name}-${mode}`, async e => {
        await oracle(e, count * 2);
        return e('shape()');
      }, {cold, transform: seed?.name === name ? seed.transform : undefined});
      expect(await live('shape()'), `${name} membership must match its cold document`).toBe(shape);
    }), {transform: retirementProbe});
}

test('each keyed removal and addition matches its cold document and retains surviving keys', async () => {
  for (const mode of modes) for (const size of sizes) {
    await compareMembership(mode, size);
  }
}, 15_000);

const visibleProbe = 'getComputedStyle(document.querySelector(\'[data-testid="ready"]\')).visibility';
const visible = e => e(visibleProbe);

async function guardedPaint(fixture, mode, options = {}) {
  const nested = fixture === 'paint-nested';
  const id = nested ? 'folded' : 'snapshot';
  const label = nested ? 'nested viewport membership' : 'mounted viewport initializer';
  const copies = fixture.endsWith('-keyed') ? 2 : 1;
  const text = e => e(`Array.from(document.querySelectorAll('[data-testid="${id}"]'), node=>node.textContent)`);
  await page(`${fixture}-${mode}`, async (e, send) => {
    expect(await visible(e)).toBe('visible');
    expect(await text(e), `${label} settled text`).toEqual(Array(copies).fill(nested ? 'Folded' : 'coarse'));
    if (!nested) {
      await send('Emulation.setTouchEmulationEnabled', {enabled:false});
      await frames(e);
      expect(await text(e), 'a mounted state keeps its initial pointer').toEqual(Array(copies).fill('coarse'));
    }
    expect(await e('errors')).toEqual([]);
  }, {...options, cold: nested ? ['folded'] : undefined, touch: !nested, pause: async e => {
    expect(await text(e)).toEqual(nested ? [] : Array(copies).fill('fine'));
    expect(await visible(e), `${label} exposed the baked snapshot before activation`).toBe('hidden');
  }});
}

test('paused first paint guards empty nested membership and mounted state initialization', async () => {
  const failures = [];
  for (const mode of modes) for (const name of ['paint-nested', 'paint-initial', 'paint-initial-keyed']) {
    try {
      await guardedPaint(name, mode);
    } catch (error) {
      failures.push(`${name} ${mode}: ${error.message}`);
    }
  }
  expect(failures).toEqual([]);
});

test('paused paint rejects omission of the guard on a hidden membership or initializer read', async () => {
  for (const mode of modes) for (const [name, reason] of [
    ['paint-nested', 'nested viewport membership exposed the baked snapshot'],
    ['paint-initial', 'mounted viewport initializer exposed the baked snapshot'],
  ]) {
    const transform = html => once(html, 'document.head.append(guard)', 'guard.remove()');
    await expect(guardedPaint(name, mode, {transform})).rejects.toThrow(reason);
  }
});

test('viewport state initializes from the first accepted observation', async () => {
  for (const mode of modes) {
    for (const [name, rollback] of [['paint-initial', 'putBack(saved);'], ['paint-initial-keyed','viewportRegions.clear();']]) {
      // Force a published view before the live sample. Leave either its
      // component state or its keyed rows in the first accepted view.
      const transform = html => {
        const early = once(html, 'platformFirst();', 'publishedView();platformFirst();');
        const start = early.indexOf('function publishedView()');
        expect(start).toBeGreaterThan(0);
        return early.slice(0, start) + once(early.slice(start), rollback, '');
      };
      await expect(guardedPaint(name, mode, {transform})).rejects.toThrow('mounted viewport initializer settled text');
    }
  }
});

test('a dormant nested viewport region leaves first paint visible', async () => {
  for (const mode of modes) await page(`paint-dormant-${mode}`, async e => {
    expect(await e('document.querySelector(\'[data-testid="folded"]\')')).toBeNull();
  }, {cold:['folded'], pause: async e => expect(await visible(e)).toBe('visible')});
});

async function emptyPaint(name, count, paint, transform) {
  await page(name, e => oracle(e, count), {
    cold: ['folded'], transform,
    pause: async e => {
      expect(await e('values()')).toEqual([]);
      expect(await visible(e), name.split(/-(release|dev)$/)[0] + ' before activation').toBe(paint);
    },
  });
}

test('empty keyed bodies stay visible, but a list subject can change painted membership', async () => {
  const failures = [];
  for (const mode of modes) for (const [name, count, paint] of [
    ['cold-empty', 0, 'visible'], ['paint-membership', 2, 'hidden'],
  ]) {
    try {
      await emptyPaint(`${name}-${mode}`, count, paint);
    } catch (error) {
      failures.push(`${mode}: ${error.message}`);
    }
  }
  expect(failures).toEqual([]);
});

async function pointerPaint(name, count, transform) {
  await page(name, async e => {
    await oracle(e, count);
    expect(await visible(e)).toBe('visible');
  }, {transform, touch: true, pause: async e => {
    expect(await e('facts().slice(0,3)')).toEqual(['390', '844', 'coarse']);
    expect(await e('values().filter(([id])=>id.includes(":pointer:")).map(([,value])=>value)'))
      .toEqual(Array(count === 1 ? 1 : 9).fill('fine'));
    expect(await visible(e), 'coarse pointer must hide baked fine text').toBe('hidden');
  }});
}

test('a pointer-only difference guards top-level and component text', async () => {
  const failures = [];
  for (const mode of modes) for (const [name, count] of [['top-2', 1], ['once-2', 1], ['pointer-width', 17]]) {
    try {
      await pointerPaint(`${name}-${mode}`, count);
    } catch (error) {
      failures.push(`${name}-${mode}: ${error.message}`);
    }
  }
  expect(failures).toEqual([]);
});

async function gateRoundTrip(name, startsOpen, resizeOpen, transform = measures) {
  await page(name, async (e, send) => {
    const width = () => e('document.querySelector(\'[data-testid="measured"]\').textContent');
    async function resize(to, open, measured, returning = false) {
      await e('reading=zero();null');
      await facts(send, 'continuous', undefined, to);
      await frames(e);
      expect(await width(), returning ? 'reopened width must return with the browser' : 'gated width after resize')
        .toBe(String(measured));
      expect(await e('reading.recipients'), 'a resize delivers to the gated row exactly when open')
        .toEqual(open ? [0, 1] : [0]);
    }
    expect(await width()).toBe(startsOpen ? '390' : '0');
    if (startsOpen !== resizeOpen) await click(e, 'toggle');
    await resize(470, resizeOpen, resizeOpen ? 470 : startsOpen ? 390 : 0);
    await click(e, 'toggle');
    if (resizeOpen) await resize(390, false, 470);
    if (resizeOpen) await click(e, 'toggle');
    expect(await width(), 'opening observes the current width').toBe(resizeOpen ? '390' : '470');
    await resize(resizeOpen ? 470 : 390, true, resizeOpen ? 470 : 390, true);
    expect(await e('errors')).toEqual([]);
  }, {transform});
}

test('an open or closed width gate tracks round trips with and without topology', async () => {
  const failures = [];
  for (const mode of modes) for (const topology of [false, true]) {
    for (const startsOpen of [false, true]) for (const resizeOpen of [false, true]) {
      const name = `gate-${topology}-${startsOpen}-${mode}`;
      try {
        await gateRoundTrip(name, startsOpen, resizeOpen);
      } catch (error) {
        failures.push(`${name} resizeOpen=${resizeOpen}: ${error.message}`);
      }
    }
  }
  expect(failures).toEqual([]);
}, 20_000);
test('the first-paint guard includes mounted viewport reads and a pushed route sees current facts', async () => {
  for (const mode of modes) {
    const name = `routed-${mode}`;
    const live = await page(name, async (e, send) => {
      await oracle(e, 33);
      expect(await visible(e)).toBe('visible');
      await facts(send, 'folded', 'vertical', 480);
      await frames(e);
      await oracle(e, 33);
      await e('reading=zero();null');
      await click(e, 'next');
      expect(await e('values().filter(([id])=>id.endsWith(":100"))')).toEqual([
        ['fact:Left:width:100','480'], ['fact:Left:devicePosture:100','folded'],
        ['fact:Left:horizontalViewportSegments:100','2'],
      ]);
      expect(await e('[location.pathname,reading.samples,reading.width,reading.delivered]')).toEqual(['/detail',0,0,0]);
      await oracle(e, 36);
      // Live navigation focuses the arriving pane on the following frame.
      const focus = 'document.activeElement?.matches(\'[data-testid="copies"][tabindex="-1"]\')';
      await fixtureReady({evaluate:e}, name, focus);
      expect(await e(focus)).toBe(true);
      return e('shape(true)');
    }, {transform: measures, pause: async (e, send) => {
      await oracle(e, 33);
      expect(await visible(e)).toBe('visible');
      expect(await e('document.querySelector(\'[data-testid="ready"]\').textContent')).toBe('platformFacts={');
      // Only the component reads posture and horizontal segments.
      await facts(send, 'folded', 'vertical');
      await fixtureReady({evaluate:e}, name, '!!document.querySelector("[data-exact-viewport-pending]")');
      expect(await visible(e)).toBe('hidden');
      await facts(send);
      await fixtureReady({evaluate:e}, name, '!document.querySelector("[data-exact-viewport-pending]")');
    }});
    const cold = await page(name, async e => {
      await oracle(e, 36);
      return e('shape()');
    }, {route:'/detail',cold:['folded','vertical',480]});
    expect(live).toBe(cold);
  }
});

test('a refused turn keeps every copy and document retirement cancels pending delivery', async () => {
  for (const mode of modes) await page(`refusal-${mode}`, async (e, send) => {
    const before = await e('shape()');
    await click(e, 'refuse');
    expect(await e('shape()')).toBe(before);
    expect(await active(e, 'posture')).toBe(1);
    await facts(send, 'folded', 'vertical', 480);
    await frames(e);
    await oracle(e, 16);
    await e(`reading=zero();dispatchEvent(new Event('resize'));
      listeners.find(row=>row.name==='document').target.dispatchEvent(new Event('exact-retire'));null`);
    await frames(e);
    expect(await e('reading')).toEqual(await e('zero()'));
    for (const kind of ['size','posture']) expect(await active(e, kind)).toBe(0);
  }, {transform: measures});
});

test('viewport copy checks refuse five independently seeded regressions', async () => {
  const replay = 'if(row.enabled)row.value=row.platform.observed;';
  const deliver = 'function platformDeliver(entry,reply){';
  const changed = 'function platformTopologyChanged(){platformChanged();}';
  const sample = 'function platformSample(first=false){';
  for (const mode of modes) {
    const name = `disjoint-8-${mode}`;
    const seeded = (anchor, replacement, run) => page(name, run, {
      transform: html => bindingProbe(measures(once(html, anchor, replacement))),
    });
    await expect(seeded(changed, changed +
      "navigator.devicePosture.addEventListener('change',platformTopologyChanged);", async e => {
      expect(await active(e, 'posture'), 'one listener for posture').toBe(1);
    })).rejects.toThrow('one listener for posture');
    await expect(seeded(replay, "if(useBaked&&row.platform.observed[0]==='folded')row.platform.observed=['continuous'];"+replay,
      (e, send) => membership(e, send, 8, 'baked'))).rejects.toThrow('new copy reads the current viewport');
    await expect(seeded(replay, replay + 'if(retireOnTurn)platformDevicePosture.close();',
      (e, send) => membership(e, send, 8, 'close'))).rejects.toThrow('other copies still need the posture reader');
    await expect(seeded(deliver, deliver +
      "if(reply.values.some(([,v])=>v[0]===470))reply.values.push([platformRows.find(i=>resources[i].value[0]==='continuous'),['folded']]);",
      (e, send) => widthWork(e, send, 8))).rejects.toThrow('width must deliver only to the width row');
    await expect(seeded(sample, sample +
      'for(const node of document.querySelectorAll(\'[data-testid*=":width:"]\'))void innerWidth;',
      (e, send) => widthWork(e, send, 8))).rejects.toThrow('one width read per frame');
  }
});

test('retirement refuses evaluation of a retired binding whose text stays equal', async () => {
  const deliver = 'function platformDeliver(entry,reply){';
  for (const mode of modes) {
    const seed = html => retirementProbe(once(html, deliver, deliver + `
      for(const key of retiredKeys){
        const texts=retired.filter(node=>(node._k??node.dataset.k).replace(/^n[0-9]+/,'')===key).map(node=>node.textContent);
        const binding=[...(evaluated.get(key)?.values()??[])].find(entry=>texts.includes(entry.value));
        if(!binding)throw Error('the retired text binding was never evaluated');
        binding.run();
      }`));
    await expect(page(`disjoint-8-${mode}`, (e, send) => membership(e, send, 8), {transform: seed}))
      .rejects.toThrow('a retired instance evaluated a viewport binding');
  }
});

test('a correct but redundant reply fails the recipient check in both modes', async () => {
  const deliver = 'function platformDeliver(entry,reply){';
  for (const mode of modes) {
    const seed = html => bindingProbe(measures(once(html, deliver, deliver + `
      if(!reply.first&&reply.values.length===1){
        const i=platformRows.find(i=>i!==reply.values[0][0]);
        reply.values.push([i,resources[i].value.slice()]);
      }`)));
    const reject = field => page(`identical-${field}-8-${mode}`, (e, send) => identicalWork(e, send, field, 8),
      {transform: seed});
    await expect(reject(0)).rejects.toThrow('width must reach only the row reading it');
  }
});

test('membership comparisons catch a defect confined to the first removal', async () => {
  for (const mode of modes) {
    await expect(compareMembership(mode, 8, {
      name: 'cold-8-drop-0',
      transform: html => once(html, '</body>',
        '<script>document.querySelector(\'[data-testid="ready"]\').textContent="Wrong cold paint";</script></body>'),
    })).rejects.toThrow('cold-8-drop-0 membership must match its cold document');
  }
});

test('membership compares the declarations of a renumbered class', async () => {
  await expect(compareMembership('release', 1, {
    name: 'cold-pair',
    transform: html => once(html, 'flex-direction:column;', 'flex-direction:column;opacity:0.5;'),
  })).rejects.toThrow('cold-pair membership must match its cold document');
});

test('guard checks reject an unmounted read and an omitted pointer predicate', async () => {
  for (const mode of modes) {
    const unmounted = html => once(html, '</head>', '<style>body *{visibility:hidden}</style></head>');
    await expect(emptyPaint(`cold-empty-${mode}`, 0, 'visible', unmounted))
      .rejects.toThrow('cold-empty before activation');
    const pointer = html => once(html, 'if(pointer.matches)document.head.append(guard)',
      'if(false)document.head.append(guard)');
    await expect(pointerPaint(`top-2-${mode}`, 1, pointer))
      .rejects.toThrow('coarse pointer must hide baked fine text');
  }
});

test('a gate with its old delivery key fails the round trip in both modes', async () => {
  const anchor = 'row.platform.gateKey=row.platform.key(value);';
  const stale = html => measures(once(html, anchor,
    'row.platform.gateKey=platformAttempted.get(resources.indexOf(row));'));
  for (const mode of modes) {
    await expect(gateRoundTrip(`gate-true-true-${mode}`, true, false, stale))
      .rejects.toThrow('reopened width must return with the browser');
  }
});

async function gateTransaction(mode, seed = html => html) {
  const state = 'document.body.gateState()';
  await page(`gate-transaction-${mode}`, async (e, send) => {
    await facts(send, 'continuous', undefined, 470);
    await frames(e);
    const before = (await e(state)).row;
    await click(e, 'refuse');
    const refused = await e(state);
    expect(refused.verdict).toBe('CommitRefused');
    expect(refused.row, 'a refused gate must leave its observation and key intact').toEqual(before);
    expect(await e('document.querySelector(\'[data-testid="measured"]\').textContent')).toBe('0');
    await click(e, 'toggle');
    const open = await e(state);
    expect(open.row.slice(0, 3)).toEqual([true, [470], '[470]']);
    await e(`reading=zero();dispatchEvent(new Event('resize'));
      document.body.dispatchEvent(new Event('exact-retire'));null`);
    await frames(e);
    expect((await e(state)).row).toEqual(open.row);
    expect(await e('reading')).toEqual(await e('zero()'));
  }, {transform: html => measures(once(seed(html), 'platformFirst();', `platformFirst();
    r.gateState=()=>{
      const i=platformRows[1], row=resources[i];
      return {verdict,row:[row.enabled,row.platform.observed,row.platform.gateKey,
        platformLatest.get(i),platformAttempted.get(i),row.platform.gateFrom]};
    };`))});
}

test('a refused gate leaves its row intact and retirement aborts a pending sample', async () => {
  const anchor = 'row.platform.gateKey=row.platform.key(value);';
  const early = html => once(html, anchor,
    anchor + 'platformAttempted.set(resources.indexOf(row),row.platform.gateKey);');
  for (const mode of modes) {
    await gateTransaction(mode);
    await expect(gateTransaction(mode, early)).rejects.toThrow('a refused gate must leave its observation and key intact');
  }
});

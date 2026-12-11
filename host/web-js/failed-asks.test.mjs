import { test, expect, afterAll, beforeEach } from 'bun:test';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { copyTree } from './glue.mjs';

// The page module's `failed` hatch (native-glue.js): one record per failed ask the page shows, with the resource's or
// mutation's name, its source, the failure's code and whether a kept answer still shows, never the call's arguments; none
// for an ask a newer one superseded, an answer the source shapes as a refusal, or a retry that succeeds. The runtime as
// the build stages it, with ts-data.js as the build writes it (let-go-rejection.test.mjs).
// `bun test ./host/web-js/failed-asks.test.mjs`.
const here = dirname(new URL(import.meta.url).pathname);
const staged = mkdtempSync(join(tmpdir(), 'rt-'));
const sources = (path) => !/\.test\.mjs$|\/(src|tests)(\/|$)|\.rs$/.test(path);
copyTree(join(here, '../web'), join(staged, 'web'), sources);
copyTree(join(here, '../web'), join(staged, 'web-js'), sources);
copyTree(here, join(staged, 'web-js'), sources);
const at = (file) => join(staged, 'web-js', file);
writeFileSync(at('names.js'), "export const sourceTypes = { lookup: [['s'], 's'], save: [['s'], 's'], broken: [['s'], 's'] };\n");
writeFileSync(at('admission-data.js'), "import { createGrantSet } from './admission.js'; export const tsGrantSet = createGrantSet(''), rustGrantSet = createGrantSet('');\n");
// The app's module: each answer a promise the test settles.
writeFileSync(at('app-source.js'), [
  'export const asked = [];',
  'export function answer(name, args) { if (name === "broken") throw new Error("broken at once"); let settle; const p = new Promise((resolve, reject) => { settle = { resolve, reject }; }); asked.push({ name, args, ...settle }); return p; }',
  '',
].join('\n'));
writeFileSync(at('ts-data.js'), readFileSync(at('ts-data.js'), 'utf8')
  .replace("'__APP_TS__'", JSON.stringify('./app-source.js'))
  .replace('__AUTH_IMPORT__', '').replace('__AUTH_INSTALL__', '')
  .replace("'__FETCH_MODULE__'", JSON.stringify('./ts-fetch.js')));
const { commit, data, res, mut, sig, M, W, Resources } = await import(at('rt.js'));
await import(at('ts-link.js'));
const { install } = await import(at('ts-data.js'));
const { asked } = await import(at('app-source.js'));
install(data);

const records = [];
const exact = (globalThis.exact ??= {});
exact.failed = (record) => records.push(record);
afterAll(() => { delete exact.failed; });
beforeEach(() => { records.length = 0; });
// Past the microtasks an answer lands in.
const landed = async () => { await new Promise((done) => setTimeout(done, 0)); await new Promise((done) => setTimeout(done, 0)); };
const last = () => asked[asked.length - 1];
// A fetch the network refused, as ts-fetch.js raises it.
const offline = () => Object.assign(new Error('the network is down'), { name: 'FetchError', kind: 'Network' });

test('a failed resource the page shows is one record, with its names, its code and no argument', async () => {
  const q = sig('private text', 's', 'q');
  const r = res('lookupOne', 'lookup', () => [q()], undefined, undefined, 's', '', false);
  expect(commit(() => r(), 'boot')).toBe(true);
  last().reject(offline());
  await landed();
  expect(r.f()).toBe(true);
  expect(records).toEqual([{ kind: 'resource', name: 'lookupOne', source: 'lookup', code: 'offline', kept: false }]);
  expect(JSON.stringify(records)).not.toContain('private text');
});

test('a failure while an answer is kept says the kept answer still shows', async () => {
  const q = sig('a', 's', 'q');
  const r = res('lookupKept', 'lookup', () => [q()], undefined, undefined, 's', '', false);
  expect(commit(() => r(), 'boot')).toBe(true);
  last().resolve('answer for a');
  await landed();
  expect(commit(() => { W(q, 'b'); r(); }, 'action')).toBe(true);
  last().reject(offline());
  await landed();
  expect(records).toEqual([{ kind: 'resource', name: 'lookupKept', source: 'lookup', code: 'offline', kept: true }]);
});

test('an ask a newer one superseded, an answer shaped as a refusal and a retry that succeeds are no record', async () => {
  const q = sig('a', 's', 'q');
  const r = res('lookupNone', 'lookup', () => [q()], undefined, undefined, 's', '', false);
  expect(commit(() => r(), 'boot')).toBe(true);
  const first = last();
  expect(commit(() => { W(q, 'b'); r(); }, 'action')).toBe(true);
  // The first ask's failure lands after the second was asked: the newest wins, and the older is let go.
  first.reject(offline());
  await landed();
  // The source answers a domain's refusal as data in its shape.
  last().resolve('refused: the registry says no');
  await landed();
  expect([r.f(), records]).toEqual([false, []]);
  // A failure, then a retry (new arguments) that succeeds: the failure is one record, the retry none.
  expect(commit(() => { W(q, 'c'); r(); }, 'action')).toBe(true);
  last().reject(offline());
  await landed();
  expect(commit(() => { W(q, 'd'); r(); }, 'action')).toBe(true);
  last().resolve('answer for d');
  await landed();
  expect([r.f(), records.map((x) => x.name)]).toEqual([false, ['lookupNone']]);
});

test('a failed send is one record for its mutation, and none without the hatch', async () => {
  const m = mut('saveOne', sig('', 's', 'saved'), [], 's', 0);
  expect(commit(() => { M(m, 'save', ['private text']); }, 'action')).toBe(true);
  last().reject(Object.assign(new Error('timed out'), { name: 'FetchError', kind: 'Timeout' }));
  await landed();
  expect(records).toEqual([{ kind: 'mutation', name: 'saveOne', source: 'save', code: 'timeout', kept: false }]);
  delete exact.failed;
  try {
    const q = sig('a', 's', 'q');
    const r = res('lookupUnheard', 'lookup', () => [q()], undefined, undefined, 's', '', false);
    expect(commit(() => r(), 'boot')).toBe(true);
    last().reject(offline());
    await landed();
    expect([r.f(), records.length]).toEqual([true, 1]);
  } finally {
    exact.failed = (record) => records.push(record);
  }
});

test('an ask asked again at once, as what it read changed in flight, sends no record for the failure it replaces', async () => {
  const q = sig('a', 's', 'q');
  const r = res('lookupAgain', 'lookup', () => [q()], undefined, undefined, 's', '', false);
  expect(commit(() => r(), 'boot')).toBe(true);
  // What it reads changed while it was in flight (a watched topic, the store): it is asked again once it lands.
  Resources.find((x) => x.name === 'lookupAgain').ticket.again = { refresh: true };
  last().reject(offline());
  await landed();
  expect(last().name).toBe('lookup');
  last().resolve('answer for a');
  await landed();
  expect([r.f(), records]).toEqual([false, []]);
});

test('a send that fails as it is sent is one record, and none when the same action clears its failure', () => {
  const slot = sig('', 's', 'typed');
  const m = mut('sendBroken', slot, [], 's', 0);
  expect(commit(() => { M(m, 'broken', ['x']); }, 'action')).toBe(true);
  expect(records).toEqual([{ kind: 'mutation', name: 'sendBroken', source: 'broken', code: 'error', kept: false }]);
  records.length = 0;
  // The same action assigns the mutation's slot after the send, which clears its failure: the page shows none.
  expect(commit(() => { M(m, 'broken', ['y']); W(slot, 'typed'); }, 'action')).toBe(true);
  expect([m.f(), records]).toEqual([false, []]);
});

// A stream's deadline (`exactTimeout`): an HTTP event or byte stream's whole life, from the ask to its end, as an
// upload's whole exchange is. Past it the stream ends as a Timeout (kind 10), after what it had delivered; one that ends
// first keeps its own end. Both on the live path (http-body.js `request`, the fetch's signal) and on a scripted stream
// (`answer stream`) on the runtime's virtual clock, as the runner's (stream_fixtures.rs `timed_out_by`).
// `bun test ./host/web/stream-deadline.test.mjs`.
import { afterEach, expect, test } from 'bun:test';
import { request } from './http-body.js';
import { parseFaults } from './faults.js';
import { createGrantSet, timeoutRefusal } from './grant-admission.js';

// `net.fetch https://api.castle.test`, sealed as the Rust grant parser seals it (module-storage-harness.mjs).
const GRANTS = createGrantSet({ version: 1, entries: [[1, 'net.fetch https://api.castle.test', ['fetch', 'https', 'api.castle.test', 443], null]], error: null, seal: '825ec7a8503217b3' });
const URL_ = 'https://api.castle.test/events';
const said = new TextDecoder();
const realFetch = globalThis.fetch, realTimeout = AbortSignal.timeout;
afterEach(() => { globalThis.fetch = realFetch; AbortSignal.timeout = realTimeout; delete globalThis.__exactFaults; });

/** The live deadline, which the test lets fall on an event it sees rather than on a timer. Its `timeoutMs` is long, so
 * the clock check before the fetch never ends the request first. */
function deadline() {
  const ended = new AbortController();
  AbortSignal.timeout = () => ended.signal;
  return () => ended.abort(new DOMException('The operation timed out.', 'TimeoutError'));
}

/** `op` as a stream, with the messages it delivered and its end as `[kind, text]`; `heard` hears each message. */
async function run(op, controller = new AbortController(), heard = () => {}) {
  const messages = [];
  const end = await request({ method: 'GET', url: URL_, headers: [], stream: true, maxResponseBytes: 1 << 20, origin: 'app', ...op },
    { grantSet: GRANTS, controllers: new Set(), controller, message: m => { messages.push(m.data); heard(m); } });
  return { messages, end: [end.kind, said.decode(end.body)] };
}

/** A live event stream that sends `events` at once, then closes after them when `closes`, else stays open until the
 * fetch's signal ends it, as a server's open stream does. */
const serve = (events, closes) => {
  globalThis.fetch = async (asked) => {
    const body = new ReadableStream({
      start(c) {
        for (const e of events) c.enqueue(new TextEncoder().encode(`data: ${e}\n\n`));
        if (closes) c.close();
        else asked.signal.addEventListener('abort', () => c.error(asked.signal.reason), { once: true });
      },
    });
    const response = new Response(body, { headers: { 'content-type': 'text/event-stream' } });
    Object.defineProperty(response, 'url', { value: asked.url });
    return response;
  };
};

test('a live stream still open at its deadline ends as a Timeout, after the events it had delivered', async () => {
  serve(['a'], false);
  const fall = deadline();
  expect(await run({ timeoutMs: 60000 }, undefined, fall)).toEqual({ messages: ['a'], end: [10, 'the request timed out after 60000 ms'] });
});

test('a live stream that ends before its deadline keeps its own end', async () => {
  serve(['a', 'b'], true);
  expect(await run({ timeoutMs: 60000 })).toEqual({ messages: ['a', 'b'], end: [1, 'the event stream ended'] });
});

test("a live stream let go before its deadline is the caller's abort, not a Timeout", async () => {
  serve(['a'], false);
  const controller = new AbortController();
  expect((await run({ timeoutMs: 60000 }, controller, () => controller.abort())).end).toEqual([4, 'request aborted']);
});

test('a byte stream waiting on a delivery that never settles still ends at its deadline', async () => {
  // The second chunk arrives once the first is handed over, whose mapper never settles: the stream then waits for
  // delivery with no read in flight, which the deadline's abort of the fetch alone would never end.
  const fall = deadline();
  let second;
  globalThis.fetch = async (asked) => {
    const body = new ReadableStream({
      start(c) {
        c.enqueue(new Uint8Array([1]));
        second = () => c.enqueue(new Uint8Array([2]));
        asked.signal.addEventListener('abort', () => c.error(asked.signal.reason), { once: true });
      },
    });
    const response = new Response(body);
    Object.defineProperty(response, 'url', { value: asked.url });
    return response;
  };
  // The deadline falls once the stream waits for the delivery to settle (a `then` with a fulfilment handler, as
  // `Promise.race` makes; `catch` only takes its failure), by when it holds the second chunk.
  const never = new Promise(() => {});
  never.then = function (fulfilled, rejected) {
    if (typeof fulfilled === 'function') fall();
    return Promise.prototype.then.call(this, fulfilled, rejected);
  };
  const delivered = [];
  const message = (m) => { delivered.push([...new Uint8Array(m.data)]); second(); return never; };
  const end = await request({ method: 'GET', url: URL_, headers: [], stream: true, maxResponseBytes: 1 << 20, origin: 'app', timeoutMs: 60000 },
    { grantSet: GRANTS, controllers: new Set(), message, protocol: { bytes: true } });
  expect({ delivered, end: [end.kind, said.decode(end.body)] }).toEqual({ delivered: [[1]], end: [10, 'the request timed out after 60000 ms'] });
});

/** A scripted stream of `steps`, run on a virtual clock the test advances to each timer it arms, in order. */
async function scripted(steps, op) {
  const stream = { status: 200, headers: {}, mode: 'events', steps };
  globalThis.__exactFaults = { entries: parseFaults(`https://api.castle.test/\t-\t-\t0\t1\t${JSON.stringify({ stream })}`), log: () => {}, pending: [] };
  const clock = { now: 0, timers: [], agent: true };
  const controller = Object.assign(new AbortController(), { clock: { clock } });
  const ran = run(op, controller);
  for (let i = 0; i < 20; i++) {
    await Promise.resolve();
    const next = clock.timers.sort((a, b) => a.due - b.due).shift();
    if (!next) break;
    clock.now = next.due;
    next.action();
  }
  return { ...(await ran), left: clock.timers.length };
}

const EVENTS = [{ kind: 'event', data: 'a', afterMs: 0 }, { kind: 'event', data: 'b', afterMs: 500 }, { kind: 'end', afterMs: 1000 }];

test('a scripted stream past its deadline ends as a Timeout on the virtual clock, before its later events', async () => {
  expect(await scripted(EVENTS, { timeoutMs: 300 })).toEqual({ messages: ['a'], end: [10, 'the request timed out after 300 ms'], left: 0 });
});

test('a scripted stream that ends before its deadline keeps its end, and leaves no timer armed', async () => {
  expect(await scripted(EVENTS, { timeoutMs: 2000 })).toEqual({ messages: ['a', 'b'], end: [1, 'the event stream ended'], left: 0 });
});

test('a deadline that falls with the idle timeout is the deadline', async () => {
  const quiet = [{ kind: 'event', data: 'a', afterMs: 0 }];
  expect((await scripted(quiet, { timeoutMs: 300, idleTimeoutMs: 300 })).end).toEqual([10, 'the request timed out after 300 ms']);
  expect((await scripted(quiet, { timeoutMs: 600, idleTimeoutMs: 300 })).end).toEqual([10, 'nothing arrived for 300 ms']);
});

test('only an HTTP event or byte stream, or an upload, takes a deadline', () => {
  const only = 'only an HTTP event or byte stream, or an upload, takes a timeout';
  expect(timeoutRefusal({ stream: true, timeoutMs: 1000, url: URL_ })).toBeNull();
  expect(timeoutRefusal({ stream: true, timeoutMs: 1000, url: '/events' })).toBeNull();
  expect(timeoutRefusal({ stream: true, timeoutMs: 1000, url: 'wss://api.castle.test/live' })).toBe(only);
  expect(timeoutRefusal({ stream: true, longPoll: {}, timeoutMs: 1000, url: URL_ })).toBe(only);
  expect(timeoutRefusal({ stream: true, upload: true, timeoutMs: 1000, url: URL_ })).toBeNull();
});

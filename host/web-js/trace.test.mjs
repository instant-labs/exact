import { test } from 'bun:test';
import assert from 'node:assert/strict';
import { flushTrace, installTrace, markPoint, measureSpan, recordSpan } from './trace.js';

test('measureSpan records Chrome DevTools Extensibility track entry and returns callback value', () => {
  flushTrace();
  const calls = [];
  let t = 10;
  const fakePerf = {
    now: () => (t += 5),
    measure: (name, options) => calls.push({ name, options }),
    mark: () => {},
  };

  const result = measureSpan('commit', () => 42, {
    track: 'Commits',
    color: 'primary',
    properties: { reason: 'click', dirty: 3 },
    performance: fakePerf,
  });

  assert.equal(result, 42);
  assert.equal(calls.length, 1);
  assert.equal(calls[0].name, 'commit');
  assert.deepEqual(calls[0].options, {
    start: 15,
    end: 20,
    detail: {
      devtools: {
        dataType: 'track-entry',
        track: 'Commits',
        trackGroup: 'Exact Runtime',
        color: 'primary',
        properties: [['reason', 'click'], ['dirty', '3']],
      },
    },
  });

  const flushed = flushTrace();
  assert.equal(flushed.spans.length, 1);
  assert.equal(flushed.spans[0].name, 'commit');
  assert.equal(flushed.spans[0].duration, 5);
  assert.equal(flushed.spans[0].track, 'Commits');
  assert.deepEqual(flushed.spans[0].properties, [['reason', 'click'], ['dirty', '3']]);
  assert.deepEqual(flushTrace(), { spans: [], marks: [] });
});

test('measureSpan records span even when callback throws and supports explicit start/end', () => {
  flushTrace();
  let t = 100;
  const fakePerf = { now: () => (t += 2), measure: () => {}, mark: () => {} };

  assert.throws(() => {
    measureSpan('failing', () => { throw new Error('boom'); }, { performance: fakePerf });
  }, /boom/);

  const explicit = measureSpan('hydrate', 12, 27.5, { track: 'Mount', performance: fakePerf });
  assert.equal(explicit.duration, 15.5);

  const { spans } = flushTrace();
  assert.equal(spans.length, 2);
  assert.equal(spans[0].name, 'failing');
  assert.equal(spans[0].duration, 2);
  assert.equal(spans[1].name, 'hydrate');
  assert.equal(spans[1].start, 12);
  assert.equal(spans[1].end, 27.5);
});

test('measureSpan and markPoint fall back cleanly on Safari-style User Timing rejection', () => {
  flushTrace();
  const measureCalls = [];
  const markCalls = [];
  const safariPerf = {
    now: () => 50,
    measure: (name, options) => {
      measureCalls.push({ name, options });
      if (options && 'detail' in options) {
        throw new TypeError('detail is not supported');
      }
    },
    mark: (name, options) => {
      markCalls.push({ name, options });
      if (options !== undefined) {
        throw new TypeError('mark options not supported');
      }
    },
  };

  recordSpan('adopt', 10, 22, { track: 'Mount', properties: { nodes: 14 }, performance: safariPerf });
  markPoint('first-commit', { route: '/home' }, 'secondary', { performance: safariPerf });

  assert.equal(measureCalls.length, 2);
  assert.ok('detail' in measureCalls[0].options);
  assert.deepEqual(measureCalls[1], { name: 'adopt', options: { start: 10, end: 22 } });

  assert.equal(markCalls.length, 2);
  assert.ok(markCalls[0].options?.detail?.devtools?.dataType === 'marker');
  assert.deepEqual(markCalls[1], { name: 'first-commit', options: undefined });

  const { spans, marks } = flushTrace();
  assert.equal(spans.length, 1);
  assert.equal(marks.length, 1);
  assert.equal(marks[0].name, 'first-commit');
  assert.equal(marks[0].time, 50);
  assert.equal(marks[0].color, 'secondary');
  assert.deepEqual(marks[0].properties, [['route', '/home']]);
});

test('installTrace wires globalThis.__exactTrace and globalThis.__exactTraceHooks', () => {
  flushTrace();
  const { trace, hooks } = installTrace();
  assert.equal(globalThis.__exactTrace, trace);
  assert.equal(globalThis.__exactTraceHooks, hooks);

  const fakePerf = { now: () => 7, measure: () => {}, mark: () => {} };
  hooks.span('event', 1, 4, { track: 'Events', performance: fakePerf });
  hooks.mark('route-ready', [['route', '/']], 'tertiary', { performance: fakePerf });

  assert.equal(trace.spans.length, 1);
  assert.equal(trace.marks.length, 1);

  const drained = trace.flush();
  assert.equal(drained.spans.length, 1);
  assert.equal(drained.marks.length, 1);
  assert.equal(trace.spans.length, 0);
  assert.equal(trace.marks.length, 0);
});

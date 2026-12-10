import { describe, expect, test } from 'bun:test';
import { engineTests } from '../../scripts/coverage.mjs';
import {
  checkAdoptionProperties,
  evaluateProperties,
  parseContractProperties,
  runBrowserDifftest,
} from './browser-difftest.mjs';

const VALID_PROPERTIES = `
always "counter and list bounds"
  count >= 0
  count is whole
  doubled >= 0
  active in [true, false]
  itemCount >= 2

never refuses inc, toggle, pushItem

expect slots.count == 2
expect derives.doubled == 4
expect dom.rowCount == 3
expect dom.bannerText == "inactive"
`;

describe('browser-difftest property parser and evaluator', () => {
  test('parses always, never refuses, and expect assertions and verifies valid traces', () => {
    const props = parseContractProperties(`
always "monotone counter"
  count >= 0
  count is whole
  done stays true
  only writes count, done

never refuses step
expect slots.count == 2
`);
    expect(props.length).toBe(3);
    const history = [
      { label: 'boot', slots: { count: 0, done: false }, derives: {}, dom: {}, ran: [] },
      { label: 'step 1', slots: { count: 1, done: true }, derives: {}, dom: {}, ran: [{ kind: 'action', name: 'step', outcome: 'ok' }] },
      { label: 'step 2', slots: { count: 2, done: true }, derives: {}, dom: {}, ran: [{ kind: 'action', name: 'step', outcome: 'ok' }] },
    ];
    const report = evaluateProperties(props, history);
    expect(report.passed).toBe(true);
    expect(report.checked).toBeGreaterThan(0);
    expect(report.failures).toEqual([]);
  });

  test('catches violated always, stays, only writes, never refuses, and expect assertions', () => {
    const props = parseContractProperties(`
always "strict bounds"
  count <= 1
  done stays true
  only writes count

never refuses step
expect slots.count == 1
`);
    const history = [
      { label: 'boot', slots: { count: 0, done: true }, derives: {}, dom: {}, ran: [] },
      { label: 'step 1', slots: { count: 2, done: false }, derives: {}, dom: {}, ran: [{ kind: 'action', name: 'step', outcome: 'refused' }] },
    ];
    const report = evaluateProperties(props, history);
    expect(report.passed).toBe(false);
    expect(report.failures.length).toBe(5);
  });

  test('checkAdoptionProperties flags adopted vs fresh divergence', () => {
    const props = parseContractProperties('always "ok"\n  count >= 0\n');
    const res = checkAdoptionProperties({
      properties: props,
      adoptedHistory: [{ label: 'boot', slots: { count: 0 }, derives: {}, dom: { html: '<div>0</div>' } }],
      freshHistory: [{ label: 'boot', slots: { count: 0 }, derives: {}, dom: { html: '<div>1</div>' } }],
    });
    expect(res.passed).toBe(false);
    expect(res.parityDiffs.length).toBe(1);
  });
});

const browserTest = await engineTests(['chromium', 'webkit']);

for (const engine of ['chromium', 'webkit']) {
  browserTest[engine](`${engine}: Contract always/expect properties pass identically on served-and-adopted vs fresh renders`, async () => {
    const result = await runBrowserDifftest({
      engine,
      propertySource: VALID_PROPERTIES,
    });
    expect(result.parityDiffs).toEqual([]);
    expect(result.adoptedReport.failures).toEqual([]);
    expect(result.freshReport.failures).toEqual([]);
    expect(result.adoptedReport.checked).toBeGreaterThan(20);
    expect(result.freshReport.checked).toBe(result.adoptedReport.checked);
    expect(result.passed).toBe(true);
  }, 60_000);
}

browserTest.chromium('chromium: catches violated Contract always and expect assertions in both served-and-adopted and fresh realms', async () => {
  const violated = `
always "impossible ceiling"
  count <= 1

expect slots.count == 999
`;
  const result = await runBrowserDifftest({
    engine: 'chromium',
    propertySource: violated,
  });
  expect(result.parityDiffs).toEqual([]);
  expect(result.passed).toBe(false);
  expect(result.adoptedReport.passed).toBe(false);
  expect(result.freshReport.passed).toBe(false);
  expect(result.adoptedReport.failures.some(f => f.property === 'impossible ceiling')).toBe(true);
  expect(result.adoptedReport.failures.some(f => f.property === 'expect slots.count == 999')).toBe(true);
  expect(result.freshReport.failures.length).toBe(result.adoptedReport.failures.length);
}, 60_000);

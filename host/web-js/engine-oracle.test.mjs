import { describe, expect, test } from 'bun:test';
import { engineTests } from '../../scripts/coverage.mjs';
import {
  DEFAULT_THRESHOLDS,
  analyzeTraceEvents,
  evaluateEngineMetrics,
  runEngineOracleSelfTest,
} from './engine-oracle.mjs';

describe('engine-oracle trace analyzer and evaluator', () => {
  test('detects forced synchronous layouts from stackTrace or script-nested Layout events', () => {
    const clean = analyzeTraceEvents([
      { name: 'EvaluateScript', ph: 'X', pid: 1, tid: 1, ts: 1000, dur: 500 },
      { name: 'UpdateLayoutTree', ph: 'X', pid: 1, tid: 1, ts: 2000, dur: 400 },
      { name: 'Layout', ph: 'X', pid: 1, tid: 1, ts: 2500, dur: 300 },
      { name: 'v8.compile', ph: 'X', pid: 1, tid: 1, ts: 500, dur: 200 },
    ]);
    expect(clean.forcedLayouts).toBe(0);
    expect(clean.updateLayoutTreeCount).toBe(1);
    expect(clean.v8CompileCount).toBe(1);

    const thrashing = analyzeTraceEvents([
      { name: 'EvaluateScript', ph: 'X', pid: 1, tid: 1, ts: 1000, dur: 5000 },
      { name: 'Layout', ph: 'X', pid: 1, tid: 1, ts: 1500, dur: 200, args: { beginData: { stackTrace: [{ functionName: 'bad' }] } } },
    ]);
    expect(thrashing.forcedLayouts).toBe(1);
  });

  test('evaluateEngineMetrics enforces every threshold and names failed checks', () => {
    const ok = evaluateEngineMetrics({
      forcedLayouts: 0,
      updateLayoutTreeMaxMs: 2,
      v8CompileMaxMs: 3,
      maxLoafMs: 0,
      unloadBlockers: 0,
      shapeMutations: 0,
      v8Probe: { available: true, mapDeopts: 0 },
    }, DEFAULT_THRESHOLDS);
    expect(ok.passed).toBe(true);
    expect(ok.failedChecks).toEqual([]);

    const bad = evaluateEngineMetrics({
      forcedLayouts: 3,
      updateLayoutTreeMaxMs: 250,
      v8CompileMaxMs: 300,
      maxLoafMs: 150,
      unloadBlockers: 1,
      shapeMutations: 2,
      v8Probe: { available: true, mapDeopts: 1 },
    }, DEFAULT_THRESHOLDS);
    expect(bad.passed).toBe(false);
    expect(bad.failedChecks).toEqual([
      'forcedLayouts',
      'updateLayoutTreeMaxMs',
      'v8CompileMaxMs',
      'maxLoafMs',
      'unloadBlockers',
      'shapeMutations',
      'v8MapDeopts',
    ]);
  });
});

const browserTest = await engineTests(['chromium']);

browserTest.chromium('chromium CDP engine oracle: clean baseline passes and every planted defect is caught', async () => {
  const report = await runEngineOracleSelfTest();
  expect(report.missed).toEqual([]);
  expect(report.passed).toBe(true);

  const byId = Object.fromEntries(report.detection.map(d => [d.id, d]));
  expect(byId.baseline.ok).toBe(true);
  expect(byId.baseline.caught).toBe(false);
  expect(byId.baseline.metrics.forcedLayouts).toBe(0);
  expect(byId.baseline.metrics.shapeMutations).toBe(0);
  expect(byId.baseline.metrics.unloadBlockers).toBe(0);

  expect(byId['defect-forced-layout'].ok).toBe(true);
  expect(byId['defect-forced-layout'].caught).toBe(true);
  expect(byId['defect-forced-layout'].failedChecks).toContain('forcedLayouts');
  expect(byId['defect-forced-layout'].metrics.forcedLayouts).toBeGreaterThan(0);

  expect(byId['defect-delete-shape'].ok).toBe(true);
  expect(byId['defect-delete-shape'].caught).toBe(true);
  expect(byId['defect-delete-shape'].failedChecks).toContain('shapeMutations');
  expect(byId['defect-delete-shape'].metrics.shapeMutations).toBeGreaterThan(0);

  expect(byId['defect-unload-bfcache'].ok).toBe(true);
  expect(byId['defect-unload-bfcache'].caught).toBe(true);
  expect(byId['defect-unload-bfcache'].failedChecks).toContain('unloadBlockers');
  expect(byId['defect-unload-bfcache'].metrics.unloadBlockers).toBeGreaterThan(0);
}, 60_000);

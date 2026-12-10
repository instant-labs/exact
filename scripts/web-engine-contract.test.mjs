import { describe, expect, test } from 'bun:test';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import {
  CONTRACT_DOC,
  REQUIRED_BINDINGS,
  check,
  measure,
  parseContract,
  stripCssComments,
  stripJsComments,
  verify,
} from './web-engine-contract.mjs';

const ROOT = resolve(import.meta.dir, '..');

function stageFixture() {
  const dir = mkdtempSync(join(tmpdir(), 'exact-web-contract-'));
  const files = [
    CONTRACT_DOC,
    'host/web/neutral.css',
    'host/web/http-body.js',
    'host/web/engagement.js',
    'host/web/wasm/boot.js',
    'host/web-js/rt.js',
    'host/web-js/mount.js',
    'host/web-js/commit-phase.js',
    'host/web-js/read-mask.js',
    'host/web-js/paint.js',
    'host/web-js/yield.js',
    'host/web-js/shape.js',
    'host/web-js/persist.js',
    'host/web-js/src/rows.rs',
    'host/web-js/src/code.rs',
    'host/web-js/src/emit.rs',
    'host/web-js/src/regions.rs',
  ];
  for (const rel of files) {
    const dest = join(dir, rel);
    mkdirSync(dirname(dest), { recursive: true });
    cpSync(join(ROOT, rel), dest);
  }
  return dir;
}

describe('web-engine-contract verifier', () => {
  test('repository passes all Binds invariants in docs/web-engine-contract.md', () => {
    const lines = [];
    const status = check({ root: ROOT, report: l => lines.push(l) });
    expect(status).toBe(0);
    for (const key of REQUIRED_BINDINGS) {
      expect(lines.some(l => l.startsWith(`${key}:`))).toBe(true);
    }
  });

  test('parseContract extracts every required invariant and rejects missing Binds', () => {
    const md = readFileSync(join(ROOT, CONTRACT_DOC), 'utf8');
    const parsed = parseContract(md);
    for (const key of REQUIRED_BINDINGS) {
      expect(parsed.bindings.has(key)).toBe(true);
    }
    expect(() => parseContract('# Empty\nNo bindings here.\n')).toThrow();
    expect(() => parseContract('Binds: `foo = 1`.\n')).toThrow();
  });

  test('stripCssComments and stripJsComments ignore commented-out violations', () => {
    expect(stripCssComments('/* :has(.foo) [style*="x"] */\n.ok {}')).not.toContain(':has(');
    expect(stripJsComments('// delete state.x;\n/* window.addEventListener("unload", f) */\nconst ok = 1;')).not.toContain('delete');
  });

  test('fails closed when a required binding is removed from docs/web-engine-contract.md', () => {
    const md = readFileSync(join(ROOT, CONTRACT_DOC), 'utf8').replace('`bfcache.unload-listeners = 0`, ', '');
    const contract = parseContract(md);
    const measured = measure(ROOT);
    const res = verify(contract, measured);
    expect(res.status).toBe(1);
    expect(res.failed).toContain('bfcache.unload-listeners');
  });

  test('catches delete on hot-path state objects in host/web-js/rt.js', () => {
    const dir = stageFixture();
    try {
      const rtPath = join(dir, 'host/web-js/rt.js');
      writeFileSync(rtPath, readFileSync(rtPath, 'utf8') + '\nfunction bad(s) { delete s.v; }\n');
      const lines = [];
      expect(check({ root: dir, report: l => lines.push(l) })).toBe(1);
      expect(lines.some(l => l.startsWith('shapes.runtime-state-delete: 1 = 0 (FAIL)'))).toBe(true);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test('catches unload listener regressions in host/web-js/', () => {
    const dir = stageFixture();
    try {
      const p = join(dir, 'host/web-js/yield.js');
      writeFileSync(p, readFileSync(p, 'utf8') + "\nwindow.addEventListener('unload', () => {});\n");
      const lines = [];
      expect(check({ root: dir, report: l => lines.push(l) })).toBe(1);
      expect(lines.some(l => l.startsWith('bfcache.unload-listeners: 1 = 0 (FAIL)'))).toBe(true);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test('catches new [style*=] and :has() selectors and unlowered ratchets in neutral.css', () => {
    const dir = stageFixture();
    try {
      const cssPath = join(dir, 'host/web/neutral.css');
      const orig = readFileSync(cssPath, 'utf8');
      writeFileSync(cssPath, orig + '\n#exact-root [style*="color"]:has(.extra) { color: red; }\n');
      const growLines = [];
      expect(check({ root: dir, report: l => growLines.push(l) })).toBe(1);
      expect(growLines.some(l => l.includes('base-sheet.style-attr-selectors:') && l.includes('GREW'))).toBe(true);
      expect(growLines.some(l => l.includes('base-sheet.has-selectors:') && l.includes('GREW'))).toBe(true);

      writeFileSync(cssPath, '#exact-root { display: block; }\n');
      const lowerLines = [];
      expect(check({ root: dir, report: l => lowerLines.push(l) })).toBe(1);
      expect(lowerLines.some(l => l.includes('base-sheet.style-attr-selectors: 0 /') && l.includes('lower bound'))).toBe(true);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test('catches broken commit-phase ordering in host/web-js/commit-phase.js', () => {
    const dir = stageFixture();
    try {
      const cpPath = join(dir, 'host/web-js/commit-phase.js');
      writeFileSync(
        cpPath,
        readFileSync(cpPath, 'utf8')
          .replace('PHASE_WRITE = 1', 'PHASE_WRITE = 3')
          .replace('PHASE_POST_MEASURE = 3', 'PHASE_POST_MEASURE = 1'),
      );
      const lines = [];
      expect(check({ root: dir, report: l => lines.push(l) })).toBe(1);
      expect(lines.some(l => l.startsWith('commit.ordered-phases: 0 = 1 (FAIL)'))).toBe(true);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });
});

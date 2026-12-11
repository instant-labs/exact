import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, '..', '..');

const BASE_SHEETS = [
  'host/web/index.html',
  'host/web/neutral.css',
];

test('base sheets contain zero [style*= or [style$= attribute selectors', () => {
  for (const rel of BASE_SHEETS) {
    const text = readFileSync(resolve(repoRoot, rel), 'utf8');
    const matches = text.match(/\[style[*$]=/g) ?? [];
    assert.deepEqual(
      matches,
      [],
      `${rel} must not match inline style attribute text via [style*= or [style$=`,
    );
  }
});

test('companion runtime JS modules contain zero [style*= or [style$= selectors', () => {
  const runtimeFiles = [
    'host/web/input-glue.js',
    'host/web/motion-glue.js',
    'host/web/presence-glue.js',
    'host/web/navigation/motion.js',
    'host/web/navigation/symbol.js',
    'host/web/navigation/type.js',
    'host/web/gpu-children.js',
    'host/web/menu-rows.js',
    'host/web/look.mjs',
    'host/web-js/agent.js',
    'host/web-js/conform-cut.mjs',
  ];
  for (const rel of runtimeFiles) {
    const text = readFileSync(resolve(repoRoot, rel), 'utf8');
    const matches = text.match(/\[style[*$]=/g) ?? [];
    assert.deepEqual(
      matches,
      [],
      `${rel} must query data-exact-* attributes rather than [style*= or [style$=`,
    );
  }
});

test('index.html registers non-inheriting @property rules for press and timeline custom properties', () => {
  const html = readFileSync(resolve(repoRoot, 'host/web/index.html'), 'utf8');
  for (const prop of [
    '--exact-press',
    '--exact-press-translate',
    '--exact-press-opacity',
    '--exact-press-opacity-to',
    '--exact-press-background-color',
    '--exact-press-color',
    '--exact-press-haptic',
    '--exact-press-timing',
    '--exact-press-timing-in',
    '--exact-animation-timeline',
    '--exact-animation-play-state',
    '--exact-animation-clock',
    '--exact-drag-timeline',
    '--exact-scroll-timeline',
    '--exact-view-timeline',
    '--exact-layout-transition',
    '--exact-fit',
    '--exact-symbol-effect',
  ]) {
    const pattern = new RegExp(`@property\\s+${prop}\\s*\\{[^}]*inherits:\\s*false`);
    assert.match(html, pattern, `index.html must register ${prop} with inherits: false`);
  }
});

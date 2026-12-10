#!/usr/bin/env bun
// Static verifier for docs/web-engine-contract.md (Chromium Blink/V8 and WebKit WebCore/JSC target invariants).
// Parses `Binds:` lines from the contract document and checks host/web-js/ and host/web/ syntactically.
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { slashRelative } from './paths.mjs';

const ROOT = resolve(import.meta.dir, '..');
export const CONTRACT_DOC = 'docs/web-engine-contract.md';

export const REQUIRED_BINDINGS = [
  'base-sheet.style-attr-selectors',
  'base-sheet.has-selectors',
  'preload.img-decoding-before-src',
  'preload.literal-img-attrs',
  'commit.ordered-phases',
  'commit.rt-uses-pipeline',
  'commit.mount-uses-slice',
  'shapes.runtime-state-delete',
  'shapes.emitted-delete',
  'shapes.positional-records',
  'bfcache.unload-listeners',
  'bfcache.pagehide-lifecycle',
  'bfcache.websocket-abort-teardown',
];

const CORE_SHAPE_RUNTIME_FILES = [
  'host/web-js/rt.js',
  'host/web-js/commit-phase.js',
  'host/web-js/read-mask.js',
  'host/web-js/paint.js',
  'host/web-js/yield.js',
  'host/web-js/shape.js',
];

const EMITTER_RUST_FILES = [
  'host/web-js/src/code.rs',
  'host/web-js/src/emit.rs',
  'host/web-js/src/regions.rs',
];

/** Parse `### \`id\`` sections and their `Binds:` lines from `docs/web-engine-contract.md`. */
export function parseContract(markdown) {
  const sections = new Map();
  const bindings = new Map();
  let current = null;
  for (const rawLine of markdown.split('\n')) {
    const heading = /^###\s+`([a-z0-9-]+)`\s*$/.exec(rawLine.trim());
    if (heading) {
      current = heading[1];
      if (sections.has(current)) throw new Error(`duplicate invariant section: ${current}`);
      sections.set(current, []);
      continue;
    }
    const binds = /^Binds:\s*(.+?)\.?$/.exec(rawLine.trim());
    if (!binds) continue;
    if (!current) throw new Error(`Binds line outside a ### \`<id>\` section: ${rawLine.trim()}`);
    const entries = [...binds[1].matchAll(/`([a-z0-9.-]+)\s*(<=|=)\s*(\d+)`/g)];
    if (!entries.length) throw new Error(`malformed Binds line in ${current}: ${rawLine.trim()}`);
    for (const [, key, op, num] of entries) {
      if (bindings.has(key)) throw new Error(`duplicate binding key: ${key}`);
      const value = Number(num);
      if (!Number.isInteger(value) || value < 0) throw new Error(`invalid numeric bound for ${key}: ${num}`);
      const item = { id: current, key, op, value };
      bindings.set(key, item);
      sections.get(current).push(item);
    }
  }
  if (!bindings.size) throw new Error('no Binds entries found in web engine contract document');
  return { sections, bindings };
}

/** Remove CSS block comments while preserving line count. */
export function stripCssComments(css) {
  return css.replace(/\/\*[\s\S]*?\*\//g, m => m.replace(/[^\n]/g, ' '));
}

/** Remove JS single-line and multi-line comments while preserving line count and string contents. */
export function stripJsComments(source) {
  let out = '';
  let i = 0;
  let quote = '';
  while (i < source.length) {
    const ch = source[i], next = source[i + 1];
    if (quote) {
      out += ch;
      if (ch === '\\' && i + 1 < source.length) { out += next; i += 2; continue; }
      if (ch === quote) quote = '';
      i++;
      continue;
    }
    if (ch === '/' && next === '/') {
      while (i < source.length && source[i] !== '\n') { out += ' '; i++; }
      continue;
    }
    if (ch === '/' && next === '*') {
      out += '  ';
      i += 2;
      while (i < source.length && !(source[i] === '*' && source[i + 1] === '/')) {
        out += source[i] === '\n' ? '\n' : ' ';
        i++;
      }
      if (i < source.length) { out += '  '; i += 2; }
      continue;
    }
    if (ch === '"' || ch === "'" || ch === '`') quote = ch;
    out += ch;
    i++;
  }
  return out;
}

function walkJsFiles(root, dir, acc = []) {
  let entries;
  try { entries = readdirSync(dir); } catch { return acc; }
  for (const name of entries.sort()) {
    if (name === 'node_modules' || name === 'target' || name === 'tests' || name === 'fixtures') continue;
    const full = join(dir, name);
    const st = statSync(full);
    if (st.isDirectory()) { walkJsFiles(root, full, acc); continue; }
    if (!/\.js$/.test(name)) continue;
    if (/\.test\.js$/.test(name)) continue;
    acc.push({ full, rel: slashRelative(root, full) });
  }
  return acc;
}

function findLines(source, regex) {
  const hits = [];
  const lines = source.split('\n');
  for (let i = 0; i < lines.length; i++) {
    if (regex.test(lines[i])) hits.push({ line: i + 1, text: lines[i].trim() });
  }
  return hits;
}

/** Measure all static web-engine contract metrics against `root`. */
export function measure(root = ROOT) {
  const details = {};
  const values = {};

  // 1. Base stylesheet checks (host/web/neutral.css).
  const neutralCssPath = join(root, 'host/web/neutral.css');
  const neutralCss = stripCssComments(readFileSync(neutralCssPath, 'utf8'));
  const styleAttrHits = findLines(neutralCss, /\[style\s*[*$^|~]?=/);
  const hasHits = findLines(neutralCss, /:has\(/);
  values['base-sheet.style-attr-selectors'] = styleAttrHits.length;
  details['base-sheet.style-attr-selectors'] = styleAttrHits.map(h => `host/web/neutral.css:${h.line}`);
  values['base-sheet.has-selectors'] = hasHits.length;
  details['base-sheet.has-selectors'] = hasHits.map(h => `host/web/neutral.css:${h.line}`);

  // 2. Hero <img> preload scanner checks (host/web-js/src/rows.rs).
  const rowsRs = readFileSync(join(root, 'host/web-js/src/rows.rs'), 'utf8');
  const decodingBeforeSrc =
    rowsRs.includes('if element == "img"') &&
    rowsRs.includes('attrs.push(("decoding".into(), decoding.into()))');
  const literalImgAttrs =
    rowsRs.includes('pub(super) fn attributes(') &&
    rowsRs.includes('attrs.push((name.clone(), value.clone()))');
  values['preload.img-decoding-before-src'] = decodingBeforeSrc ? 1 : 0;
  values['preload.literal-img-attrs'] = literalImgAttrs ? 1 : 0;

  // 3. Commit phase ordering checks.
  const commitPhaseJs = stripJsComments(readFileSync(join(root, 'host/web-js/commit-phase.js'), 'utf8'));
  const expectedPhases = [
    ['PHASE_PRE_READ', 0],
    ['PHASE_WRITE', 1],
    ['PHASE_POST_LAYOUT_WRITE', 2],
    ['PHASE_POST_MEASURE', 3],
    ['PHASE_FOCUS_AND_COMMANDS', 4],
    ['PHASE_OBSERVE', 5],
  ];
  const orderedPhases =
    expectedPhases.every(([name, idx]) => new RegExp(`\\b${name}\\s*=\\s*${idx}\\b`).test(commitPhaseJs)) &&
    /\bexport\s+function\s+runCommitPhases\b/.test(commitPhaseJs) &&
    /\bexport\s+function\s+runSlice\b/.test(commitPhaseJs);
  values['commit.ordered-phases'] = orderedPhases ? 1 : 0;

  const rtJs = stripJsComments(readFileSync(join(root, 'host/web-js/rt.js'), 'utf8'));
  const mountJs = stripJsComments(readFileSync(join(root, 'host/web-js/mount.js'), 'utf8'));
  values['commit.rt-uses-pipeline'] = /\brunCommitPhases\s*\(/.test(rtJs) ? 1 : 0;
  values['commit.mount-uses-slice'] = /\brunSlice\s*\(/.test(mountJs) ? 1 : 0;

  // 4. Monomorphic object shapes (zero `delete` property mutation on core runtime/emitted state/rows).
  const deleteOpRe = /\bdelete\s+[A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$]*|\[)/;
  const runtimeDeleteHits = [];
  for (const rel of CORE_SHAPE_RUNTIME_FILES) {
    const cleaned = stripJsComments(readFileSync(join(root, rel), 'utf8'));
    for (const hit of findLines(cleaned, deleteOpRe)) {
      runtimeDeleteHits.push(`${rel}:${hit.line}: ${hit.text}`);
    }
  }
  values['shapes.runtime-state-delete'] = runtimeDeleteHits.length;
  details['shapes.runtime-state-delete'] = runtimeDeleteHits;

  const emittedDeleteHits = [];
  for (const rel of EMITTER_RUST_FILES) {
    const src = readFileSync(join(root, rel), 'utf8');
    // Only check JS string literals emitted by the compiler, not Rust comments/identifiers.
    for (const hit of findLines(src, /"[^"]*\bdelete\s+[A-Za-z_$][\w$]*(?:\.|\[)[^"]*"/)) {
      emittedDeleteHits.push(`${rel}:${hit.line}: ${hit.text}`);
    }
  }
  values['shapes.emitted-delete'] = emittedDeleteHits.length;
  details['shapes.emitted-delete'] = emittedDeleteHits;

  const codeRs = readFileSync(join(root, 'host/web-js/src/code.rs'), 'utf8');
  const positionalRecords =
    codeRs.includes('Opcode::Field =>') &&
    codeRs.includes('format!("{e}[{}]", x.args[0])') &&
    codeRs.includes('Opcode::Record =>');
  values['shapes.positional-records'] = positionalRecords ? 1 : 0;

  // 5. BFCache / PageCache eligibility.
  const jsFiles = [
    ...walkJsFiles(root, join(root, 'host/web-js')),
    ...walkJsFiles(root, join(root, 'host/web')),
  ];
  const unloadHits = [];
  let hasPagehide = false, hasPageshow = false;
  let wsSites = 0, wsWithTeardown = 0;
  const unloadRe = /addEventListener\s*\(\s*['"]unload['"]|\bonunload\s*=(?!=)/;
  for (const { full, rel } of jsFiles) {
    const cleaned = stripJsComments(readFileSync(full, 'utf8'));
    for (const hit of findLines(cleaned, unloadRe)) {
      unloadHits.push(`${rel}:${hit.line}: ${hit.text}`);
    }
    if (/['"]pagehide['"]/.test(cleaned)) hasPagehide = true;
    if (/['"]pageshow['"]/.test(cleaned)) hasPageshow = true;
    if (/\bnew\s+WebSocket\s*\(/.test(cleaned)) {
      wsSites++;
      if (/\baddEventListener\s*\(\s*['"]abort['"]/.test(cleaned) && /\.close\s*\(/.test(cleaned)) {
        wsWithTeardown++;
      }
    }
  }
  values['bfcache.unload-listeners'] = unloadHits.length;
  details['bfcache.unload-listeners'] = unloadHits;
  values['bfcache.pagehide-lifecycle'] = hasPagehide && hasPageshow ? 1 : 0;
  values['bfcache.websocket-abort-teardown'] = wsSites === wsWithTeardown ? 1 : 0;

  return { values, details };
}

/** Compare parsed `docs/web-engine-contract.md` bindings against measured metrics. */
export function verify(contract, measured) {
  const lines = [], failed = [], unlowered = [];
  for (const key of REQUIRED_BINDINGS) {
    if (!contract.bindings.has(key)) {
      failed.push(key);
      lines.push(`${key}: MISSING binding in ${CONTRACT_DOC}`);
    }
  }
  for (const [key, binding] of contract.bindings) {
    if (!(key in measured.values)) {
      failed.push(key);
      lines.push(`${key}: UNKNOWN binding (no static check implemented)`);
      continue;
    }
    const actual = measured.values[key];
    if (binding.op === '=') {
      const ok = actual === binding.value;
      lines.push(`${key}: ${actual} = ${binding.value} (${ok ? 'ok' : 'FAIL'})`);
      if (!ok) {
        failed.push(key);
        for (const d of (measured.details[key] ?? []).slice(0, 10)) lines.push(`  ${d}`);
      }
    } else if (binding.op === '<=') {
      if (actual > binding.value) {
        failed.push(key);
        lines.push(`${key}: ${actual} / ${binding.value} (GREW by ${actual - binding.value})`);
        for (const d of (measured.details[key] ?? []).slice(0, 10)) lines.push(`  ${d}`);
      } else if (actual < binding.value) {
        unlowered.push(key);
        lines.push(`${key}: ${actual} / ${binding.value} (fell by ${binding.value - actual}; lower bound in ${CONTRACT_DOC})`);
      } else {
        lines.push(`${key}: ${actual} / ${binding.value} (ok)`);
      }
    }
  }
  const status = failed.length || unlowered.length ? 1 : 0;
  return { lines, failed, unlowered, status };
}

export function check({ root = ROOT, report = console.log } = {}) {
  const markdown = readFileSync(join(root, CONTRACT_DOC), 'utf8');
  const contract = parseContract(markdown);
  const measured = measure(root);
  const result = verify(contract, measured);
  result.lines.forEach(line => report(line));
  return result.status;
}

if (import.meta.main) {
  const args = process.argv.slice(2);
  if (args.includes('--help')) {
    console.log('Usage: bun scripts/web-engine-contract.mjs\nChecks host/web-js/ and host/web/ against the Binds: invariants in docs/web-engine-contract.md.');
  } else if (args.length) {
    console.error('Unknown option; use --help');
    process.exitCode = 1;
  } else {
    try { process.exitCode = check(); }
    catch (error) { console.error(`web-engine-contract: ${error.message}`); process.exitCode = 1; }
  }
}

// Real-browser strict CSP and zero-write adoption oracle with planted-defect self-test
// (modeled on host/android/reference/oracle.mjs).
import { test, expect } from 'bun:test';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { suiteBrowser } from '../../scripts/agent-launch.mjs';
import { hostFixtureFile } from '../web/tests/glue-fixture.mjs';
import { createDocument } from './dom.js';

const ROOT = resolve(import.meta.dir, '../..');
const BASE_SHEET = readFileSync(resolve(ROOT, 'host/web/index.html'), 'utf8').match(/<style>([\s\S]*?)<\/style>/)[1];
const NEUTRAL_CSS = readFileSync(resolve(ROOT, 'host/web/neutral.css'), 'utf8');
const STATIC_SHEET = '.c_a1b2c3d4{display:flex;flex-direction:column;gap:8px;}.c_e5f60718{display:block;width:320px;height:180px;}';
const HERO_SVG = '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180"><rect width="320" height="180" fill="#2563eb"/></svg>';
const STYLE_ATTR_SELECTOR_RE = /\[style\s*[*^$|~]?=/i;

const styleHash = css => `'sha256-${createHash('sha256').update(css, 'utf8').digest('base64')}'`;

const MONITOR_JS = `
window.__cspOracle = { violations: [], servedStyleAttrs: 0 };
document.addEventListener('securitypolicyviolation', event => {
  window.__cspOracle.violations.push({
    effectiveDirective: event.effectiveDirective || event.violatedDirective || '',
    violatedDirective: event.violatedDirective || '',
    blockedURI: event.blockedURI || '',
    sourceFile: event.sourceFile || '',
    lineNumber: event.lineNumber || 0,
  });
});
`;

function renderServedFixture(variant) {
  const doc = createDocument('');
  const hero = doc.createElement('div');
  hero.setAttribute('class', 'c_a1b2c3d4');
  hero.setAttribute('data-testid', 'hero');
  hero.style.setProperty('color', 'rgb(220, 38, 38)');
  hero.style.setProperty('padding-left', '16px');
  hero.style.setProperty('--exact-tint', '#2563eb');

  const img = doc.createElement('img');
  img.setAttribute('class', 'c_e5f60718');
  img.setAttribute('src', '/hero.svg');
  img.setAttribute('width', '320');
  img.setAttribute('height', '180');
  img.setAttribute('alt', 'Hero');
  hero.append(img);

  const badge = doc.createElement('span');
  badge.setAttribute('data-exact-mk-dim', '');
  badge.setAttribute('data-testid', 'badge');
  badge.append(doc.createTextNode('Exact'));
  hero.append(badge);

  const card = doc.createElement('div');
  card.setAttribute('class', 'c_a1b2c3d4');
  card.setAttribute('data-testid', 'card');
  card.style.setProperty('color', 'rgb(220, 38, 38)');
  card.style.setProperty('padding-left', '16px');
  card.style.setProperty('--exact-tint', '#2563eb');
  card.append(doc.createTextNode('Deduplicated dynamic style'));

  doc.root.append(hero, card);

  let rootHtml = doc.rootHTML();
  if (variant.plantInlineStyleAttr) {
    rootHtml += '<div data-testid="planted" style="color:red">planted</div>';
  }
  const heldHtml = doc.heldHTML();
  const dynMatch = heldHtml.match(/^<style[^>]*>([\s\S]*?)<\/style>$/);
  const dynCss = dynMatch ? dynMatch[1] : '';

  const baseCss = variant.plantStyleSelector
    ? `${BASE_SHEET}\n[style*="color"]{outline:1px solid red;}`
    : BASE_SHEET;

  const styleTexts = [baseCss, STATIC_SHEET];
  if (dynCss) styleTexts.push(dynCss);
  const hashes = styleTexts.map(styleHash).join(' ');
  const csp = `default-src 'self'; script-src 'self'; style-src-elem 'self' ${hashes}; style-src-attr 'none'`;

  const checkpoint = JSON.stringify({ location: `/case/${variant.id}`, answers: [] });
  const html = [
    '<!doctype html><html><head><meta charset="utf-8">',
    '<script src="/monitor.js"></script>',
    '<link rel="stylesheet" href="/neutral.css">',
    `<style data-exact-base>${baseCss}</style>`,
    `<style data-exact-static>${STATIC_SHEET}</style>`,
    heldHtml,
    `<script type="application/vnd.exact.checkpoint">${checkpoint}</script>`,
    '</head><body>',
    `<div id="exact-root">${rootHtml}</div>`,
    `<script type="module" src="/boot/${variant.id}.js"></script>`,
    '</body></html>',
  ].join('\n');

  return { html, csp, styleTexts: [baseCss, NEUTRAL_CSS, STATIC_SHEET, dynCss] };
}

function bootModuleSource(variant) {
  return `
import '/host/web-js/page-checkpoint.js';
import * as rt from '/host/web-js/rt.js';

const root = document.getElementById('exact-root');
const oracle = window.__cspOracle;
oracle.servedStyleAttrs = document.querySelectorAll('[style]').length;

const mutations = [];
const observer = new MutationObserver(records => {
  for (const record of records) {
    if (record.target === root && record.type === 'attributes' && record.attributeName === 'data-boot-ms') {
      continue;
    }
    mutations.push({
      type: record.type,
      target: record.target.nodeType === 1 ? record.target.localName : '#text',
      attributeName: record.attributeName,
    });
  }
});
observer.observe(root, { attributes: true, childList: true, characterData: true, subtree: true });

let mountError = null;
try {
  const colorSig = rt.sig('rgb(220, 38, 38)');
  const padSig = rt.sig('16px');
  const tintSig = rt.sig('#2563eb');
  rt.mount(p => {
    const hero = rt.h(p, 'div', 'c_a1b2c3d4', { 'data-testid': 'hero' }, 0);
    rt.S(hero, 'color', '', colorSig);
    rt.S(hero, 'padding-left', '', padSig);
    rt.S(hero, '--exact-tint', '', tintSig);
    rt.h(hero, 'img', 'c_e5f60718', { src: '/hero.svg', width: '320', height: '180', alt: 'Hero' }, 0);
    rt.h(hero, 'span', 0, { 'data-exact-mk-dim': '', 'data-testid': 'badge' }, 'Exact');
    const card = rt.h(p, 'div', 'c_a1b2c3d4', { 'data-testid': 'card' }, 'Deduplicated dynamic style');
    rt.S(card, 'color', '', colorSig);
    rt.S(card, 'padding-left', '', padSig);
    rt.S(card, '--exact-tint', '', tintSig);
  });
} catch (error) {
  mountError = String(error?.message ?? error);
}

// Exercise Constructable CSSStyleSheet under strict style-src-elem + style-src-attr 'none'.
const runtimeSheet = new CSSStyleSheet();
runtimeSheet.replaceSync('[data-testid="badge"]{letter-spacing:1px;}');
document.adoptedStyleSheets = [...document.adoptedStyleSheets, runtimeSheet];

${variant.plantRawStyleTag ? `
const raw = document.createElement('style');
raw.textContent = '[data-testid="card"]{opacity:0.5;}';
document.head.appendChild(raw);
` : ''}

const nextTask = () => new Promise(resolve => {
  const { port1, port2 } = new MessageChannel();
  port1.onmessage = () => { port1.close(); port2.close(); resolve(); };
  port2.postMessage(null);
});
await new Promise(resolve => requestAnimationFrame(() => resolve()));
await nextTask();
await nextTask();
observer.disconnect();

const heroEl = document.querySelector('[data-testid="hero"]');
const badgeEl = document.querySelector('[data-testid="badge"]');
const heroStyle = heroEl ? getComputedStyle(heroEl) : null;
const badgeStyle = badgeEl ? getComputedStyle(badgeEl) : null;

window.__cspOracleReport = {
  adopted: rt.Adopted,
  mountError,
  violations: oracle.violations,
  servedStyleAttrs: oracle.servedStyleAttrs,
  afterStyleAttrs: document.querySelectorAll('[style]').length,
  adoptionMutations: mutations,
  computed: {
    color: heroStyle?.color ?? '',
    paddingLeft: heroStyle?.paddingLeft ?? '',
    display: heroStyle?.display ?? '',
    letterSpacing: badgeStyle?.letterSpacing ?? '',
  },
};
`;
}

const VARIANTS = [
  {
    id: 'clean',
    expect: 'pass',
    expectedDefects: [],
  },
  {
    id: 'defect-inline-style-attr',
    expect: 'fail',
    plantInlineStyleAttr: true,
    expectedDefects: ['csp-violation:style-src-attr', 'inline-style-attr'],
  },
  {
    id: 'defect-raw-style-tag',
    expect: 'fail',
    plantRawStyleTag: true,
    expectedDefects: ['csp-violation:style-src-elem'],
  },
  {
    id: 'defect-style-selector',
    expect: 'fail',
    plantStyleSelector: true,
    expectedDefects: ['style-attr-selector'],
  },
];

function evaluateAudit(variant, styleTexts, report) {
  const defects = [];
  for (const v of report.violations) {
    defects.push(`csp-violation:${v.effectiveDirective || v.violatedDirective || 'unknown'}`);
  }
  if (report.servedStyleAttrs > 0 || report.afterStyleAttrs > 0) {
    defects.push('inline-style-attr');
  }
  if (!variant.plantInlineStyleAttr && (!report.adopted || report.adoptionMutations.length > 0)) {
    defects.push('adoption-write');
  }
  if (styleTexts.some(css => STYLE_ATTR_SELECTOR_RE.test(css))) {
    defects.push('style-attr-selector');
  }
  if (report.mountError) {
    defects.push(`mount-error:${report.mountError}`);
  }
  return {
    id: variant.id,
    passed: defects.length === 0,
    defects: [...new Set(defects)],
    report,
  };
}

test('strict CSP and zero-write adoption oracle passes clean pages and catches every planted defect in Chromium', async () => {
  const variantsById = new Map(VARIANTS.map(v => [v.id, v]));
  const renderedById = new Map(VARIANTS.map(v => [v.id, renderServedFixture(v)]));

  const server = Bun.serve({
    hostname: '127.0.0.1',
    port: 0,
    fetch(request) {
      const path = new URL(request.url).pathname;
      if (path === '/favicon.ico') return new Response(null, { status: 204 });
      if (path === '/monitor.js') {
        return new Response(MONITOR_JS, { headers: { 'content-type': 'text/javascript; charset=utf-8' } });
      }
      if (path === '/neutral.css') {
        return new Response(NEUTRAL_CSS, { headers: { 'content-type': 'text/css; charset=utf-8' } });
      }
      if (path === '/hero.svg') {
        return new Response(HERO_SVG, { headers: { 'content-type': 'image/svg+xml' } });
      }
      if (path.startsWith('/case/')) {
        const id = path.slice('/case/'.length);
        const rendered = renderedById.get(id);
        if (!rendered) return new Response('Not found', { status: 404 });
        return new Response(rendered.html, {
          headers: {
            'content-type': 'text/html; charset=utf-8',
            'content-security-policy': rendered.csp,
          },
        });
      }
      if (path.startsWith('/boot/') && path.endsWith('.js')) {
        const id = path.slice('/boot/'.length, -'.js'.length);
        const variant = variantsById.get(id);
        if (!variant) return new Response('Not found', { status: 404 });
        return new Response(bootModuleSource(variant), {
          headers: { 'content-type': 'text/javascript; charset=utf-8' },
        });
      }
      if (path.endsWith('/names.js')) {
        return new Response('export default [[], [], []]; export const types = [[], [], []]; export const sourceTypes = {};', {
          headers: { 'content-type': 'text/javascript; charset=utf-8' },
        });
      }
      const local = path.startsWith('/host/') ? resolve(ROOT, '.' + path) : resolve(ROOT, 'host', path.slice(1));
      const file = existsSync(local) ? local : resolve(ROOT, 'host/web-js', path.split('/').pop());
      const actual = existsSync(file) ? file : resolve(ROOT, 'host/web', path.split('/').pop());
      if (!existsSync(actual)) return new Response('Not found', { status: 404 });
      return new Response(hostFixtureFile(actual), {
        headers: { 'content-type': path.endsWith('.css') ? 'text/css; charset=utf-8' : 'text/javascript; charset=utf-8' },
      });
    },
  });

  let browser;
  try {
    browser = await suiteBrowser('chromium');
    const results = [];
    for (const variant of VARIANTS) {
      const page = await browser.newPage({ viewport: { width: 800, height: 600 } });
      try {
        await page.goto(`${server.url.origin}/case/${variant.id}`, { waitUntil: 'load' });
        await page.waitForFunction(() => Boolean(window.__cspOracleReport), null, { timeout: 15_000 });
        const report = await page.evaluate(() => window.__cspOracleReport);
        const rendered = renderedById.get(variant.id);
        results.push(evaluateAudit(variant, rendered.styleTexts, report));
      } finally {
        await page.close();
      }
    }

    const clean = results.find(r => r.id === 'clean');
    expect(clean.passed, JSON.stringify(clean, null, 2)).toBe(true);
    expect(clean.report.violations).toEqual([]);
    expect(clean.report.servedStyleAttrs).toBe(0);
    expect(clean.report.afterStyleAttrs).toBe(0);
    expect(clean.report.adopted).toBe(true);
    expect(clean.report.adoptionMutations).toEqual([]);
    expect(clean.report.computed).toEqual({
      color: 'rgb(220, 38, 38)',
      paddingLeft: '16px',
      display: 'flex',
      letterSpacing: '1px',
    });

    // Planted-defect self-test: fail if any planted defect escapes detection.
    const missed = [];
    for (const variant of VARIANTS.filter(v => v.expect === 'fail')) {
      const res = results.find(r => r.id === variant.id);
      const missingCodes = variant.expectedDefects.filter(code => !res.defects.includes(code));
      if (res.passed || missingCodes.length > 0) {
        missed.push({ id: variant.id, passed: res.passed, missingCodes, got: res.defects, report: res.report });
      }
    }
    expect(missed, `Planted defect(s) escaped oracle:\n${JSON.stringify(missed, null, 2)}`).toEqual([]);

    // Verify clearing the last inline style property drops the empty style="" attribute even in Blink.
    const prunePage = await browser.newPage({ viewport: { width: 800, height: 600 } });
    try {
      await prunePage.goto(`${server.url.origin}/case/clean`, { waitUntil: 'load' });
      const attr = await prunePage.evaluate(async () => {
        const rt = await import('/host/web-js/rt.js');
        const e = document.createElement('section');
        rt.css(e, 'color', '', 'rgb(1, 2, 3)', false);
        rt.css(e, 'color', '', null, false);
        return e.getAttribute('style');
      });
      expect(attr).toBeNull();
    } finally {
      await prunePage.close();
    }
  } finally {
    await browser?.close();
    server.stop(true);
  }
}, 60_000);

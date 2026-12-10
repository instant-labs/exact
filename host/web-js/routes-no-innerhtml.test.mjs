import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { resolve, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mountBackShadow } from '../web/navigation/routes.js';

const here = dirname(fileURLToPath(import.meta.url));
const repoRoot = resolve(here, '..', '..');

function makeStubNode(tag, ns = null) {
  const attrs = new Map();
  const children = [];
  return {
    tag,
    ns,
    attrs,
    children,
    textContent: '',
    setAttribute(k, v) { attrs.set(k, String(v)); },
    getAttribute(k) { return attrs.get(k) ?? null; },
    appendChild(child) { children.push(child); return child; },
  };
}

function makeStubDoc() {
  return {
    createElement: tag => makeStubNode(tag),
    createElementNS: (ns, tag) => makeStubNode(tag, ns),
  };
}

test('host/web/navigation/routes.js contains zero innerHTML writes', () => {
  const src = readFileSync(resolve(repoRoot, 'host/web/navigation/routes.js'), 'utf8');
  assert.equal(src.includes('innerHTML'), false, 'routes.js must not reference innerHTML');
});

test('mountBackShadow builds Back button DOM and adopts cached CSSStyleSheet', () => {
  const prevSheet = globalThis.CSSStyleSheet;
  let sheetCount = 0;
  class StubSheet {
    constructor() {
      sheetCount++;
      this.cssText = '';
    }
    replaceSync(css) {
      this.cssText = css;
    }
  }
  globalThis.CSSStyleSheet = StubSheet;
  try {
    const doc = makeStubDoc();
    const shadows = [];
    const makeHeader = () => ({
      ownerDocument: doc,
      attachShadow(opts) {
        assert.deepEqual(opts, { mode: 'open' });
        const shadow = { ...makeStubNode('#shadow'), adoptedStyleSheets: [] };
        shadows.push(shadow);
        return shadow;
      },
    });
    const btn1 = mountBackShadow(makeHeader());
    const btn2 = mountBackShadow(makeHeader());
    assert.equal(sheetCount, 1, 'CSSStyleSheet must be cached across headers');
    assert.equal(shadows[0].adoptedStyleSheets.length, 1);
    assert.equal(shadows[0].adoptedStyleSheets[0], shadows[1].adoptedStyleSheets[0]);
    assert.match(shadows[0].adoptedStyleSheets[0].cssText, /button\{all:unset/);
    assert.equal(btn1.tag, 'button');
    assert.equal(btn1.getAttribute('part'), 'back');
    assert.equal(btn1.getAttribute('type'), 'button');
    assert.equal(btn1.children.length, 2);
    assert.equal(btn1.children[0].tag, 'svg');
    assert.equal(btn1.children[0].ns, 'http://www.w3.org/2000/svg');
    assert.equal(btn1.children[0].children[0].tag, 'path');
    assert.equal(btn1.children[0].children[0].getAttribute('d'), 'M19 12H5m6-6-6 6 6 6');
    assert.equal(btn1.children[1].tag, 'span');
    assert.equal(shadows[0].children.map(c => c.tag).join(','), 'button,slot');
    assert.equal(btn2.tag, 'button');
  } finally {
    globalThis.CSSStyleSheet = prevSheet;
  }
});

test('mountBackShadow falls back to DOM <style> without innerHTML when CSSStyleSheet is absent', () => {
  const prevSheet = globalThis.CSSStyleSheet;
  globalThis.CSSStyleSheet = undefined;
  try {
    const doc = makeStubDoc();
    let shadow;
    const header = {
      ownerDocument: doc,
      attachShadow() {
        shadow = makeStubNode('#shadow');
        return shadow;
      },
    };
    const btn = mountBackShadow(header);
    assert.equal(shadow.children.map(c => c.tag).join(','), 'style,button,slot');
    assert.match(shadow.children[0].textContent, /button\{all:unset/);
    assert.equal(btn.getAttribute('part'), 'back');
  } finally {
    globalThis.CSSStyleSheet = prevSheet;
  }
});

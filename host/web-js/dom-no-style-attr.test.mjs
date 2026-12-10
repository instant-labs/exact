import test from 'node:test';
import assert from 'node:assert/strict';
import { createDocument } from './dom.js';

test('dom.js interns residual inline styles and symbol masks into .xdN classes with zero style attributes', () => {
  const doc = createDocument('');
  const a = doc.createElement('div');
  a.setAttribute('class', 'c3');
  a.style.setProperty('color', 'red');
  const b = doc.createElement('div');
  b.setAttribute('class', 'c5');
  b.style.setProperty('color', 'red');
  const c = doc.createElement('span');
  c.style.setProperty('opacity', '0.5');
  const sym = doc.createElement('img');
  sym.setAttribute('data-symbol-source', 'symbol:star');
  sym.setAttribute('data-symbol-path', 'M0 0h10v10z');
  doc.root.append(a, b, c, sym);

  const rootHtml = doc.rootHTML();
  const heldHtml = doc.heldHTML();

  assert.equal(rootHtml.includes(' style='), false, `rootHTML must not contain style=:\n${rootHtml}`);
  assert.equal(heldHtml.includes(' style='), false, `heldHTML must not contain style=:\n${heldHtml}`);
  assert.match(rootHtml, /class="c3 xd1"/);
  assert.match(rootHtml, /class="c5 xd1"/, 'identical declarations must deduplicate to the same xd class');
  assert.match(rootHtml, /<span class="xd2"><\/span>/);
  assert.match(rootHtml, /class="xd3"/, 'symbol mask style must intern into an xd class');
  assert.match(heldHtml, /^<style data-exact-dyn>/);
  assert.match(heldHtml, /#exact-root#exact-root \.xd1\{color:red;\}/);
  assert.match(heldHtml, /#exact-root#exact-root \.xd2\{opacity:0\.5;\}/);
  assert.match(heldHtml, /#exact-root#exact-root \.xd3\{--exact-symbol-mask:/);
});

test('dom.js emits no <style data-exact-dyn> when no elements have residual styles', () => {
  const doc = createDocument('');
  const div = doc.createElement('div');
  div.setAttribute('class', 'c1');
  doc.root.append(div);

  assert.equal(doc.rootHTML(), '<div class="c1"></div>');
  assert.equal(doc.heldHTML(), '');
});

test('dom.js heroPreload skips images inside data-exact-route-hidden containers', () => {
  const doc = createDocument('');
  const hiddenRoute = doc.createElement('div');
  hiddenRoute.setAttribute('data-exact-route-hidden', '');
  const hiddenImg = doc.createElement('img');
  hiddenImg.setAttribute('src', '/hidden.png');
  hiddenRoute.append(hiddenImg);

  const visibleRoute = doc.createElement('div');
  const visibleImg = doc.createElement('img');
  visibleImg.setAttribute('src', '/visible.png');
  visibleRoute.append(visibleImg);

  doc.root.append(hiddenRoute, visibleRoute);
  const preload = doc.heroPreload();
  assert.match(preload, /href="\/visible\.png"/);
  assert.equal(preload.includes('/hidden.png'), false);
});

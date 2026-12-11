// `openURL(url[, id][, target])` on the JS target (commands.js): a rooted path is the page's own site, opened in this tab
// with "_self" and in a new one by default; a protocol-relative URL is not a rooted path.
import { readFileSync, readdirSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { beforeEach, expect, mock, test } from 'bun:test';

mock.module('./names.js', () => ({ sourceTypes: {} }));
// navigation.js is generated at build: every name the runtime's modules import or pass on from it, each a no-op
// unless it says otherwise.
const here = dirname(fileURLToPath(import.meta.url));
const navigation = {};
for (const file of readdirSync(here).filter((f) => f.endsWith('.js'))) {
  for (const [, names] of readFileSync(join(here, file), 'utf8').matchAll(/(?:import|export)\s*\{([^}]*)\}\s*from\s*["']\.\/navigation\.js["']/g)) {
    for (const name of names.split(',').map((n) => n.trim().split(/\s+as\s+/)[0]).filter(Boolean)) navigation[name] = () => null;
  }
}
// A new tab opens through upstream's `openBlank` (navigation/urls.js), which asks the browser with no opener: here it
// records the URL it is handed.
mock.module('./navigation.js', () => ({ ...navigation, reportTime: () => [0, 0], reportPlace: () => '', declaredScheme: () => false, openBlank: (to) => (opened.push(to), true) }));
const { openURL } = await import('./commands.js');

let assigned, opened, said;
beforeEach(() => {
  assigned = []; opened = []; said = [];
  globalThis.location = { href: 'https://site.test/search?q=acme', assign: (to) => assigned.push(to) };
});
const run = (...args) => openURL((line) => said.push(line), () => false)(...args);

test('a rooted path opens on the page\'s site, in this tab with "_self"', () => {
  run('/get/acme.com?loc=SearchBox', undefined, '_self');
  expect(assigned).toEqual(['https://site.test/get/acme.com?loc=SearchBox']);
  expect(opened).toEqual([]);
});

test('by default, and with "_blank", a rooted path opens in a new tab', () => {
  run('/get/acme.com');
  run('/get/b.com', undefined, '_blank');
  expect(opened).toEqual(['https://site.test/get/acme.com', 'https://site.test/get/b.com']);
  expect(assigned).toEqual([]);
});

test('a protocol-relative URL is no rooted path, and is refused', () => {
  run('//evil.example/x', undefined, '_self');
  run('//evil.example/x');
  expect(assigned).toEqual([]);
  expect(opened).toEqual([]);
  expect(said).toHaveLength(2);
  expect(said.join('\n')).toContain('is not a rooted path or an absolute http or https URL (target="_self")');
});

// router.js asks `documentScrolls` of a plain-window document app's every router change (document-places.js).
import { expect, test } from 'bun:test';
import { documentScrolls } from './document-places.js';

const visit = (id, url, fragment = '') => [id, 'page', url, 'root', [], fragment];

test('a link to another path starts the document over, a new visit or the same one given another path', () => {
  expect(documentScrolls(visit(1, '/learn/guides/a'), visit(2, '/learn/guides/b'), false)).toBe(true);
  expect(documentScrolls(visit(1, '/learn/guides/a'), visit(1, '/faq'), false)).toBe(true);
});

test('a move that changes only the query keeps the place, whether it pushes an entry or replaces one', () => {
  expect(documentScrolls(visit(1, '/?q=acme'), visit(2, '/?q=acmes'), false)).toBe(false);
  expect(documentScrolls(visit(1, '/?q=acme'), visit(1, '/?q=acmes'), false)).toBe(false);
});

test('Back or Forward to another entry puts back its place, a query-only entry included', () => {
  expect(documentScrolls(visit(2, '/learn/guides/b'), visit(1, '/learn/guides/a'), true)).toBe(true);
  expect(documentScrolls(visit(2, '/?q=acmes'), visit(1, '/?q=acme'), true)).toBe(true);
  expect(documentScrolls(visit(1, '/faq', 'top'), visit(1, '/faq', ''), true)).toBe(true);
});

test('a change that leaves the entry as it was moves nothing', () => {
  expect(documentScrolls(visit(1, '/faq'), visit(1, '/faq'), false)).toBe(false);
  expect(documentScrolls(visit(1, '/faq'), visit(1, '/faq'), true)).toBe(false);
});

import { expect, test } from 'bun:test';
import { SHEET_MARK, startPreloads } from './glue.mjs';

// A page that reads storage names in its head what it starts with and otherwise asks for only once its script runs (the
// whole sheet, the page module's host and module), beside the storage modules its first read loads (build.mjs
// `storagePreloads`): on a phone, the Saved page's first row came two round trips after its runtime ran. A page that
// reads no storage names none, so its head does not change. `bun test ./host/web-js/storage-modules.test.mjs`.
test('a page that reads storage names its sheet and its page module in its head, and another page none', () => {
  const line = (f) => `<link rel="modulepreload" href="${f}">\n`;
  expect(startPreloads({ storage: true, native: './native-abc.js', pageModule: true })).toBe(SHEET_MARK + line('./native-abc.js') + line('./modules/index.js'));
  expect(startPreloads({ storage: true, native: false, pageModule: false })).toBe(SHEET_MARK);
  expect(startPreloads({ storage: false, native: './native-abc.js', pageModule: true })).toBe('');
  // Under the names the build gave them (content names, 7ffe182e1): the sheet.
  const renamed = startPreloads({ storage: true, native: false, pageModule: false, named: (f) => f.replace(/\.(css|js)$/, '-0a1b2c3d.$1') });
  expect(renamed).toBe(SHEET_MARK.replace('style.css', 'style-0a1b2c3d.css'));
});

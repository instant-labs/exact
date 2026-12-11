import { expect, test } from 'bun:test';
import { leftOut } from './glue.mjs';

// What a page leaves out of the navigation and input pieces (glue.mjs `leftOut`, build.mjs `unusedOf`):
// `bun test ./host/web-js/left-out.test.mjs`.
const PAGE_MODULE = 'its page module (modules/web/index.js), which hatches go through,';
const FLAG = 'SPLITS\nSHEETS\nBARS\nCLEAR_BARS';

test('a plan with no other writer leaves out what it cannot reach', () => {
  expect(leftOut('navigation.flag', FLAG, null)).toEqual(['SPLITS', 'SHEETS', 'BARS', 'CLEAR_BARS']);
  expect(leftOut('input.flag', 'PRESS_PAINT\nPANS', null)).toEqual(['PRESS_PAINT', 'PANS']);
});

test('a page module keeps every behaviour by default', () => {
  expect(leftOut('navigation.flag', FLAG, PAGE_MODULE)).toEqual([]);
  expect(leftOut('input.flag', 'PRESS_PAINT\nPANS', PAGE_MODULE)).toEqual([]);
});

test('a page module that draws no navigation leaves out what the plan cannot reach, and keeps every input behaviour', () => {
  expect(leftOut('navigation.flag', FLAG, PAGE_MODULE, true)).toEqual(['SPLITS', 'SHEETS', 'BARS', 'CLEAR_BARS']);
  expect(leftOut('navigation.flag', 'SPLITS\nBARS', PAGE_MODULE, true)).not.toContain('SHEETS');
  expect(leftOut('input.flag', 'PRESS_PAINT\nPANS', PAGE_MODULE, true)).toEqual([]);
});

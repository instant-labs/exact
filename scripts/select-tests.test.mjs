import { expect, test } from 'bun:test';
import { selectTests } from './agent-test.mjs';

// Which of a compiled file's tests a run takes (agent-test.mjs `selectTests`): `bun test ./scripts/select-tests.test.mjs`.
const compiled = ['one', 'two', 'three', 'four'].map((name) => ({ name, steps: [] }));
const picked = (options) => selectTests(compiled, options).map(({ name, index }) => [name, index]);

test('every test runs, each with its ordinal, when none is named', () => {
  expect(picked({})).toEqual([['one', 0], ['two', 1], ['three', 2], ['four', 3]]);
});

test('testIndices runs only the tests at those ordinals, in the file\'s order', () => {
  expect(picked({ testIndices: [3, 1] })).toEqual([['two', 1], ['four', 3]]);
  expect(picked({ testIndices: [] })).toEqual([]);
});

test('only narrows by name within the ordinals', () => {
  expect(picked({ only: 'four', testIndices: [1, 3] })).toEqual([['four', 3]]);
  expect(picked({ only: 'four', testIndices: [1] })).toEqual([]);
});

test('an ordinal past the last test runs none and says so', () => {
  expect(() => selectTests(compiled, { testIndices: [1, 4] })).toThrow('test index 4: the file has 4 tests');
  expect(() => selectTests(compiled, { testIndices: [-1] })).toThrow('test index -1: the file has 4 tests');
});

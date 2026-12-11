// navigation/environment.js `placeReporter`: the page launch's seed. A drawn page's launch was its render, so the seed
// its server drew, which its checkpoint names (`data-seed`, host/render/src/deferred.rs `checkpoint`), is the runtime's
// own; any other page draws its own once.
import { expect, test } from 'bun:test';
import { placeReporter } from './navigation/environment.js';

const platform = (checkpoint) => {
  let draws = 0;
  return {
    draws: () => draws,
    document: { querySelector: () => checkpoint ?? null },
    crypto: { getRandomValues: (array) => { draws++; array[0] = 42; return array; } },
    navigator: { language: 'en-US' },
    Intl,
  };
};
const named = (seed) => ({ dataset: { seed }, textContent: '{"location":"/","time":1,"logic":null,"answers":[]}' });
const seedOf = (on) => Number(placeReporter(new URLSearchParams(''), on)().split('\0')[2]);

test('a drawn page takes the seed its checkpoint names, and draws none', () => {
  for (const [seed, value] of [['4294967295', 4294967295], ['0', 0]]) {
    const on = platform(named(seed));
    expect(seedOf(on)).toBe(value);
    expect(on.draws()).toBe(0);
  }
});

test('a page without a seeded checkpoint draws its own, once', () => {
  for (const checkpoint of [
    undefined,
    { dataset: {}, textContent: '{"location":"/","time":1,"logic":null,"answers":[]}' },
    // Only the checkpoint's attribute names the launch's seed, never its text.
    { dataset: {}, textContent: '{"location":"/","seed":7,"time":1,"logic":null,"answers":[]}' },
    named('4294967296'),
    named('-1'),
    named('1.5'),
    named('seven'),
    // `Number` reads each of these as a number; none is the decimal digits a server writes.
    named(''),
    named(' '),
    named('0x10'),
    named('1e2'),
    // A checkpoint with no dataset (not an HTML element).
    { textContent: '{"location":"/","time":1,"logic":null,"answers":[]}' },
  ]) {
    const on = platform(checkpoint);
    const report = placeReporter(new URLSearchParams(''), on);
    expect(Number(report().split('\0')[2])).toBe(42);
    report();
    expect(on.draws()).toBe(1);
  }
});

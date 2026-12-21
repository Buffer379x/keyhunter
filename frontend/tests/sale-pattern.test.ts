import { test } from 'node:test';
import assert from 'node:assert/strict';
import { patternOfSpans, patternText, salePattern } from '../src/features/sale-pattern.ts';
import type { Span } from '../src/features/history-model.ts';

const NOW = new Date(2026, 11, 21, 12).getTime() / 1000;
/** `days` days up to today; `price(back)` for each day back. */
const history = (days: number, price: (back: number) => number | null) => Array.from({ length: days }, (_, index) => price(days - 1 - index));
const sales =
  (starts: number[], low = 2400, usual = 6000, length = 10) =>
  (back: number) =>
    starts.some(start => back <= start && back > start - length) ? low : usual;

test('two lows are named with month and depth, without a next date', () => {
  // 21 Dec 2026: 160 days back is mid July, 35 days back mid November.
  const pattern = salePattern(history(270, sales([160, 35])));
  assert.equal(pattern.kind, 'pattern');
  assert.equal(patternText(pattern, NOW), 'Zuletzt im Juli (−60 %) und im November (−60 %) reduziert. Ein fester Abstand ist daraus noch nicht ablesbar.');
});

test('three lows at similar distances give a rhythm and the next month', () => {
  const pattern = salePattern(history(365, sales([290, 165, 40])));
  assert.ok(pattern.kind === 'pattern');
  assert.deepEqual([pattern.lows.length, pattern.gap, pattern.next], [3, 125, 85]);
  assert.match(patternText(pattern, NOW), /Bisher etwa alle 4 Monate, der nächste Tiefpunkt käme etwa im März 2027\.$/);
  // Overdue: no month in the past.
  assert.match(patternText(salePattern(history(365, sales([330, 230, 130]))), NOW), /wäre bald fällig\.$/);
});

test('irregular lows claim no rhythm', () => {
  const pattern = salePattern(history(365, sales([340, 300, 40])));
  assert.ok(pattern.kind === 'pattern');
  assert.deepEqual([pattern.gap, pattern.next], [null, null]);
  assert.match(patternText(pattern, NOW), /Ein fester Abstand ist nicht erkennbar\.$/);
});

test('a short history, one full of holes or a single low claims nothing', () => {
  assert.deepEqual(salePattern(history(179, sales([100, 40]))), { kind: 'too_little', days: 179 });
  assert.equal(salePattern([...Array.from({ length: 200 }, () => null), ...history(100, sales([60, 20]))]).kind, 'too_little');
  assert.equal(salePattern(history(300, back => (back % 2 ? null : 6000))).kind, 'too_little');
  assert.equal(salePattern([]).kind, 'too_little');
  const single = salePattern(history(300, sales([100])));
  assert.equal(single.kind, 'none');
  assert.match(patternText(single, NOW), /Bisher nur ein Tiefpunkt, im September \(−60 %\)/);
});

test('noise, small discounts, a slow slide and a lasting cut are no sales', () => {
  let seed = 7;
  const random = () => (seed = (seed * 16807) % 2147483647) / 2147483647;
  assert.deepEqual(salePattern(history(365, () => Math.round(3000 * (0.9 + random() * 0.2)))), { kind: 'none', lows: [] });
  assert.deepEqual(salePattern(history(365, sales([200, 100], 5100))), { kind: 'none', lows: [] });
  assert.deepEqual(salePattern(history(365, back => 2000 + back * 8)), { kind: 'none', lows: [] });
  assert.deepEqual(salePattern(history(365, back => (back > 250 ? 7000 : back > 120 ? 4500 : 3000))), { kind: 'none', lows: [] });
});

test('sales are found on both sides of a lasting cut, against the usual price of their time', () => {
  const pattern = salePattern(history(365, back => (sales([280, 60])(back) === 2400 ? (back > 180 ? 3000 : 1500) : back > 180 ? 6000 : 3000)));
  assert.ok(pattern.kind === 'pattern');
  assert.deepEqual(
    pattern.lows.map(low => [low.from, low.depth]),
    [
      [280, 0.5],
      [60, 0.5],
    ],
  );
});

test('a low interrupted for days is one, a running one and one cut by the start do not count', () => {
  const flapping = salePattern(history(300, back => (back === 95 || back === 96 ? 6000 : sales([200, 100])(back))));
  assert.ok(flapping.kind === 'pattern');
  assert.equal(flapping.lows.length, 2);
  assert.equal(salePattern(history(300, sales([299, 100, 4]))).kind, 'none');
  const running = salePattern(history(365, sales([290, 165, 80, 4])));
  assert.ok(running.kind === 'pattern');
  assert.deepEqual([running.lows.length, running.next], [3, null]);
  assert.match(patternText(running, NOW), /Gerade läuft wieder ein Tiefpunkt\.$/);
});

test('spans of the server become the same days', () => {
  const day = 86400;
  const at = (back: number) => NOW - back * day;
  const spans: Span[] = [
    [at(270), at(160), 6000],
    [at(160), at(150), 2400],
    [at(150), at(35), 6000],
    [at(35), at(25), 2400],
    [at(25), NOW, 6000],
  ];
  const pattern = patternOfSpans(spans, NOW);
  assert.ok(pattern.kind === 'pattern');
  assert.deepEqual(
    pattern.lows.map(low => low.from),
    [160, 35],
  );
});

test('a low ends only when the price rises again: a long running one is no third sale', () => {
  for (const [since, running] of [
    [15, true],
    [20, true],
    [24, false],
    [44, false],
  ] as const) {
    const pattern = salePattern(history(365, back => (back <= since ? 5000 : sales([220, 120], 5000, 10000)(back))));
    assert.ok(pattern.kind === 'pattern');
    assert.deepEqual([pattern.lows.length, pattern.running, pattern.next], [2, running, null], `${since}`);
  }
});

test('exactly 20 % below the usual price is a sale, a cent less is none', () => {
  assert.equal(salePattern(history(365, sales([290, 165, 40], 800, 1000))).kind, 'pattern');
  assert.deepEqual(salePattern(history(365, sales([290, 165, 40], 801, 1000))), { kind: 'none', lows: [] });
});

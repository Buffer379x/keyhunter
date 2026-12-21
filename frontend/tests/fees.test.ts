import test from 'node:test';
import assert from 'node:assert/strict';
import { parseFeePercent, formatFeePercent, formatOrderFee, parseOrderFee } from '../src/fees.ts';

test('German decimal input preserves hundredths as integer basis points', () => {
  for (const [input, expected] of [
    ['2,50', 250],
    ['1.01', 101],
    ['0', 0],
    ['100,00', 10000],
    [' 3,2 ', 320],
  ] as const) {
    assert.equal(parseFeePercent(input), expected);
  }
});
test('invalid, negative and excessive precision never silently round into a fee', () => {
  for (const input of ['', '-1', '1,001', '100.01', 'Infinity', '1e2', '2,5.0', 'NaN']) assert.equal(parseFeePercent(input), null);
});
test('saved fee can be edited again without changing its value', () => {
  assert.equal(formatFeePercent(101), '1,01');
  assert.equal(parseFeePercent(formatFeePercent(101)), 101);
});

test('1.6.0: the fee per order is an amount up to 100 €, empty for none', () => {
  assert.deepEqual(['', ' ', '0,99', '1.5', '100', '0'].map(parseOrderFee), [null, null, 99, 150, 10000, 0]);
  assert.deepEqual(['100,01', '1,234', 'x', '-1'].map(parseOrderFee), [undefined, undefined, undefined, undefined]);
  assert.deepEqual([formatOrderFee(99), formatOrderFee(null), formatOrderFee(0)], ['0,99', '', '0,00']);
});

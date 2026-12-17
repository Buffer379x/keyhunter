import test from 'node:test';
import assert from 'node:assert/strict';
import { numericId, parseSelection } from '../src/features/filter-selection.ts';
import { matchesPriority } from '../src/features/wish-priority.ts';

test('1.5.0: read single priorities and platforms, deduplicate arrays and reject invalid ids', () => {
  const priority = (value: unknown): value is 'low' | 'lowest' => value === 'low' || value === 'lowest';
  assert.deepEqual(parseSelection('low', priority), ['low']);
  assert.deepEqual(parseSelection('all', priority), []);
  assert.deepEqual(parseSelection('["lowest","low","lowest",null]', priority), ['lowest', 'low']);
  assert.deepEqual(parseSelection('169', numericId), [169]);
  assert.deepEqual(parseSelection('[169,49,"bad"]', numericId), [169, 49]);
  assert.deepEqual(
    parseSelection('[bad', (value): value is string => typeof value === 'string'),
    [],
  );
  assert.deepEqual(parseSelection(null, numericId), []);
});

test('1.5.0: priority defaults to normal and matches any selected value', () => {
  assert.equal(matchesPriority({}, ['normal']), true);
  assert.equal(matchesPriority({}, ['low', 'lowest']), false);
  assert.equal(matchesPriority({ priority: 'lowest' }, ['low', 'lowest']), true);
  assert.equal(matchesPriority({ priority: 'low' }, []), true);
});

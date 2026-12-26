import test from 'node:test';
import assert from 'node:assert/strict';
import { asked, checking, checkWaits, checkWhat, checkWhen, lively, planLine, refreshText } from '../src/features/check-plan.ts';
import type { Check } from '../src/features/check-plan.ts';

const now = 1_800_000_000;
const check = (patch: Partial<Check> = {}): Check => ({
  id: 1,
  source: 'eneba',
  name: 'Eneba',
  kind: 'product',
  link_id: 7,
  region: 'Turkey',
  at: now + 720,
  running: false,
  requested: false,
  hold: null,
  waits: null,
  checked_at: now - 7200,
  last_error: null,
  ...patch,
});
const line = (...checks: Check[]) => planLine({ now, checks });

test('1.6.3: the line names the next check, what it is and the last one', () => {
  const next = line(check(), check({ checked_at: now - 300, at: now + 9000 }));
  assert.equal(next.when, 'in 12 Min.');
  assert.equal(next.at, now + 720);
  assert.match(next.what, /^Eneba, Preis · /);
  assert.equal(next.last, 'zuletzt vor 5 Min.');
  assert.equal(line(check({ checked_at: null })).last, 'noch nie geprüft');
  assert.equal(line().when, 'keine geplant');
});
test('1.6.3: a requested check counts down, a held or blocked one says why', () => {
  const running = [check({ running: true, at: null, requested: true }), check({ requested: true, at: now })];
  assert.deepEqual([line(...running).when, line(...running).what], ['läuft', 'noch 2 Abfragen']);
  assert.equal(checking({ now, checks: running }), true);
  // Blocked for longer: the request stays first, and the page does not read every 3 s.
  const blocked = [check({ requested: true, waits: 'retry', at: now + 1200 })];
  assert.deepEqual([line(...blocked).when, line(...blocked).what], ['in 20 Min.', 'Eneba macht gerade Pause']);
  assert.equal(checking({ now, checks: blocked }), false);
  assert.equal(lively({ now, checks: blocked }), false);
  assert.equal(lively({ now, checks: [check({ running: true, at: null })] }), true);
  assert.equal(asked({ now, checks: blocked }).length, 1);
  assert.equal(checkWaits(check({ waits: 'budget' })), 'Tagesbudget von Eneba verbraucht');
  assert.deepEqual([line(check({ hold: 'wish', at: null })).when, line(check({ hold: 'wish', at: null })).what], ['Spiel pausiert', '']);
  assert.equal(checkWhen(check({ at: null }), now), 'in mehr als 3 Tagen');
  assert.equal(checkWhat({ kind: 'search', region: null }), 'Suche nach Angeboten');
  assert.equal(checkWhat({ kind: 'product', region: null }), 'Produktdaten');
});
test('1.6.3: "Jetzt prüfen" says how many checks moved to the front', () => {
  assert.equal(refreshText({ queued: 5, recent: 0 }), '5 Abfragen stehen jetzt ganz vorne.');
  assert.equal(refreshText({ queued: 1, recent: 2 }), '1 Abfrage steht jetzt ganz vorne. 2 weitere liefen in den letzten 15 Minuten schon.');
  assert.equal(refreshText({ queued: 0, recent: 3 }), 'In den letzten 15 Minuten wurde schon alles geprüft.');
  assert.match(refreshText({ queued: 0, recent: 0 }), /kein eingeschalteter Shop/);
});

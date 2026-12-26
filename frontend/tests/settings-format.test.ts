import test from 'node:test';
import assert from 'node:assert/strict';
import {
  budgetShare,
  budgetView,
  changeView,
  dateTimeText,
  foundText,
  durationText,
  fetchPill,
  intervalLabel,
  intervalOptions,
  kindText,
  outcomeText,
  outcomeTone,
  parseDailyJobs,
  shopState,
  untilText,
  workerState,
} from '../src/features/settings/format.ts';
import type { FetchBudget, FetchShopStatus } from '../src/api.ts';

const budget = (patch: Partial<FetchBudget> = {}): FetchBudget => ({
  used: 0,
  limit: 100,
  limit_source: 'default',
  demand_per_day: 0,
  pace_seconds: 0,
  next_at: null,
  by_hour: Array.from({ length: 24 }, () => 0),
  ...patch,
});
const shop = (patch: Partial<FetchShopStatus> = {}): FetchShopStatus => ({
  source: 'eneba',
  enabled: true,
  last_success_at: 1000,
  last_error: null,
  paused_until: null,
  budget: budget({ used: 41, limit: 120 }),
  backlog: { due: 5, requested: 2, products: 3, searches: 2 },
  oldest_due_at: 500,
  next_due_at: 2000,
  worker_seen_at: 1990,
  ...patch,
});
const ago = (seconds: number) => `t${seconds}`;

test('interval options keep the current value, also when it is not a preset', () => {
  const options = intervalOptions(8 * 3600);
  assert.equal(options.find(o => o.value === 8 * 3600)?.label, '8 Stunden');
  assert.equal(options.find(o => o.value === 3600)?.label, '1 Stunde');
  assert.equal(options.find(o => o.value === 900)?.label, '15 Minuten');
  const odd = intervalOptions(5 * 3600);
  assert.deepEqual(
    odd.map(o => o.value),
    [...odd.map(o => o.value)].sort((a, b) => a - b),
  );
  assert.equal(odd.find(o => o.value === 5 * 3600)?.label, '5 Stunden');
  assert.equal(new Set(odd.map(o => o.value)).size, odd.length);
});

test('shop state says what is wrong, paused and disabled come first', () => {
  assert.deepEqual(shopState(shop({ enabled: false }), 2000, ago), { tone: 'off', text: 'Deaktiviert' });
  assert.equal(shopState(shop({ paused_until: 3000 }), 2000, ago).tone, 'warn');
  assert.equal(shopState(shop({ paused_until: 1500 }), 2000, ago).tone, 'ok');
  assert.equal(shopState(shop({ last_error: 'network' }), 2000, ago).tone, 'error');
  assert.equal(shopState(shop({ last_success_at: null }), 2000, ago).text, 'Aktiv · noch kein Abruf');
  assert.equal(shopState(shop(), 2000, ago).text, 'Aktiv · letzter Abruf t1000');
});

test('worker is stalled after five minutes without heartbeat', () => {
  assert.equal(workerState(shop({ worker_seen_at: 1990 }), 2000, ago).text, 'Läuft');
  assert.equal(workerState(shop({ worker_seen_at: 1000 }), 1200, ago).tone, 'ok');
  assert.equal(workerState(shop({ worker_seen_at: 1000 }), 1400, ago).tone, 'error');
  assert.equal(workerState(shop({ worker_seen_at: null }), 2000, ago).tone, 'off');
  assert.equal(workerState(shop({ enabled: false }), 2000, ago).tone, 'off');
});

test('daily jobs accept whole numbers from 20 to 2000 only', () => {
  assert.equal(parseDailyJobs('500'), 500);
  assert.equal(parseDailyJobs(' 1.200 '), 1200);
  assert.equal(parseDailyJobs('20'), 20);
  assert.equal(parseDailyJobs('2000'), 2000);
  for (const bad of ['', '19', '2001', '12,5', 'abc', '-40', '100000']) assert.equal(parseDailyJobs(bad), null, bad);
});

test('budget view places the demand marker and says when the limit is too low', () => {
  const plain = budgetView(budget({ used: 41, limit: 120 }));
  assert.deepEqual({ demand: plain.demand, marker: plain.demandShare, pace: plain.pace, over: plain.over }, { demand: 0, marker: 0, pace: null, over: false });
  const enough = budgetView(budget({ used: 412, limit: 500, demand_per_day: 469.2, pace_seconds: 172, limit_source: 'setting' }));
  assert.deepEqual(
    { demand: enough.demand, marker: enough.demandShare, pace: enough.pace, over: enough.over, env: enough.fromEnv },
    { demand: 470, marker: 0.94, pace: 172, over: false, env: false },
  );
  const short = budgetView(budget({ used: 120, limit: 120, demand_per_day: 610, limit_source: 'env' }));
  assert.deepEqual(
    { over: short.over, needed: short.needed, marker: short.demandShare, env: short.fromEnv },
    { over: true, needed: 610, marker: 1, env: true },
  );
  assert.equal(budgetView(budget({ used: 0, limit: 0, demand_per_day: 50 })).over, false);
});

test('fetch pill, next fetch and run kinds', () => {
  assert.deepEqual(fetchPill(shop(), 2000), { tone: 'ok', text: 'Läuft' });
  assert.deepEqual(fetchPill(shop({ paused_until: 3000 }), 2000), { tone: 'warn', text: 'Pausiert' });
  assert.equal(fetchPill(shop({ enabled: false }), 2000).text, 'Aus');
  assert.equal(fetchPill(shop({ last_error: 'network' }), 2000).text, 'Fehler');
  // 1.6.1: more precise than the error of the last fetch, but not than a pause.
  const unreadable = { affected: 3, products: 5, since: 1000 };
  assert.deepEqual(fetchPill(shop({ last_error: 'invalid_response', unreadable }), 2000), { tone: 'warn', text: 'Preise nicht lesbar' });
  assert.equal(fetchPill(shop({ paused_until: 3000, unreadable }), 2000).text, 'Pausiert');
  assert.equal(fetchPill(shop({ worker_seen_at: 1000 }), 2000).text, 'Reagiert nicht');
  assert.equal(untilText(2030, 2000), 'jetzt');
  assert.equal(untilText(2120, 2000), 'in 2 Min.');
  assert.equal(untilText(2000 + 3 * 3600, 2000), 'in 3 Std.');
  assert.equal(kindText('product'), 'Preis');
});

test('outcomes, durations and budget share', () => {
  assert.equal(outcomeText('rate_limited'), 'Abruflimit erreicht');
  assert.equal(outcomeText('weird'), 'weird');
  assert.deepEqual(['ok', 'rate_limited', 'not_found', 'network', 'access_denied'].map(outcomeTone), ['ok', 'warn', 'warn', 'error', 'error']);
  assert.equal(durationText(340), '340 ms');
  assert.equal(durationText(1250), '1,3 s');
  assert.equal(budgetShare(64, 120).toFixed(2), '0.53');
  assert.equal(budgetShare(500, 120), 1);
  assert.equal(budgetShare(1, 0), 0);
});

test('interval labels name hours and minutes in German', () => {
  assert.equal(intervalLabel(7200), '2 Stunden');
  assert.equal(intervalLabel(3600), '1 Stunde');
  assert.equal(intervalLabel(1800), '30 Minuten');
  assert.equal(intervalLabel(5400), '1,5 Stunden');
});

test('a pause beyond today names its date', () => {
  const now = Date.UTC(2026, 10, 20, 12) / 1000;
  const paused = (until: number) =>
    shopState({ enabled: true, paused_until: until, last_error: null, last_success_at: now - 60 }, now, () => 'vor 1 Min.').text;
  assert.match(paused(now + 3600), /^Pausiert bis \d\d:\d\d Uhr$/);
  assert.match(paused(now + 3 * 86400), /^Pausiert bis \d\d\.\d\d\.\d{4}, \d\d:\d\d Uhr$/);
});
test('1.0.1: dateTimeText carries the year', () => {
  assert.match(dateTimeText(Date.UTC(2026, 10, 23, 12, 5) / 1000), /^23\.11\.2026, \d\d:\d\d$/);
});
test('1.0.1: foundText turns the stored result of a fetch into words and leaves other text alone', () => {
  const eur = (cents: number) => `${(cents / 100).toFixed(2).replace('.', ',')} €`;
  assert.equal(foundText('1299 ct', eur), 'ab 12,99 €');
  assert.equal(foundText('sold_out', eur), 'ausverkauft');
  assert.equal(foundText('in_stock', eur), 'lieferbar');
  assert.equal(foundText('unknown', eur), 'unbekannt');
  assert.equal(foundText('Seite 1: 5 Produkte', eur), 'Seite 1: 5 Produkte');
  assert.equal(foundText('etwas Neues', eur), 'etwas Neues');
  assert.equal(foundText(null, eur), '–');
});

test('1.1.7: changeView compares the old and the new found value and says whether it got better', () => {
  const eur = (cents: number) => `${(cents / 100).toFixed(2).replace('.', ',')} €`;
  assert.deepEqual(changeView('3190 ct', '2890 ct', eur), {
    tone: 'better',
    was: 'ab 31,90 €',
    now: 'ab 28,90 €',
    delta: '−3,00 €',
    text: 'Günstiger: vorher ab 31,90 €, jetzt ab 28,90 € (−3,00 €)',
  });
  const up = changeView('2890 ct', '2999 ct', eur);
  assert.equal(up.tone, 'worse');
  assert.equal(up.delta, '+1,09 €');
  assert.equal(up.text, 'Teurer: vorher ab 28,90 €, jetzt ab 29,99 € (+1,09 €)');
  assert.deepEqual(
    [changeView('2890 ct', 'sold_out', eur).tone, changeView('2890 ct', 'sold_out', eur).text],
    ['worse', 'Ausverkauft: vorher ab 28,90 €, jetzt ausverkauft'],
  );
  assert.equal(changeView('sold_out', '2890 ct', eur).text, 'Wieder mit Preis: vorher ausverkauft, jetzt ab 28,90 €');
  assert.equal(changeView('sold_out', '2890 ct', eur).tone, 'better');
  assert.equal(changeView('sold_out', 'unknown', eur).tone, 'same');
  assert.equal(changeView('sold_out', 'unknown', eur).text, 'Geändert: vorher ausverkauft, jetzt unbekannt');
});

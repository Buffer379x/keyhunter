import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buyCount, changeOver, judge, percent, radarFacts, verdictLabel } from '../src/features/radar-model.ts';
import type { RadarView, TrendSpans } from '../src/features/radar-model.ts';
import type { Span } from '../src/features/history-model.ts';
import { LEVEL_DAYS, OUTLOOK_DAYS, priceOutlook } from '../src/features/price-outlook.ts';
import { dayStart } from '../src/features/history-model.ts';

const money = (cents: number) => `${(cents / 100).toFixed(2).replace('.', ',')} €`;
/** Noon of the local day `back` days before today, so the spans never cross a day boundary by a DST hour. */
const now = dayStart(Date.UTC(2026, 11, 11, 12) / 1000, 0) + 12 * 3600;
/** One span per day from `price(back)` (back = days before today, null for none), today's span ending at `now`. */
function spans(price: (back: number) => number | null): Span[] {
  const out: Span[] = [];
  for (let back = OUTLOOK_DAYS - 1; back >= 0; back--) {
    const cents = price(back);
    if (cents === null) continue;
    const start = dayStart(now, back);
    out.push([start, back === 0 ? now : dayStart(now, back - 1), cents]);
  }
  return out;
}
type Price = (back: number) => number | null;
/** The spans of both scopes, with today's prices as the server's current prices. */
const trend = (home: Price, world: Price = () => null): TrendSpans => ({
  home: spans(home),
  world: spans(world),
  current: { home: home(0), world: world(0) },
});
const facts = (home: Price, world: Price = home, basis: 'best' | 'home' = 'best') => radarFacts(trend(home, world), basis, now, money);

test('radar: a running discount is a buy, with the outlook sentence as the reason', () => {
  const f = facts(back => (back <= 2 || (back >= 40 && back <= 44) || (back >= 70 && back <= 74) ? 2599 : 3499));
  assert.equal(f.now, 2599);
  assert.equal(f.judgement?.verdict, 'buy');
  assert.match(f.judgement!.reason, /^Gerade Rabatt: 26 % unter dem üblichen Preis von 34,99 €/);
});

test('radar: a price at its 90-day low that does not fall is a buy; a flat price is stable', () => {
  const low = facts(back => (back > 60 ? 3999 : back > 3 ? 3499 : 3299));
  assert.equal(low.judgement?.verdict, 'buy');
  assert.equal(low.judgement?.reason, 'Tiefstwert der letzten 90 Tage, 6 % unter dem üblichen Preis; kein weiterer Fall in Sicht.');
  const flat = facts(() => 3499);
  assert.deepEqual(flat.judgement, { verdict: 'stable', reason: 'Der Preis bewegt sich kaum; Warten bringt voraussichtlich nichts.' });
});

test('radar: a falling price means waiting, a rising one gets dearer', () => {
  assert.equal(facts(back => (back > 20 ? 3999 : Math.round(3299 + (700 * back) / 20))).judgement?.verdict, 'wait');
  assert.equal(facts(back => (back > 20 ? 2999 : Math.round(3599 - (600 * back) / 20))).judgement?.verdict, 'up');
});

test('radar: too little history and no current price', () => {
  assert.deepEqual(facts(back => (back < 9 ? 1999 : null)).judgement, {
    verdict: 'few',
    reason: 'Erst 9 Tage Verlauf, ab 14 Tagen gibt es eine Einschätzung.',
  });
  // The last price ended yesterday: no current price, no recommendation.
  const gone = radarFacts(
    trend(back => (back > 0 ? 1999 : null)),
    'home',
    now,
    money,
  );
  assert.equal(gone.now, null);
  assert.equal(gone.judgement, null);
  // A span that still reaches now is no current price when the server says so (a sell-out in the same second).
  const soldOut = radarFacts({ ...trend(() => 1999), current: { home: null, world: null } }, 'best', now, money);
  assert.deepEqual([soldOut.now, soldOut.judgement, soldOut.daily.at(-1)], [null, null, null]);
  assert.equal(judge(null, money), null);
});

test('radar: Bestpreis judges the cheaper of both prices, Preis DE only the target country', () => {
  const home = (back: number) => (back <= 2 ? 2599 : 3499);
  const world = () => 1999;
  assert.equal(facts(home, world, 'best').now, 1999);
  assert.equal(facts(home, world, 'best').judgement?.verdict, 'stable');
  assert.equal(facts(home, world, 'home').now, 2599);
  assert.equal(facts(home, world, 'home').judgement?.verdict, 'buy');
});

test('radar: the change compares today with a day back, 90 days with the oldest day of the window', () => {
  const f = facts(back => (back >= 30 ? 4000 : 3000));
  assert.equal(changeOver(f, 30), -0.25);
  assert.equal(changeOver(f, 7), 0);
  assert.equal(changeOver(f, OUTLOOK_DAYS), -0.25);
  assert.equal(
    changeOver(
      facts(back => (back < 9 ? 1999 : null)),
      30,
    ),
    null,
  );
  assert.deepEqual([percent(-0.25), percent(0.041), percent(0.001)], ['−25 %', '+4 %', '±0 %']);
});

test('radar: the navigation counts the buys of every game', () => {
  const view: RadarView = {
    now,
    days: OUTLOOK_DAYS,
    target_country: 'DE',
    items: {
      sale: trend(back => (back <= 2 ? 2599 : 3499)),
      flat: trend(() => 3499),
    },
  };
  assert.equal(buyCount(view, 'best'), 1);
  assert.equal(verdictLabel('buy'), 'Jetzt zuschlagen');
});

test('price outlook 1.4.0: a discount longer than three weeks is a new normal price', () => {
  // 55 days at 49,99 €, then 34 days at 39,99 €: before 1.4.0 a "discount for 35 days".
  const daily = Array.from({ length: OUTLOOK_DAYS }, (_, i) => (OUTLOOK_DAYS - 1 - i > 34 ? 4999 : 3999));
  const result = priceOutlook(daily, 3999);
  assert.equal(result?.kind, 'outlook');
  if (result?.kind !== 'outlook') return;
  const o = result.outlook;
  assert.deepEqual([o.rule, o.direction, o.usual, o.days, o.levelShift], ['steady', 'stable', 3999, 35, { since: 35, before: 4999 }]);
  assert.equal(o.daily, daily, 'the chart keeps the whole history');
  assert.equal(judge(result, money)?.reason, 'Dauerhaft gesenkt: neuer Normalpreis seit 35 Tagen, vorher üblich 49,99 €.');
  // Up to three weeks it is still a running discount.
  const short = Array.from({ length: OUTLOOK_DAYS }, (_, i) => (OUTLOOK_DAYS - 1 - i >= LEVEL_DAYS ? 4999 : 3999));
  const sale = priceOutlook(short, 3999);
  assert.ok(sale?.kind === 'outlook' && sale.outlook.rule === 'discount_now' && sale.outlook.levelShift === null);
});

test('price outlook 1.4.0: scattered discount days are no new level, a second cut inside the first is', () => {
  // 90 days at 49,99 € with only every third day priced in the last 30 days, all at 39,99 €: no 21 priced days since.
  const sparse = Array.from({ length: OUTLOOK_DAYS }, (_, i) => {
    const back = OUTLOOK_DAYS - 1 - i;
    return back > 29 ? 4999 : back % 3 === 0 ? 3999 : null;
  });
  const result = priceOutlook(sparse, 3999);
  assert.ok(result?.kind === 'outlook' && result.outlook.levelShift === null, JSON.stringify(result?.kind));
  // 45 days at 50 €, 23 at 40 €, 22 at 30 €: two lasting cuts, the price is the newest normal price, no discount.
  const twice = Array.from({ length: OUTLOOK_DAYS }, (_, i) => {
    const back = OUTLOOK_DAYS - 1 - i;
    return back >= 45 ? 5000 : back >= 22 ? 4000 : 3000;
  });
  const cut = priceOutlook(twice, 3000);
  assert.equal(cut?.kind, 'outlook');
  if (cut?.kind !== 'outlook') return;
  assert.deepEqual([cut.outlook.rule, cut.outlook.levelShift, cut.outlook.low], ['steady', { since: 22, before: 4000 }, 3000]);
  assert.equal(judge(cut, money)?.verdict, 'stable');
});

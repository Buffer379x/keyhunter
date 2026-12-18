import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  addedTicks,
  alarmSentToday,
  cheaperKpi,
  cheapestShops,
  fetchKpi,
  filterShops,
  matchesChip,
  matchesText,
  reachedTrend,
  rowFacts,
  shortTitle,
  sparkHeights,
  storeFacts,
} from '../src/features/wishlist-model.ts';
import type { Row, TargetRule } from '../src/features/wishlist-model.ts';
import type { FetchBudget, FetchShopStatus, PriceBadgeData, StorePrice, WishlistItem } from '../src/api.ts';

const item = (id: string, created_at = 1000, title = id): WishlistItem => ({
  id,
  created_at,
  game_id: id,
  platform_id: 169,
  verification: 'catalog',
  game: null,
  manual_title: title,
  in_cart: false,
});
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
const badge = (cents: number | null, world: number | null = null, extra: Partial<PriceBadgeData> = {}): PriceBadgeData => ({
  state: cents === null ? 'unknown' : 'price',
  cents,
  observed_at: 1,
  checked_at: 1,
  stale: false,
  pending: false,
  world: world === null ? null : { cents: world, region: 'IN', observed_at: 1, fits_target: true, activation: 'confirmed' },
  trend: [],
  ...extra,
});
const rule = (target: number, extra: Partial<TargetRule> = {}): TargetRule => ({
  mode: 'target',
  basis: 'base',
  target_cents: target,
  enabled: true,
  ...extra,
});
const row = (id: string, b: PriceBadgeData | undefined, r?: TargetRule, title = id): Row => ({ item: item(id, 1000, title), facts: rowFacts(b, r) });

test('row facts: saving only when the cheapest region is really cheaper', () => {
  const cheaper = rowFacts(badge(2890, 1290), rule(2900));
  assert.equal(cheaper.saving, 1600);
  assert.ok(Math.abs(cheaper.share! - 1600 / 2890) < 1e-9);
  assert.equal(cheaper.reached, true);
  assert.equal(rowFacts(badge(1875, 1875), undefined).saving, null, 'same price is no saving');
  assert.equal(rowFacts(badge(null, 990), undefined).saving, null, 'no target price, no saving');
  assert.deepEqual(rowFacts(badge(null, 990), undefined).world, {
    cents: 990,
    other: null,
    region: 'IN',
    source: null,
    activation: 'confirmed',
    fitsTarget: true,
    change: null,
  });
});
test('1.3.0 Bestpreis: the cheaper of both prices, the key without VPN on a tie, never a price that is only the last known one', () => {
  const vpn = { cents: 1290, region: 'AR', observed_at: 1, fits_target: false, activation: 'blocked' as const, source: 'driffle' };
  const cheaper = rowFacts(badge(2890, null, { region: 'Europe', source: 'eneba', world: vpn }), undefined).best;
  assert.deepEqual(cheaper, { cents: 1290, other: null, region: 'AR', source: 'driffle', vpn: true, stale: false, change: null });
  const tie = rowFacts(badge(1290, null, { region: 'Europe', source: 'eneba', world: vpn }), undefined).best;
  assert.deepEqual([tie?.cents, tie?.region, tie?.source, tie?.vpn], [1290, 'Europe', 'eneba', false]);
  const stale = rowFacts(badge(990, null, { region: 'Europe', stale: true, world: vpn }), undefined).best;
  assert.deepEqual([stale?.cents, stale?.vpn], [1290, true]);
  const onlyStale = rowFacts(badge(990, null, { region: 'Europe', stale: true }), undefined).best;
  assert.deepEqual([onlyStale?.cents, onlyStale?.stale, onlyStale?.vpn], [990, true, false]);
  assert.equal(rowFacts(badge(null), undefined).best, null);
});
test('1.3.1: when the target country is cheapest, the surcharge of the cheapest offer with VPN, unless switched off', () => {
  const home = { cents: 1990, region: 'Europe', observed_at: 1, fits_target: true, activation: 'confirmed' as const };
  const facts = rowFacts(badge(1990, null, { world: home, vpn_cents: 2490 }), undefined);
  assert.deepEqual([facts.saving, facts.surcharge, facts.surchargeShare], [null, 500, 500 / 1990]);
  assert.equal(rowFacts(badge(1990, null, { world: home, vpn_cents: 2490 }), undefined, 'base', false).surcharge, null);
  // A real saving wins; an equal price, a price that is only the last known one or no offer with VPN show nothing.
  assert.equal(rowFacts(badge(2890, 1290, { vpn_cents: 1290 }), undefined).surcharge, null);
  assert.equal(rowFacts(badge(1990, null, { world: home, vpn_cents: 1990 }), undefined).surcharge, null);
  assert.equal(rowFacts(badge(1990, null, { world: home, vpn_cents: 2490, stale: true }), undefined).surcharge, null);
  assert.equal(rowFacts(badge(1990, null, { world: home }), undefined).surcharge, null);
  // "Mit Gebühren" compares the totals: the fee view's own offer with VPN, never the base one.
  const fees = { cents: 2090, base_cents: 1990, observed_at: 1, stale: false, source: 'eneba', region: 'Europe', world: { ...home, cents: 2090 }, trend: [] };
  const both = badge(1990, null, { world: home, vpn_cents: 2490, with_fees: { ...fees, vpn_cents: 2190 } });
  assert.equal(rowFacts(both, undefined, 'estimate').surcharge, 100);
  assert.equal(rowFacts({ ...both, with_fees: { ...fees, vpn_cents: null } }, undefined, 'estimate').surcharge, null);
  assert.equal(rowFacts({ ...both, with_fees: { ...fees, stale: true, vpn_cents: 2190 } }, undefined, 'estimate').surcharge, null);
});
test('FUNC-03: no saving against a price that is only the last known one', () => {
  assert.equal(rowFacts(badge(2890, 1290), undefined).saving, 1600);
  const stale = rowFacts(badge(2890, 1290, { stale: true }), undefined);
  assert.equal(stale.stale, true);
  assert.equal(stale.saving, null);
  assert.equal(stale.share, null);
});
test('RESP-14: the cheapest region keeps what the server says about its activation in the target country', () => {
  const world = { cents: 1290, region: 'IN', observed_at: 1, fits_target: false, activation: 'unknown' as const };
  assert.equal(rowFacts(badge(2890, null, { world }), undefined).world?.activation, 'unknown');
});
test('row facts: only enabled target rules on the base price count as reached, the target is shown anyway', () => {
  assert.equal(rowFacts(badge(2000), rule(2500, { enabled: false })).reached, false);
  assert.equal(rowFacts(badge(2000), rule(2500, { enabled: false })).target, 2500);
  assert.equal(rowFacts(badge(2000), rule(2500, { basis: 'estimate' })).reached, false);
  assert.equal(rowFacts(badge(2000), { mode: 'low', basis: 'base', target_cents: null, enabled: true }).target, null);
  assert.equal(rowFacts(badge(2600), rule(2500)).reached, false);
  assert.equal(rowFacts({ ...badge(2000), state: 'no_offer', cents: null }, rule(2500)).reached, false);
});
test('row facts: "Mit Gebühren" shows the estimated totals, compares estimate rules and keeps the base price for the title', () => {
  const fees = badge(1000, 800, {
    source: 'driffle',
    estimate_cents: null,
    world: { cents: 800, base_cents: 800, estimate_cents: 880, source: 'eneba', region: 'IN', observed_at: 1, fits_target: true, activation: 'confirmed' },
    with_fees: {
      cents: 1090,
      base_cents: 1000,
      observed_at: 2,
      stale: true,
      source: 'eneba',
      region: 'Global',
      world: { cents: 880, base_cents: 800, estimate_cents: 880, source: 'eneba', region: 'IN', observed_at: 1, fits_target: true, activation: 'confirmed' },
      trend: [null, 1090],
    },
  });
  const base = rowFacts(fees, rule(1050));
  assert.deepEqual([base.price, base.other, base.source, base.stale, base.world?.other], [1000, null, 'driffle', false, 880]);
  assert.equal(base.reached, true, 'base rule against the base price');
  const total = rowFacts(fees, rule(1050), 'estimate');
  assert.deepEqual([total.price, total.other, total.source, total.stale, total.basis], [1090, 1000, 'eneba', true, 'estimate']);
  assert.deepEqual(total.world, { cents: 880, other: 800, region: 'IN', source: 'eneba', activation: 'confirmed', fitsTarget: true, change: null });
  // The total without VPN is only the last known one: the best price is the cheapest region (1.3.0).
  assert.deepEqual([total.best?.cents, total.best?.region, total.best?.vpn], [880, 'IN', false]);
  assert.equal(total.saving, null, 'the total is only the last known one: no saving (FUNC-03)');
  assert.deepEqual(total.trend, [null, 1090]);
  assert.equal(total.reached, false, 'a base rule does not compare with a total');
  assert.equal(rowFacts(fees, rule(1050, { basis: 'estimate' }), 'estimate').over, 40);
  // Without any fee estimate the total is unknown, not the base price.
  const unknown = rowFacts(badge(1000, 800), undefined, 'estimate');
  assert.deepEqual([unknown.price, unknown.world, unknown.trend], [null, null, null]);
});
test('1.1.2: the last price change of Preis DE and Preis VPN, none for a price that is only the last known one', () => {
  const cheaper = { previous_cents: 2290, changed_at: 5 };
  const world = {
    cents: 990,
    region: 'IN',
    observed_at: 1,
    fits_target: true,
    activation: 'confirmed' as const,
    change: { previous_cents: 990, changed_at: null },
  };
  const facts = rowFacts(badge(1990, null, { change: cheaper, world }), undefined);
  assert.deepEqual(facts.change, cheaper);
  assert.deepEqual(facts.world?.change, { previous_cents: 990, changed_at: null });
  assert.equal(rowFacts(badge(1990, null, { change: cheaper, stale: true }), undefined).change, null);
  assert.equal(rowFacts(badge(1990), undefined).change, null, 'older servers send no change');
  // "Mit Gebühren" takes the change of the totals.
  const fees = badge(1000, null, {
    change: cheaper,
    with_fees: {
      cents: 1090,
      base_cents: 1000,
      observed_at: 2,
      stale: false,
      source: 'eneba',
      region: 'Global',
      world: null,
      trend: [],
      change: { previous_cents: 1200, changed_at: 7 },
    },
  });
  assert.deepEqual(rowFacts(fees, undefined, 'estimate').change, { previous_cents: 1200, changed_at: 7 });
});
test('row facts: a trend without any value is no trend', () => {
  assert.equal(rowFacts(badge(2000, null, { trend: Array(14).fill(null) }), undefined).trend, null);
  assert.equal(rowFacts(badge(2000), undefined).trend, null);
  assert.equal(rowFacts(badge(2000, null, { trend: [] }), undefined).trend, null);
});
test('filter chips', () => {
  const reached = rowFacts(badge(2000), rule(2500));
  const cheap = rowFacts(badge(1000, 800), undefined); // exactly 20 %
  const slightly = rowFacts(badge(1000, 850), undefined);
  const open = rowFacts(badge(null), undefined);
  assert.deepEqual(
    [reached, cheap, slightly, open].map(f => matchesChip(f, 'ziel')),
    [true, false, false, false],
  );
  assert.deepEqual(
    [reached, cheap, slightly, open].map(f => matchesChip(f, 'welt')),
    [false, true, false, false],
  );
  assert.deepEqual(
    [reached, cheap, slightly, open].map(f => matchesChip(f, 'offen')),
    [false, false, false, true],
  );
  assert.ok([reached, cheap, slightly, open].every(f => matchesChip(f, 'alle')));
});
test('added ticks: cumulative count per day of addition', () => {
  const day = 86400,
    base = Date.UTC(2026, 10, 1, 12) / 1000;
  assert.deepEqual(addedTicks([item('a', base), item('b', base + 60), item('c', base + 2 * day), item('d', base + 5 * day)]), [2, 3, 4]);
  assert.deepEqual(addedTicks([]), []);
  assert.deepEqual(addedTicks([item('a', 0)]), [], 'no creation date, no ticks');
});
test('reached trend: newly reached since yesterday and per-day counts', () => {
  const trend = (yesterday: number | null, today: number) => [...Array(12).fill(3000), yesterday, today];
  const rules = { a: rule(2500), b: rule(2500), c: rule(2500) };
  const rows = [
    row('a', badge(2400, null, { trend: trend(2600, 2400) }), rules.a), // reached today, not yesterday
    row('b', badge(2400, null, { trend: trend(2450, 2400) }), rules.b), // reached on both days
    row('c', badge(2600, null, { trend: trend(null, 2600) }), rules.c), // not reached
  ];
  const result = reachedTrend(rows, rules);
  assert.equal(result.since, 1);
  assert.deepEqual(result.ticks, [0, 0, 0, 0, 0, 0, 0, 1, 2]);
  assert.deepEqual(reachedTrend([row('a', badge(2400), rules.a)], rules), { since: null, ticks: [] }, 'no trend: nothing derived');
});
test('cheaper KPI: count from 20 %, biggest saving of all rows, sorted savings', () => {
  const rows = [
    row('fh5', badge(2890, 1290), undefined, 'Forza Horizon 5'),
    row('sf', badge(4749, 3120), undefined, 'Starfield Premium'),
    row('bg3', badge(3650, 3650)),
    row('small', badge(1000, 900)),
    row('open', badge(null)),
  ];
  const kpi = cheaperKpi(rows);
  assert.equal(kpi.count, 2);
  assert.equal(kpi.best?.item.id, 'sf');
  assert.deepEqual(kpi.ticks, [1600, 1629]);
  assert.deepEqual(cheaperKpi([row('x', badge(null))]), { count: 0, best: null, ticks: [] });
  assert.equal(shortTitle('Indiana Jones und der Große Kreis'), 'Indiana Jones');
  assert.equal(shortTitle('Forza Horizon 5'), 'Forza Horizon');
  assert.equal(shortTitle('Halo: Infinite'), 'Halo: Infinite');
  assert.equal(shortTitle('Halo: Infinite Campaign'), 'Halo: Infinite');
});
test('fetch KPI: sums enabled shops, demand and hourly ticks', () => {
  const shop = (patch: Partial<FetchBudget>, enabled = true): FetchShopStatus => ({
    source: 's',
    enabled,
    last_success_at: null,
    last_error: null,
    paused_until: null,
    budget: budget(patch),
    backlog: { due: 0, requested: 0, products: 0, searches: 0 },
    oldest_due_at: null,
    next_due_at: null,
    worker_seen_at: null,
  });
  const hours = (values: Record<number, number>) => Array.from({ length: 24 }, (_, hour) => values[hour] ?? 0);
  const at3 = new Date(2026, 10, 20, 3, 30).getTime();
  const full = fetchKpi(
    {
      shops: [
        shop({ used: 30, limit: 120, demand_per_day: 200, by_hour: hours({ 0: 10, 2: 20 }) }),
        shop({ used: 5, limit: 100, demand_per_day: 40, by_hour: hours({ 1: 5 }) }),
        shop({ used: 99, limit: 99 }, false),
      ],
      errors_24h: 0,
      recent_runs: [],
    },
    at3,
  );
  assert.deepEqual(full, { used: 35, limit: 220, demand: 240, ticks: [10, 15, 35, 35], paused: false, short: ['s'] });
  assert.deepEqual(fetchKpi({ shops: [shop({ used: 3, limit: 10 })], errors_24h: 0, recent_runs: [] }, at3), {
    used: 3,
    limit: 10,
    demand: 0,
    ticks: [0, 0, 0, 0],
    paused: false,
    short: [],
  });
  assert.equal(fetchKpi(null), null);
  assert.equal(fetchKpi({ shops: [shop({ used: 1, limit: 2 }, false)], errors_24h: 0, recent_runs: [] }), null);
  // PROD-14: the sum would be enough (450 of 500), but Eneba alone needs more than its own 400.
  const kpi = fetchKpi(
    {
      shops: [
        { ...shop({ used: 1, limit: 400, demand_per_day: 450 }), source: 'eneba' },
        { ...shop({ used: 1, limit: 100, demand_per_day: 0 }), source: 'driffle' },
      ],
      errors_24h: 0,
      recent_runs: [],
    },
    at3,
  );
  assert.deepEqual([kpi?.demand, kpi?.limit, kpi?.short], [450, 500, ['eneba']]);
});
test('alarm sent today ignores test messages and other days', () => {
  const now = new Date(2026, 10, 20, 12).getTime(),
    today = new Date(2026, 10, 20, 8).getTime() / 1000,
    yesterday = today - 86400;
  const event = (wish_id: string | null, sent_at: number | null) => ({ id: 1, wish_id, state: 'sent', observed_at: today, sent_at, cents: 100, attempts: 1 });
  assert.equal(alarmSentToday([event('a', today)], now), true);
  assert.equal(alarmSentToday([event(null, today), event('a', yesterday), event('b', null)], now), false);
  assert.equal(alarmSentToday(undefined, now), false);
});
test('sparkline heights follow the prototype scale and keep empty days', () => {
  const heights = sparkHeights([null, 1000, 2000]);
  assert.equal(heights[0], null);
  assert.equal(heights[1], Math.max(3, ((1000 - 920) / (2000 - 920)) * 22));
  assert.equal(heights[2], 22);
  assert.deepEqual(sparkHeights([null, null]), [null, null]);
});

test('fetch KPI reports a pause of the automatic checks', () => {
  const shop = {
    source: 'eneba',
    enabled: true,
    last_success_at: null,
    last_error: null,
    paused_until: null,
    budget: budget({ used: 1, limit: 10 }),
    backlog: { due: 0, requested: 0, products: 0, searches: 0 },
    oldest_due_at: null,
    next_due_at: null,
    worker_seen_at: null,
  };
  assert.equal(fetchKpi({ paused_at: 1_800_000_000, shops: [shop], errors_24h: 0, recent_runs: [] })?.paused, true);
  assert.equal(fetchKpi({ paused_at: null, shops: [shop], errors_24h: 0, recent_runs: [] })?.paused, false);
});

test('list filter: titles, and shop names keep the rows where that shop is cheapest (Preis DE or VPN)', () => {
  const names = { eneba: 'Eneba', driffle: 'Driffle' };
  assert.deepEqual(filterShops('eneba', names), ['eneba']);
  assert.deepEqual(filterShops(' DRIF ', names), ['driffle']);
  assert.deepEqual(filterShops('dr', names), [], 'from three letters on');
  assert.deepEqual(filterShops('forza', names), []);
  const home = rowFacts(
    badge(1000, 800, { source: 'eneba', world: { cents: 800, region: 'IN', source: 'driffle', observed_at: 1, fits_target: true, activation: 'confirmed' } }),
    undefined,
  );
  const none = rowFacts(badge(null), undefined);
  assert.equal(matchesText(['Forza Horizon 5'], home, 'horizon', []), true);
  assert.equal(matchesText(['Forza Horizon 5'], home, 'Eneba', filterShops('Eneba', names)), true, 'cheapest in the target country');
  assert.equal(matchesText(['Forza Horizon 5'], home, 'Driffle', filterShops('Driffle', names)), true, 'cheapest worldwide');
  assert.equal(matchesText(['Halo'], none, 'Eneba', filterShops('Eneba', names)), false, 'no price, no shop');
  assert.equal(matchesText(['Halo'], none, '', []), true);
  // With fees the cheapest shop may change: the filter follows the shown prices.
  const fees = rowFacts(
    badge(1000, null, {
      source: 'driffle',
      with_fees: { cents: 1090, base_cents: 1000, observed_at: 1, stale: false, source: 'eneba', region: 'Global', world: null, trend: [] },
    }),
    undefined,
    'estimate',
  );
  assert.equal(matchesText(['Halo'], fees, 'Driffle', ['driffle']), false);
  assert.equal(matchesText(['Halo'], fees, 'Eneba', ['eneba']), true);
});

test('1.5.0: Store-Preise requires a current store observation on either key price basis', () => {
  const store: StorePrice = { cents: 0, list_cents: 1299, until: 123, observed_at: 1, stale: false };
  for (const basis of ['base', 'estimate'] as const) {
    const matches = (price?: StorePrice | null) => matchesChip(rowFacts(badge(null, null, { store: price }), undefined, basis), 'store');
    assert.equal(matches(store), true);
    assert.equal(matches({ ...store, stale: true }), false);
    assert.equal(matches(null), false);
    assert.equal(matches(), false);
  }
  assert.equal(matchesChip(rowFacts(undefined, undefined), 'store'), false);
});

test('1.5.0: count a shop once per wish and only for the target or best price on this basis', () => {
  const world = { cents: 1200, source: 'driffle', region: 'IN', observed_at: 1, fits_target: false, activation: 'unknown' as const };
  const prices = badge(2000, null, { source: 'eneba', world });
  const sources = (data: PriceBadgeData) => cheapestShops(rowFacts(data, undefined));
  assert.deepEqual(sources(prices), ['eneba', 'driffle']);
  assert.deepEqual(sources({ ...prices, cents: 1200 }), ['eneba']);
  assert.deepEqual(sources({ ...prices, source: 'driffle' }), ['driffle']);
  assert.deepEqual(sources(badge(null, null, { world })), ['driffle']);
  assert.deepEqual(cheapestShops(rowFacts(prices, undefined, 'estimate')), []);
});

test('1.5.1: an alarm "auch mit VPN" compares the cheapest region, "nur DE" the target-country price', () => {
  const b = badge(2890, 1290);
  const home = rowFacts(b, rule(1500));
  assert.deepEqual([home.reached, home.over], [false, 1390]);
  const world = rowFacts(b, rule(1500, { reach: 'world' }));
  assert.deepEqual([world.reached, world.over], [true, null]);
  assert.equal(rowFacts(b, rule(1000, { reach: 'world' })).over, 290);
  // Without a price for the target country the region still counts.
  assert.equal(rowFacts(badge(null, 1290), rule(1500, { reach: 'world' })).reached, true);
  assert.equal(rowFacts(badge(null, 1290), rule(1500)).reached, false);
  // The target-country trend says nothing about such an alarm.
  const trend = { trend: [2000, 2000, 2890] };
  const r = rule(1500, { reach: 'world' });
  assert.deepEqual(reachedTrend([row('a', badge(2890, 1290, trend), r)], { a: r }), { since: null, ticks: [] });
});

test('1.5.1: a last known price reaches no target, and "Store-Preise" keeps the state of the alarm', () => {
  const stale = rowFacts(badge(1200, null, { stale: true }), rule(1500));
  assert.deepEqual([stale.reached, stale.over, stale.watched], [false, null, 1200]);
  const b = badge(1200, null, { store: { cents: 3000, list_cents: null, until: null, observed_at: 1, stale: false } });
  const store = storeFacts(b, rule(1500), 'base', true, 'DE');
  assert.deepEqual([store.price, store.reached, store.over], [3000, true, null]);
});

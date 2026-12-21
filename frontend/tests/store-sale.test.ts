import { test } from 'node:test';
import assert from 'node:assert/strict';
import { endsSoon, saleShort, saleText, storeSale } from '../src/features/store-sale.ts';
import { wishFlags } from '../src/features/wish-pause.ts';
import { cheapestShops, rowFacts, storeFacts } from '../src/features/wishlist-model.ts';
import type { PriceBadgeData } from '../src/api.ts';

const NOW = Date.UTC(2026, 11, 17, 12);
const until = Date.UTC(2027, 0, 7, 22, 59, 59) / 1000;

test('1.5.0: a store discount needs a higher regular price, a current observation and no past end', () => {
  const sale = storeSale({ cents: 1749, list_cents: 6999, until }, NOW);
  assert.deepEqual(sale, { cents: 1749, list: 6999, percent: 75, until });
  assert.equal(saleShort(sale!), '−75 % bis 07.01.');
  assert.match(saleText(sale!), /^Xbox Store: −75 % bis 07\.01\., regulär 69,99\s€$/);
  assert.equal(storeSale({ cents: 2999, list_cents: null, until: null }, NOW), null);
  assert.equal(storeSale({ cents: 2999, list_cents: 2999, until: null }, NOW), null);
  assert.equal(storeSale({ cents: 1749, list_cents: 6999, until, stale: true }, NOW), null);
  assert.equal(storeSale({ cents: 1749, list_cents: 6999, until: NOW / 1000 - 1 }, NOW), null);
  assert.equal(saleShort(storeSale({ cents: 1749, list_cents: 6999, until: null }, NOW)!), '−75 %');
  assert.equal(storeSale(null, NOW), null);
});

test('1.6.0: "Endet bald" within 48 hours of a known end', () => {
  const at = (hours: number) => endsSoon({ cents: 1749, list: 6999, percent: 75, until: NOW / 1000 + hours * 3600 }, NOW);
  assert.deepEqual([at(48), at(31.5), at(0.5), at(0), at(48.1)], ['noch 48 Std.', 'noch 31 Std.', 'noch unter 1 Std.', null, null]);
  assert.equal(endsSoon({ cents: 1, list: 2, percent: 50, until: null }, NOW), null);
  assert.equal(endsSoon(null, NOW), null);
});

const badge = (store: PriceBadgeData['store']): PriceBadgeData => ({
  state: 'price',
  cents: 2399,
  source: 'eneba',
  region: 'Europe',
  observed_at: 1,
  checked_at: 1,
  stale: false,
  pending: false,
  trend: [],
  world: { cents: 1299, region: 'India', observed_at: 1, fits_target: false, activation: 'unknown', source: 'driffle' },
  store,
});

test('1.5.0: the green % follows the basket and names the discount', () => {
  const item = { in_cart: true, paused: false, paused_until: null, review_count: 0, verification: 'catalog' as const };
  const store = { cents: 1749, list_cents: 6999, until, observed_at: 1, stale: false };
  const flags = wishFlags({ ...item, price_badge: badge(store) }, true, NOW);
  assert.deepEqual(
    flags.map(flag => flag.kind),
    ['cart', 'sale'],
  );
  assert.match(flags[1].label, /−75 %/);
  assert.deepEqual(wishFlags({ ...item, price_badge: badge({ ...store, list_cents: null }) }, false, NOW), []);
});

test('1.5.0: Store-Preise shows the store price in Preis DE and keeps Bestpreis as the key comparison', () => {
  const store = { cents: 2999, list_cents: null, until: null, observed_at: 1, stale: false };
  const facts = storeFacts(badge(store), null, 'base', true, 'DE');
  assert.equal(facts.price, 2999);
  assert.equal(facts.source, 'xbox');
  assert.equal(facts.region, 'DE');
  assert.equal(facts.saving, 2999 - 1299);
  assert.deepEqual(facts.best, rowFacts(badge(store), null, 'base', true).best);
  // A stale or missing store price leaves the row as it is.
  assert.equal(storeFacts(badge({ ...store, stale: true }), null, 'base', true, 'DE').price, 2399);
  assert.equal(storeFacts(badge(null), null, 'base', true, 'DE').source, 'eneba');
});

test('1.5.0: a last-known price names no cheapest shop', () => {
  const stale = { ...badge(null), stale: true, world: null };
  assert.deepEqual(cheapestShops(rowFacts(stale, null, 'base', true)), []);
  assert.deepEqual(cheapestShops(rowFacts({ ...badge(null), world: null }, null, 'base', true)), ['eneba']);
});

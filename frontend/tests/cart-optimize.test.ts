import { test } from 'node:test';
import assert from 'node:assert/strict';
import { cartSums, orderFees } from '../src/features/cart-model.ts';
import type { CartEntry, CartOffer, CartScope, ShopOffers } from '../src/features/cart-model.ts';
import { optimizeCart, proposalKey } from '../src/features/cart-optimize.ts';

const offer = (cents: number, fee: number | null = 0, extra: Partial<CartOffer> = {}): CartOffer => ({
  cents,
  estimate_cents: fee === null ? null : cents + fee,
  region: 'Global',
  observed_at: 1,
  stale: false,
  fits_target: true,
  activation: 'confirmed',
  ...extra,
});
const home = (cents: number, fee: number | null = 0): ShopOffers => ({ home: offer(cents, fee), world: null });
const entry = (id: string, offers: Record<string, ShopOffers>, source: string | null = null, scope: CartScope = 'world'): CartEntry => ({
  id,
  created_at: 1,
  added_at: 1,
  game_id: id,
  platform_id: 169,
  verification: 'catalog',
  game: null,
  manual_title: id,
  in_cart: true,
  source,
  scope,
  offers,
});
const shops = (result: ReturnType<typeof optimizeCart>) => result.choices.map(choice => choice.after?.source ?? null);

test('without order fees every game takes its cheapest total, not its cheapest key', () => {
  const cart = [entry('a', { eneba: home(1000, 200), driffle: home(1100, 0) })];
  const result = optimizeCart(cart, {}, 'home');
  assert.deepEqual(shops(result), ['driffle']);
  assert.deepEqual([result.before, result.total, result.saving, result.bundling], [1200, 1100, 100, null]);
});

test('a fee per order bundles the games in one shop when that is cheaper', () => {
  const cart = [entry('a', { eneba: home(1000), driffle: home(1050) }), entry('b', { eneba: home(2040), driffle: home(2000) })];
  const fees = { eneba: 99, driffle: 149 };
  const result = optimizeCart(cart, fees, 'home');
  assert.deepEqual(shops(result), ['eneba', 'eneba']);
  assert.deepEqual([result.before, result.total, result.saving], [3248, 3139, 109]);
  assert.deepEqual(result.orderFees, [{ source: 'eneba', cents: 99 }]);
  assert.deepEqual(result.bundling, { shops: ['eneba'], saving: 109 });
  assert.deepEqual(
    result.changes.map(choice => choice.item.id),
    ['b'],
  );
  // Not worth it: the second order costs less than the dearer offer.
  assert.deepEqual(shops(optimizeCart(cart, { eneba: 10, driffle: 10 }, 'home')), ['eneba', 'driffle']);
  // The result agrees with the totals of the cart after it was taken.
  const taken = result.choices.map(({ item, after }) => ({ ...item, source: after!.source, scope: after!.scope }));
  assert.equal(cartSums(taken, fees).total, result.total);
});

test('VPN offers only on request, and none is demoted for its activation', () => {
  const vpn: ShopOffers = { home: offer(2000), world: offer(900, 0, { region: 'India', fits_target: false, activation: 'blocked' }) };
  const cart = [entry('a', { eneba: vpn }, 'eneba', 'home')];
  assert.deepEqual(optimizeCart(cart, {}, 'home').changes, []);
  const result = optimizeCart(cart, {}, 'world');
  assert.deepEqual([result.choices[0].after?.scope, result.saving], ['world', 1100]);
  // Back to the target country is dearer and says so.
  assert.equal(optimizeCart([entry('a', { eneba: vpn })], {}, 'home').saving, -1100);
  // The same price needs no VPN.
  const same = optimizeCart([entry('a', { eneba: { home: offer(900), world: offer(900) } })], {}, 'world');
  assert.deepEqual([same.choices[0].after?.scope, same.changes.length], ['home', 0]);
});

test('unknown fees are never counted as known: named, and second at the same amount', () => {
  const cart = [entry('a', { custom: home(1000, null), eneba: home(970, 30) })];
  const tie = optimizeCart(cart, {}, 'home');
  assert.deepEqual([shops(tie), tie.unknownFees], [['eneba'], []]);
  const cheaper = optimizeCart([entry('a', { custom: home(900, null), eneba: home(970, 30) })], {}, 'home');
  assert.deepEqual([shops(cheaper), cheaper.unknownFees], [['custom'], ['custom']]);
  assert.deepEqual(
    orderFees([
      entry('a', { eneba: { ...home(1000), order_fee_cents: 99 }, custom: home(900, null) }),
      entry('b', { driffle: { ...home(1), order_fee_cents: 149 } }),
    ]),
    { eneba: 99, driffle: 149 },
  );
});

test('a game without a current offer keeps its choice and makes no other offer look cheaper', () => {
  const stale: ShopOffers = { home: offer(500, 0, { stale: true }), world: null };
  const cart = [entry('old', { driffle: stale }, 'driffle', 'home'), entry('a', { eneba: home(1000), driffle: home(1050) }), entry('none', {})];
  const result = optimizeCart(cart, { eneba: 99, driffle: 149 }, 'home');
  assert.deepEqual(shops(result), [null, 'eneba', null]);
  assert.deepEqual([result.total, result.before, result.saving, result.changes], [1099, 1099, 0, []]);
  assert.deepEqual(result.orderFees, [{ source: 'eneba', cents: 99 }]);
  // An offer proposed in place of a last known or missing price is no saving.
  const replaced = optimizeCart([entry('a', { driffle: stale, eneba: home(1000) }, 'driffle', 'home')], {}, 'home');
  assert.deepEqual([shops(replaced), replaced.saving], [['eneba'], null]);
});

test('an empty cart and a cart that is already cheapest change nothing', () => {
  assert.deepEqual([optimizeCart([], {}, 'world').total, optimizeCart([], {}, 'world').changes], [0, []]);
  const result = optimizeCart([entry('a', { eneba: home(1000) }, 'eneba', 'home')], { eneba: 99 }, 'home');
  assert.deepEqual([result.changes, result.saving, result.total], [[], 0, 1099]);
});

test('the result is the true minimum, and a full cart answers at once', () => {
  let seed = 11;
  const random = (max: number) => (seed = (seed * 16807) % 2147483647) % max;
  const names = ['a', 'b', 'c', 'd', 'e', 'f'];
  const make = (games: number, sources: string[]) =>
    Array.from({ length: games }, (_, index) =>
      entry(
        `g${index}`,
        Object.fromEntries(sources.filter((_, i) => i === index % sources.length || random(3) > 0).map(id => [id, home(1000 + random(400), random(60))])),
      ),
    );
  for (let round = 0; round < 40; round++) {
    const cart = make(4, names.slice(0, 4));
    const fees = Object.fromEntries(names.slice(0, 4).map(id => [id, random(300)]));
    // Every assignment of a shop to a game.
    let lowest = Infinity;
    const walk = (index: number, cost: number, used: string[]) => {
      if (index === cart.length) {
        lowest = Math.min(lowest, cost + [...new Set(used)].reduce((sum, id) => sum + fees[id], 0));
        return;
      }
      for (const [id, shop] of Object.entries(cart[index].offers)) walk(index + 1, cost + shop.home!.estimate_cents!, [...used, id]);
    };
    walk(0, 0, []);
    assert.equal(optimizeCart(cart, fees, 'home').total, lowest);
  }
  const started = performance.now();
  optimizeCart(make(30, names), Object.fromEntries(names.map(id => [id, 100])), 'home');
  assert.ok(performance.now() - started < 200);
});

test('many shops with a fee: bundling is found where closing one shop at a time only costs more', () => {
  const others = Object.fromEntries(Array.from({ length: 20 }, (_, i) => [`s${i}`, home(2000)]));
  const cart = [entry('a', { a: home(1000), c: home(1020), ...others }), entry('b', { b: home(1000), c: home(1020), ...others })];
  const fees = Object.fromEntries(['a', 'b', 'c', ...Object.keys(others)].map(id => [id, 100]));
  const result = optimizeCart(cart, fees, 'home');
  assert.deepEqual([shops(result), result.total], [['c', 'c'], 2140]);
});

test('an equal price does not hide that an offer is not safe in the target country', () => {
  const cart = [entry('a', { eneba: { home: offer(1000), world: offer(1000, 0, { fits_target: false, activation: 'unknown' }) } }, 'eneba', 'world')];
  const result = optimizeCart(cart, {}, 'home');
  assert.deepEqual([result.changes.length, result.changes[0].after?.scope, result.saving], [1, 'home', 0]);
});

test('an order fee counts as unsafe only when no safe game shares the order', () => {
  const unsafe = (id: string) => entry(id, { eneba: { home: null, world: offer(1000, 0, { fits_target: false, activation: 'blocked' }) } }, 'eneba');
  assert.equal(cartSums([unsafe('a')], { eneba: 500 }).risky?.total, 1500);
  assert.equal(cartSums([unsafe('a'), entry('b', { eneba: home(700) }, 'eneba', 'home')], { eneba: 500 }).risky?.total, 1000);
});

test('the totals of the cart count the fee per order once per shop, and the difference to the cheapest offers includes it', () => {
  const cart = [
    entry('a', { eneba: home(1000), driffle: home(1050) }, 'eneba', 'home'),
    entry('b', { eneba: home(2040), driffle: home(2000) }, 'eneba', 'home'),
  ];
  const sums = cartSums(cart, { eneba: 99, driffle: 149 });
  assert.deepEqual(
    sums.shops.map(shop => [shop.source, shop.orderFee, shop.total]),
    [['eneba', 99, 3139]],
  );
  assert.deepEqual([sums.keys, sums.fees, sums.total], [3040, 99, 3139]);
  // Bundled in one shop: dearer keys (+0,40), but one order fewer (−1,49).
  assert.deepEqual(sums.extra, { keys: 40, total: -109 });
});

test('a confirmed proposal no longer holds when the choice or the offer changed at the same price', () => {
  const cart = (source: string, region = 'Turkey', activation: CartOffer['activation'] = 'unknown') => [
    entry(
      'a',
      { eneba: home(1000), driffle: home(1000), custom: { home: null, world: offer(500, 0, { region, activation, fits_target: false }) } },
      source,
      'home',
    ),
  ];
  const key = (entries: CartEntry[]) => proposalKey(optimizeCart(entries, {}, 'world'));
  assert.equal(key(cart('eneba')), key(cart('eneba')));
  assert.notEqual(key(cart('eneba')), key(cart('driffle')));
  assert.notEqual(key(cart('eneba')), key(cart('eneba', 'India')));
  assert.notEqual(key(cart('eneba')), key(cart('eneba', 'Turkey', 'blocked')));
});

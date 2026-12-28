import test from 'node:test';
import assert from 'node:assert/strict';
import { comparable, hintText, partRows, partTree, priceIn, solve, sumOf, toggled, wanted } from '../src/features/parts-model.ts';
import type { Column, Part, PartOffer, PartOffers } from '../src/features/parts-model.ts';

const offer = (cents: number | undefined, source = 'eneba', home = true): PartOffer | null =>
  cents === undefined ? null : { cents, source, name: source, region: null, url: 'https://shop.example/x', observed_at: 1, home };
const offers = (key?: number, store?: number, world?: number): PartOffers => {
  const best = [key, store, world].filter((n): n is number => n !== undefined);
  return { key: offer(key), store: offer(store, 'xbox'), world: offer(best.length ? Math.min(...best) : undefined), unsure: 0 };
};
const part = (id: string, parent: string | null, prices: PartOffers = offers(), more: Partial<Part> = {}): Part => ({
  id,
  parent,
  title: id,
  name: id,
  text: null,
  game: false,
  hint: null,
  sold: false,
  offers: prices,
  ...more,
});
/** Prices of "Kakarot Legendary Edition" as read on 2026-12-28. */
const kakarot = partTree([
  part('game', null, offers(1028, 1399), { game: true }),
  part('pass1', null, offers(459, 1249, 458)),
  part('trunks', 'pass1', offers(2006, 1999)),
  part('set', 'pass1', offers(1028, 999)),
  part('part1', 'set'),
  part('part2', 'set'),
  part('fish', 'pass1'),
  part('pass2', null, offers(3983, 3999)),
  part('bardock', 'pass2', offers(undefined, 1999)),
  part('tournament', 'pass2', offers(undefined, 1399)),
  part('goku', 'pass2', offers(1458, 1399)),
  part('soup', 'pass2'),
  part('pillar', null, offers(undefined, 98)),
  part('steak', null),
  part('bowl', null),
]);
const edition = offers(5667);
const plans = (skipped: ReadonlySet<string>) =>
  Object.fromEntries((['home', 'key', 'store', 'world'] as Column[]).map(column => [column, solve(kakarot, column, skipped)])) as Record<
    Column,
    ReturnType<typeof solve>
  >;

test('the season passes win over their add-ons, and what nobody sells is named', () => {
  const all = plans(new Set());
  assert.equal(all.home.cents, 5568);
  assert.deepEqual([...all.home.buy], ['game', 'pass1', 'pass2', 'pillar']);
  assert.deepEqual(
    all.home.missing.map(node => node.id),
    ['steak', 'bowl'],
  );
  assert.equal(all.world.cents, 5567);
  assert.deepEqual(sumOf('home', all, edition), { single: 5568, missing: 2, edition: edition.key, saves: 99 });
  assert.equal(sumOf('store', all, edition).single, 6745);
  assert.equal(sumOf('store', all, edition).saves, null, 'the store no longer sells the edition');
  // No shop sells a key of the pillar: the sum of keys would hold less than the others.
  assert.equal(sumOf('key', all, edition).single, null);
});

test('a content the owner does not need changes the cheapest way', () => {
  // Only Goku of the second pass: alone it is cheaper than the pass.
  const goku = plans(new Set(['bardock', 'tournament', 'soup', 'steak', 'bowl']));
  assert.deepEqual([...goku.home.buy], ['game', 'pass1', 'goku', 'pillar']);
  assert.equal(goku.home.missing.length, 0);
  // With the soup, which only the pass holds, the pass stays.
  const soup = plans(new Set(['bardock', 'tournament', 'steak', 'bowl']));
  assert.ok(soup.home.buy.has('pass2'));
  // Nothing wanted: nothing to buy and no sum.
  const everything = new Set(partRows(kakarot).flatMap(row => [row.node.id, ...row.node.children.map(child => child.id)]));
  everything.add('part1').add('part2');
  const nothing = plans(everything);
  assert.equal(nothing.home.buy.size, 0);
  assert.equal(sumOf('home', nothing, edition).single, null);
});

test('a pack at the price of its parts is one purchase', () => {
  const tree = partTree([part('pack', null, offers(300)), part('a', 'pack', offers(100)), part('b', 'pack', offers(200))]);
  assert.deepEqual([...solve(tree, 'home', new Set()).buy], ['pack']);
  assert.deepEqual([...solve(tree, 'home', new Set(['b'])).buy], ['a']);
});

test('the rows leave out what lies deep in a pack, and name it there', () => {
  const rows = partRows(kakarot);
  const row = (id: string) => rows.find(r => r.node.id === id);
  assert.equal(row('part1'), undefined);
  assert.deepEqual(row('set')?.folded, ['part1', 'part2']);
  assert.equal(row('fish')?.inside, 'pass1');
  assert.equal(row('fish')?.missing, false);
  assert.equal(row('steak')?.missing, true);
  assert.deepEqual(
    rows.filter(r => r.missing).map(r => r.node.id),
    ['steak', 'bowl'],
  );
  // Without a price for any pack above it a deep content is missing and keeps its row.
  const open = partRows(partTree([part('a', null), part('b', 'a'), part('c', 'b'), part('d', 'c')]));
  assert.deepEqual(
    open.map(r => [r.node.id, r.depth, r.missing]),
    [
      ['a', 0, false],
      ['b', 1, false],
      ['d', 3, true],
    ],
  );
  assert.deepEqual(open[1].folded, ['c']);
});

test('the box of a pack stands for all of its contents', () => {
  const pass = kakarot[1];
  assert.equal(wanted(pass, new Set()), 'all');
  assert.equal(wanted(pass, new Set(['fish'])), 'some');
  const off = toggled(pass, new Set());
  assert.deepEqual([...off], ['trunks', 'part1', 'part2', 'fish']);
  assert.equal(wanted(pass, off), 'none');
  assert.deepEqual([...toggled(pass, new Set(['fish', 'steak']))], ['steak'], 'partly wanted becomes wanted');
});

test('the best price of the target country is the key or the store', () => {
  assert.equal(priceIn(offers(500, 400), 'home')?.source, 'xbox');
  assert.equal(priceIn(offers(500, 500), 'home')?.source, 'xbox', 'the store at the same price');
  assert.equal(priceIn(offers(499, 500), 'home')?.source, 'eneba');
  assert.equal(priceIn(offers(), 'home'), null);
});

test('only editions of the current consoles are compared', () => {
  const game = (kind: string) => ({ kind }) as never;
  assert.ok(comparable({ platform_id: 169, game: game('edition') }));
  assert.ok(comparable({ platform_id: 49, game: null }));
  assert.ok(!comparable({ platform_id: 169, game: game('base_game') }));
  assert.ok(!comparable({ platform_id: 12, game: game('edition') }));
  assert.equal(hintText(part('x', null, offers(), { hint: 'multiplayer' })), 'vermutlich Mehrspieler-Inhalt');
  assert.equal(hintText(part('x', null, offers(), { hint: 'new kind' })), null);
});

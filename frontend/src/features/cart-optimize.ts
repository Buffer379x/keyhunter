// "Günstigste Kombination" (1.6.0): the shop of every game in the cart, so that the total with the fees is lowest. A fixed fee
// per order counts once per shop used, so taking a slightly dearer offer in a shop already used can be cheaper. No React.
//
// Only current offers are proposed and counted. A game without one keeps its choice and stays out of both totals: it cannot be
// bought now, so neither its last known price nor the order fee of its shop may make another offer look cheaper. The fees of a shop without an estimate stay unknown: it counts with its key price, as in the totals of the cart, the result
// names it, and at the same amount an offer with known fees wins. An offer that cannot be activated in the target country
// is a VPN offer like any other here: it is proposed only "Mit VPN" and keeps its mark (cheaper regions are never demoted).
import { STORE, cartLine, orderFeeOf } from './cart-model.ts';
import type { CartEntry, CartLine, CartOffer, CartScope, OrderFees } from './cart-model.ts';

/** `home`: only offers for the target country; `world`: also with VPN. */
export type Reach = CartScope;

interface Option {
  source: string;
  scope: CartScope;
  offer: CartOffer;
  /** Key price plus the estimated fee, if known. */
  amount: number;
  unknown: boolean;
  /** The offer the entry already counts with. */
  current: boolean;
}
export interface Choice {
  item: CartEntry;
  /** The offer counted before; its price is only the last known one or missing when `before.base` is null or `before.stale`. */
  before: CartLine;
  /** Null: no current offer in this reach, the entry keeps its choice. */
  after: Option | null;
  /** Another shop or another price than before. */
  changed: boolean;
}
export interface Combination {
  choices: Choice[];
  changes: Choice[];
  /** Total of the entries with a current offer, with the known fees; `before` is the same games as chosen so far. */
  total: number;
  /** Fixed fees per order in `total`, by shop. */
  orderFees: { source: string; cents: number }[];
  before: number;
  /** Cents saved against the cart as it is (negative: dearer); null when both do not hold the same games at current prices. */
  saving: number | null;
  /** Shops in the result (or in the cart as it is) whose fees are unknown. */
  unknownFees: string[];
  /** Cents saved against the cheapest offer of every game by itself, thanks to fewer orders; null when that is the result. */
  bundling: { shops: string[]; saving: number } | null;
}

const byName = (a: string, b: string) => (a < b ? -1 : a > b ? 1 : 0);

/** The current offers of an entry within reach, one per shop, the best first. */
function optionsOf(entry: CartEntry, line: CartLine, reach: Reach): Option[] {
  const best = new Map<string, Option>();
  for (const [source, shop] of Object.entries(entry.offers ?? {})) {
    for (const scope of ['home', 'world'] as const) {
      const offer = shop[scope];
      if (!offer || offer.stale || offer.cents <= 0 || (scope === 'world' && (reach === 'home' || source === STORE))) continue;
      const unknown = offer.estimate_cents === null || offer.estimate_cents < offer.cents;
      const option = {
        source,
        scope,
        offer,
        amount: unknown ? offer.cents : offer.estimate_cents!,
        unknown,
        current:
          line.source === source && line.base === offer.cents && line.region === offer.region && line.risk === (offer.fits_target ? null : offer.activation),
      };
      const known = best.get(source);
      // The same price needs no VPN: the target-country offer comes first and stays.
      if (!known || option.amount < known.amount) best.set(source, option);
    }
  }
  return [...best.values()].sort(
    (a, b) => a.amount - b.amount || Number(a.unknown) - Number(b.unknown) || Number(b.current) - Number(a.current) || byName(a.source, b.source),
  );
}

interface Plan {
  picks: (Option | null)[];
  cost: number;
  unknown: number;
  shops: Set<string>;
  changes: number;
}

/**
 * The cheapest combination of a cart, exact. Only shops with a fixed fee are worth leaving out, so each of them is decided open
 * or closed (the others are always open); within a choice every game takes its cheapest offer. A branch ends when the fees of
 * the shops opened so far and the cheapest offers still allowed already cost more than the best combination found. A shop is
 * not opened when it saves less than its fee against the shops already open: with more shops open it saves even less.
 */
export function optimizeCart(entries: CartEntry[], orderFees: OrderFees, reach: Reach): Combination {
  const lines = entries.map(cartLine);
  const options = entries.map((entry, index) => optionsOf(entry, lines[index], reach));
  const feeOf = (source: string) => orderFeeOf(orderFees, source);
  const plan = (closed: ReadonlySet<string>): Plan | null => {
    const picks: (Option | null)[] = [];
    const shops = new Set<string>();
    let cost = 0,
      unknown = 0,
      changes = 0;
    for (const list of options) {
      const pick = list.length ? list.find(option => !closed.has(option.source)) : null;
      if (pick === undefined) return null;
      picks.push(pick);
      if (!pick) continue;
      cost += pick.amount;
      unknown += Number(pick.unknown);
      changes += Number(!pick.current);
      shops.add(pick.source);
    }
    for (const source of shops) cost += feeOf(source);
    return { picks, cost, unknown, shops, changes };
  };
  const better = (a: Plan, b: Plan) =>
    a.cost - b.cost ||
    a.unknown - b.unknown ||
    a.shops.size - b.shops.size ||
    a.changes - b.changes ||
    byName([...a.shops].sort().join(), [...b.shops].sort().join());

  // Every game by itself: always possible, since nothing is closed.
  const single = plan(new Set())!;
  let best = single;
  const charged = [...new Set(options.flat().map(option => option.source))].filter(source => feeOf(source) > 0).sort(byName);
  // The shops most games would take first: their combinations are cheap early, so more branches end early.
  const wanted = (source: string) => options.filter(list => list[0]?.source === source).length;
  charged.sort((a, b) => wanted(b) - wanted(a) || byName(a, b));
  const closed = new Set<string>();
  const amounts = charged.map(source => options.map(list => list.find(option => option.source === source)?.amount ?? Infinity));
  const free = options.map(list => list.find(option => feeOf(option.source) === 0)?.amount ?? Infinity);
  /** `open`: per game the cheapest offer of the shops surely open. */
  const search = (depth: number, opened: number, open: number[]) => {
    let bound = opened;
    for (let game = 0; game < options.length; game++) {
      if (!options[game].length) continue;
      let cheapest = open[game];
      for (let shop = depth; shop < charged.length; shop++) if (amounts[shop][game] < cheapest) cheapest = amounts[shop][game];
      if (cheapest === Infinity) return;
      bound += cheapest;
    }
    if (bound > best.cost) return;
    if (depth === charged.length) {
      const next = plan(closed);
      if (next && better(next, best) < 0) best = next;
      return;
    }
    const offers = amounts[depth];
    const fee = feeOf(charged[depth]);
    const saves = open.reduce((sum, amount, game) => (offers[game] < amount ? sum + amount - offers[game] : sum), 0);
    if (saves >= fee)
      search(
        depth + 1,
        opened + fee,
        open.map((amount, game) => Math.min(amount, offers[game])),
      );
    closed.add(charged[depth]);
    search(depth + 1, opened, open);
    closed.delete(charged[depth]);
  };
  search(0, 0, free);

  const choices = entries.map((item, index): Choice => {
    const after = best.picks[index];
    return { item, before: lines[index], after, changed: !!after && !after.current };
  });
  const priced = lines.filter((line, index) => options[index].length > 0 && line.base !== null);
  const beforeShops = new Set(priced.map(line => line.source!));
  const before = priced.reduce((sum, line) => sum + line.base! + (line.fee ?? 0), 0) + [...beforeShops].reduce((sum, source) => sum + feeOf(source), 0);
  // A price that is missing or only the last known one cannot be bought: against it nothing is saved.
  const comparable = choices.every(choice => !choice.after || (choice.before.base !== null && !choice.before.stale));
  const unknownFees = new Set([
    ...choices.flatMap(choice => (choice.after?.unknown ? [choice.after.source] : [])),
    ...priced.flatMap(line => (line.fee === null ? [line.source!] : [])),
  ]);
  return {
    choices,
    changes: choices.filter(choice => choice.changed),
    total: best.cost,
    orderFees: [...best.shops]
      .sort(byName)
      .map(source => ({ source, cents: feeOf(source) }))
      .filter(fee => fee.cents > 0),
    before,
    saving: comparable ? before - best.cost : null,
    unknownFees: [...unknownFees].sort(byName),
    bundling: single.cost > best.cost && best.shops.size < single.shops.size ? { shops: [...best.shops].sort(byName), saving: single.cost - best.cost } : null,
  };
}

/** The cart as chosen now, for the server to compare before it saves. */
export const selection = (result: Combination) => result.choices.map(({ item }) => ({ wish_id: item.id, source: item.source, scope: item.scope }));
/** Everything the owner confirms with "Übernehmen": two equal ones mean the same cart, the same offers and the same amounts. */
export const proposalKey = (result: Combination) =>
  JSON.stringify([
    selection(result),
    result.before,
    result.total,
    result.changes.map(({ item, before, after }) => [
      item.id,
      [before.source, before.region, before.base, before.fee, before.stale],
      after && [after.source, after.scope, after.amount, after.unknown, after.offer.region, after.offer.fits_target, after.offer.activation],
    ]),
  ]);

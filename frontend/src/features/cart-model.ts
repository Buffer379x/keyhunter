import type { WishlistItem } from '../api.ts';
import { storeSale } from './store-sale.ts';
import type { StoreSale } from './store-sale.ts';

/**
 * Shopping cart: pure sums over the offers the server sends per cart entry (each shop's best key price valid in the target
 * country, "home", and of any region, "world"). An entry counts with one offer: its own shop, or the cheapest one when it has
 * none (0.8.1), in its own scope. The button on the game page adds the cheapest variant, shop and region independent
 * (no shop, scope "world"). Fees are the shop's estimate from the settings; a shop without an estimate has unknown fees, and
 * the total with fees then holds only its key price. Nothing is invented: an entry without a price is listed apart.
 */

export type CartScope = 'home' | 'world';
export interface CartOffer {
  cents: number;
  estimate_cents: number | null;
  region: string | null;
  observed_at: number;
  stale: boolean;
  /** Can be bought for the target country (0.9.3, RESP-14): always for `home`, not always for a `world` offer. */
  fits_target: boolean;
  /** Activation of the offer in the target country. */
  activation: 'confirmed' | 'blocked' | 'unknown';
}
export interface ShopOffers {
  home: CartOffer | null;
  world: CartOffer | null;
  /** Fixed fee per order in cents (1.6.0); missing without one or while the fee estimate of the shop is off. */
  order_fee_cents?: number;
}
export interface CartEntry extends WishlistItem {
  added_at: number;
  /** The shop chosen in the cart; null: the cheapest one. */
  source: string | null;
  scope: CartScope;
  offers: Record<string, ShopOffers>;
}

/** Fixed fee per order in cents by shop (1.6.0); it counts once per shop used. */
export type OrderFees = Readonly<Record<string, number>>;
export const orderFeeOf = (fees: OrderFees, source: string) => (Object.hasOwn(fees, source) ? fees[source] : 0);
/** The order fees the server sent with the offers, so they are as current as the estimates per game. */
export const orderFees = (entries: CartEntry[]): OrderFees =>
  Object.fromEntries(
    entries.flatMap(entry => Object.entries(entry.offers ?? {}).flatMap(([id, shop]) => (shop.order_fee_cents ? [[id, shop.order_fee_cents]] : []))),
  );

export interface CartLine {
  item: CartEntry;
  /** Shop and region of the counted offer; the shop also without a price when the entry has one of its own. */
  source: string | null;
  region: string | null;
  /** Key price (base price) in cents; null when there is no price for this shop and scope. */
  base: number | null;
  /** Estimated fee in cents; null when the shop has no fee estimate (or there is no price). */
  fee: number | null;
  /** The price is only the last known one (no current offer). */
  stale: boolean;
  /**
   * Why the counted offer is not safe to use in the target country (RESP-14): its activation there, or null when it fits
   * (always for a target-country offer). `confirmed` here means activatable but sold in another market.
   */
  risk: 'confirmed' | 'blocked' | 'unknown' | null;
  /** The running discount when the line counts with the Xbox Store (1.5.1). */
  sale: StoreSale | null;
  /** The cheapest variant of this game (any shop, any region), for the comparison; null without any offer. */
  cheapest: { source: string; base: number; fee: number | null } | null;
}

interface ShopSum {
  source: string;
  count: number;
  keys: number;
  fees: number | null;
  /** The fixed fee of one order (1.6.0), 0 without one. */
  orderFee: number;
  total: number;
  /** Cents the running Xbox Store discounts take off the regular prices (1.5.1), 0 without any. */
  discount: number;
}

interface CartSums {
  lines: CartLine[];
  shops: ShopSum[];
  keys: number;
  /** Estimated fees that are known, the fixed ones per order included. */
  fees: number;
  /** keys + fees (shops without an estimate count with their key price). */
  total: number;
  unknownFees: string[];
  /**
   * Games whose counted offer is not safely activatable in the target country, with their key prices and totals; null without
   * any (RESP-14). An order fee belongs to them only when no safe game shares the order.
   */
  risky: { count: number; keys: number; total: number } | null;
  missing: CartEntry[];
  /**
   * Extra cost of the chosen shops and scopes against the cheapest composition (every game at its cheapest variant), on the
   * key prices and on the totals with fees; null while every entry counts at its cheapest. Games without a price are left out.
   */
  extra: { keys: number; total: number } | null;
}

const fee = (offer: CartOffer) => (offer.estimate_cents !== null && offer.estimate_cents >= offer.cents ? offer.estimate_cents - offer.cents : null);
/** The shop with the lowest key price in a scope; ties keep the alphabetical first. */
function cheapestShop(offers: Record<string, ShopOffers>, scope: CartScope): string | null {
  let best: [string, number] | null = null;
  for (const [source, shop] of Object.entries(offers).sort(([a], [b]) => a.localeCompare(b))) {
    const offer = shop[scope];
    if (offer && offer.cents > 0 && (best === null || offer.cents < best[1])) best = [source, offer.cents];
  }
  return best?.[0] ?? null;
}

/** The cheapest variant of a game: any shop, any region (a target-country price counts too, it may be the last known one). */
function cheapestVariant(offers: Record<string, ShopOffers>): { source: string; offer: CartOffer } | null {
  let best: { source: string; offer: CartOffer } | null = null;
  for (const [source, shop] of Object.entries(offers).sort(([a], [b]) => a.localeCompare(b))) {
    for (const offer of [shop.world, shop.home]) {
      if (offer && offer.cents > 0 && (best === null || offer.cents < best.offer.cents)) best = { source, offer };
    }
  }
  return best;
}

/** No shop and any region: the cheapest variant, what the button on the game page adds. */
const automatic = (entry: CartEntry) => entry.source === null && entry.scope === 'world';

/** The Xbox Store sells the game itself: no key, no fees, only the store of the target country (1.5.1). */
export const STORE = 'xbox';
/**
 * What the cart saves for a newly chosen shop (null: the cheapest variant, shop and region independent). The Xbox Store only
 * has the target country; a key shop keeps the scope, except after the store, when it has nothing for the target country.
 */
export function shopChoice(entry: CartEntry, source: string | null): { source: string | null; scope: CartScope } {
  if (source === null) return { source, scope: 'world' };
  if (source === STORE) return { source, scope: 'home' };
  const offers = entry.offers?.[source];
  return { source, scope: entry.source === STORE && !offers?.home ? 'world' : entry.scope };
}

/** The shop an entry counts with: its own, or the cheapest one (in its scope). */
export const entryShop = (entry: CartEntry) =>
  automatic(entry) ? (cheapestVariant(entry.offers ?? {})?.source ?? null) : (entry.source ?? cheapestShop(entry.offers ?? {}, entry.scope));

export function cartLine(item: CartEntry): CartLine {
  const offers = item.offers ?? {};
  const variant = cheapestVariant(offers);
  const cheapest = variant && { source: variant.source, base: variant.offer.cents, fee: fee(variant.offer) };
  const source = entryShop(item);
  const offer = automatic(item) ? (variant?.offer ?? null) : source ? (offers[source]?.[item.scope] ?? null) : null;
  if (!offer || offer.cents <= 0) return { item, source, region: null, base: null, fee: null, stale: false, risk: null, sale: null, cheapest };
  const risk = offer.fits_target ? null : offer.activation;
  // The badge is read a moment before the offers: its discount only belongs to the same price.
  const store = item.price_badge?.store;
  const sale = source === STORE && !offer.stale && store?.cents === offer.cents ? storeSale(store) : null;
  return { item, source, region: offer.region, base: offer.cents, fee: fee(offer), stale: offer.stale, risk, sale, cheapest };
}

export function cartSums(entries: CartEntry[], perOrder: OrderFees = {}): CartSums {
  const lines = entries.map(cartLine);
  const priced = lines.filter(line => line.base !== null);
  const shops = new Map<string, ShopSum>();
  for (const line of priced) {
    const source = line.source ?? '';
    const sum = shops.get(source) ?? { source, count: 0, keys: 0, fees: 0, orderFee: orderFeeOf(perOrder, source), total: 0, discount: 0 };
    sum.count += 1;
    sum.keys += line.base!;
    sum.fees = sum.fees === null || line.fee === null ? null : sum.fees + line.fee;
    sum.discount += line.sale ? line.sale.list - line.sale.cents : 0;
    shops.set(source, sum);
  }
  const shopSums = [...shops.values()]
    .map(sum => ({ ...sum, total: sum.keys + (sum.fees ?? 0) + sum.orderFee }))
    .sort((a, b) => b.total - a.total || a.source.localeCompare(b.source));
  const keys = priced.reduce((total, line) => total + line.base!, 0);
  const ordersOf = (sources: string[]) => [...new Set(sources)].reduce((total, source) => total + orderFeeOf(perOrder, source), 0);
  const fees = priced.reduce((total, line) => total + (line.fee ?? 0), 0) + ordersOf(priced.map(line => line.source ?? ''));
  // Against the cheapest composition: only games that have a price in both, so a missing price is no "saving".
  const compared = priced.filter(line => line.cheapest !== null);
  const chosen = entries.some(entry => entry.source !== null || entry.scope !== 'world');
  const extraKeys = compared.reduce((total, line) => total + line.base! - line.cheapest!.base, 0);
  const extraTotal =
    compared.reduce((total, line) => total + line.base! + (line.fee ?? 0) - line.cheapest!.base - (line.cheapest!.fee ?? 0), 0) +
    ordersOf(compared.map(line => line.source ?? '')) -
    ordersOf(compared.map(line => line.cheapest!.source));
  const risky = priced.filter(line => line.risk !== null);
  const safe = new Set(priced.filter(line => line.risk === null).map(line => line.source ?? ''));
  const riskyOrders = ordersOf(risky.map(line => line.source ?? '').filter(source => !safe.has(source)));
  return {
    lines,
    shops: shopSums,
    risky: risky.length
      ? { count: risky.length, keys: risky.reduce((n, l) => n + l.base!, 0), total: risky.reduce((n, l) => n + l.base! + (l.fee ?? 0), riskyOrders) }
      : null,
    keys,
    fees,
    total: keys + fees,
    unknownFees: shopSums.filter(sum => sum.fees === null).map(sum => sum.source),
    missing: lines.filter(line => line.base === null).map(line => line.item),
    extra: chosen && (extraKeys !== 0 || extraTotal !== 0) ? { keys: extraKeys, total: extraTotal } : null,
  };
}

import type { AlertEvent, FetchStatusResponse, PriceBadgeData, PriceChange, WishlistItem } from '../api.ts';

/**
 * Pure derivations of the wishlist page (rows, filter chips, KPI tiles) from real API data only:
 * the items, their price badges, the alarm rules, the alert log and the fetch status. Nothing here invents a number;
 * a value that cannot be derived is `null` (or an empty tick list) and the page leaves it out.
 */

/** Share below the target-country price from which the cheapest region counts as "Mit VPN günstiger" ("Weltweit günstiger" until 1.2.2). */
export const WORLD_SHARE = 0.2;

/** The part of an alarm rule the list needs (see PriceAlerts.Rule). */
export interface TargetRule {
  mode: 'target' | 'low';
  basis: 'base' | 'estimate';
  target_cents: number | null;
  enabled: boolean;
  /** 'world': the cheapest region counts too, also with a VPN (1.5.1); missing like 'home'. */
  reach?: 'home' | 'world';
}

/** Prices of the list: base prices ("Ohne Gebühren") or estimated totals with the shop fee ("Mit Gebühren", 0.7.3). */
export type PriceBasis = 'base' | 'estimate';

export interface RowFacts {
  /** Current Xbox Store price, independent of the key price basis (1.5.0). */
  hasStorePrice: boolean;
  /** Best price valid in the target country on the chosen basis (the badge price), null without one. */
  price: number | null;
  /** The same offer on the other basis: the estimated total of a base price, the base price of a total; null when unknown. */
  other: number | null;
  /** Shop of `price`, and whether it is only the last known one. */
  source: string | null;
  /** Region of `price` (the target country, Europe, Global …), shown as a flag since 1.2.3. */
  region: string | null;
  stale: boolean;
  /** Cheapest current offer of any region; `other` as above. */
  world: {
    cents: number;
    other: number | null;
    region: string | null;
    source: string | null;
    activation: 'confirmed' | 'blocked' | 'unknown' | null;
    /** The offer can be bought for the target country (activation confirmed there, same market). */
    fitsTarget: boolean;
    change: PriceChange | null;
  } | null;
  /**
   * "Bestpreis" (1.3.0): the cheaper of the target-country price and the cheapest region; on a tie the key without VPN.
   * A target-country price that is only the last known one is no comparison: then the cheapest region, else that price.
   * `vpn` tells whether activating it likely needs a VPN connection.
   */
  best: {
    cents: number;
    other: number | null;
    region: string | null;
    source: string | null;
    vpn: boolean;
    stale: boolean;
    change: PriceChange | null;
  } | null;
  /** Cents the cheapest region saves against `price` (only when it is really cheaper). */
  saving: number | null;
  /** `saving` as a share of `price` (0..1). */
  share: number | null;
  /**
   * 1.3.1: when the target-country price is the cheapest, the cents the cheapest offer with VPN costs more ("Aufpreis");
   * null when there is a saving, no current price to compare or the setting `surcharge` is off. `surchargeShare` against `price`.
   */
  surcharge: number | null;
  surchargeShare: number | null;
  /** Alarm target in cents (target rules only, enabled or not). */
  target: number | null;
  /** The price the alarm looks at: `price`, or the cheaper of it and Preis VPN for "auch mit VPN" (1.5.1). */
  watched: number | null;
  /** Enabled target on this basis met by the current watched price. */
  reached: boolean;
  /** Cents above an enabled base-price target ("4,99 € über Ziel"), null when reached or not comparable. */
  over: number | null;
  /** Daily target-country best price, oldest → newest (the badge trend), null when the badge has none. */
  trend: (number | null)[] | null;
  /** Last change of `price` (1.1.2), null when there is nothing to compare or the price is only the last known one. */
  change: PriceChange | null;
  /** Basis of every price above. */
  basis: PriceBasis;
}

const positive = (cents: number | null | undefined) => (typeof cents === 'number' && Number.isFinite(cents) && cents > 0 ? cents : null);
/** Only enabled target rules on the shown basis can be compared with the price ("Ziel erreicht", "über Ziel"). */
const comparable = (rule: TargetRule | null | undefined, basis: PriceBasis) =>
  !!rule && rule.enabled && rule.mode === 'target' && rule.basis === basis && rule.target_cents !== null;

export function rowFacts(badge: PriceBadgeData | undefined, rule: TargetRule | null | undefined, basis: PriceBasis = 'base', showSurcharge = true): RowFacts {
  const fees = basis === 'estimate' ? badge?.with_fees : undefined;
  const priced = !!badge && badge.state === 'price';
  const price = !priced ? null : basis === 'estimate' ? positive(fees?.cents) : positive(badge!.cents);
  const other = price === null ? null : basis === 'estimate' ? positive(fees?.base_cents) : positive(badge!.estimate_cents);
  const best = basis === 'estimate' ? fees?.world : badge?.world;
  const world =
    best && Number.isFinite(best.cents)
      ? {
          cents: best.cents,
          other: positive(basis === 'estimate' ? best.base_cents : best.estimate_cents),
          region: best.region,
          source: best.source ?? null,
          activation: best.activation,
          fitsTarget: !!best.fits_target,
          change: best.change ?? null,
        }
      : null;
  // A saving against a price that is only the last known one would be invented (FUNC-03).
  const stale = price !== null && !!(basis === 'estimate' ? fees?.stale : badge?.stale);
  const saving = price !== null && !stale && world !== null && world.cents < price ? price - world.cents : null;
  const vpn = positive(basis === 'estimate' ? fees?.vpn_cents : badge?.vpn_cents);
  const surcharge = showSurcharge && price !== null && !stale && saving === null && vpn !== null && vpn > price ? vpn - price : null;
  const target = rule && rule.mode === 'target' ? rule.target_cents : null;
  const days = basis === 'estimate' ? fees?.trend : badge?.trend;
  const trend = days && days.some(value => value !== null) ? days : null;
  const change = (basis === 'estimate' ? fees?.change : badge?.change) ?? null;
  const source = price === null ? null : ((basis === 'estimate' ? fees?.source : badge?.source) ?? null);
  const region = price === null ? null : ((basis === 'estimate' ? fees?.region : badge?.region) ?? null);
  const lastChange = price !== null && !stale ? change : null;
  const bestPrice: RowFacts['best'] =
    world && (price === null || stale || world.cents < price)
      ? { cents: world.cents, other: world.other, region: world.region, source: world.source, vpn: !world.fitsTarget, stale: false, change: world.change }
      : price !== null
        ? { cents: price, other, region, source, vpn: false, stale, change: lastChange }
        : null;
  // 1.5.1: an alarm "auch mit VPN" compares the cheaper of both prices, the others the target-country price.
  const watched = rule?.reach === 'world' ? bestPrice && { cents: bestPrice.cents, stale: bestPrice.stale } : price !== null ? { cents: price, stale } : null;
  const compared = comparable(rule, basis) && watched ? watched.cents : null;
  const goal = rule?.target_cents ?? 0;
  return {
    hasStorePrice: badge?.store != null && !badge.store.stale,
    price,
    other,
    source,
    region,
    stale,
    world,
    best: bestPrice,
    saving,
    share: saving !== null ? saving / price! : null,
    surcharge,
    surchargeShare: surcharge !== null ? surcharge / price! : null,
    target,
    watched: watched?.cents ?? null,
    // A price that is only the last known one reaches nothing: the alarm does not fire on it either (1.5.1).
    reached: compared !== null && compared <= goal && !watched!.stale,
    over: compared !== null && compared > goal ? compared - goal : null,
    trend,
    change: lastChange,
    basis,
  };
}

/**
 * "Store-Preise" (1.5.0): the row with the current Xbox Store price as its target-country price, so the column, the saving
 * and the sort follow the store. Preis VPN and Bestpreis stay the comparison of every shop. A store price has no fees: it
 * is the same on both bases. Without a current store price the row stays as it is.
 */
export function storeFacts(
  badge: PriceBadgeData | undefined,
  rule: TargetRule | null | undefined,
  basis: PriceBasis,
  showSurcharge: boolean,
  region: string | null,
): RowFacts {
  const facts = rowFacts(badge, rule, basis, showSurcharge);
  const store = badge?.store;
  if (!badge || !store || store.stale) return facts;
  const own = { cents: store.cents, source: 'xbox', region, stale: false, change: null, observed_at: store.observed_at };
  const priced: PriceBadgeData = {
    ...badge,
    ...own,
    state: 'price',
    estimate_cents: store.cents,
    with_fees: badge.with_fees && { ...badge.with_fees, ...own, base_cents: store.cents },
  };
  const shown = rowFacts(priced, rule, basis, showSurcharge);
  // The alarm looks at every offer, whatever the column shows.
  return { ...shown, best: facts.best, watched: facts.watched, reached: facts.reached, over: facts.over };
}

/**
 * Shops named by the filter text (0.7.4): every shop whose name starts with it, from three letters on ("eneb", "Driffle").
 * The list then also shows the rows where such a shop has the cheapest price, in Preis DE or Preis VPN.
 */
export function filterShops(text: string, names: Record<string, string>): string[] {
  const query = text.trim().toLocaleLowerCase('de-DE');
  if (query.length < 3) return [];
  return Object.entries(names)
    .filter(([, name]) => name.toLocaleLowerCase('de-DE').startsWith(query))
    .map(([id]) => id);
}

/** Shops shown in the target and best price columns (1.5.0). Count a shared source once per game. */
export function cheapestShops(facts: RowFacts): string[] {
  // Only current prices: a last-known price is no cheapest shop (1.5.0).
  const best = facts.best && !facts.best.stale ? facts.best.source : null;
  const shops = facts.source && !facts.stale ? [facts.source] : [];
  if (best && !shops.includes(best)) shops.push(best);
  return shops;
}

/** The text filter: a title or alias contains the text, or a named shop ([filterShops]) has the row's cheapest price. */
export function matchesText(titles: string[], facts: RowFacts, text: string, shops: string[]): boolean {
  const query = text.trim().toLocaleLowerCase('de-DE');
  if (!query) return true;
  if (titles.some(title => title.toLocaleLowerCase('de-DE').includes(query))) return true;
  return shops.some(shop => facts.source === shop || facts.world?.source === shop);
}

/** 'pause': wishes paused on their own (0.9.0); a fact of the item, checked by the list itself. */
export type ChipFilter = 'alle' | 'ziel' | 'welt' | 'store' | 'offen' | 'pause';
const isWorldCheaper = (facts: RowFacts) => facts.share !== null && facts.share >= WORLD_SHARE - 1e-9;
export function matchesChip(facts: RowFacts, chip: ChipFilter): boolean {
  if (chip === 'ziel') return facts.reached;
  if (chip === 'welt') return isWorldCheaper(facts);
  if (chip === 'store') return facts.hasStorePrice;
  if (chip === 'offen') return facts.price === null;
  return true;
}

export interface Row {
  item: WishlistItem;
  facts: RowFacts;
}

const localDay = (seconds: number) => {
  const date = new Date(seconds * 1000);
  return `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`;
};

/** "Wünsche" ticks: cumulative number of items per local day they were added (empty without creation dates). */
export function addedTicks(items: WishlistItem[]): number[] {
  const dates = items
    .map(item => item.created_at)
    .filter(at => Number.isFinite(at) && at > 0)
    .sort((a, b) => a - b);
  if (!dates.length) return [];
  const ticks: number[] = [];
  let last = '';
  dates.forEach((at, index) => {
    const day = localDay(at);
    if (day === last) ticks[ticks.length - 1] = index + 1;
    else {
      ticks.push(index + 1);
      last = day;
    }
  });
  return ticks;
}

const reachedOn = (row: Row, rule: TargetRule | null | undefined, day: number) => {
  const value = row.facts.trend?.[day];
  return comparable(rule, row.facts.basis) && value !== null && value !== undefined && value <= rule!.target_cents!;
};

/**
 * "Ziel erreicht" from the trend: `since` = items reached now that were not reached at the end of yesterday
 * (null when no row carries a trend), `ticks` = reached items per day of the last `days` days (empty without a trend).
 */
export function reachedTrend(rows: Row[], rules: Record<string, TargetRule | undefined>, days = 9): { since: number | null; ticks: number[] } {
  // The trend holds target-country prices only: an alarm "auch mit VPN" has no past to compare with (1.5.1).
  rows = rows.filter(row => rules[row.item.id]?.reach !== 'world');
  const withTrend = rows.filter(row => row.facts.trend !== null);
  if (!withTrend.length) return { since: null, ticks: [] };
  const length = Math.max(...withTrend.map(row => row.facts.trend!.length));
  const yesterday = length - 2;
  const since = rows.filter(row => row.facts.reached && row.facts.trend !== null && !reachedOn(row, rules[row.item.id], yesterday)).length;
  const ticks: number[] = [];
  for (let day = Math.max(0, length - days); day < length; day++) ticks.push(withTrend.filter(row => reachedOn(row, rules[row.item.id], day)).length);
  return { since, ticks };
}

interface CheaperKpi {
  count: number;
  best: Row | null;
  ticks: number[];
}
/** "Mit VPN günstiger": rows whose cheapest region is at least 20 % below the target-country price, the biggest saving and the sorted savings. */
export function cheaperKpi(rows: Row[]): CheaperKpi {
  const cheaper = rows.filter(row => isWorldCheaper(row.facts));
  const best = rows.reduce<Row | null>((top, row) => (row.facts.saving !== null && (top === null || row.facts.saving > top.facts.saving!) ? row : top), null);
  return { count: cheaper.length, best, ticks: cheaper.map(row => row.facts.saving!).sort((a, b) => a - b) };
}

/** First two words of a title for the KPI foot ("Indiana Jones und der Große Kreis" → "Indiana Jones"). */
export const shortTitle = (title: string) =>
  title
    .split(/\s+/)
    .filter(Boolean)
    .slice(0, 2)
    .join(' ')
    .replace(/[:,–-]+$/, '');

interface FetchKpi {
  used: number;
  limit: number;
  demand: number;
  ticks: number[];
  /** The owner paused the automatic checks (0.7.0). */
  paused: boolean;
  /**
   * Shops whose daily demand is above their own limit (PROD-14). Per shop, not summed: a shop with room to spare cannot run
   * the checks of another one.
   */
  short: string[];
}
/** "Abrufe heute" summed over the enabled shops; with demand and the hourly ticks. */
export function fetchKpi(status: FetchStatusResponse | null, nowMs = Date.now()): FetchKpi | null {
  const shops = status?.shops.filter(shop => shop.enabled) ?? [];
  if (!shops.length) return null;
  const used = shops.reduce((sum, shop) => sum + shop.budget.used, 0);
  const limit = shops.reduce((sum, shop) => sum + shop.budget.limit, 0);
  const demand = shops.reduce((sum, shop) => sum + shop.budget.demand_per_day, 0);
  const hours = shops.map(shop => shop.budget.by_hour);
  const perHour = Array.from({ length: 24 }, (_, hour) => hours.reduce((sum, list) => sum + (list[hour] ?? 0), 0));
  // Up to the current hour (or the last hour with requests, if the server clock is ahead): later hours are still empty.
  const lastActive = perHour.reduce((last, value, hour) => (value > 0 ? hour : last), -1);
  const end = Math.max(new Date(nowMs).getHours(), lastActive);
  let total = 0;
  const ticks = perHour.slice(0, end + 1).map(value => (total += value));
  const short = shops.filter(shop => shop.budget.demand_per_day > shop.budget.limit).map(shop => shop.source);
  return { used, limit, demand, ticks, paused: !!status?.paused_at, short };
}

/** Was an alarm (not a test message) delivered today (local day)? */
export function alarmSentToday(events: AlertEvent[] | null | undefined, nowMs = Date.now()): boolean {
  const today = localDay(nowMs / 1000);
  return !!events?.some(event => event.wish_id !== null && event.sent_at !== null && localDay(event.sent_at) === today);
}

/** Bar heights (px) of the 14-day sparkline, scaled like the prototype (22 px track, min 3 px); null days stay empty. */
export function sparkHeights(trend: (number | null)[]): (number | null)[] {
  const values = trend.filter((value): value is number => value !== null);
  if (!values.length) return trend.map(() => null);
  const low = Math.min(...values) * 0.92,
    high = Math.max(...values);
  return trend.map(value => (value === null ? null : Math.max(3, ((value - low) / (high - low || 1)) * 22)));
}

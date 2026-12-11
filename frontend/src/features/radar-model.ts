// Preisradar (1.4.0): pure helpers that turn the price spans of `GET /radar` into a recommendation per game. The page, the
// count in the navigation and the price outlook of the game page use the same functions, so they always agree. No React.
import type { Span } from './history-model.ts';
import { spanColumns } from './history-model.ts';
import type { Outlook, OutlookResult } from './price-outlook.ts';
import { MIN_DAYS, OUTLOOK_DAYS, outlookText, priceOutlook } from './price-outlook.ts';

/** GET /radar: the price spans of every wished game (or of `?id=`), over `days` days up to the server's `now`. */
export interface RadarView {
  now: number;
  days: number;
  target_country: string;
  items: Record<string, TrendSpans>;
}
export interface TrendSpans {
  /** Best price valid in the target country. */
  home: Span[];
  /** Cheapest in-stock price of any region. */
  world: Span[];
  /** The current prices by the rules of the wishlist and the game page; the spans only tell the history. */
  current: { home: number | null; world: number | null };
}

/** Which price the radar judges: the cheaper of Preis DE and Preis VPN ("Bestpreis"), or the target-country price. */
export type RadarBasis = 'best' | 'home';
export const RADAR_BASIS_KEY = 'keyhunter.radar.basis';
export function storedBasis(): RadarBasis {
  try {
    return localStorage.getItem(RADAR_BASIS_KEY) === 'home' ? 'home' : 'best';
  } catch {
    return 'best';
  }
}

export type Verdict = 'buy' | 'wait' | 'up' | 'stable' | 'few';
/** Verdicts in the order of the page. */
export const VERDICTS: { id: Verdict; label: string }[] = [
  { id: 'buy', label: 'Jetzt zuschlagen' },
  { id: 'wait', label: 'Abwarten' },
  { id: 'up', label: 'Wird teurer' },
  { id: 'stable', label: 'Stabil' },
  { id: 'few', label: 'Zu wenig Verlauf' },
];
export const verdictLabel = (verdict: Verdict) => VERDICTS.find(v => v.id === verdict)!.label;

/** At the 90-day low: today's price at most this much above the lowest day … */
const LOW_MARGIN = 0.005;
/** … and at least this much below the usual price, so a flat price is no "low". */
const LOW_DEPTH = 0.03;

export interface Judgement {
  verdict: Verdict;
  reason: string;
}
/**
 * The recommendation of an outlook: a running discount (it will most likely end) or a price at its 90-day low that is not
 * falling is a buy; a falling price or a due discount means waiting; then rising and stable. Null without a current price.
 */
export function judge(result: OutlookResult | null, money: (cents: number) => string): Judgement | null {
  if (!result) return null;
  if (result.kind === 'too_little')
    return { verdict: 'few', reason: `Erst ${result.days} ${result.days === 1 ? 'Tag' : 'Tage'} Verlauf, ab ${MIN_DAYS} Tagen gibt es eine Einschätzung.` };
  const o = result.outlook;
  const text = outlookText(o, money).reason;
  if (o.rule === 'discount_now') return { verdict: 'buy', reason: text };
  if (o.direction === 'falling') return { verdict: 'wait', reason: text };
  if (atLow(o))
    return {
      verdict: 'buy',
      reason: `Tiefstwert der letzten ${OUTLOOK_DAYS} Tage, ${Math.round(((o.usual - o.now) / o.usual) * 100)} % unter dem üblichen Preis; kein weiterer Fall in Sicht.`,
    };
  if (o.direction === 'rising') return { verdict: 'up', reason: text };
  return { verdict: 'stable', reason: o.levelShift ? text : 'Der Preis bewegt sich kaum; Warten bringt voraussichtlich nichts.' };
}
const atLow = (o: Outlook) => o.now <= o.low * (1 + LOW_MARGIN) && o.now <= o.usual * (1 - LOW_DEPTH);

export interface RadarFacts {
  /** Daily lowest price of the basis, oldest first (index 0 = 89 days back), null for a day without a price. */
  daily: (number | null)[];
  now: number | null;
  result: OutlookResult | null;
  judgement: Judgement | null;
}

/** Daily prices, outlook and recommendation of one game on a basis. */
export function radarFacts(spans: TrendSpans, basis: RadarBasis, now: number, money: (cents: number) => string): RadarFacts {
  const days = spanColumns(spans.home, basis === 'best' ? spans.world : [], OUTLOOK_DAYS, OUTLOOK_DAYS, now);
  const daily = days.map(column => {
    const home = column.home?.cents ?? null,
      world = column.world?.cents ?? null;
    return home === null ? world : world === null ? home : Math.min(home, world);
  });
  const home = spans.current.home,
    world = basis === 'best' ? spans.current.world : null;
  const current = home === null ? world : world === null ? home : Math.min(home, world);
  // Today is the current price, as everywhere else (the last span may still run while the offer view rejects it).
  daily[daily.length - 1] = current;
  const result = priceOutlook(daily, current);
  return { daily, now: current, result, judgement: judge(result, money) };
}

/** Change of today's price against the day `back` days ago, at most the oldest day of the window (a share, negative =
 *  cheaper); null without both prices. */
export function changeOver(facts: RadarFacts, back: number): number | null {
  const then = facts.daily[Math.max(0, facts.daily.length - 1 - back)];
  return facts.now === null || then == null ? null : (facts.now - then) / then;
}

/** The number of games to buy now, for the navigation. */
export function buyCount(view: RadarView, basis: RadarBasis): number {
  const money = (cents: number) => String(cents);
  return Object.values(view.items).filter(spans => radarFacts(spans, basis, view.now, money).judgement?.verdict === 'buy').length;
}

/** "−36 %", "+4 %", "±0 %" of a share. */
export function percent(share: number): string {
  const value = Math.round(share * 100);
  return `${value > 0 ? '+' : value < 0 ? '−' : '±'}${Math.abs(value)} %`;
}

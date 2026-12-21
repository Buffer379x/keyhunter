// Recurring sales (1.6.0): from up to a year of the own price history, when a game was clearly cheaper before. No outside
// sale calendar and no guess: with too little history or fewer than two finished lows nothing is claimed, and a next date is
// named only from three lows on that came at similar distances. "Preis DE" and "Preis VPN" are judged apart. No React.
//  - usual price of a day: the median of the priced days up to 45 days before and after it, so a lasting price cut moves the
//    usual price and is no sale.
//  - low: starts from a higher price on a day at least 20 % below the usual price and ends only when the price rises above that
//    limit again; two lows less than a week apart are one. One that does not end is a lasting cut and no sale.
import { spanColumns } from './history-model.ts';
import { LEVEL_DAYS } from './price-outlook.ts';
import type { Span } from './history-model.ts';

/** Days the server reads for it (`YEAR_DAYS` in radar.rs). */
const PATTERN_DAYS = 365;
/** Days between the first price and today before anything is said. */
export const PATTERN_MIN_DAYS = 180;
/** Share of these days that must have a price: a history full of holes hides the sales between them. */
const COVERAGE = 0.6;
const WINDOW = 45;
const DEPTH_PERCENT = 20;
const JOIN_DAYS = 7;
/** Largest distance of a gap from the mean gap, as a share of it, for a rhythm. */
const RHYTHM = 0.35;

interface Low {
  /** Days back of the first and the last low day (0 = today). */
  from: number;
  to: number;
  /** Share below the usual price at the deepest day. */
  depth: number;
  /** Usual price it is measured against: the highest one seen while the price was low. The median itself follows a long low. */
  usual: number;
}
export type SalePattern =
  | { kind: 'too_little'; days: number }
  /** Enough history, but fewer than two finished lows. */
  | { kind: 'none'; lows: Low[] }
  /**
   * `gap`: mean days between the starts, only for a rhythm; `next`: days until the next start by it (negative: overdue), null
   * while a low runs (`running`).
   */
  | { kind: 'pattern'; lows: Low[]; gap: number | null; next: number | null; running: boolean };

const median = (values: number[]) => {
  const sorted = [...values].sort((a, b) => a - b);
  const mid = sorted.length >> 1;
  return sorted.length % 2 ? sorted[mid] : (sorted[mid - 1] + sorted[mid]) / 2;
};

/** The pattern of daily lowest prices, oldest first and today last, null for a day without a price. */
export function salePattern(daily: (number | null)[]): SalePattern {
  const first = daily.findIndex(cents => cents !== null);
  const days = first < 0 ? 0 : daily.length - first;
  const priced = daily.filter(cents => cents !== null).length;
  if (days < PATTERN_MIN_DAYS || priced < days * COVERAGE) return { kind: 'too_little', days: Math.min(days, priced) };
  const last = daily.length - 1;
  const lows: Low[] = [];
  let open: Low | null = null;
  /** A higher price was seen before: a history that begins inside a low does not know when it started. */
  let higher = false;
  // Compared in whole cents, so exactly 20 % is low enough.
  const isLow = (cents: number, usual: number) => cents * 100 <= usual * (100 - DEPTH_PERCENT);
  daily.forEach((cents, index) => {
    if (cents === null) return;
    const usual = median(daily.slice(Math.max(0, index - WINDOW), index + WINDOW + 1).filter((value): value is number => value !== null));
    const back = last - index;
    if (open) {
      open.usual = Math.max(open.usual, isLow(cents, usual) ? usual : 0);
      if (isLow(cents, open.usual)) {
        open.to = back;
        open.depth = Math.max(open.depth, 1 - cents / open.usual);
        // Longer than the median looks back: the new normal price, the next low is measured against it.
        if (open.from - back > WINDOW) open = null;
        return;
      }
      lows.push(open);
      open = null;
    }
    if (!isLow(cents, usual)) higher = true;
    else if (higher) {
      const before: Low | undefined = lows[lows.length - 1];
      if (before && before.to - back <= JOIN_DAYS) {
        open = lows.pop()!;
        open.to = back;
        open.depth = Math.max(open.depth, 1 - cents / open.usual);
      } else open = { from: back, to: back, depth: 1 - cents / usual, usual };
    }
  });
  // A low that still runs is no finished one: it does not count as a past sale. After three weeks it is the new price, as in
  // the outlook above it.
  const running = open !== null && (open as Low).from < LEVEL_DAYS;
  if (lows.length < 2) return { kind: 'none', lows };
  const gaps = lows.slice(1).map((low, index) => lows[index].from - low.from);
  const mean = gaps.reduce((sum, gap) => sum + gap, 0) / gaps.length;
  const steady = gaps.length >= 2 && gaps.every(gap => Math.abs(gap - mean) <= mean * RHYTHM);
  return { kind: 'pattern', lows, gap: steady ? mean : null, next: steady && !running ? Math.round(mean - lows[lows.length - 1].from) : null, running };
}

/** The same from the spans of `GET /radar?id=…&history=year`. */
export const patternOfSpans = (spans: Span[], now: number) =>
  salePattern(spanColumns(spans, [], PATTERN_DAYS, PATTERN_DAYS, now).map(column => column.home?.cents ?? null));

/** "Juli", with the year when it is not the current one: "November 2025". */
function month(now: number, back: number): string {
  const date = new Date(now * 1000);
  const year = date.getFullYear();
  date.setHours(12, 0, 0, 0);
  date.setDate(date.getDate() - back);
  return date.toLocaleDateString('de-DE', date.getFullYear() === year ? { month: 'long' } : { month: 'long', year: 'numeric' });
}
const percent = (share: number) => `${Math.round(share * 100)} %`;
const distance = (days: number) =>
  days >= 45 ? `${Math.round(days / 30.4)} Monate` : days >= 14 ? `${Math.round(days / 7)} Wochen` : `${Math.round(days)} Tage`;

/** One sentence about a pattern, two with a rhythm. */
export function patternText(pattern: SalePattern, now: number): string {
  if (pattern.kind === 'too_little') return 'Der Verlauf reicht noch nicht für eine Aussage.';
  if (pattern.kind === 'none')
    return pattern.lows.length
      ? `Bisher nur ein Tiefpunkt, im ${month(now, pattern.lows[0].from)} (−${percent(pattern.lows[0].depth)}). Daraus lässt sich nichts ableiten.`
      : 'Bisher nie deutlich reduziert.';
  const [before, latest] = pattern.lows.slice(-2);
  const [a, b] = [month(now, before.from), month(now, latest.from)];
  const text =
    a === b
      ? `Zuletzt zweimal im ${b} reduziert (−${percent(before.depth)} und −${percent(latest.depth)}).`
      : `Zuletzt im ${a} (−${percent(before.depth)}) und im ${b} (−${percent(latest.depth)}) reduziert.`;
  if (pattern.running) return `${text} Gerade läuft wieder ein Tiefpunkt.`;
  if (pattern.gap === null) return `${text} Ein fester Abstand ist ${pattern.lows.length > 2 ? 'nicht erkennbar' : 'daraus noch nicht ablesbar'}.`;
  const next = pattern.next! <= 7 ? 'der nächste Tiefpunkt wäre bald fällig' : `der nächste Tiefpunkt käme etwa im ${month(now, -pattern.next!)}`;
  return `${text} Bisher etwa alle ${distance(pattern.gap)}, ${next}.`;
}

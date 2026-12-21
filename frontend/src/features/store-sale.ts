import { money } from './price-format.ts';

/** A price of the Xbox Store (1.5.0): the current price, the regular one when discounted, the end of the discount (unix s). */
interface StoreQuote {
  cents: number;
  list_cents?: number | null;
  until?: number | null;
  stale?: boolean;
}

export interface StoreSale {
  cents: number;
  list: number;
  /** Rounded discount in percent, at least 1. */
  percent: number;
  until: number | null;
}

/** The running discount of a store price, null without one: not stale, a regular price above the current one, not ended. */
export function storeSale(quote: StoreQuote | null | undefined, nowMs = Date.now()): StoreSale | null {
  if (!quote || quote.stale || !quote.list_cents || quote.list_cents <= quote.cents) return null;
  if (quote.until && quote.until * 1000 <= nowMs) return null;
  const percent = Math.max(1, Math.round((1 - quote.cents / quote.list_cents) * 100));
  return { cents: quote.cents, list: quote.list_cents, percent, until: quote.until ?? null };
}

/** "Endet bald" (1.6.0): a known end within the next 48 hours. */
const SOON = 48 * 3600;
/** "noch 31 Std." of a discount that ends soon, else null. */
export function endsSoon(sale: StoreSale | null, nowMs = Date.now()): string | null {
  if (!sale?.until) return null;
  const left = sale.until - nowMs / 1000;
  if (left <= 0 || left > SOON) return null;
  return left < 3600 ? 'noch unter 1 Std.' : `noch ${Math.floor(left / 3600)} Std.`;
}

const day = (seconds: number) => new Date(seconds * 1000).toLocaleDateString('de-DE', { day: '2-digit', month: '2-digit' });

/** "−75 % bis 07.01." or "−75 %" without a known end. */
export const saleShort = (sale: StoreSale) => `−${sale.percent} %${sale.until ? ` bis ${day(sale.until)}` : ''}`;

/** "Xbox Store: −75 % bis 07.01., regulär 69,99 €", the tooltip and accessible name of the % symbol. */
export const saleText = (sale: StoreSale) => `Xbox Store: ${saleShort(sale)}, regulär ${money(sale.list)}`;

import type { Assigned, Mismatch } from './offers-model.ts';
import { mismatchText } from './offers-model.ts';

/** One open mapping of the page "Prüfen" (1.6.1, `GET /reviews`): the shop product next to the game it was found for. */
export interface ReviewItem {
  id: number;
  wish_id: string;
  game: string;
  cover_url: string | null;
  platform_id: number;
  source: string;
  name: string | null;
  url: string;
  /** `confirmed`: only here because of a new title or a second game with the same product. */
  review: 'pending' | 'confirmed';
  can_confirm: boolean;
  mismatch: Mismatch[];
  /** False for anything but an Xbox key for this system: never confirmable (FUNC-04). */
  manual_allowed: boolean;
  renamed: { from: string; to: string } | null;
  assigned_elsewhere: Assigned[];
  product: { name: string; region: string | null; activation: string; availability: string };
  cents: number | null;
}
export interface ReviewsView {
  items: ReviewItem[];
  /** Mappings the shop has not delivered product data for yet. */
  waiting: number;
  target_country: string;
}

const fold = (text: string) =>
  text
    .toLocaleLowerCase('de')
    .replace(/[^\p{L}\p{N}]+/gu, ' ')
    .trim();

/** Why a mapping waits for the owner: short pills, `detail` is the full sentence. */
export function reviewReasons(item: ReviewItem): { label: string; detail: string }[] {
  const reasons: { label: string; detail: string }[] = [];
  const text = mismatchText(item.mismatch, item.game);
  if (item.review === 'pending') {
    if (item.mismatch.includes('key_type'))
      reasons.push({ label: 'Kein Xbox-Key', detail: 'Laut Shop ist das kein Aktivierungscode, sondern etwa ein Konto.' });
    if (item.mismatch.includes('title'))
      reasons.push({ label: fold(item.product.name).startsWith(fold(item.game)) ? 'Andere Edition?' : 'Titel weicht ab', detail: text });
    if (item.mismatch.includes('platform')) reasons.push({ label: 'Andere Plattform', detail: text });
    if (item.mismatch.includes('platform_unknown')) reasons.push({ label: 'Shop nennt keine Plattform', detail: text });
    if (item.mismatch.includes('year')) reasons.push({ label: 'Gleichnamiges Spiel?', detail: text });
  }
  if (item.renamed) reasons.push({ label: 'Name beim Shop geändert', detail: `Bisher „${item.renamed.from}“.` });
  if (item.assigned_elsewhere.length > 0) reasons.push({ label: 'Doppelt zugeordnet', detail: 'Dasselbe Produkt gehört auch zu einem anderen Spiel.' });
  if (reasons.length === 0) reasons.push({ label: 'Noch nicht bestätigt', detail: 'Titel, Edition und Plattform passen laut Shop.' });
  return reasons;
}

/** Whether "Bestätigen" settles anything: not for a product that is no key, nor for one that is only assigned twice. */
export const confirmable = (item: ReviewItem) => item.manual_allowed && (item.review === 'pending' || !!item.renamed);

/** "in DE aktivierbar", for the line below the product name. */
export function activationText(activation: string, country: string): string {
  if (activation === 'confirmed' && country) return `in ${country} aktivierbar`;
  if (activation === 'blocked' && country) return `in ${country} nicht aktivierbar`;
  return country ? `Aktivierung in ${country} ungeklärt` : 'Aktivierung ungeklärt';
}

/** "5 Zuordnungen in 4 Spielen brauchen deine Entscheidung". */
export function reviewSummary(items: ReviewItem[]): string {
  const games = new Set(items.map(item => item.wish_id)).size;
  return items.length === 1
    ? '1 Zuordnung braucht deine Entscheidung'
    : `${items.length} Zuordnungen in ${games} ${games === 1 ? 'Spiel' : 'Spielen'} brauchen deine Entscheidung`;
}

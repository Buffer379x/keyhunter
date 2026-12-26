// When the shops are asked about a game next (1.6.3): the texts of the line in the game's head and of its table.
import { relativeTime } from '../time.ts';
import { countryData } from './regions.ts';
import { untilText } from './settings/format.ts';

/** One check of a game: the price of one product or the search of one shop (backend jobs/forecast.rs). */
export interface Check {
  id: number;
  source: string;
  name: string;
  kind: string;
  link_id: number | null;
  region: string | null;
  /** Estimated start; null while it runs or is held, and when it is not expected within three days. */
  at: number | null;
  running: boolean;
  /** Asked for with "Jetzt prüfen": first in the queue. */
  requested: boolean;
  /** Why it does not run at all: shop switched off, game paused, all checks paused, or an edition nobody looks at. */
  hold: string | null;
  /** Why the shop starts nothing right now: a pause after an error ("retry") or the daily budget is used up ("budget"). */
  waits: string | null;
  checked_at: number | null;
  last_error: string | null;
}
export interface CheckPlan {
  now: number;
  checks: Check[];
}
/** Answer of "Jetzt prüfen": checks now at the front, and those left out because they ran in the last 15 minutes. */
export interface RefreshAnswer {
  queued: number;
  recent: number;
}

const HOLDS: Record<string, string> = {
  shop: 'Shop ausgeschaltet',
  wish: 'Spiel pausiert',
  all: 'Abfragen pausiert',
  rest: 'ruht',
};
const checks = (count: number) => (count === 1 ? '1 Abfrage' : `${count} Abfragen`);

/** Checks the owner asked for that still have to run. */
export const asked = (plan: CheckPlan | null) => (plan?.checks ?? []).filter(check => check.requested && !check.hold);
/** Such a check can run now; its shop is not blocked for longer. */
export const checking = (plan: CheckPlan) => asked(plan).some(check => check.running || !check.waits);
/** The page reads every few seconds while a check runs or is about to because the owner asked for it. */
export const lively = (plan: CheckPlan) => checking(plan) || plan.checks.some(check => check.running);

/** "Preis · Türkei", "Suche nach Angeboten", "Produktdaten" of a product not read yet. */
export const checkWhat = (check: Pick<Check, 'kind' | 'region'>) =>
  check.kind === 'search' ? 'Suche nach Angeboten' : check.region ? `Preis · ${countryData(check.region).name}` : 'Produktdaten';

/** "in 12 Min.", "läuft gerade", "Spiel pausiert". */
export function checkWhen(check: Check, now: number): string {
  if (check.running) return 'läuft gerade';
  if (check.hold) return HOLDS[check.hold] ?? 'pausiert';
  return check.at === null ? 'in mehr als 3 Tagen' : untilText(check.at, now);
}
/** Why a check waits for its shop, null when it only waits for its turn. */
export const checkWaits = (check: Pick<Check, 'waits' | 'name'>) =>
  check.waits === 'budget' ? `Tagesbudget von ${check.name} verbraucht` : check.waits === 'retry' ? `${check.name} macht gerade Pause` : null;

/** The line in the head: when the next check runs, what it is, and when the game was checked last. */
export function planLine(plan: CheckPlan): { when: string; at: number | null; what: string; last: string } {
  const [first] = plan.checks;
  const checked = Math.max(0, ...plan.checks.map(check => check.checked_at ?? 0));
  const last = checked ? `zuletzt ${relativeTime(checked, plan.now * 1000)}` : 'noch nie geprüft';
  if (!first) return { when: 'keine geplant', at: null, what: '', last };
  const open = asked(plan);
  const when = checkWhen(first, plan.now);
  if (checking(plan)) return { when: 'läuft', at: null, what: `noch ${checks(open.length)}`, last };
  // The same reason for every check needs no shop beside it ("Spiel pausiert").
  const what = first.hold ? '' : (checkWaits(first) ?? `${first.name}, ${checkWhat(first)}`);
  return { when, at: first.at, what, last };
}

/** The popup after "Jetzt prüfen". */
export function refreshText({ queued, recent }: RefreshAnswer): string {
  if (!queued) return recent ? 'In den letzten 15 Minuten wurde schon alles geprüft.' : 'Gerade prüft kein eingeschalteter Shop dieses Spiel.';
  const front = queued === 1 ? '1 Abfrage steht jetzt ganz vorne.' : `${queued} Abfragen stehen jetzt ganz vorne.`;
  return recent ? `${front} ${recent} weitere ${recent === 1 ? 'lief' : 'liefen'} in den letzten 15 Minuten schon.` : front;
}

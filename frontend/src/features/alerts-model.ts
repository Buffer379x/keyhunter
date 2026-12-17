import type { PriceBadgeData } from '../api.ts';
import { rowFacts } from './wishlist-model.ts';
import type { TargetRule } from './wishlist-model.ts';

/** What the Preisalarme table needs from one alert rule (GET /alerts). */
export interface AlarmRule extends TargetRule {
  wish_id: string;
  title: string;
}

export interface AlarmRow {
  id: string;
  title: string;
  /** Target in cents; null for "Neuer Tiefstpreis" rules. */
  target: number | null;
  /** The price the rule watches, on its basis: the best of the target country, or of every region for "auch mit VPN" (1.5.1). */
  current: number | null;
  region: string | null;
  /** `current` needs a VPN. */
  vpn: boolean;
  /** current − target in cents (negative: below the target); null without both. */
  distance: number | null;
  reached: boolean;
  enabled: boolean;
  stale: boolean;
}

/**
 * Rows of the Preisalarme table, sorted by distance to the target (closest and reached first, as in the prototype),
 * then rules with a target but no price yet, then "Neuer Tiefstpreis" rules; ties by German title order.
 */
export function alarmRows(rules: AlarmRule[], badges: Record<string, PriceBadgeData | undefined>): AlarmRow[] {
  const rank = (row: AlarmRow) => (row.distance !== null ? 0 : row.target !== null ? 1 : 2);
  return rules
    .map(rule => {
      const facts = rowFacts(badges[rule.wish_id], rule, rule.basis);
      const world = rule.reach === 'world' ? facts.best : null;
      const current = rule.reach === 'world' ? (world?.cents ?? null) : facts.price;
      const target = rule.mode === 'target' ? rule.target_cents : null;
      const distance = target !== null && current !== null ? current - target : null;
      return {
        id: rule.wish_id,
        title: rule.title,
        target,
        current,
        region: world ? world.region : facts.region,
        vpn: !!world?.vpn,
        distance,
        reached: rule.enabled && distance !== null && distance <= 0,
        enabled: rule.enabled,
        stale: world ? world.stale : facts.stale,
      };
    })
    .sort((a, b) => rank(a) - rank(b) || (a.distance ?? 0) - (b.distance ?? 0) || a.title.localeCompare(b.title, 'de', { sensitivity: 'base', numeric: true }));
}

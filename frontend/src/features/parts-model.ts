// "Einzelkauf prüfen" (1.7.0): the contents of an edition as a tree and the cheapest way to buy the wanted ones, without
// React (unit-tested). The server sends every content with its prices (backend/src/parts.rs).
import type { WishlistItem } from '../api';

export interface PartOffer {
  cents: number;
  source: string;
  name: string;
  region: string | null;
  url: string;
  observed_at: number;
  /** Can be bought for the target country, so no VPN is needed. */
  home: boolean;
}
export interface PartOffers {
  /** Best key for the target country, the price of its Xbox Store, and the cheapest offer of any region. */
  key: PartOffer | null;
  store: PartOffer | null;
  world: PartOffer | null;
  /** Offers that do not match surely enough to count. */
  unsure: number;
}
export interface Part {
  id: string;
  /** The pack it belongs to; null directly in the edition. */
  parent: string | null;
  title: string;
  name: string;
  text: string | null;
  game: boolean;
  /** What the content probably is (`hintText`). */
  hint: string | null;
  /** The Xbox Store sells it by itself. */
  sold: boolean;
  offers: PartOffers;
}
export interface PartsView {
  status: string;
  checked_at: number | null;
  product: { url: string; title: string | null; chosen: boolean } | null;
  /** Shop requests still open. */
  pending: number;
  /** When the shops go on, while all that are still to ask rest (after an error, or the daily budget is used up). */
  resumes_at: number | null;
  edition: PartOffers;
  parts: Part[];
  skipped: string[];
  target_country: string;
}
export interface PartNode extends Part {
  children: PartNode[];
}
/** Best key and store of the target country, each of them alone, or any region. */
export type Column = 'home' | 'key' | 'store' | 'world';

/** Whether a wish can be compared: an edition or bundle (or a title typed by hand) for Xbox One or Series X|S. */
export const comparable = (item: Pick<WishlistItem, 'platform_id' | 'game'>) =>
  [169, 49].includes(item.platform_id) && (!item.game || ['edition', 'bundle', 'expanded_game'].includes(item.game.kind));

export function priceIn(offers: PartOffers, column: Column): PartOffer | null {
  if (column !== 'home') return offers[column];
  const { key, store } = offers;
  return key && (!store || key.cents < store.cents) ? key : store;
}
const priced = (part: Part) => !!(part.offers.key ?? part.offers.store ?? part.offers.world);

export function partTree(parts: Part[]): PartNode[] {
  const nodes = new Map(parts.map(part => [part.id, { ...part, children: [] as PartNode[] }]));
  const roots: PartNode[] = [];
  for (const node of nodes.values()) (nodes.get(node.parent ?? '')?.children ?? roots).push(node);
  return roots;
}

/** The single contents below a node; the node itself when it is no pack. */
export const leaves = (node: PartNode): PartNode[] => (node.children.length ? node.children.flatMap(leaves) : [node]);

export interface Plan {
  cents: number;
  /** What is bought, by id. */
  buy: Set<string>;
  /** Wanted contents without a price in this column. */
  missing: PartNode[];
}
const none = (): Plan => ({ cents: 0, buy: new Set(), missing: [] });
const join = (a: Plan, b: Plan): Plan => ({ cents: a.cents + b.cents, buy: new Set([...a.buy, ...b.buy]), missing: [...a.missing, ...b.missing] });

/**
 * The cheapest way to buy the contents that are not skipped: for every pack the pack itself or its parts, whichever
 * leaves fewer contents out, then whichever costs less.
 */
export function solve(nodes: PartNode[], column: Column, skipped: ReadonlySet<string>): Plan {
  return nodes.map(node => solveNode(node, column, skipped)).reduce(join, none());
}
function solveNode(node: PartNode, column: Column, skipped: ReadonlySet<string>): Plan {
  if (leaves(node).every(leaf => skipped.has(leaf.id))) return none();
  const price = priceIn(node.offers, column);
  const whole: Plan | null = price && { cents: price.cents, buy: new Set([node.id]), missing: [] };
  if (!node.children.length) return whole ?? { ...none(), missing: [node] };
  const single = solve(node.children, column, skipped);
  return whole && (single.missing.length > 0 || whole.cents <= single.cents) ? whole : single;
}

export interface PartRow {
  node: PartNode;
  depth: number;
  /** Sold neither by itself nor inside a pack of the edition. */
  missing: boolean;
  /** Title of the nearest pack with a price, for a content without one of its own. */
  inside: string | null;
  /** Contents of a pack that have no row of their own. */
  folded: string[];
}

/** The rows of the table; below the second level only what has a price of its own or is missing gets a row. */
export function partRows(nodes: PartNode[], depth = 0, inside: string | null = null): PartRow[] {
  return nodes.flatMap(node => {
    const own = priced(node);
    const pack = own ? node.title : inside;
    const below = partRows(node.children, depth + 1, pack);
    const shown = (row: PartRow) => row.depth < 2 || row.missing || priced(row.node);
    const direct = new Set(node.children.map(child => child.id));
    return [
      {
        node,
        depth,
        missing: !node.children.length && !own && !inside,
        inside: own || node.children.length ? null : inside,
        folded: below.filter(row => direct.has(row.node.id) && !shown(row)).map(row => row.node.title),
      },
      ...below.filter(shown),
    ];
  });
}

/** Whether all, some or none of the contents below a node are wanted. */
export function wanted(node: PartNode, skipped: ReadonlySet<string>): 'all' | 'some' | 'none' {
  const ids = leaves(node);
  const count = ids.filter(leaf => !skipped.has(leaf.id)).length;
  return count === ids.length ? 'all' : count ? 'some' : 'none';
}

/** The skipped contents after the box of a row was clicked: a pack that is partly wanted becomes wanted. */
export function toggled(node: PartNode, skipped: ReadonlySet<string>): Set<string> {
  const next = new Set(skipped);
  const skip = wanted(node, skipped) === 'all';
  for (const leaf of leaves(node)) {
    if (skip) next.add(leaf.id);
    else next.delete(leaf.id);
  }
  return next;
}

export interface Sum {
  /** Price of the wanted contents one by one; null when nothing of them can be bought here. */
  single: number | null;
  /** Wanted contents that are not part of `single`. */
  missing: number;
  edition: PartOffer | null;
  /** What the single purchase saves; negative when it costs more. */
  saves: number | null;
}

/**
 * The sums of a column. Those of a single shop ("Key DE", "Xbox Store") only count when they hold as much as the best of
 * both: a cheap sum with half of the contents would mislead.
 */
export function sumOf(column: Column, plans: Record<Column, Plan>, edition: PartOffers): Sum {
  const plan = plans[column];
  const short = column !== 'world' && plan.missing.length > plans.home.missing.length;
  const single = plan.buy.size && !short ? plan.cents : null;
  const whole = priceIn(edition, column);
  return { single, missing: plan.missing.length, edition: whole, saves: single !== null && whole ? whole.cents - single : null };
}

const HINTS: Record<string, string> = {
  currency: 'Spielwährung',
  music: 'Musik',
  multiplayer: 'Mehrspieler-Inhalt',
  cosmetic: 'Kostüm oder Aussehen',
  story: 'Story-Inhalt',
  bonus: 'Bonus-Gegenstand',
};
/** "vermutlich Mehrspieler-Inhalt": guessed from the words of the store page. */
export const hintText = (part: Part) => (part.hint && HINTS[part.hint] ? `vermutlich ${HINTS[part.hint]}` : null);
export const contentCount = (n: number) => (n === 1 ? '1 Inhalt' : `${n} Inhalte`);

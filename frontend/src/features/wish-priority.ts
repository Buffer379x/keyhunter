import type { Priority, WishlistItem } from '../api';

/**
 * Check priority of a wish (1.3.0). A lower one makes every check interval of the game three or eight times as long; the
 * price trend still decides the order within the game, so its cheapest offer stays the most frequently checked one.
 */
export const PRIORITIES: { value: Priority; label: string; hint: string }[] = [
  { value: 'normal', label: 'Normal', hint: 'Prüfabstände nach Preislage' },
  { value: 'low', label: 'Niedrig', hint: 'Dreimal so lange Abstände' },
  { value: 'lowest', label: 'Sehr niedrig', hint: 'Achtmal so lange Abstände' },
];
export const priorityOf = (item: Pick<WishlistItem, 'priority'>): Priority => item.priority ?? 'normal';
/** "Niedrig", "Sehr niedrig" or "Normal". */
export const priorityLabel = (item: Pick<WishlistItem, 'priority'>) => PRIORITIES.find(p => p.value === priorityOf(item))!.label;
/** "Priorität niedrig" for the pill; empty for the normal priority, which shows nothing. */
export const priorityText = (item: Pick<WishlistItem, 'priority'>) => (priorityOf(item) === 'normal' ? '' : `Priorität ${priorityLabel(item).toLowerCase()}`);
/** Tooltip of the pill: what the priority does. */
export const priorityTitle = (item: Pick<WishlistItem, 'priority'>) => {
  const p = PRIORITIES.find(entry => entry.value === priorityOf(item))!;
  return `${priorityText(item)}: ${p.hint.toLowerCase()} zwischen den Prüfungen. Die Spieleseite ändert sie.`;
};

/** A priority filter accepts any selected priority, or all if empty (1.5.0). */
export const matchesPriority = (item: Pick<WishlistItem, 'priority'>, chosen: Priority[]) => !chosen.length || chosen.includes(priorityOf(item));

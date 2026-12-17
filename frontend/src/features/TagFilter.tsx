import { useEffect, useMemo } from 'react';
import type { Priority, TagRef, WishlistItem } from '../api';
import { CheckList, selectionChips } from '../ui/FilterPanel';
import { PRIORITIES, matchesPriority, priorityOf } from './wish-priority';
import { numericId, useSelection } from './filter-selection';

/** The tags the wishlist uses, by name, each with the number of its games. */
function usedTags(items: WishlistItem[]): (TagRef & { count: number })[] {
  const byId = new Map<number, TagRef & { count: number }>();
  for (const item of items)
    for (const tag of item.tags ?? []) {
      const known = byId.get(tag.id);
      if (known) known.count += 1;
      else byId.set(tag.id, { ...tag, count: 1 });
    }
  return [...byId.values()].sort((a, b) => a.name.localeCompare(b.name, 'de', { sensitivity: 'base' }));
}

/** A game passes when it carries every chosen tag (1.3.0: "alle gewählten"). */
const hasTags = (item: WishlistItem, chosen: number[]) => chosen.every(id => item.tags?.some(tag => tag.id === id));

const isPriority = (value: unknown): value is Priority => PRIORITIES.some(p => p.value === value);

/** Tags and priorities share the same controls and matching rules on both pages (1.5.0). */
export function useWishFilters(page: 'wishlist' | 'radar', items: WishlistItem[] | null, onChange?: () => void) {
  const [chosenTags, chooseTags] = useSelection(`keyhunter.${page}.tags`, numericId, onChange);
  const [priority, choosePriority] = useSelection(`keyhunter.${page}.priority`, isPriority, onChange);
  const tags = useMemo(() => usedTags(items ?? []).map(tag => ({ ...tag, value: tag.id, label: tag.name })), [items]);
  const activeTags = chosenTags.filter(id => tags.some(tag => tag.id === id));
  // Forget tags removed from the last game only after a successful read.
  useEffect(() => {
    if (items && activeTags.length !== chosenTags.length) chooseTags(activeTags);
  }, [items, activeTags, chosenTags, chooseTags]);
  const tagSelection = { options: tags, chosen: activeTags, onChange: chooseTags };
  const priorities = {
    options: PRIORITIES.map(({ value, label }) => ({ value, label, count: items?.filter(item => priorityOf(item) === value).length ?? 0 })),
    chosen: priority,
    onChange: choosePriority,
  };
  return {
    matches: (item: WishlistItem) => hasTags(item, activeTags) && matchesPriority(item, priority),
    reset: () => {
      chooseTags([]);
      choosePriority([]);
    },
    chips: [...selectionChips('tag', tagSelection), ...selectionChips('priority', priorities)],
    sections: (
      <>
        {tags.length > 0 && <CheckList title="Tags" hint="Spiele mit allen gewählten Tags" {...tagSelection} />}
        <CheckList title="Priorität" hint="Nichts gewählt = alle" {...priorities} />
      </>
    ),
  };
}

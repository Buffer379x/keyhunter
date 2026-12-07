import type { TagRef, WishlistItem } from '../api';
import { Icon, TagChip } from '../components';
import Popover from './Popover';

/** The tags the wishlist uses, by name, each with the number of its games. */
export function usedTags(items: WishlistItem[]): (TagRef & { count: number })[] {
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
export const hasTags = (item: WishlistItem, chosen: number[]) => chosen.every(id => item.tags?.some(tag => tag.id === id));

/**
 * Tag filter of the wishlist (1.3.0): a menu of the tags in use, each a checkbox; several chosen show the games that carry
 * all of them. The button names the count of chosen tags.
 */
export default function TagFilter({
  tags,
  chosen,
  onChange,
  disabled = false,
}: {
  tags: (TagRef & { count: number })[];
  chosen: number[];
  onChange: (next: number[]) => void;
  disabled?: boolean;
}) {
  const toggle = (id: number) => onChange(chosen.includes(id) ? chosen.filter(other => other !== id) : [...chosen, id]);
  return (
    <Popover
      menu
      triggerLabel={chosen.length ? `Nach Tags filtern, ${chosen.length} gewählt` : 'Nach Tags filtern'}
      triggerClassName={`btn sm tag-filter-btn${chosen.length ? ' on' : ''}`}
      panelClassName="tag-filter"
      trigger={
        <>
          <Icon name="tag" />
          Tags{chosen.length ? ` · ${chosen.length}` : ''}
        </>
      }
    >
      {close => (
        <>
          <span className="label pause-menu-head">Spiele mit allen gewählten Tags</span>
          {tags.map(tag => (
            <button
              key={tag.id}
              type="button"
              role="menuitemcheckbox"
              aria-checked={chosen.includes(tag.id)}
              disabled={disabled}
              onClick={() => toggle(tag.id)}
            >
              <Icon name="check" className="menu-check" />
              <TagChip tag={tag} />
              <span className="tag-count mono">{tag.count}</span>
            </button>
          ))}
          {chosen.length > 0 && (
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onChange([]);
                close();
              }}
            >
              <Icon name="x" />
              Auswahl aufheben
            </button>
          )}
        </>
      )}
    </Popover>
  );
}

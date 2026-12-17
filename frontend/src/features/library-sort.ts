import type { LibraryItem } from '../api.ts';
export function libraryItems(items: LibraryItem[], systems: number[], sort: 'added' | 'name'): LibraryItem[] {
  return items
    .filter(item => systems.length === 0 || systems.includes(item.platform_id))
    .sort((a, b) => {
      const name = (a.game?.name ?? a.manual_title ?? '').localeCompare(b.game?.name ?? b.manual_title ?? '', 'de', { numeric: true, sensitivity: 'base' });
      return sort === 'name' ? name || b.acquired_at - a.acquired_at : b.acquired_at - a.acquired_at || name;
    });
}

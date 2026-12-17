import { useCallback, useState } from 'react';
import { api, CART_CHANGED } from '../api';
import type { LibraryItem, WishlistItem } from '../api';
import { Button, ConfirmDialog, Cover, EmptyState, Field, Icon, IconButton, Inset, Notice, PageHeading, Panel, PanelHead } from '../components';
import { DlcTag, itemName, platformName } from './catalog-ui';
import CatalogSearch from './CatalogSearch';
import { CheckList, FilterPanel, RadioList, selectionChips } from '../ui/FilterPanel';
import { numericId, useSelection } from './filter-selection';
import { libraryItems } from './library-sort';
import { notify, notifyError } from '../notify';
import { usePolled } from '../usePolled';

type Order = 'added' | 'name';
type View = 'tiles' | 'rows';
type Action = { kind: 'restore' | 'remove'; item: LibraryItem } | null;
const stored = (key: string, fallback: string) => {
  try {
    return localStorage.getItem(key) ?? fallback;
  } catch {
    return fallback;
  }
};
const store = (key: string, value: string) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* Keep in memory. */
  }
};
const SORT_KEY = 'keyhunter.library.order';
const VIEW_KEY = 'keyhunter.library.view';
const games = (n: number) => `${n} ${n === 1 ? 'Spiel' : 'Spiele'}`;
/** Lower case without accents, so "pokemon" finds "Pokémon" (0.9.0 filter). */
const fold = (text: string) =>
  text
    .normalize('NFKD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLocaleLowerCase('de');

interface Props {
  /** The add dialog of the library (top bar "Spiel hinzufügen" on this page): picks go straight in as owned. */
  addOpen: boolean;
  onAddOpen: (open: boolean) => void;
  onRestored: (item: WishlistItem) => void;
  onOpenWishlist: () => void;
  onCountChange: (count: number) => void;
}

export default function Library({ addOpen, onAddOpen, onRestored, onOpenWishlist, onCountChange }: Props) {
  const [items, setItems] = useState<LibraryItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState('');
  const [reload, setReload] = useState(0);
  const [action, setAction] = useState<Action>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  /** The cover buttons (restore, delete) only show after the lock in the page head is opened; every visit starts locked. */
  const [unlocked, setUnlocked] = useState(false);
  const [selectedSystems, chooseSystems] = useSelection('keyhunter.library.system', numericId);
  // A–Z is the default (0.6.5); a new key, so the earlier default "Zuletzt gekauft" does not stick.
  const [sort, setSort] = useState<Order>(() => (stored(SORT_KEY, 'name') === 'added' ? 'added' : 'name'));
  const [view, setView] = useState<View>(() => (stored(VIEW_KEY, 'tiles') === 'rows' ? 'rows' : 'tiles'));
  /** Full-text filter of the tiles and the list (0.9.0): title, edition and system; empty shows everything. */
  const [query, setQuery] = useState('');
  const systems = [...new Set(items.map(item => item.platform_id))].sort((a, b) => platformName(a).localeCompare(platformName(b), 'de'));
  const systemSelection = {
    options: systems.map(value => ({ value, label: platformName(value), count: items.filter(item => item.platform_id === value).length })),
    chosen: selectedSystems.filter(id => systems.includes(id)),
    onChange: chooseSystems,
  };
  const words = fold(query).split(/\s+/).filter(Boolean);
  const visible = libraryItems(items, systemSelection.chosen, sort).filter(item => {
    const text = fold(`${itemName(item)} ${platformName(item.platform_id)}`);
    return words.every(word => text.includes(word));
  });
  const order = (value: Order) => {
    setSort(value);
    store(SORT_KEY, value);
  };
  const show = (value: View) => {
    setView(value);
    store(VIEW_KEY, value);
  };
  const closeAdd = useCallback(() => onAddOpen(false), [onAddOpen]);
  function added(item: WishlistItem, created: boolean) {
    const entry = item as LibraryItem;
    // A wish moved over as bought leaves the cart (0.8.0).
    window.dispatchEvent(new Event(CART_CHANGED));
    if (created) {
      const rows = [entry, ...items.filter(row => row.id !== entry.id)];
      setItems(rows);
      onCountChange(rows.length);
    }
    if (systemSelection.chosen.length && !systemSelection.chosen.includes(entry.platform_id)) chooseSystems([]);
    notify(created ? `${itemName(entry)} ist jetzt in der Bibliothek.` : `${itemName(entry)} ist bereits in der Bibliothek.`);
  }

  usePolled<LibraryItem[]>('/library', {
    restart: [reload],
    onData: rows => {
      setItems(rows);
      onCountChange(rows.length);
      setLoading(false);
    },
    onError: e => {
      setLoadError(e instanceof Error ? e.message : 'Bibliothek konnte nicht geladen werden.');
      notifyError(e);
      setLoading(false);
    },
  });
  const retry = () => {
    setLoading(true);
    setLoadError('');
    setReload(n => n + 1);
  };

  const ask = useCallback((kind: 'restore' | 'remove', item: LibraryItem) => {
    setError('');
    setAction({ kind, item });
  }, []);
  async function confirm() {
    if (!action || busy) return;
    const { kind, item } = action;
    setBusy(true);
    setError('');
    try {
      if (kind === 'restore') {
        await api(`/library/${item.id}/restore`, 'POST', { confirm: true });
        setAction(null);
        onRestored(item);
      } else {
        await api(`/wishlist/${encodeURIComponent(item.id)}`, 'DELETE');
        const rows = items.filter(row => row.id !== item.id);
        setItems(rows);
        onCountChange(rows.length);
        setAction(null);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : kind === 'restore' ? 'Verschieben fehlgeschlagen.' : 'Entfernen fehlgeschlagen.');
      notifyError(e);
    } finally {
      setBusy(false);
    }
  }

  const empty = !loading && !loadError && items.length === 0;
  const sub = loading
    ? 'Wird geladen …'
    : items.length === 0
      ? 'Noch keine Spiele'
      : visible.length === items.length
        ? `${games(items.length)} gekauft`
        : `${visible.length} von ${games(items.length)}`;
  return (
    <section className="page library-page" aria-labelledby="library-title">
      <PageHeading
        id="library-title"
        title="Bibliothek"
        sub={sub}
        help="Gekaufte Spiele. KeyHunter fragt für sie keine Preise mehr ab; der gespeicherte Preisverlauf bleibt erhalten."
        actions={
          <IconButton className="lib-add" label="Spiel zur Bibliothek hinzufügen" onClick={() => onAddOpen(true)}>
            <Icon name="plus" />
          </IconButton>
        }
      />
      {loadError && (
        <Notice error>
          {loadError}
          <Button size="sm" onClick={retry}>
            Erneut laden
          </Button>
        </Notice>
      )}
      {empty ? (
        <Panel>
          <EmptyState
            icon="library"
            title="Noch keine Spiele in der Bibliothek"
            action={
              <div className="lib-empty-actions">
                <Button variant="primary" onClick={() => onAddOpen(true)}>
                  <Icon name="plus" />
                  Spiel hinzufügen
                </Button>
                <Button onClick={onOpenWishlist}>Zur Wunschliste</Button>
              </div>
            }
          >
            Füge gekaufte Spiele direkt hinzu, oder markiere sie auf der Wunschliste als gekauft; dann bleibt ihr Preisverlauf erhalten.
          </EmptyState>
        </Panel>
      ) : (
        !loadError && (
          /* (1.0.2) In a box like the wishlist: the tools in its head, the games on the inner surface. */
          <Panel aria-label="Gekaufte Spiele" className="lib-panel">
            {items.length > 0 && (
              <PanelHead className="lib-tools-row">
                <Field icon="search" className="filter-search">
                  <input
                    type="search"
                    placeholder="Bibliothek filtern …"
                    aria-label="Bibliothek filtern"
                    value={query}
                    maxLength={200}
                    onChange={event => setQuery(event.target.value)}
                  />
                </Field>
                <FilterPanel
                  title="Filter & Sortierung"
                  page="Bibliothek"
                  results={visible.length}
                  chips={selectionChips('system', systemSelection)}
                  reset={() => chooseSystems([])}
                >
                  <RadioList
                    title="Sortieren"
                    value={sort}
                    onChange={order}
                    options={[
                      { value: 'name', label: 'A–Z' },
                      { value: 'added', label: 'Zuletzt gekauft' },
                    ]}
                  />
                  <CheckList title="System" hint="Nichts gewählt = alle" {...systemSelection} />
                  <RadioList
                    segments
                    title="Ansicht"
                    value={view}
                    onChange={show}
                    options={[
                      { value: 'tiles', label: 'Kacheln' },
                      { value: 'rows', label: 'Liste' },
                    ]}
                  />
                </FilterPanel>
                <IconButton
                  className={`lib-lock${unlocked ? ' open' : ''}`}
                  aria-pressed={unlocked}
                  onClick={() => setUnlocked(open => !open)}
                  label={unlocked ? 'Bearbeiten sperren' : 'Bearbeiten entsperren'}
                >
                  <Icon name={unlocked ? 'unlock' : 'lock'} />
                </IconButton>
              </PanelHead>
            )}
            <Inset className="lib-wrap">
              {loading ? (
                <>
                  <p className="sr-only" role="status">
                    Bibliothek wird geladen …
                  </p>
                  <ul className={`lib lib-skeleton${view === 'rows' ? ' rows' : ''}`} aria-hidden="true">
                    {[0, 1, 2, 3, 4, 5].map(n => (
                      <li key={n} className="lib-item">
                        <span className="lib-ghost ghost-cover" />
                        <span className="lib-ghost line" />
                      </li>
                    ))}
                  </ul>
                </>
              ) : visible.length === 0 ? (
                <p className="empty">Kein Spiel passt zu diesem Filter.</p>
              ) : (
                <ul className={`lib${view === 'rows' ? ' rows' : ''}`} aria-label="Meine Spiele">
                  {visible.map(item => {
                    const name = itemName(item);
                    return (
                      <li key={item.id} className="lib-item">
                        <div className="lib-cover">
                          <Cover size="fluid" src={item.game?.cover_url} title={name} />
                          <DlcTag game={item.game} className="cover-tag" />
                          {unlocked && (
                            <div className="lib-tools">
                              <IconButton label={`${name} zurück in die Wunschliste`} onClick={() => ask('restore', item)}>
                                <Icon name="undo" />
                              </IconButton>
                              <IconButton variant="danger" label={`${name} aus der Bibliothek entfernen`} onClick={() => ask('remove', item)}>
                                <Icon name="trash" />
                              </IconButton>
                            </div>
                          )}
                        </div>
                        <div className="lib-info">
                          <b title={name}>
                            {name}
                            <DlcTag game={item.game} className="row-tag" />
                          </b>
                          <span className="lib-sub">{platformName(item.platform_id)}</span>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </Inset>
          </Panel>
        )
      )}
      <CatalogSearch target="library" open={addOpen} items={items} onClose={closeAdd} onAdded={added} />
      <ConfirmDialog
        open={action !== null}
        busy={busy}
        onCancel={() => setAction(null)}
        onConfirm={() => void confirm()}
        title={action?.kind === 'remove' ? 'Aus der Bibliothek entfernen?' : 'Zurück in die Wunschliste?'}
        confirmLabel={action?.kind === 'remove' ? 'Entfernen bestätigen' : 'In Wunschliste verschieben'}
        danger={action?.kind === 'remove'}
      >
        {action?.kind === 'remove' ? (
          <p>„{itemName(action.item)}“ wird dauerhaft aus der Bibliothek entfernt. Das lässt sich nicht rückgängig machen.</p>
        ) : (
          <p>
            „{action ? itemName(action.item) : ''}“ wird aus der Bibliothek wieder in die Wunschliste verschoben. Der gespeicherte Preisverlauf bleibt erhalten.
          </p>
        )}
        {error && <Notice error>{error}</Notice>}
      </ConfirmDialog>
    </section>
  );
}

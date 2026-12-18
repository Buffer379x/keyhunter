import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import type { PriceBadgeData, WishlistItem } from '../api';
import { api, CART_CHANGED } from '../api';
import { Button, EmptyState, Field, Help, Icon, Inset, Notice, Panel, PanelHead, Switch } from '../components';
import CatalogSearch from './CatalogSearch';
import FirstSteps from './FirstSteps';
import { fromList, listDepth, navigate, onRouteChange, returnToList, useRoute } from '../route';
import type { TabId } from '../route';
import GameDetail from './GameDetail';
import { useWishDetail, WishDialogs } from './useWishDetail';
import WishlistRow from './WishlistRow';
import { mergeBadges } from './price-badges';
import type { Rule } from './PriceAlerts';
import { nextSort, parseSort, serializeSort, sortWishlist } from './wishlist-sort';
import type { SortKey, WishlistSort } from './wishlist-sort';
import { cheapestShops, filterShops, matchesChip, matchesText, rowFacts, storeFacts } from './wishlist-model';
import { shopNames, shopTitle } from './shop-names';
import { storeSale } from './store-sale';
import { Pager, pageCount, useListView } from './list-view';
import type { ChipFilter, PriceBasis, Row, RowFacts } from './wishlist-model';
import { itemName } from './catalog-ui';
import { BADGE_POLL_MS, badgePollDelay, refreshing } from '../poll';
import { usePolled } from '../usePolled';
import { columnOrder, openMode, visibleColumns } from './wishlist-columns';
import type { WishlistColumn } from './wishlist-columns';
import { notify, notifyError } from '../notify';
import { useWishFilters } from './TagFilter';
import { useSelection } from './filter-selection';
import { CheckList, FilterPanel, FilterSection, RadioGroup, RadioList } from '../ui/FilterPanel';

interface Props {
  targetCountry: string | null;
  targetLabel: string;
  /** Column order, hidden columns and what opens the game page, from the settings (missing = defaults). */
  columns?: string[];
  hidden?: string[];
  opener?: string;
  /** Direction of the price-change arrows (1.1.3). */
  arrows?: 'price' | 'rating';
  /** "Ersparnis" also shows the surcharge with VPN when the target country is cheapest (1.3.1, on unless switched off). */
  surcharge?: boolean;
  /** The game page compares the other editions (1.5.2, on unless switched off). */
  editions?: boolean;
  /** Order and hidden columns of the offers table on the game page (0.8.2). */
  offersColumns?: string[];
  offersHidden?: string[];
  /** The add dialog; the top bar's "Spiel hinzufügen" opens it, so the state lives in the shell. */
  addOpen: boolean;
  onAddOpen: (open: boolean) => void;
  /** For the first steps (PROD-02): the IGDB state and whether a key shop is on; undefined while unknown. */
  indexState?: string;
  shopsActive?: boolean;
  /** Title of the open game for the breadcrumb (null without a selection). */
  onTitle: (title: string | null) => void;
  onSettings: () => void;
  onCountChange: (count: number) => void;
}

/**
 * Sortable column header: the first click sorts in the column's natural direction, the second reverses it, the third returns to
 * "newest first". `aria-sort` tells screen readers the state; on cards the panel takes over sorting (1.5.0).
 */
function SortHeader({
  id,
  sort,
  onSort,
  right = false,
  className = '',
  children,
}: {
  id: SortKey;
  sort: WishlistSort;
  onSort: (key: SortKey) => void;
  right?: boolean;
  className?: string;
  children: string;
}) {
  const active = sort.key === id;
  return (
    <th className={`${className}${right ? ' r' : ''}`.trim() || undefined} aria-sort={active ? (sort.dir === 'asc' ? 'ascending' : 'descending') : 'none'}>
      <button
        type="button"
        className={`th-sort${active ? ' on' : ''}`}
        onClick={() => onSort(id)}
        title={active ? (sort.dir === 'asc' ? 'Aufsteigend sortiert' : 'Absteigend sortiert') : `Nach ${children} sortieren`}
      >
        {children}
        <Icon name={active && sort.dir === 'desc' ? 'down' : 'up'} />
      </button>
    </th>
  );
}
const SORT_KEY = 'keyhunter.wishlist.sort';
const BASIS_KEY = 'keyhunter.wishlist.basis';
/** "Nur mit Rabatt im Xbox Store" (1.5.1): on top of every choice of "Anzeigen", so also of "Store-Preise". */
const SALE_KEY = 'keyhunter.wishlist.sale';
const PAUSED_KEY = 'keyhunter.wishlist.has-paused';
const scroller = () => document.getElementById('main-content');
type AlertRules = Record<string, Rule>;
const chipLabels: [ChipFilter, string][] = [
  ['alle', 'Alle'],
  ['ziel', 'Ziel erreicht'],
  ['welt', 'Mit VPN günstiger'],
  ['store', 'Store-Preise'],
  ['offen', 'Ohne Preis'],
  ['pause', 'Pausiert'],
];
const CHIPS = chipLabels.map(([id]) => id);
const count = (value: number) => value.toLocaleString('de-DE');

/**
 * Wishlist page: the list (filter chips, table; the KPI tiles moved to the Preisradar in 1.4.0) or, with `?item=`, the game detail as its own full-width page.
 * The list state (filter, sort, scroll position) survives a visit to a game; browser back returns to the same place.
 */
export default function Wishlist({
  targetCountry,
  targetLabel,
  columns,
  hidden,
  opener,
  arrows,
  surcharge = true,
  editions = true,
  offersColumns,
  offersHidden,
  addOpen,
  onAddOpen,
  indexState,
  shopsActive,
  onTitle,
  onSettings,
  onCountChange,
}: Props) {
  const [items, setItems] = useState<WishlistItem[]>([]);
  const [loading, setLoading] = useState(true);
  const [listError, setListError] = useState('');
  /** Messages after an action are popups at the bottom right (0.9.1). */
  // The view (chip, search, page size, page) is kept when the owner leaves the list and comes back (0.9.1).
  const view = useListView<ChipFilter>('keyhunter.list.wishlist', CHIPS, 'alle');
  const chip = view.filter;
  const setChip = view.setFilter;
  // The open game comes from the URL; the filter starts from it and follows browser back/forward.
  const route = useRoute();
  const selectedId = route.item;
  const [filter, setFilter] = useState(() => route.filter || view.text);
  const firstPage = () => view.setPage(1);
  const filters = useWishFilters(loading || listError ? null : items, firstPage);
  const [chosenShops, chooseShops] = useSelection('keyhunter.wishlist.shops', (id): id is string => typeof id === 'string' && id.length > 0, firstPage);
  // Prices without or with the estimated shop fees (0.7.3); a view choice of this browser, like the sort.
  const [basis, setBasis] = useState<PriceBasis>(() => {
    try {
      return localStorage.getItem(BASIS_KEY) === 'estimate' ? 'estimate' : 'base';
    } catch {
      return 'base';
    }
  });
  const [onlySale, setOnlySale] = useState(() => {
    try {
      return localStorage.getItem(SALE_KEY) === '1';
    } catch {
      return false;
    }
  });
  const chooseSale = (value: boolean) => {
    firstPage();
    setOnlySale(value);
    try {
      localStorage.setItem(SALE_KEY, value ? '1' : '0');
    } catch {
      /* Keep in memory. */
    }
  };
  // Keep the "Pausiert" option available while reloading a list with paused wishes.
  const [hadPaused] = useState(() => {
    try {
      return localStorage.getItem(PAUSED_KEY) === '1';
    } catch {
      return false;
    }
  });
  const chooseBasis = (value: PriceBasis) => {
    firstPage();
    setBasis(value);
    try {
      localStorage.setItem(BASIS_KEY, value);
    } catch {
      /* Keep in memory. */
    }
  };
  const [sort, setSort] = useState<WishlistSort>(() => {
    try {
      return parseSort(localStorage.getItem(SORT_KEY));
    } catch {
      return parseSort(null);
    }
  });
  const [badges, setBadges] = useState<Record<string, PriceBadgeData>>({});
  const [alerts, setAlerts] = useState<AlertRules>({});
  /** An active notification channel exists (GET /alerts); null until read. */
  const [channel, setChannel] = useState<boolean | null>(null);
  const listScroll = useRef(0);
  const showingDetail = useRef(false);
  const returnFocus = useRef<string | null>(null);
  const loadGeneration = useRef(0);
  /** The rows of the last `/wishlist` read with the target country they were priced for; their badges are current. */
  const listRead = useRef<{ items: WishlistItem[]; target: string | null } | null>(null);
  const targetRef = useRef(targetCountry);
  targetRef.current = targetCountry;
  const listHeading = useRef<HTMLHeadingElement>(null);
  const focusListAfterRemove = useRef(false);
  const rows = useRef(new Map<string, HTMLButtonElement>());
  const selected = items.find(item => item.id === selectedId);
  const updateBadges = useCallback((entries: Record<string, PriceBadgeData>) => {
    setBadges(current => mergeBadges(current, entries));
  }, []);
  const updateRule = useCallback(
    (id: string, rule: Rule | null) =>
      setAlerts(current => {
        if (!rule) {
          if (!(id in current)) return current;
          const { [id]: _removed, ...rest } = current;
          return rest;
        }
        const previous = current[id];
        return previous &&
          previous.mode === rule.mode &&
          previous.basis === rule.basis &&
          previous.enabled === rule.enabled &&
          previous.target_cents === rule.target_cents &&
          previous.reach === rule.reach
          ? current
          : { ...current, [id]: rule };
      }),
    [],
  );

  // Badges of every wish, again after each change of the list (a failed read keeps the saved ones).
  usePolled<Record<string, PriceBadgeData>>(items.length ? `/wishlist/price-badges?anchor=${selected?.id ?? ''}` : null, {
    every: BADGE_POLL_MS,
    fastWhen: data => refreshing(Object.values(data)),
    retry: BADGE_POLL_MS,
    restart: [items, targetCountry],
    // The list just read carries the badges of this target country (PERF-06): the first read waits a full interval.
    wait: () => {
      const fresh = listRead.current;
      listRead.current = null;
      return fresh?.items === items && fresh.target === targetCountry ? badgePollDelay(items.map(item => item.price_badge)) : 0;
    },
    onData: updateBadges,
  });
  // Alarm targets ("Ziel" column, "Ziel erreicht") and the delivery log ("Alarm gesendet"), read once; the open detail keeps the rules current.
  usePolled<{ rules: (Rule & { wish_id: string })[]; configured?: boolean }>('/alerts', {
    onData: data => {
      setAlerts(Object.fromEntries(data.rules.map(rule => [rule.wish_id, rule])));
      setChannel(data.configured ?? null);
    },
  });
  const closeSearch = useCallback(() => onAddOpen(false), [onAddOpen]);

  const load = useCallback(async () => {
    const generation = ++loadGeneration.current;
    setLoading(true);
    setListError('');
    try {
      const rows = await api<WishlistItem[]>('/wishlist');
      if (generation !== loadGeneration.current) return;
      updateBadges(Object.fromEntries(rows.flatMap(item => (item.price_badge ? [[item.id, item.price_badge]] : []))));
      listRead.current = { items: rows, target: targetRef.current };
      setItems(rows);
      onCountChange(rows.length);
    } catch (e) {
      if (generation === loadGeneration.current) {
        setListError(e instanceof Error ? e.message : 'Wunschliste konnte nicht geladen werden.');
        notifyError(e);
      }
    } finally {
      if (generation === loadGeneration.current) setLoading(false);
    }
  }, [onCountChange, updateBadges]);
  useEffect(() => {
    void load();
    const generation = loadGeneration;
    return () => {
      ++generation.current;
    };
  }, [load]);
  useEffect(
    () =>
      onRouteChange((next, _previous, browser) => {
        if (browser) setFilter(next.filter);
      }),
    [],
  );
  // The game's page: its editions, tab and actions; a wish that leaves the list closes it.
  const wish = useWishDetail(selected, {
    targetCountry,
    editions,
    badges,
    updateBadges,
    patch: (id, fields) => setItems(current => current.map(item => (item.id === id ? { ...item, ...fields } : item))),
    drop: (item, reason) => {
      ++loadGeneration.current;
      const next = items.filter(row => row.id !== item.id);
      setItems(next);
      onCountChange(next.length);
      // Removed or bought: the server took it out of the cart as well.
      if (item.in_cart) window.dispatchEvent(new Event(CART_CHANGED));
      returnFocus.current = null;
      closeDetail();
      if (reason === 'removed') focusListAfterRemove.current = true;
      else requestAnimationFrame(() => listHeading.current?.focus({ preventScroll: true }));
    },
  });
  const removeOpen = wish.dialogs.removeItem !== null;
  useEffect(() => {
    if (!removeOpen && focusListAfterRemove.current) {
      focusListAfterRemove.current = false;
      listHeading.current?.focus({ preventScroll: true });
    }
  }, [removeOpen]);

  // List and game are two pages in one scroll area: the game starts at the top, the list returns to where it was.
  const detailOpen = !!selected;
  useLayoutEffect(() => {
    showingDetail.current = detailOpen;
    const main = scroller();
    if (detailOpen) {
      main?.scrollTo?.(0, 0);
      return;
    }
    main?.scrollTo?.(0, listScroll.current);
    const id = returnFocus.current;
    returnFocus.current = null;
    if (id) rows.current.get(id)?.focus({ preventScroll: true });
  }, [detailOpen]);
  useEffect(() => {
    const main = scroller();
    if (!main) return;
    const remember = () => {
      if (!showingDetail.current) listScroll.current = main.scrollTop;
    };
    main.addEventListener('scroll', remember, { passive: true });
    return () => main.removeEventListener('scroll', remember);
  }, []);

  /** Opens a game from the list, on its first tab or on `tab` (the warning triangle opens Zuordnungen, PROD-03). */
  function open(id: string, tab?: TabId) {
    // From the list one step back leads to it; from a game opened from the list one more; from a deep link none.
    const depth = showingDetail.current ? (listDepth() ? listDepth() + 1 : 0) : 1;
    if (!showingDetail.current) listScroll.current = scroller()?.scrollTop ?? 0;
    returnFocus.current = showingDetail.current ? null : id;
    navigate({ view: null, item: id, tab: tab && tab !== 'preis' ? tab : null }, { state: fromList(depth) });
  }
  /** Back to the list: a game opened from the list goes back in history (filter, sort and scroll are kept); a deep link pushes the list. */
  function closeDetail() {
    if (!returnToList()) navigate({ view: 'wishlist', item: null, tab: null });
  }
  function filterList(value: string) {
    setFilter(value);
    view.setText(value);
    view.setPage(1);
    // `view` too: without a filter, a link from before 1.4.0 (`/?filter=`) would otherwise become the Preisradar.
    navigate({ view: 'wishlist', filter: value || null }, { replace: true });
  }
  function sortBy(key: SortKey) {
    saveSort(nextSort(sort, key));
  }
  function saveSort(value: WishlistSort) {
    setSort(value);
    try {
      localStorage.setItem(SORT_KEY, serializeSort(value));
    } catch {
      /* Keep in memory. */
    }
  }
  function added(item: WishlistItem, created: boolean) {
    ++loadGeneration.current;
    const next = [item, ...items.filter(existing => existing.id !== item.id)];
    if (item.price_badge) updateBadges({ [item.id]: item.price_badge });
    setItems(next);
    onCountChange(next.length);
    filterList('');
    setChip('alle');
    open(item.id);
    notify(created ? `${itemName(item)} wurde vorgemerkt.` : 'Dieser Titel ist bereits auf deiner Wunschliste.');
  }

  // Derived list data: facts per row (price, cheapest region, saving, target), chips, sorting and KPI tiles.
  const facts = useMemo(
    () =>
      Object.fromEntries(items.map(item => [item.id, rowFacts(badges[item.id] ?? item.price_badge, alerts[item.id], basis, surcharge)])) as Record<
        string,
        RowFacts
      >,
    [items, badges, alerts, basis, surcharge],
  );
  const all: Row[] = useMemo(() => items.map(item => ({ item, facts: facts[item.id] })), [items, facts]);
  // The filter matches titles, and shop names: "Eneba" keeps the games where Eneba has the cheapest price (0.7.4).
  const shopLabels = Object.fromEntries(Object.entries(shopNames).filter(([id]) => id !== 'igdb'));
  const shops = filterShops(filter, shopLabels);
  const shopCounts = new Map<string, number>();
  for (const { facts } of all) for (const id of cheapestShops(facts)) shopCounts.set(id, (shopCounts.get(id) ?? 0) + 1);
  // A selected shop can temporarily have no results when the price basis changes. The Xbox Store is always there (1.5.1).
  const shopSelection = {
    options: [...new Set(['xbox', ...shopCounts.keys(), ...chosenShops])]
      .map(value => ({ value, label: shopTitle(value), count: shopCounts.get(value) ?? 0 }))
      .sort((a, b) => a.label.localeCompare(b.label, 'de')),
    chosen: chosenShops,
    onChange: chooseShops,
  };
  const discounted = (item: WishlistItem) => storeSale((badges[item.id] ?? item.price_badge)?.store) !== null;
  const discountedCount = items.filter(discounted).length;
  const matching = items.filter(
    item =>
      (chip === 'pause' ? !!item.paused : matchesChip(facts[item.id], chip)) &&
      (!onlySale || discounted(item)) &&
      filters.matches(item) &&
      (!chosenShops.length || cheapestShops(facts[item.id]).some(id => chosenShops.includes(id))) &&
      matchesText([itemName(item), ...(item.game?.aliases ?? [])], facts[item.id], filter, shops),
  );
  // "Store-Preise" (1.5.0): the price column, saving and sort follow the Xbox Store; counts and filters keep the key prices.
  const storeMode = chip === 'store';
  const viewFacts = useMemo(
    () =>
      storeMode
        ? (Object.fromEntries(
            items.map(item => [item.id, storeFacts(badges[item.id] ?? item.price_badge, alerts[item.id], basis, surcharge, targetCountry)]),
          ) as Record<string, RowFacts>)
        : facts,
    [storeMode, items, badges, alerts, basis, surcharge, targetCountry, facts],
  );
  const visible = sortWishlist(matching, viewFacts, sort);
  // Page by page (0.9.1), like the log; a list that shrank shows its last page.
  const page = Math.min(view.page, pageCount(visible.length, view.perPage));
  const shown = visible.slice((page - 1) * view.perPage, page * view.perPage);
  const priced = all.filter(row => row.facts.price !== null).length;
  const reachedCount = all.filter(row => row.facts.reached).length;
  const chipCounts: Record<ChipFilter, number> = {
    alle: items.length,
    ziel: reachedCount,
    welt: all.filter(row => matchesChip(row.facts, 'welt')).length,
    store: all.filter(row => matchesChip(row.facts, 'store')).length,
    offen: items.length - priced,
    pause: items.filter(item => item.paused).length,
  };
  const hasPaused = chipCounts.pause > 0;
  useEffect(() => {
    if (loading || listError) return;
    try {
      localStorage.setItem(PAUSED_KEY, hasPaused ? '1' : '0');
    } catch {
      /* Kept for this visit. */
    }
  }, [loading, listError, hasPaused]);

  const title = selected ? itemName(selected) : null;
  useEffect(() => {
    onTitle(title);
  }, [title, onTitle]);
  useEffect(() => () => onTitle(null), [onTitle]);
  const scopeLabel =
    basis === 'estimate'
      ? `Tiefster aktivierbarer Gesamtpreis mit geschätzten Gebühren · ${targetLabel}`
      : `Tiefster aktivierbarer Grundpreis · ${targetLabel}`;
  const code = targetCountry?.toUpperCase() ?? '';
  const priceLabel = storeMode ? `Xbox Store${code ? ` ${code}` : ''}` : code ? `Preis ${code}` : 'Preis';
  const mode = openMode(opener);
  const order = visibleColumns(columnOrder(columns), hidden, mode);
  const sortable: Partial<Record<WishlistColumn, { value: SortKey; label: string; className: string; right?: boolean }>> = {
    game: { value: 'title', label: 'Spiel', className: 'c-game' },
    price: { value: 'price', label: priceLabel, className: 'c-de', right: true },
    world: { value: 'world', label: 'Preis VPN', className: 'c-world' },
    best: { value: 'best', label: 'Bestpreis', className: 'c-best', right: true },
    save: { value: 'save', label: 'Ersparnis', className: 'c-save', right: true },
    target: { value: 'target', label: 'Ziel', className: 'c-target', right: true },
    status: { value: 'status', label: 'Status', className: 'c-status' },
  };
  const sortOptions = order.flatMap(column => sortable[column] ?? []);
  const headers: Partial<Record<WishlistColumn, ReactNode>> = {
    trend: (
      <th key="trend" className="no-sort c-trend">
        14 Tage
      </th>
    ),
    open: (
      <th key="open" className="no-sort c-more">
        <span className="sr-only">Öffnen</span>
      </th>
    ),
  };

  for (const column of order) {
    const option = sortable[column];
    if (option)
      headers[column] = (
        <SortHeader key={column} id={option.value} className={option.className} sort={sort} onSort={sortBy} right={option.right}>
          {option.label}
        </SortHeader>
      );
  }
  const active = (chip !== 'alle' ? 1 : 0) + (onlySale ? 1 : 0) + (basis === 'estimate' ? 1 : 0) + filters.active + chosenShops.length;
  function resetFilters() {
    setChip('alle');
    chooseSale(false);
    chooseBasis('base');
    filters.reset();
    chooseShops([]);
  }

  const dialogs = (
    <>
      <CatalogSearch open={addOpen} items={items} onClose={closeSearch} onAdded={added} />
      <WishDialogs dialogs={wish.dialogs} />
    </>
  );

  // The game as its own page (breadcrumb "Wunschliste › Titel" through onTitle).
  if (wish.open)
    return (
      <>
        <GameDetail
          key={wish.open.item.id}
          wish={wish.open}
          targetCountry={targetCountry}
          targetLabel={targetLabel}
          offersColumns={offersColumns}
          offersHidden={offersHidden}
          arrows={arrows === 'rating' ? 'rating' : 'price'}
          onSettings={onSettings}
          onRule={updateRule}
        />
        {dialogs}
      </>
    );
  if (loading && selectedId)
    return (
      <p className="wl-loading" role="status">
        Wird geladen …
      </p>
    );

  const sub = loading
    ? 'Wird geladen …'
    : `${count(items.length)} ${items.length === 1 ? 'Spiel' : 'Spiele'} · ${targetCountry ? `Zielland ${targetLabel}` : 'Kein Zielland gewählt'}`;
  const ready = !loading && !listError;
  return (
    <div className="page wishlist-page">
      <header className="page-head">
        <div>
          <div className="page-title">
            <h1 id="wishlist-title" ref={listHeading} tabIndex={-1}>
              Wunschliste
            </h1>
            <Help label="Hilfe zur Wunschliste">
              <span>
                „Preis {targetCountry || 'Zielland'}“ ist der beste Preis eines Keys, den du ohne VPN aktivierst, etwa für dein Land, Europa oder Global; die
                Flagge zeigt seine Region. „Preis VPN“ ist die günstigste Region weltweit, für die du beim Aktivieren meist eine VPN-Verbindung brauchst. Ist
                ein Key ohne VPN am günstigsten, steht er dort grün hinterlegt. „Bestpreis“ zeigt immer den günstigeren der beiden Preise und sortiert danach.
                Verglichen werden alle Regionen, abgefragt werden alle gleich.
              </span>
              <span>
                Der Pfeil vor einem Preis zeigt dessen letzte Änderung: grün günstiger, rot teurer, grau nach rechts unverändert in den letzten 14 Tagen.
                {arrows === 'rating' ? ' Grün zeigt nach oben, rot nach unten.' : ' Der Pfeil zeigt in die Richtung des Preises.'}
              </span>
              <span>Das Suchfeld filtert nach Titel; ein Shop-Name zeigt die Spiele, bei denen dieser Shop am günstigsten ist.</span>
            </Help>
          </div>
          <p>{sub}</p>
        </div>
      </header>
      {!loading && selectedId && !selected && <Notice>Der verlinkte Eintrag ist nicht mehr in deiner Wunschliste.</Notice>}
      {listError && (
        <Notice error>
          {listError}
          <Button onClick={() => void load()}>Liste erneut laden</Button>
        </Notice>
      )}
      <Panel aria-label="Spiele" className="wl-panel">
        <PanelHead>
          <Field icon="search" className="filter-search">
            <input
              type="search"
              placeholder="Spiel oder Shop filtern …"
              aria-label="Liste filtern"
              value={filter}
              maxLength={200}
              onChange={event => filterList(event.target.value)}
              disabled={!ready || items.length === 0}
            />
          </Field>
          <FilterPanel page="Wunschliste" results={visible.length} active={active} reset={resetFilters}>
            <div className="wl-card-sort">
              <RadioList<SortKey>
                title="Sortieren"
                hint="Auf dem Handy statt der Spaltenköpfe"
                value={sort.key}
                onChange={sortBy}
                options={[{ value: 'added', label: 'Hinzugefügt' }, ...sortOptions]}
              >
                <RadioGroup
                  segments
                  title="Reihenfolge"
                  value={sort.dir}
                  onChange={dir => saveSort({ ...sort, dir })}
                  options={[
                    { value: 'asc', label: 'Aufsteigend' },
                    { value: 'desc', label: 'Absteigend' },
                  ]}
                />
              </RadioList>
            </div>
            <RadioList
              title="Anzeigen"
              value={chip}
              onChange={setChip}
              options={chipLabels
                .filter(([id]) => id !== 'pause' || (ready ? hasPaused : hadPaused) || chip === 'pause')
                .map(([value, label]) => ({
                  value,
                  label,
                  count: chipCounts[value],
                  detail: value === 'store' ? 'nur Spiele mit aktuellem Xbox-Store-Preis' : undefined,
                }))}
            />
            <FilterSection title="Preise" kind="Ein/Aus">
              <Switch aria-label="Gebühren einrechnen" checked={basis === 'estimate'} onChange={checked => chooseBasis(checked ? 'estimate' : 'base')}>
                Gebühren einrechnen<small>Geschätzte Shop-Gebühren zum Key-Preis addieren</small>
              </Switch>
              <Switch aria-label="Nur mit Rabatt im Xbox Store" checked={onlySale} onChange={chooseSale}>
                Nur mit Rabatt im Xbox Store
                <small>
                  {discountedCount} {discountedCount === 1 ? 'Spiel hat' : 'Spiele haben'} gerade einen Rabatt
                </small>
              </Switch>
            </FilterSection>
            {filters.sections}
            <CheckList title="Günstigster Shop" {...shopSelection} />
          </FilterPanel>
        </PanelHead>
        <Inset className="table-wrap wl-wrap">
          {loading ? (
            <p className="empty" role="status">
              Wunschliste wird geladen …
            </p>
          ) : items.length === 0 ? (
            <EmptyState
              icon="heart"
              title={listError ? 'Die Liste ist derzeit nicht abrufbar.' : 'Deine Liste ist noch leer.'}
              action={
                !listError && (
                  <Button variant="primary" onClick={() => onAddOpen(true)}>
                    <Icon name="search" />
                    Im Katalog suchen
                  </Button>
                )
              }
            >
              {listError ? '' : 'Suche ein Spiel und merke es vor, dann beobachtet KeyHunter den Preis.'}
            </EmptyState>
          ) : visible.length === 0 ? (
            <p className="empty">Kein Spiel passt zu diesem Filter.</p>
          ) : (
            <>
              {shops.length > 0 && (
                <p className="wl-shop-note" role="status">
                  {shops.map(id => shopLabels[id]).join(', ')}: Spiele, bei denen {shops.length === 1 ? 'dieser Shop' : 'einer dieser Shops'} den günstigsten
                  Preis {code || 'im Zielland'} oder VPN hat.
                </p>
              )}
              <table className="wl" aria-label="Vorgemerkte Spiele">
                <thead>
                  <tr>{order.map(column => headers[column])}</tr>
                </thead>
                <tbody>
                  {shown.map(item => (
                    <WishlistRow
                      key={item.id}
                      item={item}
                      badge={badges[item.id] ?? item.price_badge}
                      facts={viewFacts[item.id]}
                      storeMode={storeMode}
                      keyFacts={storeMode ? facts[item.id] : undefined}
                      columns={order}
                      mode={mode}
                      arrows={arrows === 'rating' ? 'rating' : 'price'}
                      code={code}
                      compare
                      scopeLabel={scopeLabel}
                      targetDisabled={!!alerts[item.id] && !alerts[item.id].enabled}
                      onOpen={() => open(item.id)}
                      onReview={() => open(item.id, 'zuordnungen')}
                      openRef={element => {
                        if (element) rows.current.set(item.id, element);
                        else rows.current.delete(item.id);
                      }}
                    />
                  ))}
                </tbody>
              </table>
            </>
          )}
        </Inset>
        {ready && <Pager label="Wunschliste" total={visible.length} page={page} perPage={view.perPage} onPage={view.setPage} onPerPage={view.setPerPage} />}
      </Panel>
      {ready && (
        <FirstSteps
          state={{
            country: targetCountry ? targetLabel : null,
            index: indexState,
            shops: shopsActive,
            games: items.length,
            channel: channel ?? undefined,
          }}
          onAdd={() => onAddOpen(true)}
        />
      )}
      {dialogs}
    </div>
  );
}

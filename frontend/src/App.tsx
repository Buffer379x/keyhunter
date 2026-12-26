import { lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { api, CART_CHANGED, HttpError, onSessionEnd, setCsrf } from './api';
import type { Settings, SourceStatuses } from './api';
import Wishlist from './features/Wishlist';
import Radar from './features/Radar';
import { buyCount } from './features/radar-model';
import type { RadarView } from './features/radar-model';
import Library from './features/Library';
import Cart from './features/Cart';
import CatalogSearch from './features/CatalogSearch';
import type { WishlistItem } from './api';
import PriceAlerts from './features/PriceAlerts';
import Review from './features/Review';
import SettingsPage from './features/SettingsPage';
import { readCaptureMessage } from './features/custom-shops';
import type { CapturePayload } from './features/custom-shops';
import { setShopNames } from './features/shop-names';
import AuthScreen from './features/AuthScreen';
import { Brand, Button, Icon, IconButton, Toaster } from './components';
import { notifyError } from './notify';
import type { IconName } from './components';
import FetchStatus from './FetchStatus';
import { usePolled } from './usePolled';
import { mediaQuery } from './breakpoints';
import { useMediaQuery } from './useMediaQuery';
import { useSettingsDraft } from './features/settings/draft';
import UnsavedDialog from './features/settings/UnsavedDialog';
import { appVersion } from './version';
import { sectionLabel } from './features/settings/sections';
import { navigate, onRouteChange, returnToList, useRoute } from './route';
import type { Page, TabId } from './route';
import type { Section } from './features/settings/sections';

const CapturePage = lazy(() => import('./features/CapturePage'));

type Screen = 'loading' | 'setup' | 'login' | 'ready' | 'offline';
const errorText = (error: unknown) => (error instanceof Error ? error.message : 'Ein Fehler ist aufgetreten.');

export default function App() {
  const [screen, setScreen] = useState<Screen>('loading');
  const [searchOpen, setSearchOpen] = useState(false);
  const [addOpen, setAddOpen] = useState(false);
  const [libraryAddOpen, setLibraryAddOpen] = useState(false);
  const [navOpen, setNavOpen] = useState(false);
  const [wishlistRevision, setWishlistRevision] = useState(0);
  const { page, section } = useRoute();
  const [incoming, setIncoming] = useState<CapturePayload | null>(null);
  const clearIncoming = useCallback(() => setIncoming(null), []);
  useEffect(() => {
    const opener = window.opener as Window | null;
    if (page !== 'capture' || !opener) return;
    let received = false;
    function receive(event: MessageEvent) {
      if (received || event.source !== opener) return;
      const capture = readCaptureMessage(event.origin, event.data);
      if (capture) {
        received = true;
        setIncoming(capture);
      }
    }
    window.addEventListener('message', receive);
    opener.postMessage({ type: 'keyhunter-ready' }, '*');
    return () => window.removeEventListener('message', receive);
  }, [page]);

  const [gameTitle, setGameTitle] = useState<string | null>(null);
  const [wishlistCount, setWishlistCount] = useState<number | null>(null);
  /** Games to buy now (Preisradar, 1.4.0). */
  const [radarCount, setRadarCount] = useState<number | null>(null);
  const [libraryCount, setLibraryCount] = useState<number | null>(null);
  const [alertCount, setAlertCount] = useState<number | null>(null);
  const [cartCount, setCartCount] = useState<number | null>(null);
  /** Open mappings (page "Prüfen", 1.6.1). */
  const [reviewCount, setReviewCount] = useState<number | null>(null);
  const [cartRevision, setCartRevision] = useState(0);
  // A change of the wishlist size (add, remove, purchase) also changes the other counts; its first report does not.
  const [wishlistSize, setWishlistSize] = useState(0);
  const knownWishlist = useRef(wishlistCount);
  knownWishlist.current = wishlistCount;
  const reportWishlistCount = useCallback((count: number) => {
    if (knownWishlist.current !== null && knownWishlist.current !== count) setWishlistSize(n => n + 1);
    setWishlistCount(count);
  }, []);
  const drawer = useMediaQuery(mediaQuery.drawer);
  const [sourceStatus, setSourceStatus] = useState<SourceStatuses | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const menuButton = useRef<HTMLButtonElement>(null);
  const sidebar = useRef<HTMLElement>(null);

  const refreshSources = useCallback(() => {
    void api<SourceStatuses>('/sources/status')
      .then(setSourceStatus)
      .catch(() => setSourceStatus(null));
  }, []);

  async function loadSettings() {
    const data = await api<Settings>('/settings');
    setShopNames(data.sources);
    auto.reset(data);
    refreshSources();
  }
  async function initialize() {
    setScreen('loading');
    setError('');
    try {
      const status = await api<{ required: boolean }>('/setup');
      if (status.required) {
        setScreen('setup');
        return;
      }
      try {
        const session = await api<{ csrf_token: string }>('/me');
        setCsrf(session.csrf_token);
        await loadSettings();
        setScreen('ready');
      } catch (e) {
        if (e instanceof HttpError && e.status === 401) setScreen('login');
        else throw e;
      }
    } catch (e) {
      setError(errorText(e));
      setScreen('offline');
    }
  }
  useEffect(() => {
    void initialize();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- runs once on mount; initialize only reads local app state
  }, []);

  async function signIn(password: string, token?: string, targetCountry?: string) {
    setBusy(true);
    setError('');
    try {
      const session = await api<{ csrf_token: string }>(
        token !== undefined ? '/setup' : '/session',
        'POST',
        token !== undefined ? { token, password, target_country: targetCountry } : { password },
      );
      setCsrf(session.csrf_token);
      await loadSettings();
      setScreen('ready');
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  }
  /** The session ended: back to the sign-in, with the server's message after a 401 (none after "Abmelden"). */
  const endSession = useCallback((message = '') => {
    setCsrf('');
    setWishlistCount(null);
    setRadarCount(null);
    setLibraryCount(null);
    setAlertCount(null);
    setCartCount(null);
    setReviewCount(null);
    setSearchOpen(false);
    setAddOpen(false);
    setLibraryAddOpen(false);
    setNavOpen(false);
    setError(message);
    setScreen('login');
  }, []);
  // Any request that answers 401 ends the session (api.ts); the page stays in the URL for the next sign-in.
  useEffect(() => onSessionEnd(e => endSession(e.message)), [endSession]);
  /** The session ended on purpose ("Abmelden", "Überall abmelden"): the sign-in, then the start page (the Preisradar since 1.4.0). */
  const signedOut = () => {
    endSession();
    navigate({}, { replace: true, reset: true });
  };
  async function logout() {
    setBusy(true);
    setError('');
    try {
      await api('/session', 'DELETE');
      signedOut();
    } catch (e) {
      notifyError(e);
    } finally {
      setBusy(false);
    }
  }
  const auto = useSettingsDraft({ onSaved: refreshSources });
  const savedCountry = auto.saved?.target_country ?? null;
  /** Go to a page (and settings section). `add` opens the wishlist's add dialog on arrival. */
  const openPage = useCallback(
    (next: Page, nextSection: Section = 'general', add = false) => {
      setSearchOpen(false);
      setNavOpen(false);
      setError('');
      if (next === 'settings') {
        refreshSources();
        document.getElementById('main-content')?.scrollTo?.({ top: 0 });
      }
      // The game is a page of its own below the wishlist: every navigation entry leads to a list, never to the last game.
      navigate({
        view: next === 'radar' ? null : next,
        section: next === 'settings' && nextSection !== 'general' ? nextSection : null,
        // The wishlist's filter would make the Preisradar's URL a wishlist link again.
        ...(next === 'radar' ? { filter: null } : {}),
        item: null,
        tab: null,
      });
      setAddOpen(add);
    },
    [refreshSources],
  );
  // Leaving the settings (also with browser back) with unsaved changes asks whether to save or discard them.
  const lastSection = useRef<Section>(section);
  if (page === 'settings') lastSection.current = section;
  const [leaving, setLeaving] = useState<Section | null>(null);
  const wasSettings = useRef(page === 'settings');
  useEffect(() => {
    if (wasSettings.current && page !== 'settings' && auto.dirty) setLeaving(lastSection.current);
    if (page === 'settings') setLeaving(null);
    wasSettings.current = page === 'settings';
  }, [page, auto.dirty]);
  // Browser back/forward and a link to another page or settings tab close the search, the add dialog and the drawer.
  useEffect(
    () =>
      onRouteChange((next, previous, browser) => {
        if (!browser && next.page === previous.page && next.section === previous.section) return;
        setSearchOpen(false);
        setAddOpen(false);
        setNavOpen(false);
      }),
    [],
  );
  const openSearch = useCallback(() => setSearchOpen(true), []);
  const closeSearch = useCallback(() => setSearchOpen(false), []);
  /** A game on its page below the wishlist (search, library, cart); `tab` opens one tab directly (the cart's warning triangle, PROD-03). */
  const showGame = useCallback((item: Pick<WishlistItem, 'id'>, tab?: TabId) => {
    navigate({ view: null, section: null, filter: null, item: item.id, tab });
    setError('');
    setWishlistRevision(n => n + 1);
  }, []);
  const openReviewed = useCallback((id: string) => showGame({ id }, 'zuordnungen'), [showGame]);
  const selectSearchResult = useCallback((item: WishlistItem) => showGame(item), [showGame]);
  /** "Spiel hinzufügen" in the top bar: in the library it adds straight to the library (0.7.2); elsewhere the
   * dialog belongs to the wishlist, so open that page first. */
  function openAdd() {
    if (page === 'library') setLibraryAddOpen(true);
    else if (page !== 'wishlist') openPage('wishlist', 'general', true);
    else setAddOpen(true);
  }
  /** Breadcrumb "Wunschliste" in the game view: back to the list without a selection. */
  function backToList() {
    // Opened from the list: go back, so the list keeps its place.
    if (!returnToList()) navigate({ view: 'wishlist', item: null, tab: null });
  }
  useEffect(() => {
    function keyboard(event: KeyboardEvent) {
      if (document.querySelector('dialog[open]')) return;
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
        const input = document.getElementById('global-query');
        if (input) {
          event.preventDefault();
          setNavOpen(false);
          input.focus();
          openSearch();
        }
      }
    }
    window.addEventListener('keydown', keyboard);
    return () => window.removeEventListener('keydown', keyboard);
  }, [openSearch]);
  // Drawer (up to 900 px): Escape closes it and returns focus to the menu button; opening moves focus into it.
  // The button is in the page, which is inert while the drawer is open: it gets the focus once the drawer has closed.
  const focusMenu = useRef(false);
  useEffect(() => {
    if (!navOpen) {
      if (focusMenu.current) menuButton.current?.focus();
      focusMenu.current = false;
      return;
    }
    sidebar.current?.querySelector<HTMLElement>('.nav-item[aria-current="page"], .nav-item')?.focus();
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        focusMenu.current = true;
        setNavOpen(false);
      }
    };
    window.addEventListener('keydown', escape);
    return () => window.removeEventListener('keydown', escape);
  }, [navOpen]);
  useEffect(() => {
    if (!drawer) setNavOpen(false);
  }, [drawer]);
  const openSettings = useCallback((next: Section = 'general') => openPage('settings', next), [openPage]);
  // Counts in the navigation (CODE-08): one small read after sign-in, on every page change and whenever the wishlist
  // or the cart changes. The open list page reports its own count, so a read in flight never overwrites it.
  useEffect(() => {
    const changed = () => setCartRevision(n => n + 1);
    window.addEventListener(CART_CHANGED, changed);
    return () => window.removeEventListener(CART_CHANGED, changed);
  }, []);
  usePolled<{ wishlist: number; cart: number; library: number; alerts: number; reviews: number }>(screen === 'ready' ? '/counts' : null, {
    restart: [page, wishlistSize, cartRevision],
    onData: counts => {
      if (page !== 'wishlist') setWishlistCount(counts.wishlist);
      if (page !== 'cart') setCartCount(counts.cart);
      if (page !== 'library') setLibraryCount(counts.library);
      setAlertCount(counts.alerts);
      if (page !== 'review') setReviewCount(counts.reviews);
    },
  });
  // The price history of the Preisradar: one read for the page and the count in the navigation, every five minutes and
  // after a change of the wishlist or the target country, not with every page change. The open page reports the count of
  // its own basis.
  const [radarError, setRadarError] = useState('');
  const radarView = usePolled<RadarView>(screen === 'ready' ? '/radar' : null, {
    every: 5 * 60_000,
    retry: 60_000,
    restart: [wishlistSize, savedCountry],
    onData: view => {
      setRadarError('');
      setRadarCount(buyCount(view, 'best'));
    },
    onError: e => setRadarError(e instanceof Error ? e.message : 'Der Preisverlauf konnte nicht geladen werden.'),
  });

  const countryNames = useMemo(() => new Intl.DisplayNames(['de'], { type: 'region' }), []);
  const countries = useMemo(
    () => (auto.settings?.countries ?? []).map(code => ({ code, name: countryNames.of(code) ?? code })).sort((a, b) => a.name.localeCompare(b.name, 'de')),
    [auto.settings?.countries, countryNames],
  );
  const targetLabel = savedCountry ? countryNames.of(savedCountry) : 'Noch nicht gewählt';

  if (screen !== 'ready') return <AuthScreen screen={screen} busy={busy} error={error} onRetry={() => void initialize()} onSubmit={signIn} />;

  const overview: { page: Page; label: string; icon: IconName; count: number | null }[] = [
    { page: 'radar', label: 'Preisradar', icon: 'radar', count: radarCount },
    { page: 'wishlist', label: 'Wunschliste', icon: 'heart', count: wishlistCount },
    { page: 'cart', label: 'Warenkorb', icon: 'cart', count: cartCount },
    { page: 'library', label: 'Bibliothek', icon: 'library', count: libraryCount },
    { page: 'alerts', label: 'Preisalarme', icon: 'bell', count: alertCount },
    { page: 'review', label: 'Prüfen', icon: 'checklist', count: reviewCount },
  ];
  const crumbs =
    page === 'wishlist' && gameTitle ? (
      <>
        <button type="button" onClick={backToList}>
          Wunschliste
        </button>
        <Icon name="chev" size={14} />
        <span className="here" aria-current="page">
          {gameTitle}
        </span>
      </>
    ) : page === 'settings' ? (
      <>
        <span>Einstellungen</span>
        <Icon name="chev" size={14} />
        <span className="here" aria-current="page">
          {sectionLabel(section)}
        </span>
      </>
    ) : (
      <>
        <span>KeyHunter</span>
        <Icon name="chev" size={14} />
        <span className="here" aria-current="page">
          {page === 'capture' ? 'Preis übernehmen' : overview.find(item => item.page === page)?.label}
        </span>
      </>
    );
  // RESP-08: the open drawer is modal; the page behind it is inert, so Tab and the screen reader stay in the navigation.
  const modalNav = navOpen && drawer;
  return (
    <div className={`app${navOpen ? ' nav-open' : ''}`}>
      <a href="#main-content" className="skip-link" inert={modalNav}>
        Zum Inhalt
      </a>
      <aside
        className="side"
        id="app-sidebar"
        ref={sidebar}
        aria-label="Seitenleiste"
        role={modalNav ? 'dialog' : undefined}
        aria-modal={modalNav || undefined}
      >
        <a
          className="brand-box"
          href={window.location.pathname}
          aria-label="KeyHunter, zum Preisradar"
          title={`KeyHunter ${appVersion}`}
          onClick={event => {
            event.preventDefault();
            openPage('radar');
          }}
        >
          <Brand />
        </a>
        <nav className="side-nav" aria-label="Hauptnavigation">
          <div className="nav-group" role="group" aria-labelledby="nav-overview">
            <span className="label" id="nav-overview">
              Übersicht
            </span>
            {overview.map(item => (
              <button
                key={item.page}
                type="button"
                className="nav-item"
                aria-current={page === item.page ? 'page' : undefined}
                onClick={() => openPage(item.page)}
              >
                <Icon name={item.icon} />
                {item.label}
                <span className="count" aria-hidden="true">
                  {item.count ?? '–'}
                </span>
              </button>
            ))}
          </div>
        </nav>
        <div className="side-foot">
          <FetchStatus onOpen={() => openSettings('status')} />
          {/* 0.8.3: the settings are one page with tabs; the sidebar keeps only these two buttons below the fetch status. */}
          <div className="side-actions">
            <IconButton
              label="Einstellungen"
              aria-current={page === 'settings' ? 'page' : undefined}
              onClick={() => openSettings(page === 'settings' ? section : 'general')}
            >
              <Icon name="settings" />
            </IconButton>
            <IconButton label="Abmelden" disabled={busy} onClick={() => void logout()}>
              <Icon name="logout" />
            </IconButton>
          </div>
        </div>
      </aside>
      <div className="scrim" aria-hidden="true" onClick={() => setNavOpen(false)} />
      <div className="main" inert={modalNav}>
        <header className="top">
          <IconButton
            ref={menuButton}
            className="menu-btn"
            label="Menü öffnen"
            aria-expanded={navOpen}
            aria-controls="app-sidebar"
            onClick={() => setNavOpen(true)}
          >
            <Icon name="menu" />
          </IconButton>
          <nav className="crumbs" aria-label="Pfad">
            {crumbs}
          </nav>
          <div className="top-right">
            <CatalogSearch inline open={searchOpen} onOpen={openSearch} onClose={closeSearch} onAdded={selectSearchResult} />
            <IconButton className="hide-sm" label="Preisalarme" onClick={() => openPage('alerts')}>
              <Icon name="bell" />
            </IconButton>
            <Button variant="primary" className="hide-sm" onClick={openAdd}>
              <Icon name="plus" />
              Spiel hinzufügen
            </Button>
            {/* 1.0: on the phone the same action as a symbol button, so adding stays one tap away with a filled list. */}
            <IconButton variant="primary" className="show-sm" label="Spiel hinzufügen" onClick={openAdd}>
              <Icon name="plus" />
            </IconButton>
          </div>
        </header>
        <main id="main-content" className="content" tabIndex={-1}>
          {page === 'radar' ? (
            <Radar
              targetCountry={savedCountry}
              targetLabel={targetLabel ?? 'Noch nicht gewählt'}
              surcharge={auto.saved?.vpn_surcharge !== false}
              opener={auto.saved?.wishlist_open}
              onOpen={selectSearchResult}
              onOpenWishlist={() => openPage('wishlist')}
              radar={radarView}
              radarError={radarError}
              onCountChange={setRadarCount}
            />
          ) : page === 'wishlist' ? (
            <Wishlist
              key={wishlistRevision}
              targetCountry={savedCountry}
              columns={auto.saved?.wishlist_columns}
              hidden={auto.saved?.wishlist_hidden}
              opener={auto.saved?.wishlist_open}
              arrows={auto.saved?.trend_arrows}
              surcharge={auto.saved?.vpn_surcharge !== false}
              editions={auto.saved?.editions_enabled !== false}
              offersColumns={auto.saved?.offers_columns}
              offersHidden={auto.saved?.offers_hidden}
              targetLabel={targetLabel ?? 'Noch nicht gewählt'}
              addOpen={addOpen}
              onAddOpen={setAddOpen}
              indexState={sourceStatus ? (sourceStatus.igdb?.state ?? 'not_configured') : undefined}
              shopsActive={auto.saved ? auto.saved.sources.some(source => source.kind === 'shop' && source.enabled && source.configured) : undefined}
              onTitle={setGameTitle}
              onSettings={() => openSettings()}
              onCountChange={reportWishlistCount}
            />
          ) : page === 'library' ? (
            <Library
              addOpen={libraryAddOpen}
              onAddOpen={setLibraryAddOpen}
              onRestored={selectSearchResult}
              onOpenWishlist={() => openPage('wishlist')}
              onCountChange={setLibraryCount}
            />
          ) : page === 'cart' ? (
            <Cart
              targetCountry={savedCountry ?? ''}
              onOpen={selectSearchResult}
              onReview={item => showGame(item, 'zuordnungen')}
              onOpenWishlist={() => openPage('wishlist')}
              onCountChange={setCartCount}
            />
          ) : page === 'review' ? (
            <Review onOpen={openReviewed} onCountChange={setReviewCount} />
          ) : page === 'capture' ? (
            <Suspense fallback={<p>Preisübernahme wird geladen …</p>}>
              <CapturePage incoming={incoming} onConsumed={clearIncoming} />
            </Suspense>
          ) : page === 'alerts' ? (
            <PriceAlerts targetCountry={savedCountry} targetLabel={targetLabel ?? 'Zielland'} />
          ) : (
            auto.settings && (
              <SettingsPage
                section={section}
                onSection={openSettings}
                settings={auto.settings}
                auto={auto}
                busy={busy}
                countries={countries}
                sourceStatus={sourceStatus}
                onSourcesChanged={refreshSources}
                onShopsChanged={async () => {
                  const data = await api<Settings>('/settings');
                  setShopNames(data.sources);
                  auto.syncSources(data);
                  refreshSources();
                }}
                onLogout={() => void logout()}
                onSignedOut={signedOut}
              />
            )
          )}
        </main>
      </div>
      <Toaster />
      <UnsavedDialog
        open={leaving !== null && auto.dirty}
        error={auto.state === 'error' ? auto.error : ''}
        onSave={async () => {
          const ok = await auto.save();
          if (ok) setLeaving(null);
          return ok;
        }}
        onDiscard={() => {
          auto.discard();
          setLeaving(null);
        }}
        onBack={() => {
          const back = leaving ?? 'general';
          setLeaving(null);
          openPage('settings', back);
        }}
      />
    </div>
  );
}

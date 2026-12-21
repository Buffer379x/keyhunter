import { useEffect, useState } from 'react';
import type { CatalogGame } from '../api';
import { Button, Cover, Icon, Notice, Panel, Pill, StatePill, TabPanel, TagChip, Tabs } from '../components';
import AlarmTab from './AlarmTab';
import GameInfoTab from './GameInfoTab';
import EditionComparison, { editionName } from './EditionComparison';
import HistoryTab from './HistoryTab';
import InfosTab, { reviewLinks } from './InfosTab';
import OffersTab from './Offers';
import { fetchFailed, offerRows, summarize } from './offers-model';
import type { Basis, OffersView, Summary } from './offers-model';
import { rulePrice, ruleTarget, targetReached, useAlertRule } from './PriceAlerts';
import type { AlertState, Rule } from './PriceAlerts';
import PriceTab from './PriceTab';
import Popover from './Popover';
import { money } from './price-format';
import { itemName, platformName } from './catalog-ui';
import { countryData } from './regions';
import { useOffersView } from './useOffersView';
import { usePolled } from '../usePolled';
import type { RadarView } from './radar-model';
import { PAUSE_WEEKS, pauseEnd, pauseText, weeksText } from './wish-pause';
import { SaleFlag } from './WishFlags';
import { PRIORITIES, priorityLabel, priorityText, priorityTitle } from './wish-priority';
import TagEditor from './TagEditor';
import type { TabId } from '../route';
import type { OpenWish } from './useWishDetail';
import type { TrendArrows } from './WishlistRow';

type Props = {
  /** The open wish: its editions, tab, actions and their state (useWishDetail). */
  wish: OpenWish;
  targetCountry: string | null;
  targetLabel: string;
  /** Order and hidden columns of the offers table (0.8.2). */
  offersColumns?: string[];
  offersHidden?: string[];
  /** Direction of the price arrows (settings, 1.1.3), for the price outlook. */
  arrows?: TrendArrows;
  onSettings: () => void;
  /** The alert rule as read or saved here, so the list's target column stays current. */
  onRule: (id: string, rule: Rule | null) => void;
};

/** Game detail (design v4): head panel with cover, edition and actions, then the tabs Preis · Angebote · Verlauf · Editionen · Alarm · Zuordnungen. */
export default function GameDetail(props: Props) {
  const { wish, onRule } = props;
  const { item, viewed, preview } = wish;
  const alert = useAlertRule(item.id);
  useEffect(() => {
    if (alert.ready) onRule(item.id, alert.rule);
  }, [alert.ready, alert.rule, item.id, onRule]);
  // Keyed by the viewed edition: its offers, basis and chart state start fresh when the edition changes.
  return <Detail key={viewed.id} {...props} alert={alert} rule={preview ? null : alert.rule} />;
}

const year = (game: CatalogGame | null) => (game?.first_release_date ? String(new Date(game.first_release_date * 1000).getUTCFullYear()) : null);

function StatusPill({
  view,
  summary,
  failed,
  rule,
  searching,
  code,
}: {
  view: OffersView | null;
  summary: Summary;
  /** The fetch failed and nothing current is left (RESP-11). */
  failed: boolean;
  rule: Rule | null;
  searching: boolean;
  code: string;
}) {
  if (!view) return null;
  const target = ruleTarget(rule);
  const cents = rulePrice(rule, view);
  if (targetReached(rule, cents)) return <StatePill state="reached" />;
  if (target !== null && rule?.enabled && cents !== null) return <Pill>{money(cents - target)} über Ziel</Pill>;
  if (summary.targetCents === null) {
    if (searching && summary.pricedCount === 0) return <StatePill state="searching" />;
    if (failed) return <StatePill state="error" />;
    return (
      <StatePill state="missing">
        {summary.pricedCount === 0 ? 'Kein Angebot' : summary.currentCount === 0 ? 'Kein aktueller Preis' : `Nichts in ${code} gültig`}
      </StatePill>
    );
  }
  return null;
}

function Detail(props: Props & { alert: AlertState; rule: Rule | null }) {
  const { wish, targetCountry, targetLabel, offersColumns, offersHidden, arrows, onSettings, alert, rule } = props;
  const {
    item,
    viewed,
    preview,
    editions,
    variants,
    editionItems,
    editionError,
    badges,
    tab,
    purchasing,
    carting,
    onCart,
    pausing,
    onPause,
    prioritizing,
    onPriority,
    onTags,
    onCartOffer,
    onTab,
    onPurchase,
    onRemove,
    onView,
    onClearPreview,
    onBadge,
  } = wish;
  const state = useOffersView(viewed.id, onBadge);
  const { view } = state;
  // 1.4.0: the price outlook reads the days of the Preisradar, again after every new observation; since 1.6.0 with the whole
  // stored year for the recurring sales.
  const lastObserved = view ? Math.max(0, ...view.links.map(link => link.observed_at ?? 0)) : 0;
  // Read again with every new price, a changed best price (an offer ran out or a mapping was rejected) and the target
  // country, and every few minutes, so the outlook never outlives the offers it judges.
  // Only once the offers are there: their first answer would otherwise start a second read at once.
  const radar = usePolled<RadarView>(view ? `/radar?id=${encodeURIComponent(viewed.id)}&history=year` : null, {
    every: 5 * 60_000,
    retry: 60_000,
    restart: [lastObserved, view?.best_base ?? null, view?.target_country ?? null],
  });
  const trend = radar?.items[viewed.id] ? { spans: radar.items[viewed.id], now: radar.now } : null;
  const [basis, setBasis] = useState<Basis>('base');
  const code = (targetCountry ?? view?.target_country ?? '').toUpperCase();
  // Country name for sentences ("Deutschland ist gerade weltweit am günstigsten"), also while the setting is still loading.
  const land = code ? countryData(code).name : targetLabel;
  const rows = offerRows(view, basis);
  const summary = summarize(view, rows, basis, code);
  const searching = !!view?.searches.some(s => ['queued', 'searching'].includes(s.status)) || !!view?.discovery_running;
  const reviews = view ? reviewLinks(view.links).length : 0;
  const hasEstimates = !!view?.links.some(link => link.quotes.some(quote => quote.estimated_total_cents !== null));
  const game = viewed.game;
  const savedName = item.game ? editionName(item.game) : itemName(item);
  const viewedName = game ? editionName(game) : itemName(viewed);
  const target = ruleTarget(rule);
  // The wish's own platform, not every system of the game (RESP-10): "Xbox One · 2021".
  const meta = [platformName(item.platform_id), year(game)].filter(Boolean).join(' · ');
  const itemOf = (g: CatalogGame) => (g.igdb_id === item.game?.igdb_id ? item : editionItems.find(it => it.game?.igdb_id === g.igdb_id));
  const badgeOf = (g: CatalogGame) => {
    const it = itemOf(g);
    return it ? (badges[it.id] ?? it.price_badge) : undefined;
  };
  const canView = (g: CatalogGame) => !!itemOf(g);
  const items = [
    { id: 'preis', label: 'Preis' },
    { id: 'info', label: 'Info' },
    { id: 'angebote', label: 'Angebote', count: view ? view.offer_count : null },
    { id: 'verlauf', label: 'Verlauf' },
    // 1.5.2: Einstellungen → Spieleindex switches the comparison of editions.
    ...(editions ? [{ id: 'editionen', label: 'Editionen', count: item.game ? variants.length : null }] : []),
    { id: 'alarm', label: 'Alarm' },
    // PROD-03: the shop mappings to review; named after the task, the count shows what is open.
    { id: 'zuordnungen', label: 'Zuordnungen', count: reviews > 0 ? reviews : null },
  ];
  const go = (id: string) => onTab(id as TabId);
  const loading =
    !view && !state.error ? (
      <p role="status" className="muted">
        Preisdaten werden geladen …
      </p>
    ) : null;

  return (
    <section className="page game-detail" aria-labelledby="game-title">
      <Panel>
        <div className="game-head">
          <Cover size="lg" src={game?.cover_url} title={itemName(viewed)} />
          <div className="game-meta">
            <span className="label">{meta}</span>
            <h1 id="game-title">
              {itemName(viewed)}
              <SaleFlag badge={badges[viewed.id] ?? viewed.price_badge} size={16} />
            </h1>
            <div className="row">
              {item.game && !editions ? (
                <Pill>{savedName}</Pill>
              ) : item.game ? (
                <select
                  className="edition-select"
                  aria-label="Edition"
                  value={game?.igdb_id ?? item.game.igdb_id}
                  onChange={event => {
                    const next = variants.find(g => g.igdb_id === Number(event.target.value));
                    if (next) onView(next);
                  }}
                >
                  {variants.map(g => (
                    <option key={g.igdb_id} value={g.igdb_id} disabled={!canView(g)}>
                      {editionName(g)}
                      {g.igdb_id === item.game?.igdb_id ? ' · gemerkt' : g.igdb_id === game?.igdb_id ? ' · Vorschau' : ''}
                    </option>
                  ))}
                </select>
              ) : (
                <StatePill state="review">Manuell · ungeprüft</StatePill>
              )}
              <StatusPill view={view} summary={summary} failed={fetchFailed(view, rows)} rule={rule} searching={searching} code={code || 'Zielland'} />
              {item.paused && (
                <StatePill state="paused" className="pause-pill">
                  {pauseText(item)}
                </StatePill>
              )}
              {priorityText(item) && (
                <StatePill state="slow" title={priorityTitle(item)}>
                  {priorityText(item)}
                </StatePill>
              )}
              {/* 1.3.1: the game's tags in the size of the pills; "Tags" among the actions gives and takes them. */}
              {!preview && item.tags?.map(tag => <TagChip key={tag.id} tag={tag} />)}
            </div>
            {editionError && <span className="hint">{editionError}</span>}
          </div>
          {!preview && (
            <div className="game-actions">
              <Button onClick={() => go('alarm')}>
                <Icon name="target" />
                {target !== null ? `Ziel ${money(target)}` : rule?.mode === 'low' ? 'Tiefstpreis-Alarm' : 'Ziel setzen'}
              </Button>
              <Button
                className={item.in_cart ? 'in-cart-btn' : undefined}
                aria-pressed={!!item.in_cart}
                loading={carting}
                onClick={onCart}
                title={item.in_cart ? 'Liegt im Warenkorb; klicken nimmt es wieder heraus' : undefined}
              >
                {!carting && <Icon name={item.in_cart ? 'check' : 'cart'} />}
                {item.in_cart ? 'Im Warenkorb' : 'In den Warenkorb'}
              </Button>
              <TagEditor tags={item.tags ?? []} onSave={onTags} />
              <Popover
                align="end"
                triggerLabel={`Priorität: ${priorityLabel(item)}`}
                triggerClassName={`btn${(item.priority ?? 'normal') === 'normal' ? '' : ' slow-btn'}`}
                panelClassName="priority-menu"
                menu
                trigger={
                  <>
                    <Icon name="gauge" />
                    {(item.priority ?? 'normal') === 'normal' ? 'Priorität' : priorityLabel(item)}
                  </>
                }
              >
                {close => (
                  <>
                    <span className="label pause-menu-head">Wie oft prüfen?</span>
                    {PRIORITIES.map(option => (
                      <button
                        key={option.value}
                        type="button"
                        role="menuitemradio"
                        aria-checked={(item.priority ?? 'normal') === option.value}
                        disabled={prioritizing}
                        onClick={() => {
                          close();
                          onPriority(option.value);
                        }}
                      >
                        <Icon name="check" className="menu-check" />
                        <span>
                          {option.label}
                          <small>{option.hint}</small>
                        </span>
                      </button>
                    ))}
                    <p className="menu-note">Gilt für alle Angebote des Spiels. Das günstigste wird weiterhin am häufigsten geprüft.</p>
                  </>
                )}
              </Popover>
              {item.paused ? (
                <Button className="paused-btn" loading={pausing} onClick={() => onPause(false)} title={`${pauseText(item)}; klicken setzt sie fort`}>
                  {!pausing && <Icon name="play" />}Fortsetzen
                </Button>
              ) : (
                <Popover
                  align="end"
                  triggerLabel="Abfragen pausieren"
                  triggerClassName="btn"
                  panelClassName="pause-menu"
                  menu
                  trigger={
                    <>
                      <Icon name="pause" />
                      Pausieren
                    </>
                  }
                >
                  {close => (
                    <>
                      <span className="label pause-menu-head">Abfragen pausieren für</span>
                      {PAUSE_WEEKS.map(weeks => (
                        <button
                          key={weeks}
                          type="button"
                          role="menuitem"
                          disabled={pausing}
                          onClick={() => {
                            close();
                            onPause(pauseEnd(weeks));
                          }}
                        >
                          {weeksText(weeks)}
                        </button>
                      ))}
                      <button
                        type="button"
                        role="menuitem"
                        disabled={pausing}
                        onClick={() => {
                          close();
                          onPause(null);
                        }}
                      >
                        Bis ich fortsetze
                      </button>
                    </>
                  )}
                </Popover>
              )}
              <Button loading={purchasing} onClick={onPurchase}>
                {!purchasing && <Icon name="bag" />}Gekauft
              </Button>
              <Popover menu align="end" triggerLabel="Weitere Aktionen" triggerClassName="icon-btn" trigger={<Icon name="more" />}>
                {close => (
                  <>
                    <button
                      type="button"
                      role="menuitem"
                      disabled={state.busy || searching}
                      onClick={() => {
                        close();
                        void state.write('/refresh', 'POST', undefined, 'Angebotssuche angefragt.');
                      }}
                    >
                      <Icon name="refresh" />
                      Jetzt prüfen
                    </button>
                    <button
                      type="button"
                      role="menuitem"
                      className="danger"
                      onClick={() => {
                        close();
                        onRemove();
                      }}
                    >
                      <Icon name="x" />
                      Von Wunschliste entfernen
                    </button>
                  </>
                )}
              </Popover>
            </div>
          )}
        </div>
      </Panel>
      {preview && (
        <div className="note" role="status">
          <Icon name="info" />
          <span>
            Vorschau: <b>{viewedName}</b> · gemerkt ist {savedName}. Andere Editionen belegen keinen Platz.
          </span>
          <Button size="sm" onClick={onClearPreview}>
            Zur gemerkten Edition
          </Button>
        </div>
      )}
      {!targetCountry && (
        <div className="note">
          <Icon name="globe" />
          <span>Wähle dein Zielland für den Preisvergleich.</span>
          <Button size="sm" onClick={onSettings}>
            Zielland wählen
          </Button>
        </div>
      )}
      {item.verification !== 'catalog' && (
        <Notice>
          {item.verification === 'needs_review'
            ? 'Die Katalogdaten bestätigen diese Auswahl nicht mehr. Bitte prüfe Plattform und Produkttyp.'
            : 'Manueller Titel · Zuordnungen werden vor dem Preisvergleich geprüft.'}
        </Notice>
      )}
      <Tabs id="gd" label="Spieldetails" items={items} value={tab} onChange={go} />
      {state.error && (
        <Notice error>
          {state.error}
          <Button size="sm" onClick={state.refetch}>
            Erneut laden
          </Button>
        </Notice>
      )}
      <TabPanel id="gd" tab="preis" value={tab}>
        {loading ?? (
          <PriceTab
            view={view}
            rows={rows}
            summary={summary}
            basis={basis}
            onBasis={setBasis}
            hasEstimates={hasEstimates}
            code={code || 'Zielland'}
            land={land}
            rule={rule}
            searching={searching}
            arrows={arrows}
            trend={trend}
            onTab={go}
          />
        )}
      </TabPanel>
      <TabPanel id="gd" tab="info" value={tab}>
        <GameInfoTab item={item} game={game} />
      </TabPanel>
      <TabPanel id="gd" tab="angebote" value={tab}>
        {loading ?? (
          <OffersTab
            state={state}
            rows={rows}
            summary={summary}
            basis={basis}
            onBasis={setBasis}
            hasEstimates={hasEstimates}
            code={code || 'Zielland'}
            searching={searching}
            reviewCount={reviews}
            onTab={go}
            onCart={preview ? undefined : onCartOffer}
            cartBusy={carting}
            columns={offersColumns}
            hidden={offersHidden}
          />
        )}
      </TabPanel>
      <TabPanel id="gd" tab="verlauf" value={tab}>
        {view ? <HistoryTab view={view} summary={summary} code={code || 'Zielland'} land={land} target={rule?.basis === 'base' ? target : null} /> : loading}
      </TabPanel>
      {editions && (
        <TabPanel id="gd" tab="editionen" value={tab}>
          {item.game ? (
            <EditionComparison
              gameId={item.game.igdb_id}
              platformId={item.platform_id}
              games={variants}
              savedId={item.game.igdb_id}
              viewedId={game?.igdb_id}
              code={code || 'Zielland'}
              badgeOf={badgeOf}
              canView={canView}
              onView={onView}
            />
          ) : (
            <Notice>Für diesen manuellen Titel liegen keine bestätigten Editionen vor.</Notice>
          )}
        </TabPanel>
      )}
      <TabPanel id="gd" tab="alarm" value={tab}>
        <AlarmTab id={item.id} alert={alert} editionName={savedName} code={code || 'Zielland'} hasEstimates={hasEstimates} />
      </TabPanel>
      <TabPanel id="gd" tab="zuordnungen" value={tab}>
        <InfosTab item={item} state={state} />
      </TabPanel>
    </section>
  );
}

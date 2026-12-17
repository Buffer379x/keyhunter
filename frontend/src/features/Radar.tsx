import { useEffect, useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import type { AlertEvent, WishlistItem } from '../api';
import { Button, Cover, EmptyState, Field, IconButton, Icon, Inset, Label, Notice, PageHeading, Panel, PanelHead, Reg, Seg, formatPrice } from '../components';
import { usePolled } from '../usePolled';
import { notifyError } from '../notify';
import type { Rule } from './PriceAlerts';
import WishlistKpis from './WishlistKpis';
import { useWishFilters } from './TagFilter';
import { FilterPanel, RadioList } from '../ui/FilterPanel';
import { itemName, platformName } from './catalog-ui';
import { OUTLOOK_DAYS } from './price-outlook';
import { RADAR_BASIS_KEY, VERDICTS, changeOver, percent, radarFacts, storedBasis, verdictLabel } from './radar-model';
import type { RadarBasis, RadarFacts, RadarView, Verdict } from './radar-model';
import { countryData, regionCode } from './regions';
import { openMode } from './wishlist-columns';
import type { OpenMode } from './wishlist-columns';
import { SaleFlag } from './WishFlags';
import { matchesTitle } from './wishlist-model';

// Preisradar (1.4.0), the start page: a dashboard over every wished game. The wishlist's four tiles, the games to buy now,
// where today's price stands in its 90-day range (grouped by recommendation), the share of each recommendation and the
// biggest moves. No table: a game opens on its own page.

interface Props {
  targetCountry: string | null;
  targetLabel: string;
  /** "Mit VPN günstiger" counts the VPN surcharge like the wishlist (1.3.1). */
  surcharge?: boolean;
  /** What opens a game (settings "Detailseite öffnen über", 1.5.0): the details button, the title or the cover, as in the wishlist. */
  opener?: string | null;
  onOpen: (item: WishlistItem) => void;
  onOpenWishlist: () => void;
  /** The price history, read by the app for this page and the navigation count (null while loading). */
  radar: RadarView | null;
  /** The last failed read of it, empty after a good one. */
  radarError: string;
  /** Games to buy now, for the navigation. */
  onCountChange: (count: number) => void;
}

/** The price history changes with new observations only; the list and the spans are read again every five minutes. */
const RADAR_POLL_MS = 5 * 60_000;
const PERIOD_KEY = 'keyhunter.radar.period';
/** The search text (1.5.1) stays for the visit of this browser tab, so it is still there after a look at a game. */
const TEXT_KEY = 'keyhunter.radar.text';
type Period = '7' | '30' | '90';
const read = <T extends string>(key: string, allowed: readonly T[], fallback: T): T => {
  try {
    const value = localStorage.getItem(key);
    return allowed.includes(value as T) ? (value as T) : fallback;
  } catch {
    return fallback;
  }
};
const store = (key: string, value: string) => {
  try {
    localStorage.setItem(key, value);
  } catch {
    /* Kept for this visit. */
  }
};
const count = (value: number) => value.toLocaleString('de-DE');
const money = (cents: number) => formatPrice(cents);
const stand = (seconds: number) => {
  const date = new Date(seconds * 1000);
  return `Stand ${date.toLocaleDateString('de-DE', { day: 'numeric', month: 'short' }).replace(/\.$/, '')} · ${date.toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' })}`;
};

interface Entry {
  item: WishlistItem;
  facts: RadarFacts | null;
}

/** Region of today's price on the chosen basis (1.5.0): the target-country key, or on "Bestpreis" the cheaper of it and the VPN price. */
function priceRegion(item: WishlistItem, basis: RadarBasis): string | null {
  const badge = item.price_badge;
  const home = badge?.state === 'price' && !badge.stale && badge.cents !== null ? { cents: badge.cents, region: badge.region ?? null } : null;
  const world = badge?.world ?? null;
  if (basis === 'home') return home?.region ?? null;
  return world && (!home || world.cents < home.cents) ? world.region : (home?.region ?? null);
}
/** The flag of a region, the target country marked as home; nothing without a region. */
function Flag({ region, code }: { region: string | null | undefined; code: string }) {
  if (!region?.trim()) return null;
  const reg = regionCode(region);
  return <Reg code={reg} home={reg === code} title={countryData(region).name} />;
}

/** The parts of a game that may open it, as the setting says: only one of them is a button (1.5.0, like the wishlist). */
function Opener({ mode, name, onOpen, children }: { mode: OpenMode; name: string; onOpen: () => void; children: { cover: ReactNode; title: ReactNode } }) {
  return (
    <>
      {mode === 'cover' ? (
        <button type="button" className="cover-open" aria-label={`Details zu ${name}`} title="Details öffnen" onClick={onOpen}>
          {children.cover}
        </button>
      ) : (
        children.cover
      )}
      {mode === 'title' ? (
        <button type="button" className="title-open" title="Details öffnen" onClick={onOpen}>
          {children.title}
        </button>
      ) : (
        children.title
      )}
    </>
  );
}
const DetailsButton = ({ name, onOpen }: { name: string; onOpen: () => void }) => (
  <IconButton label={`Details zu ${name}`} className="rd-open" onClick={onOpen}>
    <Icon name="details" />
  </IconButton>
);

/** The marker of a recommendation: its own shape, so it never depends on colour alone. */
function Mark({ verdict, className = '', left }: { verdict: Verdict; className?: string; left?: string }) {
  return <i className={`rd-mark v-${verdict} ${className}`.trim()} style={left ? { left } : undefined} aria-hidden="true" />;
}
function VerdictPill({ verdict }: { verdict: Verdict }) {
  return (
    <span className={`rd-pill v-${verdict}`}>
      <Mark verdict={verdict} />
      {verdictLabel(verdict)}
    </span>
  );
}

/** 90 days of the judged price with the usual price as a dashed line and today as a dot. */
function Spark({ facts, verdict }: { facts: RadarFacts; verdict: Verdict }) {
  const W = 240,
    H = 44;
  const values = facts.daily.filter((cents): cents is number => cents !== null);
  if (!values.length) return null;
  const usual = facts.result?.kind === 'outlook' ? facts.result.outlook.usual : null;
  const lo = Math.min(...values, usual ?? Infinity) * 0.97,
    hi = Math.max(...values, usual ?? -Infinity) * 1.02;
  const y = (cents: number) => H - 4 - ((cents - lo) / (hi - lo || 1)) * (H - 8);
  const x = (index: number) => 2 + (index / (facts.daily.length - 1)) * (W - 8);
  let path = '',
    open = false;
  facts.daily.forEach((cents, index) => {
    if (cents === null) {
      open = false;
      return;
    }
    path += `${open ? 'L' : 'M'}${x(index).toFixed(1)} ${y(cents).toFixed(1)}`;
    open = true;
  });
  return (
    <svg className="rd-spark" viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" aria-hidden="true">
      {usual !== null && <line className="rd-usual" x1={0} x2={W} y1={y(usual)} y2={y(usual)} />}
      <path d={path} />
      {facts.now !== null && <circle className={`v-${verdict}`} cx={x(facts.daily.length - 1)} cy={y(facts.now)} r={3.5} />}
    </svg>
  );
}

function BuyTile({ entry, code, mode, onOpen }: { entry: Entry; code: string; mode: OpenMode; onOpen: () => void }) {
  const { item, facts } = entry;
  const name = itemName(item);
  const badge = item.price_badge;
  const outlook = facts?.result?.kind === 'outlook' ? facts.result.outlook : null;
  // Only a current price, as in the recommendation: a last-known one (stale) is no offer to act on.
  const home = badge?.state === 'price' && !badge.stale ? badge.cents : null;
  const world = badge?.world ?? null;
  return (
    <article className="rd-tile" aria-label={name}>
      <div className="rd-tile-head">
        <Opener mode={mode} name={name} onOpen={onOpen}>
          {{
            cover: <Cover src={item.game?.cover_url} title={name} />,
            title: (
              <span className="rd-tile-name">
                <span className="rd-name-line">
                  <b>{name}</b>
                  <SaleFlag badge={badge} />
                </span>
                <small>{platformName(item.platform_id)}</small>
              </span>
            ),
          }}
        </Opener>
        {mode === 'button' && <DetailsButton name={name} onOpen={onOpen} />}
      </div>
      {outlook && facts?.now != null && (
        <div className="rd-tile-big">
          <b className={facts.now < outlook.usual ? 'gain' : undefined}>{percent((facts.now - outlook.usual) / outlook.usual)}</b>
          <span>ggü. üblich ({money(outlook.usual)})</span>
        </div>
      )}
      {facts && <Spark facts={facts} verdict="buy" />}
      <div className="rd-tile-prices">
        <span>
          <Label>Preis {code}</Label>
          {home !== null && <Flag region={badge?.region} code={code} />}
          <b>{home !== null && home !== undefined ? money(home) : '–'}</b>
        </span>
        <span>
          <Label>Preis VPN</Label>
          {world && <Flag region={world.region} code={code} />}
          <b className="world">{world ? money(world.cents) : '–'}</b>
        </span>
      </div>
      <p className="rd-why">{facts?.judgement?.reason}</p>
    </article>
  );
}

/** One game in the Preislage: today's price within its own 90-day range, the usual price as a tick. */
function RangeRow({ entry, code, basis, mode, onOpen }: { entry: Entry; code: string; basis: RadarBasis; mode: OpenMode; onOpen: () => void }) {
  const { item, facts } = entry;
  const name = itemName(item);
  const open = mode === 'button' && <DetailsButton name={name} onOpen={onOpen} />;
  const verdict = facts?.judgement?.verdict ?? 'few';
  const outlook = facts?.result?.kind === 'outlook' ? facts.result.outlook : null;
  const values = facts?.daily.filter((cents): cents is number => cents !== null) ?? [];
  const title = (
    <span className="rd-row-name" title={facts?.judgement?.reason}>
      <Opener mode={mode} name={name} onOpen={onOpen}>
        {{ cover: <Cover size="xs" src={item.game?.cover_url} title={name} />, title: <b>{name}</b> }}
      </Opener>
      <SaleFlag badge={item.price_badge} />
    </span>
  );
  if (!outlook || facts?.now == null || !values.length)
    return (
      <li className={`rd-row${open ? ' with-open' : ''}`}>
        {title}
        <span className="rd-track rd-track-none">{facts?.judgement?.reason ?? 'Noch kein Preis.'}</span>
        <span className="rd-row-value faint">–</span>
        {open}
      </li>
    );
  const lo = Math.min(...values, facts.now),
    hi = Math.max(...values, facts.now);
  const at = (cents: number) => `${(((cents - lo) / (hi - lo || 1)) * 100).toFixed(1)}%`;
  const share = (facts.now - outlook.usual) / outlook.usual;
  const trend = outlook.perWeek === null || Math.abs(outlook.perWeek) < 0.015 ? 'flat' : outlook.perWeek < 0 ? 'falling' : 'rising';
  return (
    <li className={`rd-row${open ? ' with-open' : ''}`}>
      {title}
      <span
        className="rd-track"
        role="img"
        aria-label={`Heute ${money(facts.now)}, üblich ${money(outlook.usual)}, in ${OUTLOOK_DAYS} Tagen zwischen ${money(lo)} und ${money(hi)}`}
      >
        <small className="rd-lo">{money(lo)}</small>
        <span className="rd-bar">
          <i className="rd-line" />
          <i className="rd-usual" style={{ left: at(outlook.usual) }} />
          <Mark verdict={verdict} className="rd-now" left={at(facts.now)} />
        </span>
        <small className="rd-hi">{money(hi)}</small>
      </span>
      <span className={`rd-row-value${share <= -0.1 ? ' good' : share >= 0.05 ? ' bad' : ''}`}>
        <Flag region={priceRegion(item, basis)} code={code} />
        {percent(share)}
        <span className={`rd-trend ${trend}`} title={trend === 'flat' ? 'Trend: kaum Bewegung' : trend === 'falling' ? 'Trend: fallend' : 'Trend: steigend'}>
          <Icon name="arrow" size={12} />
        </span>
      </span>
      {open}
    </li>
  );
}

export default function Radar({
  targetCountry,
  targetLabel,
  surcharge = true,
  opener,
  radar: polled,
  radarError,
  onOpen,
  onOpenWishlist,
  onCountChange,
}: Props) {
  const mode = openMode(opener);
  // A history of another target country (the country changed, its new read failed) recommends nothing.
  const radar = polled && (!targetCountry || polled.target_country.toUpperCase() === targetCountry.toUpperCase()) ? polled : null;
  const [items, setItems] = useState<WishlistItem[] | null>(null);
  const [error, setError] = useState('');
  const [alerts, setAlerts] = useState<Record<string, Rule>>({});
  const [events, setEvents] = useState<AlertEvent[] | null>(null);
  const [basis, setBasis] = useState<RadarBasis>(storedBasis);
  const [period, setPeriod] = useState<Period>(() => read(PERIOD_KEY, ['7', '30', '90'] as const, '30'));
  const [focus, setFocus] = useState<Verdict | null>(null);
  const [text, setText] = useState(() => {
    try {
      return sessionStorage.getItem(TEXT_KEY) ?? '';
    } catch {
      return '';
    }
  });
  const search = (value: string) => {
    setText(value);
    try {
      sessionStorage.setItem(TEXT_KEY, value);
    } catch {
      /* Keep in memory. */
    }
  };
  usePolled<WishlistItem[]>('/wishlist', {
    every: RADAR_POLL_MS,
    retry: RADAR_POLL_MS,
    onData: rows => {
      setItems(rows);
      setError('');
    },
    onError: e => {
      setError(e instanceof Error ? e.message : 'Wunschliste konnte nicht geladen werden.');
      notifyError(e);
    },
  });
  usePolled<{ rules: (Rule & { wish_id: string })[]; events?: AlertEvent[] }>('/alerts', {
    onData: data => {
      setAlerts(Object.fromEntries(data.rules.map(rule => [rule.wish_id, rule])));
      setEvents(data.events ?? null);
    },
  });

  const entries: Entry[] = useMemo(
    () =>
      (items ?? []).map(item => {
        const spans = radar?.items[item.id];
        return { item, facts: spans && radar ? radarFacts(spans, basis, radar.now, money) : null };
      }),
    [items, radar, basis],
  );
  const buys = entries.filter(entry => entry.facts?.judgement?.verdict === 'buy').length;
  const ready = items !== null && radar !== null;
  // A failed read of the price history says so instead of loading forever (it retries by itself).
  const waiting = radarError && radar === null ? 'Preisverlauf nicht geladen.' : 'Wird geladen …';
  useEffect(() => {
    if (ready) onCountChange(buys);
  }, [ready, buys, onCountChange]);

  const filters = useWishFilters('radar', items);
  const shown = entries.filter(({ item }) => filters.matches(item) && matchesTitle([itemName(item), ...(item.game?.aliases ?? [])], text));
  const judged = shown.filter(entry => entry.facts?.judgement);
  const byVerdict = (verdict: Verdict) =>
    judged
      .filter(entry => entry.facts!.judgement!.verdict === verdict)
      .sort((a, b) => share(a) - share(b) || itemName(a.item).localeCompare(itemName(b.item), 'de'));
  const tiles = byVerdict('buy');
  const unpriced = shown.length - judged.length;
  const back = Number(period);
  const moves = judged
    .map(entry => ({ entry, change: changeOver(entry.facts!, back) }))
    .filter((move): move is { entry: Entry; change: number } => move.change !== null && Math.abs(move.change) >= 0.03)
    .sort((a, b) => Math.abs(b.change) - Math.abs(a.change))
    .slice(0, 6);
  const biggest = Math.max(...moves.map(move => Math.abs(move.change)), 0.01);
  const code = targetCountry?.toUpperCase() ?? '';

  const chooseBasis = (value: RadarBasis) => {
    setBasis(value);
    store(RADAR_BASIS_KEY, value);
  };
  const choosePeriod = (value: Period) => {
    setPeriod(value);
    store(PERIOD_KEY, value);
  };
  const homeLabel = code ? `Preis ${code}` : 'Preis Zielland';

  const sub = !ready
    ? waiting
    : `${count(items.length)} ${items.length === 1 ? 'Spiel' : 'Spiele'} · ${targetCountry ? `Zielland ${targetLabel}` : 'Kein Zielland gewählt'} · ${stand(radar.now)}`;
  const tools = (
    <FilterPanel
      page="Preisradar"
      results={shown.length}
      active={filters.active + (basis === 'home' ? 1 : 0)}
      reset={() => {
        chooseBasis('best');
        filters.reset();
      }}
    >
      <RadioList
        segments
        title="Preisbasis"
        hint="Welcher Preis bewertet wird: weltweit günstigster oder der fürs Zielland"
        value={basis}
        onChange={chooseBasis}
        options={[
          { value: 'best', label: 'Bestpreis' },
          { value: 'home', label: homeLabel },
        ]}
      />
      {filters.sections}
    </FilterPanel>
  );

  return (
    <div className="page radar-page">
      <PageHeading
        title="Preisradar"
        sub={sub}
        help={
          <>
            <span>
              Der Preisradar schätzt für jedes Spiel aus seinem eigenen Preisverlauf der letzten {OUTLOOK_DAYS} Tage, ob sich Zuschlagen jetzt lohnt. Es zählen
              nur gespeicherte Preise, keine fremden Daten; es ist eine Schätzung, keine Garantie.
            </span>
            <span>
              „Jetzt zuschlagen“: ein Rabatt läuft gerade (mindestens 10 % unter dem üblichen Preis) oder der Preis liegt auf dem Tiefstwert der {OUTLOOK_DAYS}{' '}
              Tage, mindestens 3 % unter üblich, ohne zu fallen. „Abwarten“: der Preis fällt seit drei Wochen um mindestens 1,5 % pro Woche, oder nach dem
              bisherigen Rhythmus ist ein Rabatt bald fällig. „Wird teurer“ und „Stabil“: kein Preisverfall zu erwarten. Ein Rabatt, der länger als drei Wochen
              läuft, gilt als neuer Normalpreis.
            </span>
            <span>
              „Bestpreis“ beurteilt den günstigeren Preis aus Preis {code || 'Zielland'} und Preis VPN, „Preis {code || 'Zielland'}“ nur Keys ohne VPN. Die
              Spielseite zeigt dieselbe Einschätzung für Preis {code || 'Zielland'} unter „Preistendenz“.
            </span>
          </>
        }
      />
      {error && !items && (
        <Notice error>
          {error}
          <Button onClick={() => window.location.reload()}>Neu laden</Button>
        </Notice>
      )}
      {radarError && radar && (
        <Notice>
          Der Preisverlauf konnte nicht aktualisiert werden ({radarError}). Die Empfehlungen zeigen den {stand(radar.now)}.
        </Notice>
      )}
      {radarError && !radar && items && (
        <Notice error>
          Der Preisverlauf konnte nicht geladen werden ({radarError}). KeyHunter versucht es in einer Minute erneut.
          <Button onClick={() => window.location.reload()}>Neu laden</Button>
        </Notice>
      )}
      <WishlistKpis items={items ?? []} alerts={alerts} events={events} surcharge={surcharge} loading={items === null} />
      {ready && items.length === 0 ? (
        <Panel>
          <EmptyState
            icon="radar"
            title="Noch keine Spiele auf der Wunschliste"
            action={
              <Button variant="primary" onClick={onOpenWishlist}>
                Zur Wunschliste
              </Button>
            }
          >
            Sobald Spiele auf der Wunschliste stehen und KeyHunter ihre Preise eine Weile verfolgt hat, zeigt der Preisradar, wo sich Zuschlagen lohnt.
          </EmptyState>
        </Panel>
      ) : (
        /* 1.5.1: one box like the wishlist, the search and the filter in its head, what they act on inside. */
        <Panel className="rd-box" aria-label="Spiele">
          <PanelHead>
            <Field icon="search" className="filter-search">
              <input
                type="search"
                placeholder="Spiel filtern …"
                aria-label="Preisradar filtern"
                value={text}
                maxLength={200}
                onChange={event => search(event.target.value)}
                disabled={!ready}
              />
            </Field>
            {tools}
          </PanelHead>
          <Panel className="rd-buy" aria-labelledby="rd-buy-title">
            <PanelHead>
              <Label id="rd-buy-title">Jetzt zuschlagen</Label>
              {ready && <span className="mono muted">{tiles.length}</span>}
            </PanelHead>
            {!ready ? (
              <Inset className="rd-note">{waiting}</Inset>
            ) : tiles.length ? (
              <div className="rd-tiles">
                {tiles.map(entry => (
                  <BuyTile key={entry.item.id} entry={entry} code={code || 'Ziel'} mode={mode} onOpen={() => onOpen(entry.item)} />
                ))}
              </div>
            ) : (
              <Inset className="rd-note">
                {shown.length
                  ? 'Gerade läuft kein Rabatt und kein Spiel steht auf seinem Tiefstwert. Die Preislage zeigt, was sich bewegt.'
                  : 'Kein Spiel passt zu diesem Filter.'}
              </Inset>
            )}
          </Panel>
          <div className="rd-grid">
            <Panel aria-labelledby="rd-range-title">
              <PanelHead>
                <Label id="rd-range-title">Preislage · {OUTLOOK_DAYS} Tage</Label>
                <span className="spacer" />
                <span className="rd-key" aria-hidden="true">
                  <span>
                    <i className="k-line" />
                    Tiefst – Höchst
                  </span>
                  <span>
                    <i className="k-usual" />
                    üblich
                  </span>
                  <span>
                    <i className="k-now" />
                    heute
                  </span>
                </span>
              </PanelHead>
              <Inset className="rd-range">
                {!ready ? (
                  <p className="rd-note">{waiting}</p>
                ) : (
                  VERDICTS.filter(({ id }) => !focus || focus === id).map(({ id }) => {
                    const list = byVerdict(id);
                    if (!list.length) return null;
                    return (
                      <section key={id} className="rd-group" aria-label={`Preislage: ${verdictLabel(id)}`}>
                        <div className="rd-group-head">
                          <VerdictPill verdict={id} />
                          <span className="mono muted">{list.length}</span>
                        </div>
                        <ul>
                          {list.map(entry => (
                            <RangeRow key={entry.item.id} entry={entry} code={code} basis={basis} mode={mode} onOpen={() => onOpen(entry.item)} />
                          ))}
                        </ul>
                      </section>
                    );
                  })
                )}
                {ready && focus && byVerdict(focus).length === 0 && (
                  <p className="rd-note" role="status">
                    Mit diesen Filtern steht kein Spiel auf „{verdictLabel(focus)}“.{' '}
                    <Button size="sm" onClick={() => setFocus(null)}>
                      Alle Empfehlungen zeigen
                    </Button>
                  </p>
                )}
                {ready && unpriced > 0 && !focus && (
                  <p className="rd-note">
                    {count(unpriced)} {unpriced === 1 ? 'Spiel hat' : 'Spiele haben'} gerade keinen aktuellen Preis und {unpriced === 1 ? 'fehlt' : 'fehlen'}{' '}
                    hier.
                  </p>
                )}
              </Inset>
            </Panel>
            <div className="rd-side">
              <Panel aria-labelledby="rd-share-title">
                <PanelHead>
                  <Label id="rd-share-title">Empfehlungen</Label>
                </PanelHead>
                <Inset className="rd-share">
                  <div className="rd-share-bar" aria-hidden="true">
                    {VERDICTS.map(({ id }) => {
                      const n = byVerdict(id).length;
                      return n ? <i key={id} className={`v-${id}`} style={{ flexGrow: n }} /> : null;
                    })}
                  </div>
                  <ul>
                    {VERDICTS.map(({ id, label }) => (
                      <li key={id}>
                        <button
                          type="button"
                          aria-pressed={focus === id}
                          title={focus === id ? 'Wieder alle zeigen' : `Nur „${label}“ in der Preislage zeigen`}
                          onClick={() => setFocus(focus === id ? null : id)}
                        >
                          <Mark verdict={id} />
                          <span>{label}</span>
                          <b className="mono">{ready ? count(byVerdict(id).length) : '–'}</b>
                        </button>
                      </li>
                    ))}
                  </ul>
                </Inset>
              </Panel>
              <Panel aria-labelledby="rd-moves-title">
                <PanelHead>
                  <Label id="rd-moves-title">Größte Veränderungen</Label>
                  <span className="spacer" />
                  <Seg
                    label="Zeitraum"
                    value={period}
                    onChange={choosePeriod}
                    options={[
                      { value: '7', label: '7 T' },
                      { value: '30', label: '30 T' },
                      { value: '90', label: '90 T' },
                    ]}
                  />
                </PanelHead>
                <Inset>
                  {moves.length ? (
                    <ol className="rd-moves">
                      {moves.map(({ entry, change }) => (
                        <li key={entry.item.id} className={mode === 'button' ? 'with-open' : undefined}>
                          <span className="rd-move-name">
                            <Flag region={priceRegion(entry.item, basis)} code={code} />
                            <Opener mode={mode} name={itemName(entry.item)} onOpen={() => onOpen(entry.item)}>
                              {{
                                cover: mode === 'cover' ? <Cover size="xs" src={entry.item.game?.cover_url} title={itemName(entry.item)} /> : null,
                                title: <span className="rd-move-title">{itemName(entry.item)}</span>,
                              }}
                            </Opener>
                          </span>
                          <span className="rd-bar" aria-hidden="true">
                            <i className={change < 0 ? 'down' : 'up'} style={{ width: `${(Math.abs(change) / biggest) * 50}%` }} />
                          </span>
                          <span className={`mono ${change < 0 ? 'good' : 'bad'}`}>{percent(change)}</span>
                          {mode === 'button' && <DetailsButton name={itemName(entry.item)} onOpen={() => onOpen(entry.item)} />}
                        </li>
                      ))}
                    </ol>
                  ) : (
                    <p className="rd-note">{ready ? `Kein Preis hat sich in ${back} Tagen um mehr als 3 % bewegt.` : waiting}</p>
                  )}
                  <p className="rd-moves-foot">
                    <span>
                      <i className="down" aria-hidden="true" />
                      günstiger
                    </span>
                    <span>
                      <i className="up" aria-hidden="true" />
                      teurer
                    </span>
                    <span className="muted">heute ggü. vor {back} Tagen</span>
                  </p>
                </Inset>
              </Panel>
            </div>
          </div>
        </Panel>
      )}
    </div>
  );
}

/** Today against the usual price (0 without an outlook), for the order within a group. */
function share(entry: Entry): number {
  const outlook = entry.facts?.result?.kind === 'outlook' ? entry.facts.result.outlook : null;
  return outlook && entry.facts?.now != null ? (entry.facts.now - outlook.usual) / outlook.usual : 0;
}

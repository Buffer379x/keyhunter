import { useState } from 'react';
import { Button, EmptyState, Help, Icon, IconButton, Inset, Label, Panel, PanelHead, Pill, Price, Reg, StatePill, Switch } from '../components';
import { relativeTime } from '../time';
import { regionCode } from './regions';
import { dateTime, money } from './price-format';
import { fetchFailed, nextAttempt, reasonList, tempo, tempoText, tempoTone, TEMPO_OFTEN, TEMPO_RARE, validity } from './offers-model';
import { offersColumnName, offersOrder, visibleOffersColumns } from './offers-columns';
import type { OffersColumn } from './offers-columns';
import type { ReactNode } from 'react';
import type { Basis, OfferRow, Summary } from './offers-model';
import { BasisSwitch, regionName, shopName } from './PriceTab';
import { shopNames } from './shop-names';
import { saleShort, storeSale } from './store-sale';
import type { OffersState } from './useOffersView';

export { shopNames } from './shop-names';
const sourceErrors: Record<string, string> = {
  network: 'Verbindung fehlgeschlagen',
  rate_limited: 'Abruflimit erreicht',
  access_denied: 'Abruf abgelehnt',
  invalid_response: 'Antwort konnte nicht gelesen werden',
};
const searchNames: Record<string, string> = {
  queued: 'Suche eingeplant',
  searching: 'Angebote werden gesucht',
  no_match: 'Keine passenden Produkte gefunden',
  error: 'Suche fehlgeschlagen',
  disabled: 'Deaktiviert',
  paused: 'Abrufe pausiert',
};
const missingText = (row: OfferRow) =>
  row.status === 'sold_out'
    ? 'ausverkauft'
    : row.status === 'review'
      ? 'Zuordnung prüfen'
      : row.status === 'fees_unknown'
        ? 'Gebühren unbekannt'
        : 'kein Preis';

type Props = {
  state: OffersState;
  rows: OfferRow[];
  summary: Summary;
  basis: Basis;
  onBasis: (basis: Basis) => void;
  hasEstimates: boolean;
  code: string;
  searching: boolean;
  reviewCount: number;
  onTab: (tab: string) => void;
  /** Put this offer's shop into the cart (0.8.1): its target-country price when the offer counts there, else any region. */
  onCart?: (source: string, scope: 'home' | 'world') => void;
  cartBusy?: boolean;
  /** Order and hidden columns from the settings (0.8.2). */
  columns?: readonly string[];
  hidden?: readonly string[];
};

/** When the offer was last seen; a stale time in the grey clock pill of "Veraltet" (DS-04), none as "–" (the validity says why). */
function Seen({ row }: { row: OfferRow }) {
  const at = row.link.observed_at;
  if (!at) return <span className="save none">–</span>;
  const time = (
    <time dateTime={new Date(at * 1000).toISOString()} title={dateTime(at)}>
      {relativeTime(at)}
    </time>
  );
  return row.link.stale || row.link.reasons?.includes('stale') ? <StatePill state="stale">{time}</StatePill> : time;
}

/**
 * Angebote: every offer of every region, ordered by price only, with its validity in the target country and the difference to its best price.
 * 1.0: the cells carry their column (`c-…`), so offers.css can compact the table, keep the actions in view and turn the rows into
 * cards when the table's own box is narrow (container query); on the card `data-label` names the values the table head explains.
 */
export default function OffersTab({
  state,
  rows,
  summary,
  basis,
  onBasis,
  hasEstimates,
  code,
  searching,
  reviewCount,
  onTab,
  onCart,
  cartBusy = false,
  columns: storedColumns,
  hidden: hiddenColumns,
}: Props) {
  const columns = visibleOffersColumns(offersOrder(storedColumns), hiddenColumns);
  const { view, busy, write } = state;
  // Off by default: cheaper regions are never hidden unless the owner asks for it.
  const [onlyValid, setOnlyValid] = useState(false);
  if (!view) return null;
  const failed = fetchFailed(view, rows);
  const retry = failed ? nextAttempt(view, Date.now() / 1000) : null;
  const shown = onlyValid ? rows.filter(row => row.eligible) : rows;
  const hidden = rows.filter(row => !row.eligible && row.price !== null);
  const bestKey = summary.targetRow?.key;
  const pending = view.links.filter(link => link.review !== 'rejected' && link.enabled && !link.product).length;
  // Search and source states that need attention ("Eneba: Suche eingeplant"), each status as its own text.
  const notes: { who: string; what: string }[] = [
    ...view.searches
      .filter(search => searchNames[search.status])
      .map(search => ({
        who: shopNames[search.source] ?? search.source,
        what: `${searchNames[search.status]}${search.last_error ? ` (${sourceErrors[search.last_error] ?? 'Quelle vorübergehend nicht erreichbar'})` : ''}`,
      })),
    ...(view.sources ?? [])
      .filter(source => !source.status.enabled || source.status.last_error)
      .map(source => ({
        who: shopNames[source.source] ?? source.source,
        what: !source.status.enabled ? 'deaktiviert' : (sourceErrors[source.status.last_error ?? ''] ?? 'pausiert'),
      })),
    ...(pending > 0 ? [{ who: '', what: `${pending} Produktabrufe ausstehend` }] : []),
  ];
  return (
    <Panel aria-labelledby="offers-title">
      <PanelHead>
        <Label id="offers-title">Angebote · nach Preis</Label>
        <span className="mono muted count">
          {shown.length} von {rows.length}
        </span>
        <span className="spacer" />
        {hasEstimates && <BasisSwitch basis={basis} onChange={onBasis} />}
        <Switch checked={onlyValid} onChange={setOnlyValid}>
          Nur in {code} aktivierbar
        </Switch>
      </PanelHead>
      <Inset className="table-wrap offers-wrap" tabIndex={0} role="region" aria-label="Angebotstabelle">
        {rows.length === 0 ? (
          <EmptyState
            icon="search"
            title={searching ? 'KeyHunter sucht Angebote' : failed ? 'Abruf fehlgeschlagen' : 'Noch keine regionalen Preise'}
            headingLevel={3}
            action={
              !searching && (
                <Button disabled={busy} onClick={() => void write('/refresh', 'POST', undefined)}>
                  Angebote automatisch suchen
                </Button>
              )
            }
          >
            {searching ? (
              'Die Suche nach regionalen Produkten für diese Edition läuft.'
            ) : failed ? (
              <>
                Die Shops waren nicht erreichbar.
                <Help label="Hilfe zum fehlgeschlagenen Abruf">
                  <span>Das ist kein Ergebnis „keine Angebote“: KeyHunter konnte die Shops nicht lesen und versucht es automatisch erneut.</span>
                  {retry && <span>Nächster Versuch ca. {dateTime(retry)}.</span>}
                </Help>
              </>
            ) : (
              'Für diese Edition wurden noch keine Angebote gefunden.'
            )}
          </EmptyState>
        ) : (
          <table className="offers" aria-label="Angebote nach Preis">
            <thead>
              <tr>
                {columns.map(column => (
                  <th
                    key={column}
                    scope="col"
                    className={`c-${column}${column === 'price' || column === 'diff' ? ' r' : ''}`}
                    aria-sort={column === 'price' ? 'ascending' : undefined}
                  >
                    {offersColumnName(column, code)}
                    {column === 'score' && (
                      <Help label="Hilfe zum Prüftempo">
                        <span>Wie oft KeyHunter dieses Angebot prüft. Der Score (0 bis 100) bestimmt es; die Farbe zeigt ihn.</span>
                        <span>
                          Häufig (grün): ab {TEMPO_OFTEN} von 100, das Angebot liegt beständig nahe am günstigsten Preis des Spiels in allen Regionen (höchstens
                          etwa 20 % darüber) und kommt öfter dran. Selten (gelb): bis {TEMPO_RARE}, es kostet beständig etwa 60 % mehr oder ist ausverkauft.
                          Dazwischen: normal.
                        </span>
                        <span>Ob die Region im Zielland gilt, spielt keine Rolle: Gleich teure Angebote werden gleich oft geprüft.</span>
                        <span>Das Tempo ist geplant; bei knappem Abrufbudget kann es länger dauern.</span>
                      </Help>
                    )}
                  </th>
                ))}
                <th scope="col" className="c-actions">
                  <span className="sr-only">Link</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {shown.map(row => {
                const valid = validity(row, code),
                  reasons = row.eligible ? [] : reasonList(row.link, code).slice(1);
                // No saving against a price that is not current (FUNC-03).
                const diff = row.current && row.price !== null && summary.targetCents !== null ? row.price - summary.targetCents : null;
                const speed = tempo(row.link.score);
                // 1.5.0: the official Xbox Store of the target country, bought there without a key; its discount struck and as a pill.
                const store = row.link.source === 'xbox';
                const sale =
                  store && row.quote && row.current
                    ? storeSale({ cents: row.quote.base_cents, list_cents: row.quote.list_cents, until: row.quote.until })
                    : null;
                const cells: Record<OffersColumn, ReactNode> = {
                  shop: (
                    <td key="shop" className="c-shop">
                      <b className="shop">{shopName(row)}</b>
                      {row.quote?.seller && <small className="muted seller">{store ? `${row.quote.seller} · offizieller Store` : row.quote.seller}</small>}
                    </td>
                  ),
                  region: (
                    <td key="region" className="c-region">
                      <div className="world-cell">
                        <Reg code={regionCode(row.link.product?.region)} home={regionCode(row.link.product?.region) === code} decorative />
                        {regionName(row)}
                      </div>
                      {row.link.product?.activation_from_title && (
                        <small className="muted" title="KeyHunter leitet die Aktivierung aus der Region im Produktnamen ab.">
                          Aktivierung laut Titel
                        </small>
                      )}
                    </td>
                  ),
                  validity: (
                    <td key="validity" className="c-validity">
                      <Pill tone={valid.tone} icon={valid.icon}>
                        {valid.text}
                      </Pill>
                      {sale && (
                        <Pill tone="ok" icon="percent" className="sale">
                          {saleShort(sale)}
                        </Pill>
                      )}
                      {reasons.length > 0 && <small className="muted reasons">{reasons.join(' · ')}</small>}
                    </td>
                  ),
                  price: (
                    <td key="price" className="c-price r">
                      {row.price !== null ? (
                        <>
                          {sale && <Price cents={sale.list} struck className="offer-was" />}
                          <Price cents={row.price} tone={row.key === bestKey ? 'hot' : row.current ? 'default' : 'stale'} />
                        </>
                      ) : (
                        <span className="price-missing">{missingText(row)}</span>
                      )}
                    </td>
                  ),
                  diff: (
                    <td key="diff" className="c-diff r" data-label={offersColumnName('diff', code)}>
                      {diff === null ? (
                        <span className="save none">–</span>
                      ) : Math.abs(diff) < 1 ? (
                        <span className="save none">bester</span>
                      ) : (
                        <span className={diff < 0 ? 'save gain' : 'save none'}>
                          {diff < 0 ? '−' : '+'}
                          {money(Math.abs(diff))}
                        </span>
                      )}
                    </td>
                  ),
                  // 0.8.2 "Score", since 0.9.3 "Prüftempo" (häufig / normal / selten): how often the offer is checked, not a rating.
                  score: (
                    <td key="score" className="c-score" data-label={offersColumnName('score', code)}>
                      {speed === null ? (
                        <span className="save none">–</span>
                      ) : (
                        <Help label={`Prüftempo ${speed}, Score ${row.link.score} von 100`} trigger={<Pill tone={tempoTone(speed)}>{speed}</Pill>}>
                          <span>{tempoText(row.link, speed)}</span>
                        </Help>
                      )}
                    </td>
                  ),
                  seen: (
                    <td key="seen" className="c-seen muted nowrap">
                      <Seen row={row} />
                    </td>
                  ),
                };
                const shopAction = row.link.mode === 'browser' ? 'Im Shop öffnen und übernehmen' : store ? 'Zum Store' : 'Zum Shop';
                return (
                  <tr key={row.key} className={row.key === bestKey ? 'best' : undefined}>
                    {columns.map(column => cells[column])}
                    <td className="c-actions r">
                      <span className="offer-actions">
                        {onCart && row.current && row.price !== null && (
                          <IconButton
                            className="offer-cart"
                            disabled={cartBusy}
                            onClick={() => onCart(row.link.source, row.eligible ? 'home' : 'world')}
                            label={`${shopName(row)} · ${regionName(row)} in den Warenkorb`}
                          >
                            <Icon name="cart" />
                          </IconButton>
                        )}
                        <a
                          className="btn sm"
                          href={row.link.url}
                          target="_blank"
                          rel="noopener noreferrer"
                          aria-label={shopAction + ': ' + shopName(row) + ' · ' + regionName(row)}
                        >
                          {shopAction}
                          <Icon name="ext" />
                        </a>
                      </span>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
        {onlyValid && hidden.length > 0 && (
          <button type="button" className="hidden-strip" onClick={() => setOnlyValid(false)}>
            <span>
              {hidden.length} {hidden.length === 1 ? 'Angebot' : 'Angebote'} in {code} nicht aktivierbar ·{' '}
              {[...new Set(hidden.map(regionName))].slice(0, 4).join(', ')} · ab {money(hidden[0].price!)}
            </span>
            <b>Anzeigen</b>
          </button>
        )}
      </Inset>
      {(notes.length > 0 || reviewCount > 0 || basis === 'estimate') && (
        <p className="panel-foot">
          {basis === 'estimate' && <span>Geschätzte Gesamtpreise mit den Gebühren aus den Einstellungen</span>}
          {notes.map(note => (
            <span key={note.who + note.what}>
              {note.who && `${note.who}: `}
              <span>{note.what}</span>
            </span>
          ))}
          {reviewCount > 0 && (
            <button type="button" className="text-button" onClick={() => onTab('zuordnungen')}>
              {reviewCount} {reviewCount === 1 ? 'Zuordnung' : 'Zuordnungen'} prüfen
            </button>
          )}
        </p>
      )}
    </Panel>
  );
}

// The four tiles of the wishlist (Wünsche, Ziel erreicht, Mit VPN günstiger, Abrufe heute). Since 1.4.0 they head the
// Preisradar, the start page; the wishlist starts with its list.
import type { AlertEvent, WishlistItem } from '../api';
import { useFetchStatus } from '../fetch-status';
import { Kpi, formatPrice } from '../components';
import { openSection } from '../route';
import type { Rule } from './PriceAlerts';
import { addedTicks, alarmSentToday, cheaperKpi, fetchKpi, reachedTrend, rowFacts, shortTitle } from './wishlist-model';
import type { Row } from './wishlist-model';
import { itemName } from './catalog-ui';
import { shopNames } from './shop-names';

const count = (value: number) => value.toLocaleString('de-DE');
/** A tile without a footer value keeps an empty footer row, so all four tiles stay the same height. */
const emptyFoot = <span aria-hidden="true">{'\u00a0'}</span>;

export default function WishlistKpis({
  items,
  alerts,
  events,
  surcharge = true,
  loading,
}: {
  items: WishlistItem[];
  alerts: Record<string, Rule>;
  events: AlertEvent[] | null;
  surcharge?: boolean;
  loading: boolean;
}) {
  // Request budget for the "Abrufe heute" tile, from the app's one fetch-status poller (shared with the sidebar card).
  const { data: fetchStatus } = useFetchStatus();
  const all: Row[] = items.map(item => ({ item, facts: rowFacts(item.price_badge, alerts[item.id], 'base', surcharge) }));
  const priced = all.filter(row => row.facts.price !== null).length;
  const reachedCount = all.filter(row => row.facts.reached).length;
  const reached = reachedTrend(all, alerts);
  const cheaper = cheaperKpi(all);
  const budget = fetchKpi(fetchStatus);
  const sentToday = alarmSentToday(events);
  const best = cheaper.best;
  return (
    <>
      {/* PERF-05: while the list loads the tiles stand as placeholders, so the list below does not jump when they fill. */}
      {loading && (
        <div className="kpis" aria-hidden="true">
          {['Wünsche', 'Ziel erreicht', 'Mit VPN günstiger', 'Abrufe heute'].map(label => (
            <Kpi key={label} label={label} value="–" unit={'\u00a0'} foot={emptyFoot} />
          ))}
        </div>
      )}
      {!loading && items.length > 0 && (
        <div className="kpis">
          <Kpi
            label="Wünsche"
            value={count(items.length)}
            unit={items.length === 1 ? 'Spiel' : 'Spiele'}
            ticks={addedTicks(items)}
            foot={
              <>
                <span>{count(priced)} mit Preis</span>
                <span>{count(items.length - priced)} offen</span>
              </>
            }
          />
          <Kpi
            label="Ziel erreicht"
            value={count(reachedCount)}
            unit={reachedCount === 1 ? 'Spiel' : 'Spiele'}
            ticks={reached.ticks}
            foot={
              !reached.since && !sentToday ? (
                emptyFoot
              ) : (
                <>
                  <span className="good">{reached.since ? `+${count(reached.since)} seit gestern` : ''}</span>
                  {sentToday && <span>Alarm gesendet</span>}
                </>
              )
            }
          />
          <Kpi
            label="Mit VPN günstiger"
            value={count(cheaper.count)}
            unit="ab 20 %"
            ticks={cheaper.ticks}
            foot={
              !best ? (
                emptyFoot
              ) : (
                <>
                  <span>bis</span>
                  <span className="gain">
                    −{formatPrice(best.facts.saving!)} · {shortTitle(itemName(best.item))}
                  </span>
                </>
              )
            }
          />
          <Kpi
            label="Abrufe heute"
            className={budget?.short.length && !budget.paused ? 'short' : undefined}
            value={budget ? count(budget.used) : '–'}
            unit={budget ? `/ ${count(budget.limit)}` : undefined}
            ticks={budget?.ticks}
            foot={
              budget?.paused ? (
                <>
                  <span>Automatische Abfragen</span>
                  <span className="warn">pausiert</span>
                </>
              ) : !budget ? (
                emptyFoot
              ) : (
                <>
                  <span>Bedarf ≈ {count(budget.demand)} pro Tag</span>
                  {budget.short.length ? (
                    // PROD-14: a shop needs more checks a day than it may make; its limit is set under Key-Shops.
                    <button
                      type="button"
                      className="text-button warn"
                      title="Mehr Abrufe nötig, als das Tageslimit erlaubt: Preise bleiben länger alt. Das Limit stellst du unter Einstellungen › Key-Shops ein."
                      onClick={() => openSection('shops')}
                    >
                      zu knapp: {budget.short.map(id => shopNames[id] ?? id).join(', ')}
                    </button>
                  ) : (
                    <span className="good">reicht</span>
                  )}
                </>
              )
            }
          />
        </div>
      )}
    </>
  );
}

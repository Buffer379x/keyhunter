import { useMemo, useState } from 'react';
import { ConfirmDialog, Notice, Pill, Price, Reg, Seg, formatPrice } from '../components';
import { itemName } from './catalog-ui';
import { optimizeCart } from './cart-optimize';
import type { Choice, Combination, Reach } from './cart-optimize';
import type { CartEntry, OrderFees } from './cart-model';
import { shopNames } from './shop-names';
import { regCode } from './WishlistRow';

const shopName = (id: string) => shopNames[id] ?? id;
const names = (ids: string[]) =>
  ids
    .map(shopName)
    .join(', ')
    .replace(/, ([^,]*)$/, ' und $1');

function Offer({ choice, side }: { choice: Choice; side: 'before' | 'after' }) {
  const { before, after } = choice;
  const offer =
    side === 'before' || !after
      ? before.base !== null && before.source
        ? { source: before.source, region: before.region, amount: before.base + (before.fee ?? 0), stale: before.stale }
        : null
      : { source: after.source, region: after.offer.region, amount: after.amount, stale: false };
  if (!offer) return <span className="muted">kein Angebot</span>;
  const reg = regCode(offer.region);
  return (
    <span className="combo-offer">
      {shopName(offer.source)}
      {reg && <Reg code={reg.code} title={reg.name} />}
      <Price cents={offer.amount} tone={offer.stale ? 'stale' : 'default'} />
      {offer.stale && <small className="muted">zuletzt bekannt</small>}
    </span>
  );
}

/** "Günstigste Kombination" (1.6.0): the proposal with its saving; nothing changes before "Übernehmen". Mounted only while open. */
export default function CartOptimize({
  entries,
  fees,
  code,
  busy,
  error,
  onClose,
  onApply,
}: {
  entries: CartEntry[];
  fees: OrderFees;
  /** Target country code, or "Zielland". */
  code: string;
  busy: boolean;
  error: string;
  onClose: () => void;
  onApply: (result: Combination, reach: Reach) => void;
}) {
  // A cart bought for the target country only stays there unless the owner asks for more.
  const [reach, setReach] = useState<Reach>(() => (entries.every(entry => entry.scope === 'home') ? 'home' : 'world'));
  const result = useMemo(() => optimizeCart(entries, fees, reach), [entries, fees, reach]);
  const { changes, saving, bundling } = result;
  const blocked = changes.filter(choice => choice.after && !choice.after.offer.fits_target).length;
  const without = result.choices.filter(choice => !choice.after).length;
  const nothing = without === result.choices.length;
  return (
    <ConfirmDialog
      open
      title="Günstigste Kombination"
      confirmLabel="Übernehmen"
      busy={busy}
      confirmDisabled={changes.length === 0}
      onCancel={onClose}
      onConfirm={() => onApply(result, reach)}
    >
      <div className="combo">
        <div className="combo-head">
          <span className="muted">Mit allen bekannten Gebühren, je Spiel und je Bestellung.</span>
          <Seg
            label="Angebote für die Kombination"
            value={reach}
            onChange={setReach}
            options={[
              { value: 'home', label: `Nur ${code}`, disabled: busy },
              { value: 'world', label: 'Mit VPN', disabled: busy },
            ]}
          />
        </div>
        {changes.length > 0 && (
          <ul className="combo-list" aria-label="Änderungen">
            {changes.map(choice => (
              <li key={choice.item.id}>
                <b>{itemName(choice.item)}</b>
                <span className="combo-change">
                  <span className="sr-only">Bisher: </span>
                  <span className="combo-before">
                    <Offer choice={choice} side="before" />
                  </span>
                  <span aria-hidden="true">→</span>
                  <span className="sr-only">Neu: </span>
                  <Offer choice={choice} side="after" />
                </span>
              </li>
            ))}
          </ul>
        )}
        <dl className="combo-sums" aria-label="Vergleich">
          {result.orderFees.length > 0 && (
            <>
              <dt>davon je Bestellung ({names(result.orderFees.map(fee => fee.source))})</dt>
              <dd className="mono">{formatPrice(result.orderFees.reduce((sum, fee) => sum + fee.cents, 0))}</dd>
            </>
          )}
          <dt>Bisher</dt>
          <dd className="mono">{formatPrice(result.before)}</dd>
          <dt>
            <b>Neu</b>
          </dt>
          <dd className="mono">
            <b>{formatPrice(result.total)}</b>
          </dd>
        </dl>
        <p className={`combo-result${saving !== null && saving > 0 ? ' gain' : ''}`} role="status">
          {nothing
            ? 'Gerade gibt es kein aktuelles Angebot.'
            : changes.length === 0
              ? `Deine Auswahl ist ${reach === 'home' ? `für ${code}` : 'auch mit VPN'} schon die günstigste.`
              : saving === null
                ? 'Keine Ersparnis berechenbar: Bisher fehlt ein aktueller Preis.'
                : saving > 0
                  ? `Du sparst ${formatPrice(saving)}.`
                  : saving === 0
                    ? 'Gleich teuer.'
                    : `${formatPrice(-saving)} teurer als bisher, weil ohne VPN weniger Angebote zählen.`}
        </p>
        {bundling && (
          <p className="hint">
            Weniger Bestellungen lohnen sich: Die Bündelung bei {names(bundling.shops)} ist {formatPrice(bundling.saving)} günstiger als das jeweils günstigste
            Angebot je Spiel.
          </p>
        )}
        {blocked > 0 && (
          <Pill tone="warn" icon="alert">
            {blocked === 1 ? '1 Angebot' : `${blocked} Angebote`} nicht sicher in {code} aktivierbar
          </Pill>
        )}
        {result.unknownFees.length > 0 && (
          <p className="hint">Ohne die Gebühren von {names(result.unknownFees)}: Dafür ist keine Schätzung eingestellt (Einstellungen › Key-Shops).</p>
        )}
        {without > 0 && (
          <p className="hint">
            {without === 1 ? '1 Spiel bleibt unverändert und zählt' : `${without} Spiele bleiben unverändert und zählen`} hier nicht mit, weil es kein aktuelles
            Angebot gibt{reach === 'home' ? ` (${code})` : ''}.
          </p>
        )}
        {error && <Notice error>{error}</Notice>}
      </div>
    </ConfirmDialog>
  );
}

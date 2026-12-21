import { useCallback, useEffect, useMemo, useState } from 'react';
import { api, CART_CHANGED, sessionEnded } from '../api';
import { notify, notifyError } from '../notify';
import type { WishlistItem } from '../api';
import {
  Button,
  ConfirmDialog,
  Cover,
  EmptyState,
  Icon,
  Help,
  IconButton,
  Inset,
  Label,
  Notice,
  PageHeading,
  Panel,
  PanelHead,
  Pill,
  Price,
  Reg,
  Seg,
  formatPrice,
} from '../components';
import { usePolled } from '../usePolled';
import { itemName, platformName } from './catalog-ui';
import CartOptimize from './CartOptimize';
import { optimizeCart, proposalKey, selection } from './cart-optimize';
import type { Combination, Reach } from './cart-optimize';
import { STORE, cartSums, entryShop, orderFees, shopChoice } from './cart-model';
import type { CartEntry, CartLine, CartScope } from './cart-model';
import { shopNames } from './shop-names';
import { regCode } from './WishlistRow';
import { WishFlags } from './WishFlags';
import { saleShort } from './store-sale';

/** Prices follow the saved shop checks: the cart reads them again this often while the tab is visible. */
const REFRESH_MS = 60_000;
const games = (n: number) => `${n} ${n === 1 ? 'Spiel' : 'Spiele'}`;
const shopName = (id: string | null) => (id ? (shopNames[id] ?? id) : 'Shop unbekannt');
/** Warning chip text of an offer that is not safely activatable in the target country (RESP-14). */
const riskText = (risk: NonNullable<CartLine['risk']>, code: string) =>
  risk === 'blocked' ? `In ${code} nicht aktivierbar` : risk === 'unknown' ? `Aktivierung in ${code} ungeklärt` : 'Anderer Kaufkontext';
const time = (ms: number) => new Date(ms).toLocaleTimeString('de-DE', { hour: '2-digit', minute: '2-digit' });

interface Props {
  /** Target country code ("DE"), or "" without one. */
  targetCountry: string;
  onOpen: (item: WishlistItem) => void;
  /** The warning triangle of a line: the game on its Zuordnungen tab (1.1, PROD-03). */
  onReview: (item: WishlistItem) => void;
  onOpenWishlist: () => void;
  /** The number of entries for the navigation, after each read. */
  onCountChange: (count: number) => void;
}

/**
 * Warenkorb (0.8.0): wishes the owner plans to buy together, with the total without and with the estimated fees, split by
 * shop. Each wish is in it once; "Gekauft" (on the game page or, since 1.2.2, on its line here) or deleting the wish takes it out.
 */
export default function Cart({ targetCountry, onOpen, onReview, onOpenWishlist, onCountChange }: Props) {
  const [entries, setEntries] = useState<CartEntry[] | null>(null);
  const [loadedAt, setLoadedAt] = useState<number | null>(null);
  const [loadError, setLoadError] = useState('');
  const [busy, setBusy] = useState(false);
  const [reload, setReload] = useState(0);
  /** The line whose game goes into the library after the confirmation (1.2.2). */
  const [buying, setBuying] = useState<WishlistItem | null>(null);
  const [buyError, setBuyError] = useState('');
  /** "Günstigste Kombination" is open (1.6.0). */
  const [combining, setCombining] = useState(false);
  const [combineError, setCombineError] = useState('');
  const fees = useMemo(() => orderFees(entries ?? []), [entries]);
  const code = targetCountry.toUpperCase();

  // Games come into the cart only from the wishlist (0.9.0: no picker here any more).
  usePolled<CartEntry[]>('/cart', {
    every: REFRESH_MS,
    retry: REFRESH_MS,
    restart: [reload],
    onData: cart => {
      setEntries(cart);
      onCountChange(cart.length);
      setLoadedAt(Date.now());
      setLoadError('');
    },
    onError: e => {
      if (!sessionEnded(e)) setLoadError(e instanceof Error ? e.message : 'Warenkorb konnte nicht geladen werden.');
    },
  });

  const change = useCallback(async (method: 'POST' | 'PUT' | 'DELETE', path: string, body?: unknown) => {
    setBusy(true);
    try {
      await api(path, method, body);
      window.dispatchEvent(new Event(CART_CHANGED));
      setReload(n => n + 1);
      return true;
    } catch (e) {
      notifyError(e);
      return false;
    } finally {
      setBusy(false);
    }
  }, []);

  /** Bought: the game moves into the library, the server takes it out of the cart in the same step. */
  const purchase = async () => {
    if (!buying) return;
    const item = buying;
    setBusy(true);
    setBuyError('');
    try {
      await api(`/wishlist/${encodeURIComponent(item.id)}/purchase`, 'POST', {});
      setBuying(null);
      setEntries(current => current?.filter(entry => entry.id !== item.id) ?? current);
      window.dispatchEvent(new Event(CART_CHANGED));
      setReload(n => n + 1);
      notify(`${itemName(item)} wurde in die Bibliothek verschoben.`);
    } catch (e) {
      setBuyError(e instanceof Error ? e.message : 'Verschieben fehlgeschlagen.');
      notifyError(e);
    } finally {
      setBusy(false);
    }
  };

  const combine = async (confirmed: Combination, reach: Reach) => {
    setBusy(true);
    setCombineError('');
    try {
      // Prices move while the dialog is open: only a proposal that still holds is taken.
      const fresh = await api<CartEntry[]>('/cart');
      if (proposalKey(optimizeCart(fresh, orderFees(fresh), reach)) !== proposalKey(confirmed)) {
        setEntries(fresh);
        setCombineError('Preise oder Auswahl haben sich inzwischen geändert. Der Vorschlag ist neu berechnet, bitte noch einmal prüfen.');
        return;
      }
      // The server refuses it when the cart changed after this read.
      await api('/cart', 'PUT', {
        expected: selection(confirmed),
        choices: confirmed.changes.map(({ item, after }) => ({ wish_id: item.id, source: after!.source, scope: after!.scope })),
      });
      setCombining(false);
      notify('Günstigste Kombination übernommen.');
    } catch (e) {
      setCombineError(e instanceof Error ? e.message : 'Übernehmen fehlgeschlagen.');
      notifyError(e);
    } finally {
      // Read again either way: a refused change means that the cart shown here is no longer the saved one.
      setReload(n => n + 1);
      setBusy(false);
    }
  };

  // A line that left the cart meanwhile (another tab, the game page) closes its question instead of buying a game the
  // cart no longer holds.
  useEffect(() => {
    if (buying && entries && !busy && !entries.some(entry => entry.id === buying.id)) setBuying(null);
  }, [buying, entries, busy]);

  const sums = entries ? cartSums(entries, fees) : null;
  const homeLabel = `Preis ${code || 'Zielland'}`;
  /** An entry's shop and scope (0.8.1). DE/VPN keeps the shop it shows, so a cheapest-shop entry then keeps that shop. */
  const save = (line: CartLine, choice: { source: string | null; scope: CartScope }) => void change('PUT', `/cart/${encodeURIComponent(line.item.id)}`, choice);
  const chooseShop = (line: CartLine, source: string | null) => save(line, shopChoice(line.item, source));
  const chooseScope = (line: CartLine, scope: CartScope) => save(line, { source: line.item.source ?? entryShop(line.item), scope });
  const sub = !entries
    ? 'Wird geladen …'
    : entries.length === 0
      ? 'Leer · lege Spiele aus der Wunschliste hinein'
      : `${games(entries.length)}${loadedAt ? ` · Stand ${time(loadedAt)}` : ''}`;

  return (
    <section className="page cart-page" aria-labelledby="cart-title">
      <PageHeading
        id="cart-title"
        title="Warenkorb"
        sub={sub}
        help={
          <>
            <span>Die Preise kommen aus den letzten Shop-Abfragen und aktualisieren sich von selbst.</span>
            <span>
              „Günstigster“ nimmt je Spiel das günstigste Angebot nach Key-Preis, egal welcher Shop und welche Region. {code || 'Zielland'} zählt nur im ohne
              VPN aktivierbare Keys des gewählten Shops, VPN die günstigste Region dieses Shops, für die du meist eine VPN-Verbindung brauchst.
            </span>
            <span>
              Der Xbox Store ist immer der Store {code || 'deines Ziellands'}: Du kaufst dort direkt, ohne Key, VPN und Gebühren. Läuft eine Aktion, steht der
              reguläre Preis durchgestrichen daneben.
            </span>
          </>
        }
      />
      {loadError && (
        <Notice error>
          {loadError}
          <Button size="sm" onClick={() => setReload(n => n + 1)}>
            Erneut laden
          </Button>
        </Notice>
      )}
      {entries?.length === 0 && (
        <Panel>
          <EmptyState
            icon="cart"
            title="Der Warenkorb ist leer"
            action={
              <Button variant="ghost" onClick={onOpenWishlist}>
                Zur Wunschliste
              </Button>
            }
          >
            Lege Spiele über „In den Warenkorb“ auf der Seite eines Spiels hinein, dann siehst du den Gesamtpreis mit und ohne Gebühren, nach Shops aufgeteilt.
          </EmptyState>
        </Panel>
      )}
      {sums && entries && entries.length > 0 && (
        <div className="cart-grid">
          <Panel aria-labelledby="cart-items-title">
            <PanelHead>
              <Label id="cart-items-title">Im Warenkorb</Label>
            </PanelHead>
            <Inset className="table-wrap">
              <table className="cart-table" aria-label="Spiele im Warenkorb">
                <thead>
                  <tr>
                    <th>Spiel</th>
                    <th>Shop</th>
                    <th className="r">Preis</th>
                    <th className="r">Gebühren</th>
                    <th className="r">Gesamt</th>
                    <th>
                      <span className="sr-only">Aktionen</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {sums.lines.map(line => {
                    const name = itemName(line.item);
                    const reg = regCode(line.region);
                    const offers = line.item.offers ?? {};
                    const shops = Object.keys(offers)
                      .filter(id => id !== STORE)
                      .sort((a, b) => shopName(a).localeCompare(shopName(b), 'de'));
                    const shopPrice = (id: string) => {
                      const offer = offers[id]?.[shopChoice(line.item, id).scope];
                      return offer ? ` · ${formatPrice(offer.cents)}` : '';
                    };
                    /** Bought in the Xbox Store itself: no key, no region to choose, no fees (1.5.1). */
                    const store = line.source === STORE;
                    const storeOffer = offers[STORE]?.home;
                    return (
                      <tr key={line.item.id} className={line.item.source !== null || line.item.scope !== 'world' ? 'chosen' : undefined}>
                        <td className="c-game">
                          <div className="game-cell">
                            <Cover size="xs" src={line.item.game?.cover_url} title={name} />
                            <div className="game-name">
                              <span className="game-title">
                                <button type="button" className="title-open" title="Details öffnen" onClick={() => onOpen(line.item)}>
                                  <b>{name}</b>
                                </button>
                                <WishFlags item={line.item} onReview={() => onReview(line.item)} />
                              </span>
                              {/* RESP-10: the same game for two systems stays apart */}
                              <small>{platformName(line.item.platform_id)}</small>
                            </div>
                          </div>
                        </td>
                        <td className="c-shop">
                          <select
                            aria-label={`Shop für ${name}`}
                            value={line.item.source ?? ''}
                            disabled={busy}
                            onChange={event => chooseShop(line, event.target.value || null)}
                          >
                            <option value="">Günstigster{line.item.source === null && line.source ? ` (${shopName(line.source)})` : ''}</option>
                            {shops.length > 0 && (
                              <optgroup label="Keys">
                                {shops.map(id => (
                                  <option key={id} value={id}>
                                    {shopName(id)}
                                    {shopPrice(id)}
                                  </option>
                                ))}
                              </optgroup>
                            )}
                            <optgroup label="Direkt kaufen">
                              {/* Listed without a price too, so it is clear that the game is not (or not yet) found there. */}
                              <option value={STORE} disabled={!storeOffer && line.item.source !== STORE}>
                                {shopName(STORE)} · {storeOffer ? formatPrice(storeOffer.cents) : 'kein Preis'}
                              </option>
                            </optgroup>
                          </select>
                          {/* 0.9.1: DE/VPN (INT until 1.2.2) under the shop, one column less, so the table fits next to the totals. */}
                          <span className="cart-scope">
                            {!store && (
                              <Seg
                                label={`Preisgrundlage für ${name}`}
                                value={line.item.scope}
                                onChange={scope => chooseScope(line, scope)}
                                options={[
                                  { value: 'home', label: code || 'Ziel', disabled: busy },
                                  { value: 'world', label: 'VPN', disabled: busy },
                                ]}
                              />
                            )}
                            {line.base !== null && reg && (
                              <span className="cart-region">
                                <Reg code={reg.code} title={reg.name} />
                                {store ? `${reg.name} · direkt im Store` : reg.name}
                              </span>
                            )}
                            {line.base !== null && line.risk && (
                              <span className="cart-risk">
                                <Pill tone="warn" icon="alert">
                                  {riskText(line.risk, code || 'Zielland')}
                                </Pill>
                                <Help label={`Hilfe zur Aktivierung für ${name}`}>
                                  <span>
                                    Dieses Angebot ist günstiger, aber KeyHunter kann nicht sicher sagen, dass der Key in {code || 'deinem Zielland'}{' '}
                                    funktioniert (Aktivierung ungeklärt, gesperrt oder anderer Kaufkontext).
                                  </span>
                                  <span>Prüfe die Produktseite oder wechsle oben auf {code || 'Ziel'}, dann zählt nur ein sicher aktivierbarer Key.</span>
                                </Help>
                              </span>
                            )}
                          </span>
                        </td>
                        <td className={`c-key r${store ? ' store' : ''}`}>
                          {line.base !== null ? (
                            <>
                              <Price cents={line.base} tone={line.stale ? 'stale' : 'default'} />
                              {line.sale && (
                                <div className="wl-sub cart-sale">
                                  <Price cents={line.sale.list} struck className="was" />
                                  <span className="store-sub">{saleShort(line.sale)}</span>
                                </div>
                              )}
                              {line.stale && <div className="wl-sub">zuletzt bekannt</div>}
                            </>
                          ) : (
                            <span className="wl-note muted">
                              {line.item.scope === 'home' ? `Kein ${homeLabel}` : 'Kein Angebot'}
                              {line.item.source ? ` bei ${shopName(line.item.source)}` : ''}
                            </span>
                          )}
                        </td>
                        <td className="c-fee r">
                          {line.base === null ? (
                            <span className="faint">–</span>
                          ) : store ? (
                            <span className="wl-note muted">keine</span>
                          ) : line.fee !== null ? (
                            <span className="mono">+{formatPrice(line.fee)}</span>
                          ) : (
                            <span className="wl-note muted" title={`Für ${shopName(line.source)} ist keine Gebührenschätzung eingestellt`}>
                              unbekannt
                            </span>
                          )}
                        </td>
                        <td className="c-total r">{line.base !== null ? <Price cents={line.base + (line.fee ?? 0)} /> : <span className="faint">–</span>}</td>
                        <td className="c-remove r">
                          <div className="cart-actions">
                            <IconButton
                              label={`${name} als gekauft in die Bibliothek verschieben`}
                              disabled={busy}
                              onClick={() => {
                                setBuyError('');
                                setBuying(line.item);
                              }}
                            >
                              <Icon name="library" />
                            </IconButton>
                            <IconButton
                              variant="danger"
                              label={`${name} aus dem Warenkorb nehmen`}
                              disabled={busy}
                              onClick={() => void change('DELETE', `/cart/${encodeURIComponent(line.item.id)}`)}
                            >
                              <Icon name="trash" />
                            </IconButton>
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </Inset>
          </Panel>
          <Panel aria-labelledby="cart-sum-title" className="cart-sum">
            <PanelHead>
              <Label id="cart-sum-title">Gesamt</Label>
            </PanelHead>
            <Inset>
              <ul className="cart-shops" aria-label="Nach Shops">
                {sums.shops.map(shop => (
                  <li key={shop.source}>
                    <div className="cart-shop-head">
                      <b>{shopName(shop.source)}</b>
                      <span className="muted">{games(shop.count)}</span>
                      <span className="mono">{formatPrice(shop.total)}</span>
                    </div>
                    <dl className="cart-split">
                      {shop.source === STORE ? (
                        <>
                          <dt>Direkt im Store, ohne Gebühren</dt>
                          <dd className="mono">{formatPrice(shop.keys)}</dd>
                          {shop.discount > 0 && (
                            <>
                              <dt>Rabatt auf den regulären Preis</dt>
                              <dd className="mono cart-discount">−{formatPrice(shop.discount)}</dd>
                            </>
                          )}
                        </>
                      ) : (
                        <>
                          <dt>Keys</dt>
                          <dd className="mono">{formatPrice(shop.keys)}</dd>
                          <dt>Gebühren</dt>
                          <dd className="mono">{shop.fees !== null ? `+${formatPrice(shop.fees)}` : 'unbekannt'}</dd>
                          {shop.orderFee > 0 && (
                            <>
                              <dt>Gebühr je Bestellung</dt>
                              <dd className="mono">+{formatPrice(shop.orderFee)}</dd>
                            </>
                          )}
                        </>
                      )}
                    </dl>
                  </li>
                ))}
              </ul>
              <dl className="cart-totals" aria-label="Summe">
                <dt>{sums.shops.some(shop => shop.source === STORE) ? 'Preise ohne Gebühren' : 'Reine Key-Kosten'}</dt>
                <dd className="mono">{formatPrice(sums.keys)}</dd>
                <dt className="with-help">
                  Gebühren (geschätzt)
                  <Help label="Hilfe zu den Gebühren">
                    Die Gebühren sind Schätzungen aus den Einstellungen (Key-Shops › Geschätzte Gebühren). Ein Shop ohne Schätzung zählt nur mit seinem
                    Key-Preis.
                  </Help>
                </dt>
                <dd className="mono">+{formatPrice(sums.fees)}</dd>
                <dt className="cart-grand">Gesamt mit Gebühren</dt>
                <dd className="cart-grand mono">{formatPrice(sums.total)}</dd>
                {sums.risky && (
                  <>
                    <dt className="with-help cart-risky">
                      davon nicht sicher in {code || 'Zielland'} aktivierbar
                      <Help label="Hilfe zu unsicheren Keys">
                        {games(sums.risky.count)} im Warenkorb zählen mit einem Angebot, dessen Aktivierung in {code || 'deinem Zielland'} nicht bestätigt ist.
                        Die Summe oben enthält sie.
                      </Help>
                    </dt>
                    <dd className="cart-risky mono">{formatPrice(sums.risky.total)}</dd>
                  </>
                )}
              </dl>
              {sums.extra && (
                <dl className="cart-extra" aria-label="Unterschied">
                  <dt>Unterschied zum günstigsten Angebot je Spiel</dt>
                  <dd>
                    <span className="mono">
                      {sums.extra.total >= 0 ? '+' : '−'}
                      {formatPrice(Math.abs(sums.extra.total))}
                    </span>{' '}
                    mit Gebühren ·{' '}
                    <span className="mono">
                      {sums.extra.keys >= 0 ? '+' : '−'}
                      {formatPrice(Math.abs(sums.extra.keys))}
                    </span>{' '}
                    ohne Gebühren
                  </dd>
                </dl>
              )}
              <Button
                className="combo-open"
                disabled={busy}
                onClick={() => {
                  setCombineError('');
                  setCombining(true);
                }}
              >
                Günstigste Kombination
              </Button>
              {sums.unknownFees.length > 0 && (
                <p className="hint">
                  Für {sums.unknownFees.map(shopName).join(', ')} ist keine Gebührenschätzung eingestellt (Einstellungen › Key-Shops); dort zählt nur der
                  Key-Preis.
                </p>
              )}
              {sums.missing.length > 0 && (
                <p className="hint">Nicht eingerechnet, ohne Preis für den gewählten Shop: {sums.missing.map(itemName).join(', ')}.</p>
              )}
            </Inset>
          </Panel>
        </div>
      )}
      {combining && entries && entries.length > 0 && (
        <CartOptimize
          entries={entries}
          fees={fees}
          code={code || 'Zielland'}
          busy={busy}
          error={combineError}
          onClose={() => setCombining(false)}
          onApply={(result, reach) => void combine(result, reach)}
        />
      )}
      <ConfirmDialog
        open={buying !== null}
        title="Als gekauft markieren?"
        confirmLabel="In die Bibliothek verschieben"
        busy={busy}
        onCancel={() => setBuying(null)}
        onConfirm={() => void purchase()}
      >
        <p>
          „{buying ? itemName(buying) : ''}“ kommt in die Bibliothek. Die Preisabfragen und der Preisalarm enden, der Eintrag im Warenkorb wird entfernt. Zurück
          geht es über die Bibliothek.
        </p>
        {buyError && <Notice error>{buyError}</Notice>}
      </ConfirmDialog>
    </section>
  );
}

import { useEffect, useRef, useState } from 'react';
import { api } from '../api';
import { Button, Cover, EmptyState, Icon, Inset, Label, Notice, PageHeading, Panel, PanelHead, Pill, Price } from '../components';
import { notify, notifyError } from '../notify';
import { usePolled } from '../usePolled';
import { platformName } from './catalog-ui';
import { assignedNames } from './InfosTab';
import { countryData } from './regions';
import { activationText, confirmable, reviewReasons, reviewSummary } from './review-model';
import type { ReviewItem, ReviewsView } from './review-model';
import { shopTitle } from './shop-names';

/** One open mapping: what the shop sells, why it waits, and everything needed to decide without leaving the page. */
function Row({
  item,
  country,
  current,
  busy,
  onFocus,
  onDecide,
  onOpen,
}: {
  item: ReviewItem;
  country: string;
  current: boolean;
  busy: boolean;
  onFocus: () => void;
  onDecide: (decision: 'confirmed' | 'rejected') => void;
  onOpen: () => void;
}) {
  const shop = shopTitle(item.source, item.name ?? undefined);
  const { product } = item;
  const what = `${product.name} (${shop}) für ${item.game}`;
  return (
    <li className={current ? 'review-row current' : 'review-row'} tabIndex={-1} aria-label={`${item.game}: ${shop}, ${product.name}`} onFocus={onFocus}>
      <Cover src={item.cover_url} title={item.game} />
      <div className="review-body">
        <b>
          {item.game} <span className="review-platform">{platformName(item.platform_id)}</span>
        </b>
        <span className="review-product">
          {shop}: {product.name}
        </span>
        {item.renamed && <span className="review-note">Bisher: {item.renamed.from}</span>}
        {item.assigned_elsewhere.length > 0 && <span className="review-note">Gehört auch zu {assignedNames(item.assigned_elsewhere, item.platform_id)}</span>}
        <span className="review-meta">
          <Price cents={item.cents} missing={product.availability === 'sold_out' ? 'ausverkauft' : 'kein Preis'} />
          <span>
            {product.region ? countryData(product.region).name : 'Region unbekannt'} · {activationText(product.activation, country)}
          </span>
          {reviewReasons(item).map(reason => (
            <span key={reason.label} title={reason.detail}>
              <Pill tone="warn" icon="alert">
                {reason.label}
              </Pill>
            </span>
          ))}
        </span>
      </div>
      <div className="review-actions">
        <a className="btn" href={item.url} target="_blank" rel="noopener noreferrer" title={item.url} aria-label={`Produktseite ${what} öffnen`}>
          Produktseite
          <Icon name="ext" />
        </a>
        <Button onClick={onOpen} aria-label={`Zum Spiel ${item.game}`}>
          Zum Spiel
          <Icon name="chev" />
        </Button>
        <Button variant="danger" disabled={busy} onClick={() => onDecide('rejected')} aria-label={`Verwerfen: ${what}`}>
          <Icon name="x" />
          Verwerfen
        </Button>
        {confirmable(item) && (
          <Button className="confirm" disabled={busy} onClick={() => onDecide('confirmed')} aria-label={`Bestätigen: ${what}`}>
            <Icon name="check" />
            Bestätigen
          </Button>
        )}
      </div>
    </li>
  );
}

/**
 * The page "Prüfen" (1.6.1): the open mappings of every game in one list, decided right here. The product page opens in a
 * new tab; after a decision the next mapping has the focus. The same decisions as in a game's tab Zuordnungen.
 */
export default function Review({ onOpen, onCountChange }: { onOpen: (wish: string) => void; onCountChange: (count: number) => void }) {
  const [revision, setRevision] = useState(0);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(false);
  const [current, setCurrent] = useState<number | null>(null);
  /** Place in the list that gets the focus once the list after a decision is there. */
  const next = useRef<number | null>(null);
  const list = useRef<HTMLUListElement>(null);
  const done = useRef<HTMLDivElement>(null);
  const view = usePolled<ReviewsView>('/reviews', {
    restart: [revision],
    onData: data => {
      setError('');
      setBusy(false);
      onCountChange(data.items.length);
    },
    onError: e => {
      setBusy(false);
      setError(e instanceof Error ? e.message : 'Die offenen Zuordnungen konnten nicht geladen werden.');
    },
  });
  useEffect(() => {
    if (next.current === null || !view) return;
    const rows = list.current?.children;
    const row = rows?.[Math.min(next.current, rows.length - 1)] as HTMLElement | undefined;
    next.current = null;
    (row ?? done.current)?.focus();
  }, [view]);

  async function decide(item: ReviewItem, index: number, decision: 'confirmed' | 'rejected') {
    setBusy(true);
    try {
      // The pills name what does not match; confirming here is the explicit confirmation by hand.
      await api(`/wishlist/${item.wish_id}/offers/${item.id}`, 'PUT', decision === 'confirmed' ? { decision, manual: !item.can_confirm } : { decision });
      notify(decision === 'confirmed' ? 'Zuordnung bestätigt.' : 'Zuordnung verworfen. Im Spiel unter „Zuordnungen“ holst du sie zurück.');
    } catch (e) {
      notifyError(e);
    }
    // Also after an error: the shop may have put another product behind the link.
    next.current = index;
    setRevision(n => n + 1);
  }

  const items = view?.items ?? [];
  const marked = items.some(item => item.id === current) ? current : items[0]?.id;
  return (
    <div className="page review-page">
      <PageHeading title="Prüfen" sub={items.length > 0 ? reviewSummary(items) : undefined} />
      {error && (
        <Notice error>
          {error}{' '}
          <button type="button" className="text-button" onClick={() => setRevision(n => n + 1)}>
            Erneut versuchen
          </button>
        </Notice>
      )}
      {!view && !error && (
        <p className="hint" role="status">
          Zuordnungen werden geladen …
        </p>
      )}
      {view && (
        <Panel aria-labelledby="review-title">
          <PanelHead>
            <Label as="h2" tone="soft" id="review-title">
              Offene Zuordnungen
            </Label>
          </PanelHead>
          <Inset>
            {items.length > 0 ? (
              <ul className="review-list" ref={list}>
                {items.map((item, index) => (
                  <Row
                    key={item.id}
                    item={item}
                    country={view.target_country}
                    current={item.id === marked}
                    busy={busy}
                    onFocus={() => setCurrent(item.id)}
                    onDecide={decision => void decide(item, index, decision)}
                    onOpen={() => onOpen(item.wish_id)}
                  />
                ))}
              </ul>
            ) : (
              <div ref={done} tabIndex={-1} className="review-done">
                <EmptyState icon="check" title="Alles geprüft" headingLevel={3}>
                  Findet KeyHunter ein Produkt, das nicht eindeutig zu einem Spiel passt, steht es hier.
                </EmptyState>
              </div>
            )}
          </Inset>
        </Panel>
      )}
      {view && view.waiting > 0 && (
        <p className="hint">
          {view.waiting === 1 ? 'Eine weitere Zuordnung wartet' : `${view.waiting} weitere Zuordnungen warten`} noch auf die Produktdaten des Shops.
        </p>
      )}
    </div>
  );
}

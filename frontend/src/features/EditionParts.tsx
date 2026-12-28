import { useMemo, useRef, useState } from 'react';
import type { CSSProperties, FormEvent, ReactNode } from 'react';
import { api } from '../api';
import { Button, Field, Help, Icon, Inset, Label, Notice, Panel, PanelHead, Pill } from '../components';
import { notifyError } from '../notify';
import { BADGE_POLL_MS } from '../poll';
import { relativeTime } from '../time';
import { usePolled } from '../usePolled';
import { countryData } from './regions';
import { contentCount, hintText, leaves, partRows, partTree, priceIn, solve, sumOf, toggled, wanted } from './parts-model';
import type { Column, PartNode, PartOffer, PartOffers, PartRow, PartsView, Plan } from './parts-model';
import { dateTime, money } from './price-format';

const COLUMNS: Column[] = ['key', 'store', 'home', 'world'];
/** The two sums on the right stay on a phone, the single shops go. */
const wide = (column: Column) => (column === 'key' || column === 'store' ? ' w' : '');
const reading = (view: PartsView) => view.status === 'reading' || view.pending > 0;
const lively = (view: PartsView) => reading(view) && !view.resumes_at;

/**
 * "Einzelkauf" (1.7.0): what the edition consists of, what every part costs by itself, and whether buying them one by one is
 * cheaper than the edition's key. Checked only when the owner asks.
 */
export default function EditionParts({ id, code }: { id: string; code: string }) {
  const path = `/wishlist/${encodeURIComponent(id)}/parts`;
  const [round, setRound] = useState(0);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState(false);
  const [linking, setLinking] = useState(false);
  const view = usePolled<PartsView>(path, {
    fastWhen: lively,
    every: BADGE_POLL_MS,
    retry: 10_000,
    restart: [round],
    onData: () => setFailed(false),
    onError: () => setFailed(true),
  });
  // The boxes change the sums at once; the server only keeps them.
  const [own, setOwn] = useState<ReadonlySet<string> | null>(null);
  const saving = useRef(Promise.resolve());
  const skipped = useMemo(() => own ?? new Set(view?.skipped), [own, view?.skipped]);

  async function check(url?: string) {
    setBusy(true);
    try {
      await api<PartsView>(path, 'POST', url ? { url } : {});
      setLinking(false);
      setRound(n => n + 1);
    } catch (error) {
      notifyError(error);
    }
    setBusy(false);
  }
  function toggle(node: PartNode) {
    const next = toggled(node, skipped);
    setOwn(next);
    // One after the other, so the last click is what stays.
    saving.current = saving.current.then(() => api<void>(`${path}/skipped`, 'PUT', { ids: [...next] }).catch(notifyError));
  }

  const status = view?.status ?? 'loading';
  const table = !!view?.parts.length;
  const link = <LinkForm busy={busy} onCheck={check} onCancel={linking ? () => setLinking(false) : undefined} />;
  return (
    <Panel className="parts" aria-labelledby="parts-title">
      <PanelHead>
        <Label id="parts-title">Einzelkauf</Label>
        <Help label="Hilfe zum Einzelkauf">
          <span>KeyHunter liest im Microsoft-Katalog, was in der Edition steckt, und sucht für jeden Teil den günstigsten Preis.</span>
          <span>Geprüft wird nur, wenn du es hier anstößt. Die Abfragen zählen zum Tagesbudget der Shops.</span>
        </Help>
        <span className="spacer" />
        {view?.checked_at && (
          <span className="mono muted stand" title={dateTime(view.checked_at)}>
            geprüft {relativeTime(view.checked_at)}
          </span>
        )}
        {table && <State view={view!} skipped={skipped} />}
        {status !== 'loading' && status !== 'none' && (
          <Button size="sm" loading={busy} disabled={status === 'reading'} onClick={() => void check()}>
            {!busy && <Icon name="refresh" />}
            Neu prüfen
          </Button>
        )}
      </PanelHead>
      <Inset>
        {!view &&
          (failed ? (
            <p className="parts-say">Der Stand konnte nicht geladen werden. KeyHunter versucht es gleich noch einmal.</p>
          ) : (
            <p className="parts-say">wird geladen …</p>
          ))}
        {status === 'none' && (
          <div className="parts-say">
            <p>Ist diese Edition günstiger, wenn du Spiel, Season Pass und DLCs einzeln kaufst? Du siehst auch, was es einzeln nicht gibt.</p>
            <Button variant="primary" loading={busy} onClick={() => void check()}>
              Einzelkauf prüfen
            </Button>
          </div>
        )}
        {status === 'reading' && !table && (
          <p className="parts-say" role="status">
            Der Inhalt der Edition wird gelesen …
          </p>
        )}
        {status === 'not_found' && (
          <div className="parts-say">
            <p>Im Microsoft-Katalog gibt es keine Edition mit diesem Titel. Gib den Link zu ihrer Seite im Xbox Store ein.</p>
            {link}
          </div>
        )}
        {(status === 'single' || status === 'unclear') && (
          <div className="parts-say">
            <p>
              {status === 'single'
                ? 'Laut Microsoft-Katalog besteht dieser Titel aus einem einzigen Produkt, es gibt nichts einzeln zu kaufen.'
                : 'Der Microsoft-Katalog nennt für diese Edition keinen eindeutigen Inhalt. Ein Vergleich wäre geraten.'}{' '}
              {view?.product && <Source product={view.product} />}
            </p>
            {!linking && <LinkButton onClick={() => setLinking(true)} />}
          </div>
        )}
        {status === 'unavailable' && (
          <Notice error>Der Microsoft-Katalog hat nicht geantwortet.{table ? ' Du siehst den letzten Stand.' : ' Versuche es später noch einmal.'}</Notice>
        )}
        {table && view!.pending > 0 && (
          <p className="parts-say muted">
            {view!.resumes_at
              ? `Der Shop macht gerade Pause. Die restlichen Abfragen laufen ab ${dateTime(view!.resumes_at)} von selbst weiter.`
              : 'Die Shops werden nacheinander gefragt, das dauert einige Minuten. Du kannst die Seite verlassen.'}
          </p>
        )}
        {table && <PartsTable view={view!} skipped={skipped} code={code} onToggle={toggle} />}
        {linking && status !== 'not_found' && <div className="parts-say">{link}</div>}
      </Inset>
      {table && (
        <div className="parts-foot">
          <p>
            Haken weg: besitze oder brauche ich nicht. Preise ohne Gebühren. Inhalte laut Microsoft-Katalog
            {view!.product && (
              <>
                : <Source product={view!.product} />
              </>
            )}
            .
          </p>
          {!linking && <LinkButton onClick={() => setLinking(true)} />}
        </div>
      )}
    </Panel>
  );
}

const Source = ({ product }: { product: NonNullable<PartsView['product']> }) => (
  <a href={product.url} target="_blank" rel="noopener noreferrer">
    {product.title ?? 'Xbox Store'}
  </a>
);
const LinkButton = ({ onClick }: { onClick: () => void }) => (
  <Button size="sm" variant="ghost" onClick={onClick}>
    Falsche Edition? Link eingeben
  </Button>
);

function LinkForm({ busy, onCheck, onCancel }: { busy: boolean; onCheck: (url: string) => Promise<void>; onCancel?: () => void }) {
  const [url, setUrl] = useState('');
  function submit(event: FormEvent) {
    event.preventDefault();
    void onCheck(url.trim());
  }
  return (
    <form className="parts-link" onSubmit={submit}>
      <Field icon="ext">
        <input
          type="url"
          required
          value={url}
          onChange={event => setUrl(event.target.value)}
          aria-label="Link zur Edition im Xbox Store"
          placeholder="https://www.xbox.com/de-DE/games/store/…"
        />
      </Field>
      <Button type="submit" loading={busy}>
        Prüfen
      </Button>
      {onCancel && (
        <Button variant="ghost" onClick={onCancel}>
          Abbrechen
        </Button>
      )}
    </form>
  );
}

function PartsTable({ view, skipped, code, onToggle }: { view: PartsView; skipped: ReadonlySet<string>; code: string; onToggle: (node: PartNode) => void }) {
  const tree = useMemo(() => partTree(view.parts), [view.parts]);
  const rows = useMemo(() => partRows(tree), [tree]);
  const plans = useMemo(() => Object.fromEntries(COLUMNS.map(column => [column, solve(tree, column, skipped)])) as Record<Column, Plan>, [tree, skipped]);
  const sums = Object.fromEntries(COLUMNS.map(column => [column, sumOf(column, plans, view.edition)])) as Record<Column, ReturnType<typeof sumOf>>;
  const games = view.parts.filter(part => part.game).length;
  const { home, world } = sums;
  const saves = [home.saves, world.saves].filter((n): n is number => n !== null);
  // Without a price of the edition the comparison is open; its offers may only wait for the owner's confirmation.
  const unsure = view.edition.world ? 0 : view.edition.unsure;
  const dearer = saves.length > 0 && saves.every(n => n <= 0);
  return (
    <table className="parts-table" aria-labelledby="parts-title">
      <thead>
        <tr>
          <th className="k">
            <span className="sr-only">Kaufen</span>
          </th>
          <th>Inhalt</th>
          <th className="r w">Key {code}</th>
          <th className="r w">Xbox Store</th>
          <th className="r">Bester {code}</th>
          <th className="r">Bester VPN</th>
        </tr>
      </thead>
      <tbody>
        {rows.map(row => (
          <Row key={row.node.id} row={row} plans={plans} skipped={skipped} single={games === 1} busy={reading(view)} onToggle={onToggle} />
        ))}
      </tbody>
      <tfoot>
        <SumRow label="Einzeln gekauft">
          {column => {
            const sum = sums[column];
            if (sum.single === null) return <None />;
            return (
              <>
                <b className="n">{money(sum.single)}</b>
                {sum.missing > 0 && <small>ohne {contentCount(sum.missing)}</small>}
              </>
            );
          }}
        </SumRow>
        <SumRow label="Edition als ein Key" hint={unsure ? `${unsure === 1 ? '1 Angebot wartet' : `${unsure} Angebote warten`} unter Zuordnungen` : undefined}>
          {column => {
            const offer = sums[column].edition;
            if (offer) return <PriceLink offer={offer} column={column} />;
            return column === 'store' ? <span className="muted">nicht im Verkauf</span> : <None />;
          }}
        </SumRow>
        <SumRow label={dearer ? 'Einzelkauf kostet mehr' : 'Einzelkauf spart'} result>
          {column => {
            const { saves } = sums[column];
            if (column === 'key' || column === 'store') return null;
            if (saves === null) return <None />;
            return <b className={saves > 0 ? 'n good' : 'n'}>{money(dearer ? -saves : saves)}</b>;
          }}
        </SumRow>
      </tfoot>
    </table>
  );
}

/** Beside the heading: what is still asked for, or how many contents nobody sells one by one. */
function State({ view, skipped }: { view: PartsView; skipped: ReadonlySet<string> }) {
  const missing = useMemo(() => partRows(partTree(view.parts)).filter(row => row.missing), [view.parts]);
  if (view.status === 'reading') return <Pill tone="hot">Inhalt wird gelesen</Pill>;
  if (view.pending)
    return (
      <Pill tone="hot">
        noch {view.pending} {view.pending === 1 ? 'Abfrage' : 'Abfragen'}
      </Pill>
    );
  if (!missing.length) return <Pill tone="ok">alles einzeln erhältlich</Pill>;
  const relevant = missing.filter(row => !skipped.has(row.node.id)).length;
  if (!relevant) return <Pill>{contentCount(missing.length)} nur als Edition, unwichtig</Pill>;
  return (
    <Pill tone="warn">
      {contentCount(relevant)} {relevant === 1 ? 'fehlt' : 'fehlen'}
    </Pill>
  );
}

const None = () => <span className="muted">–</span>;

function SumRow({ label, hint, result, children }: { label: string; hint?: string; result?: boolean; children: (column: Column) => ReactNode }) {
  return (
    <tr className={result ? 'tot res' : 'tot'}>
      <th scope="row" colSpan={2}>
        {label}
        {hint && <small>{hint}</small>}
      </th>
      {COLUMNS.map(column => (
        <td key={column} className={`r${wide(column)}`}>
          {children(column)}
        </td>
      ))}
    </tr>
  );
}

function PriceLink({ offer, column }: { offer: PartOffer; column: Column }) {
  const region = column === 'world' && offer.source !== 'xbox' && offer.region ? ` · ${countryData(offer.region).name}` : '';
  return (
    <a
      className="parts-price"
      href={offer.url}
      target="_blank"
      rel="noopener noreferrer"
      title={`${offer.name}${offer.region ? ` · ${countryData(offer.region).name}` : ''} · Stand ${dateTime(offer.observed_at)}`}
    >
      <b className="n">{money(offer.cents)}</b>
      {column !== 'store' && (
        <small>
          {offer.name}
          {region}
        </small>
      )}
    </a>
  );
}

type RowProps = {
  row: PartRow;
  plans: Record<Column, Plan>;
  skipped: ReadonlySet<string>;
  /** The edition holds one game, so it is "Grundspiel". */
  single: boolean;
  busy: boolean;
  onToggle: (node: PartNode) => void;
};
function Row({ row, plans, skipped, single, busy, onToggle }: RowProps) {
  const { node, depth, missing, inside, folded } = row;
  const state = wanted(node, skipped);
  const title = node.game && single ? 'Grundspiel' : node.title;
  const name = (
    <td className="i" style={{ '--depth': Math.min(depth, 3) } as CSSProperties}>
      <span className="t">{title}</span>
      <Detail node={node} title={title} inside={inside} folded={folded} missing={missing} depth={depth} />
    </td>
  );
  const classes = [depth ? 'sub' : '', state === 'none' && 'off'].filter(Boolean).join(' ');
  // Sold neither alone nor in a pack: nothing to buy, only to decide whether it matters.
  if (missing && !busy)
    return (
      <tr className={`${classes} miss`}>
        <td className="k" />
        {name}
        <td className="r" colSpan={4}>
          <span className="parts-missing">
            <Pill tone={state === 'none' ? undefined : 'warn'}>nicht einzeln erhältlich</Pill>
            <label>
              <input type="checkbox" checked={state === 'none'} onChange={() => onToggle(node)} aria-label={`${title}: unwichtig`} />
              Unwichtig
            </label>
          </span>
        </td>
      </tr>
    );
  return (
    <tr className={classes}>
      <td className="k">
        <label className="parts-box">
          <input
            type="checkbox"
            checked={state === 'all'}
            ref={box => {
              if (box) box.indeterminate = state === 'some';
            }}
            onChange={() => onToggle(node)}
            aria-label={`${title}: brauche ich`}
          />
        </label>
      </td>
      {name}
      {COLUMNS.map(column => (
        <td key={column} className={`r${wide(column)}${isBought(plans, column, node.id) ? ` buy ${column}` : ''}`}>
          <Cell offers={node.offers} column={column} />
        </td>
      ))}
    </tr>
  );
}
/** The prices of the cheapest way stand out; the two columns of single shops follow the best price of the target country. */
const isBought = (plans: Record<Column, Plan>, column: Column, id: string) => plans[column === 'world' ? 'world' : 'home'].buy.has(id);

function Cell({ offers, column }: { offers: PartOffers; column: Column }) {
  const offer = priceIn(offers, column);
  return offer ? <PriceLink offer={offer} column={column} /> : <None />;
}

/** The small line below a title: what a pack holds, where a content comes from, or what it probably is. */
function Detail({ node, title, inside, folded, missing, depth }: Pick<PartRow, 'node' | 'inside' | 'folded' | 'missing' | 'depth'> & { title: string }) {
  let text: string | null = null;
  if (node.children.length) text = folded.length ? `enthält ${folded.join(', ')}` : contentCount(leaves(node).length);
  else if (inside) text = [`nur im ${inside}`, hintText(node)].filter(Boolean).join(' · ');
  else if (node.game) text = title === node.title ? null : node.title;
  else if (missing || !depth) text = [node.text, hintText(node)].filter(Boolean).join(' · ');
  const unsure = missing && node.offers.unsure > 0 ? 'Es gibt ähnliche Angebote, die sich nicht sicher zuordnen lassen.' : null;
  return (
    <>
      {text && <small title={text}>{text}</small>}
      {unsure && <small>{unsure}</small>}
    </>
  );
}

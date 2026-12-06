import { useCallback, useEffect, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { api, HttpError, sessionEnded } from '../api';
import type { WishlistItem } from '../api';
import { Button, FormRow, Notice, PageHeading, Panel } from '../components';
import { itemName, platformName } from './catalog-ui';
import { SHOP_HTML_LIMIT } from './custom-shops';
import type { CapturePayload, CaptureResult, CustomShop } from './custom-shops';
import { money } from './price-format';

type CaptureInput = CapturePayload | { url: string; file: File };
type CaptureState =
  | { kind: 'idle' | 'reading' }
  | { kind: 'error'; message: string; retry?: { input: CaptureInput; previewOnly: boolean } }
  | { kind: 'preview'; payload: CapturePayload; shop: CustomShop; result: CaptureResult; confirmExisting: boolean };

const availability = { in_stock: 'Verfügbar', sold_out: 'Ausverkauft', unknown: 'Verfügbarkeit unbekannt' };
const htmlTooLarge = 'Der HTML-Quelltext darf höchstens 4 MiB groß sein.';

function pastedCapture(url: string, text: string): CapturePayload {
  if (!text.trimStart().startsWith('{')) return { url, html: text };
  try {
    const data: unknown = JSON.parse(text);
    if (data && typeof data === 'object' && 'url' in data && typeof data.url === 'string' && 'html' in data && typeof data.html === 'string') {
      return { url: data.url, html: data.html };
    }
  } catch {
    // Invalid JSON and a missing URL or HTML use the same message.
  }
  throw new Error('Das eingefügte JSON muss die Produkt-URL und den HTML-Quelltext enthalten.');
}

function productUrl(raw: string): URL {
  const message = 'Gib die vollständige HTTPS-Adresse der Produktseite ein.';
  const authority = raw.match(/^https:\/\/([^/?#]+)/i)?.[1];
  if (!authority || /[:@\\]/.test(authority)) throw new Error(message);
  try {
    return new URL(raw);
  } catch {
    throw new Error(message);
  }
}

async function readHtml(input: CaptureInput): Promise<string> {
  let html: string;
  if ('file' in input) {
    if (input.file.size > SHOP_HTML_LIMIT) throw new Error(htmlTooLarge);
    try {
      html = await input.file.text();
    } catch {
      throw new Error('Die HTML-Datei konnte nicht gelesen werden.');
    }
  } else {
    html = input.html;
  }
  if (!html.trim()) throw new Error('Füge den HTML-Quelltext ein oder wähle eine HTML-Datei.');
  if (new TextEncoder().encode(html).length > SHOP_HTML_LIMIT) throw new Error(htmlTooLarge);
  return html;
}

function WishAssignment({ payload, onStored }: { payload: CapturePayload; onStored: (result: CaptureResult) => void }) {
  const [wishlist, setWishlist] = useState<WishlistItem[] | null>(null);
  const [query, setQuery] = useState('');
  const [wishId, setWishId] = useState('');
  const [loadError, setLoadError] = useState('');
  const [retry, setRetry] = useState(0);
  const [saveError, setSaveError] = useState('');
  const [saving, setSaving] = useState(false);
  const saveRequest = useRef<AbortController | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    queueMicrotask(() => {
      if (controller.signal.aborted) return;
      void api<WishlistItem[]>('/wishlist', 'GET', undefined, controller.signal).then(
        items => {
          if (!controller.signal.aborted) setWishlist(items);
        },
        error => {
          if (!controller.signal.aborted && !sessionEnded(error)) {
            setLoadError(error instanceof Error ? error.message : 'Die Wunschliste konnte nicht geladen werden.');
          }
        },
      );
    });
    return () => controller.abort();
  }, [retry]);

  useEffect(() => () => saveRequest.current?.abort(), []);

  async function assign(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!selectedWishId || saveRequest.current) return;
    const controller = new AbortController();
    saveRequest.current = controller;
    setSaving(true);
    setSaveError('');
    try {
      const result = await api<CaptureResult>('/shops/capture', 'POST', { ...payload, wish_id: selectedWishId }, controller.signal);
      if (controller.signal.aborted) return;
      if (result.needs_wish) {
        setSaveError('Das Angebot konnte dem Wunsch nicht zugeordnet werden.');
      } else {
        onStored(result);
      }
    } catch (error) {
      if (!controller.signal.aborted && !sessionEnded(error)) {
        setSaveError(error instanceof Error ? error.message : 'Das Angebot konnte nicht gespeichert werden.');
      }
    } finally {
      saveRequest.current = null;
      if (!controller.signal.aborted) setSaving(false);
    }
  }

  if (loadError)
    return (
      <>
        <Notice error>{loadError}</Notice>
        <Button
          onClick={() => {
            setLoadError('');
            setRetry(count => count + 1);
          }}
        >
          Wunschliste erneut laden
        </Button>
      </>
    );
  if (!wishlist) return <Notice>Die Wunschliste wird geladen …</Notice>;
  if (!wishlist.length) return <Notice>Deine Wunschliste ist leer. Füge dort ein Spiel hinzu, um das Angebot zuzuordnen.</Notice>;

  const search = query.trim().toLocaleLowerCase('de-DE');
  const matches = wishlist.filter(wish => itemName(wish).toLocaleLowerCase('de-DE').includes(search));
  const selectedWishId = matches.some(wish => wish.id === wishId) ? wishId : '';

  return (
    <form onSubmit={event => void assign(event)} style={{ display: 'grid', gap: 12, justifyItems: 'start' }}>
      <FormRow label="Spiel suchen">
        <input type="search" value={query} onChange={event => setQuery(event.target.value)} disabled={saving} />
      </FormRow>
      <FormRow label="Spiel aus der Wunschliste">
        <select
          name="wish_id"
          value={selectedWishId}
          onChange={event => setWishId(event.target.value)}
          required
          disabled={saving || !matches.length}
          style={{ maxWidth: '100%' }}
        >
          <option value="" disabled>
            Spiel wählen …
          </option>
          {matches.map(wish => (
            <option key={wish.id} value={wish.id}>
              {itemName(wish)} · {platformName(wish.platform_id)}
            </option>
          ))}
        </select>
      </FormRow>
      {!matches.length && <Notice>Keine Spiele gefunden.</Notice>}
      {saveError && <Notice error>{saveError}</Notice>}
      <Button type="submit" variant="primary" loading={saving} disabled={!selectedWishId}>
        Zuordnen und speichern
      </Button>
    </form>
  );
}

export default function CapturePage({ incoming, onConsumed }: { incoming: CapturePayload | null; onConsumed: () => void }) {
  const [state, setState] = useState<CaptureState>({ kind: 'idle' });
  const [file, setFile] = useState<File | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const captureRequest = useRef<AbortController | null>(null);

  const capture = useCallback(async (input: CaptureInput, previewOnly = false) => {
    captureRequest.current?.abort();
    const controller = new AbortController();
    captureRequest.current = controller;
    setState({ kind: 'reading' });

    try {
      const url = input.url.trim();
      const { hostname } = productUrl(url);
      const payload = { url, html: await readHtml(input) };
      if (controller.signal.aborted) return;
      const shops = await api<CustomShop[]>('/shops/custom', 'GET', undefined, controller.signal);
      if (controller.signal.aborted) return;
      const shop = shops.find(item => item.host === hostname);
      if (!shop) throw new Error('Für ' + hostname + ' ist kein eigener Key-Shop eingerichtet.');
      const result = await api<CaptureResult>('/shops/capture', 'POST', { ...payload, preview_only: previewOnly }, controller.signal);
      if (!controller.signal.aborted) setState({ kind: 'preview', payload, shop, result, confirmExisting: previewOnly && !result.needs_wish });
    } catch (error) {
      if (!controller.signal.aborted && !sessionEnded(error)) {
        const retry = error instanceof HttpError && (error.status === 0 || error.status >= 500) ? { input, previewOnly } : undefined;
        setState({ kind: 'error', message: error instanceof Error ? error.message : 'Die Produktseite konnte nicht übernommen werden.', retry });
      }
    }
  }, []);

  useEffect(() => {
    if (!incoming) return;
    // Let the current effect consume the opener payload once, after sign-in.
    let current = true;
    queueMicrotask(() => {
      if (current) {
        onConsumed();
        void capture(incoming, true);
      }
    });
    return () => {
      current = false;
    };
  }, [capture, incoming, onConsumed]);
  useEffect(() => () => captureRequest.current?.abort(), []);

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const url = String(data.get('url') ?? '');
    try {
      void capture(file ? { url, file } : pastedCapture(url, String(data.get('html') ?? '')));
    } catch (error) {
      setState({ kind: 'error', message: error instanceof Error ? error.message : 'Die Eingabe konnte nicht gelesen werden.' });
    }
  }

  const busy = state.kind === 'reading';
  return (
    <>
      <PageHeading title="Produktseite übernehmen" />
      {busy && <Notice>Die Produktseite wird gelesen …</Notice>}
      {state.kind === 'error' && (
        <div style={{ display: 'grid', gap: 8, justifyItems: 'start', marginBottom: 12 }}>
          <Notice error>{state.message}</Notice>
          {state.retry && <Button onClick={() => state.retry && void capture(state.retry.input, state.retry.previewOnly)}>Erneut versuchen</Button>}
        </div>
      )}
      {state.kind === 'preview' && (
        <Panel aria-label="Produktvorschau" style={{ marginBottom: 12 }}>
          <div className="form-grid">
            <div>
              <p className="label">{state.shop.name}</p>
              <h2 style={{ margin: '4px 0', overflowWrap: 'anywhere' }}>{state.result.product.title || state.result.product.name}</h2>
              <p style={{ margin: 0 }}>
                {[
                  state.result.product.price_cents === null ? 'Kein Preis erkannt' : money(state.result.product.price_cents),
                  availability[state.result.product.availability],
                  state.result.product.region,
                  state.result.product.platform_ids?.map(platformName).join(', ') || 'Plattform unbekannt',
                ]
                  .filter(Boolean)
                  .join(' · ')}
              </p>
            </div>
            {state.result.stored.length > 0 && <Notice>Gespeichert für {state.result.stored.map(item => item.game).join(', ')}.</Notice>}
            {state.result.needs_wish && (
              <WishAssignment payload={state.payload} onStored={result => setState(current => (current === state ? { ...state, result } : current))} />
            )}
            {state.confirmExisting ? (
              <Button variant="primary" onClick={() => void capture(state.payload)}>
                Preis speichern
              </Button>
            ) : (
              !state.result.needs_wish && state.result.stored.length === 0 && <Notice>Für dieses Angebot wurde kein neuer Stand gespeichert.</Notice>
            )}
          </div>
        </Panel>
      )}
      <Panel as="section" aria-label="Produktseite manuell übernehmen">
        <form className="form-grid" onSubmit={submit}>
          <h2 style={{ margin: 0 }}>Manuell übernehmen</h2>
          <FormRow label="Produkt-URL" hint="Bei JSON aus dem Lesezeichen ist die URL bereits enthalten.">
            <input name="url" type="text" inputMode="url" placeholder="https://…" required={!!file} disabled={busy} />
          </FormRow>
          <FormRow label="JSON oder HTML einfügen">
            <textarea name="html" rows={5} disabled={busy || !!file} />
          </FormRow>
          <FormRow label="Oder HTML-Datei auswählen">
            <input
              ref={fileInput}
              type="file"
              accept=".html,.htm,text/html"
              disabled={busy}
              onChange={event => setFile(event.currentTarget.files?.[0] ?? null)}
            />
          </FormRow>
          {file && (
            <Button
              style={{ justifySelf: 'start' }}
              onClick={() => {
                if (fileInput.current) fileInput.current.value = '';
                setFile(null);
              }}
              disabled={busy}
            >
              Dateiauswahl entfernen
            </Button>
          )}
          <Button type="submit" variant="primary" loading={busy} style={{ justifySelf: 'start' }}>
            Produktseite übernehmen
          </Button>
        </form>
      </Panel>
    </>
  );
}

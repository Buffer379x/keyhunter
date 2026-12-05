import { useState } from 'react';
import { api, HttpError } from '../../api';
import { Button, ConfirmDialog } from '../../components';
import { productLinkPattern, SHOP_HTML_LIMIT } from '../custom-shops';
import type { CustomShop, DiscoveryMode, ProductPreview, ReadingRule, RuleField, ShopConfig, ShopMode, ShopTestResult } from '../custom-shops';
import { Facts } from './parts';

const defaults: ShopConfig = {
  name: '',
  example_url: '',
  mode: 'server',
  link_pattern: '',
  discovery: 'none',
  purchase_country: 'DE',
  rules: {},
};

const fields: [RuleField, string][] = [
  ['name', 'Name'],
  ['price', 'Preis'],
  ['currency', 'Währung'],
  ['availability', 'Verfügbarkeit'],
  ['region', 'Region'],
  ['platform', 'Plattform'],
  ['product_id', 'Produkt-ID'],
];

function message(error: unknown) {
  return error instanceof Error ? error.message : 'Die Shop-Einstellungen konnten nicht gespeichert werden.';
}

function hostname(value: string) {
  try {
    return new URL(value).hostname;
  } catch {
    return '';
  }
}

function RuleEditor({
  field,
  label,
  rule,
  change,
}: {
  field: RuleField;
  label: string;
  rule: ReadingRule | null | undefined;
  change: (value: ReadingRule | null) => void;
}) {
  const script = rule && 'script' in rule ? rule : null;
  const css = rule && 'css' in rule ? rule : null;
  return (
    <fieldset className="form-grid">
      <legend>{label}</legend>
      <label htmlFor={'rule-type-' + field}>Regel für {label}</label>
      <select
        id={'rule-type-' + field}
        value={script ? 'script' : css ? 'css' : ''}
        onChange={event => {
          switch (event.currentTarget.value) {
            case 'css':
              change({ css: '', attr: null });
              break;
            case 'script':
              change({ script: '', pointer: '' });
              break;
            default:
              change(null);
          }
        }}
      >
        <option value="">Automatisch erkennen</option>
        <option value="css">CSS-Selektor</option>
        <option value="script">Script-Selektor und JSON-Pointer</option>
      </select>
      {css && (
        <>
          <label htmlFor={'rule-css-' + field}>CSS-Selektor für {label}</label>
          <input id={'rule-css-' + field} maxLength={200} value={css.css} onChange={event => change({ ...css, css: event.currentTarget.value })} />
          <label htmlFor={'rule-attr-' + field}>Attribut für {label} (optional)</label>
          <input
            id={'rule-attr-' + field}
            maxLength={200}
            value={css.attr ?? ''}
            onChange={event => change({ ...css, attr: event.currentTarget.value || null })}
          />
        </>
      )}
      {script && (
        <>
          <label htmlFor={'rule-script-' + field}>Script-Selektor für {label}</label>
          <input
            id={'rule-script-' + field}
            maxLength={200}
            value={script.script}
            onChange={event => change({ ...script, script: event.currentTarget.value })}
          />
          <label htmlFor={'rule-pointer-' + field}>JSON-Pointer für {label}</label>
          <input
            id={'rule-pointer-' + field}
            maxLength={200}
            value={script.pointer}
            onChange={event => change({ ...script, pointer: event.currentTarget.value })}
          />
        </>
      )}
    </fieldset>
  );
}

function Preview({ product }: { product: ProductPreview }) {
  const providers: Record<string, string> = { json_ld: 'JSON-LD', meta: 'Meta', rule: 'Regel', title: 'Aus dem Titel', url: 'Produktlink' };
  const display = (field: string, value: string) => {
    const source = providers[product.field_sources[field]];
    return source ? value + ' · ' + source : value;
  };
  const platforms: Record<number, string> = { 169: 'Xbox Series X|S', 49: 'Xbox One', 12: 'Xbox 360', 11: 'Xbox' };
  const price =
    product.price_cents === null ? 'Kein Preis' : new Intl.NumberFormat('de-DE', { style: 'currency', currency: 'EUR' }).format(product.price_cents / 100);
  return (
    <section aria-label="Erkannt">
      <h3>Erkannt</h3>
      <Facts
        items={[
          { label: 'Name', value: display('name', product.name) },
          { label: 'Titel für den Abgleich', value: product.title || 'Unbekannt' },
          { label: 'Preis', value: display('price', price) },
          {
            label: 'Verfügbarkeit',
            value: display('availability', { in_stock: 'Lieferbar', sold_out: 'Ausverkauft', unknown: 'Unbekannt' }[product.availability]),
          },
          { label: 'Region', value: display('region', product.region ?? 'Unbekannt') },
          { label: 'Aktivierung', value: product.allowed.length ? product.allowed.length + ' Länder' : 'Unbekannt' },
          { label: 'Plattform', value: display('platform', product.platform_ids.map(id => platforms[id] ?? String(id)).join(', ') || 'Unbekannt') },
          { label: 'Keytyp', value: product.key_game ? 'Spiel' : product.addon ? 'DLC' : 'Kein Key' },
          { label: 'Produkt-ID', value: display('product_id', product.id) },
        ]}
      />
      {product.availability === 'unknown' && product.price_cents !== null && <p>Der Preis zählt im Vergleich, sobald der Shop die Verfügbarkeit bestätigt.</p>}
    </section>
  );
}

export default function CustomShopEditor({
  shop,
  countries,
  onClose,
  onSaved,
}: {
  shop?: CustomShop;
  countries: string[];
  onClose: () => void;
  onSaved: (id: string) => Promise<void>;
}) {
  const [config, setConfig] = useState<ShopConfig>(shop ?? defaults);
  const [html, setHtml] = useState('');
  const [result, setResult] = useState<ShopTestResult | null>(null);
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState('');
  const [suggestBrowser, setSuggestBrowser] = useState(false);
  const [manualPattern, setManualPattern] = useState(!!shop);
  const countryNames = new Intl.DisplayNames(['de'], { type: 'region' });
  const countryOptions = countries.map(code => ({ code, name: countryNames.of(code) ?? code })).sort((a, b) => a.name.localeCompare(b.name, 'de'));
  function update(patch: Partial<ShopConfig>) {
    setConfig(current => ({ ...current, ...patch }));
    setResult(null);
    setError('');
    setSuggestBrowser(false);
  }
  async function test() {
    setWaiting(true);
    setResult(null);
    setError('');
    setSuggestBrowser(false);
    try {
      let markup = html;
      if (config.mode === 'browser' && html.trimStart().startsWith('{')) {
        const payload = JSON.parse(html) as { html?: unknown };
        if (typeof payload.html === 'string') markup = payload.html;
      }
      setResult(
        await api<ShopTestResult>('/shops/custom/test', 'POST', {
          config,
          url: config.example_url,
          ...(config.mode === 'browser' ? { html: markup } : {}),
        }),
      );
    } catch (error) {
      setError(message(error));
      setSuggestBrowser(config.mode === 'server' && error instanceof HttpError && (error.status === 403 || error.code === 'access_denied'));
    } finally {
      setWaiting(false);
    }
  }
  async function save() {
    if (!result) return;
    setWaiting(true);
    setError('');
    try {
      const body = { ...config, test_token: result.test_token };
      const id = shop?.id;
      if (id) {
        await api('/shops/custom/' + encodeURIComponent(id), 'PUT', body);
        await onSaved(id);
      } else {
        const saved = await api<{ id: string }>('/shops/custom', 'POST', body);
        await onSaved(saved.id);
      }
    } catch (error) {
      setError(message(error));
    } finally {
      setWaiting(false);
    }
  }
  function changeHtml(value: string) {
    setHtml(value);
    setResult(null);
    setError('');
  }
  return (
    <ConfirmDialog
      open
      title={shop ? 'Shop bearbeiten' : 'Shop hinzufügen'}
      confirmLabel="Speichern"
      confirmDisabled={!result}
      busy={waiting}
      onCancel={onClose}
      onConfirm={() => void save()}
    >
      <fieldset className="form-grid custom-shop-editor" disabled={waiting}>
        <label htmlFor="custom-shop-name">Name</label>
        <input id="custom-shop-name" required maxLength={40} value={config.name} onChange={event => update({ name: event.currentTarget.value })} />
        <label htmlFor="custom-shop-example">Beispiel-Produktlink</label>
        <input
          id="custom-shop-example"
          type="url"
          required
          placeholder="https://…"
          value={config.example_url}
          onChange={event => {
            const value = event.currentTarget.value;
            update(manualPattern ? { example_url: value } : { example_url: value, link_pattern: productLinkPattern(value) });
          }}
        />
        {hostname(config.example_url) && <span className="muted">{hostname(config.example_url)}</span>}
        <label htmlFor="custom-shop-mode">Abrufart</label>
        <select id="custom-shop-mode" value={config.mode} onChange={event => update({ mode: event.currentTarget.value as ShopMode })}>
          <option value="server">Automatisch</option>
          <option value="browser">Über deinen Browser</option>
        </select>
        <label htmlFor="custom-shop-pattern">Produktlinks erkennen an</label>
        <input
          id="custom-shop-pattern"
          maxLength={200}
          value={config.link_pattern}
          aria-describedby="custom-shop-pattern-help"
          onChange={event => {
            setManualPattern(true);
            update({ link_pattern: event.currentTarget.value });
          }}
        />
        <small id="custom-shop-pattern-help">/product/* passt auf ein Pfadsegment. /de/** erlaubt mehrere Segmente.</small>
        {config.mode === 'server' && (
          <>
            <label htmlFor="custom-shop-browser-user-agent">Browser-Kennung verwenden</label>
            <input
              id="custom-shop-browser-user-agent"
              type="checkbox"
              checked={config.browser_user_agent ?? false}
              aria-describedby="custom-shop-browser-user-agent-help"
              onChange={event => update({ browser_user_agent: event.currentTarget.checked })}
            />
            <small id="custom-shop-browser-user-agent-help">
              Ändert die HTTP-Kennung beim automatischen Seitenabruf. Wenn der Shop weiterhin sperrt, schlägt der Test fehl.
            </small>
            <label htmlFor="custom-shop-discovery">Neue Produkte finden</label>
            <select id="custom-shop-discovery" value={config.discovery} onChange={event => update({ discovery: event.currentTarget.value as DiscoveryMode })}>
              <option value="none">Nicht automatisch</option>
              <option value="sitemap">Über eine Sitemap</option>
              <option value="search">Über die Suche des Shops</option>
            </select>
            {config.discovery === 'sitemap' && (
              <>
                <label htmlFor="custom-shop-sitemap">Sitemap-Adresse</label>
                <input
                  id="custom-shop-sitemap"
                  type="url"
                  value={config.sitemap_url ?? ''}
                  onChange={event => update({ sitemap_url: event.currentTarget.value })}
                />
              </>
            )}
            {config.discovery === 'search' && (
              <>
                <label htmlFor="custom-shop-search">Suchadresse mit {'{suche}'}</label>
                <input
                  id="custom-shop-search"
                  type="url"
                  value={config.search_url ?? ''}
                  onChange={event => update({ search_url: event.currentTarget.value })}
                />
              </>
            )}
          </>
        )}
        <label htmlFor="custom-shop-country">Kaufland der Preise</label>
        <select id="custom-shop-country" value={config.purchase_country} onChange={event => update({ purchase_country: event.currentTarget.value })}>
          {countryOptions.map(option => (
            <option key={option.code} value={option.code}>
              {option.name}
            </option>
          ))}
        </select>
        <details>
          <summary>Erweitert</summary>
          {fields.map(([field, label]) => (
            <RuleEditor
              key={field}
              field={field}
              label={label}
              rule={config.rules[field]}
              change={rule => update({ rules: { ...config.rules, [field]: rule } })}
            />
          ))}
        </details>
        {config.mode === 'browser' && (
          <>
            <label htmlFor="custom-shop-html">HTML der geöffneten Produktseite einfügen</label>
            <textarea id="custom-shop-html" value={html} rows={3} onChange={event => changeHtml(event.currentTarget.value)} />
            <label htmlFor="custom-shop-upload">Gespeicherte Seite hochladen</label>
            <input
              id="custom-shop-upload"
              type="file"
              accept=".html,.htm,text/html"
              onChange={event => {
                const file = event.currentTarget.files?.[0];
                if (!file) return;
                if (file.size > SHOP_HTML_LIMIT) setError('Die HTML-Datei darf höchstens 4 MiB groß sein.');
                else
                  void file
                    .text()
                    .then(changeHtml)
                    .catch(() => setError('Die HTML-Datei konnte nicht gelesen werden.'));
              }}
            />
          </>
        )}
        <div className="dialog-actions">
          <Button disabled={!config.name || !config.example_url || !config.link_pattern || (config.mode === 'browser' && !html)} onClick={() => void test()}>
            Testen
          </Button>
        </div>
      </fieldset>
      {error && (
        <p role="alert" className="hint bad">
          {error}
        </p>
      )}
      {suggestBrowser && <Button onClick={() => update({ mode: 'browser' })}>Abrufart „Über deinen Browser“ wählen</Button>}
      {result && <Preview product={result.product} />}
    </ConfirmDialog>
  );
}

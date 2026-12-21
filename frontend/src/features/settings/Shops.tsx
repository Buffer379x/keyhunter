import { shopTitle } from '../shop-names';
import { lazy, Suspense, useEffect, useRef, useState } from 'react';
import { api } from '../../api';
import type { FetchShopStatus, Settings, SourceSettings } from '../../api';
import { Button, ConfirmDialog, Help, Seg, Switch, TabPanel } from '../../components';
import { parseFeePercent, parseOrderFee } from '../../fees';
import { orderFeeKey } from './draft';
import { SettingsPanel } from './parts';
import { captureBookmarklet } from '../custom-shops';
import type { CustomShop } from '../custom-shops';
import { DAILY_JOBS_MAX, DAILY_JOBS_MIN, intervalOptions, parseDailyJobs } from './format';
import type { SettingsDraft } from './draft';

const CustomShopEditor = lazy(() => import('./CustomShopEditor'));

function Bookmarklet() {
  const anchor = useRef<HTMLAnchorElement>(null);
  useEffect(() => {
    anchor.current?.setAttribute('href', captureBookmarklet(window.location.origin));
  }, []);
  return (
    <div>
      <p>Preise über deinen Browser übernehmen</p>
      <p>Ziehe das Lesezeichen in die Lesezeichenleiste und klicke es auf der geöffneten Produktseite an.</p>
      <a ref={anchor} draggable onClick={event => event.preventDefault()}>
        KeyHunter: Preis übernehmen
      </a>
      {' · '}
      <a href="/?view=capture">Erfassungsseite öffnen</a>
    </div>
  );
}

/** "Abrufe pro Tag (höchstens)": a valid number is saved like any text field (700 ms after the last key); anything else stays a local draft with a hint. */
function DailyJobs({
  source,
  status,
  change,
}: {
  source: SourceSettings;
  status: FetchShopStatus | undefined;
  change: (patch: Partial<SourceSettings>) => void;
}) {
  const [draft, setDraft] = useState<string | null>(null);
  const [blurred, setBlurred] = useState(false);
  const id = `${source.id}-daily-jobs`;
  const shown = draft ?? (typeof source.daily_jobs === 'number' ? String(source.daily_jobs) : '');
  const invalid = draft !== null && draft.trim() !== '' && parseDailyJobs(draft) === null;
  const fallback = typeof source.daily_jobs_default === 'number' ? source.daily_jobs_default : undefined;
  const env = status?.budget.limit_source === 'env';
  function type(text: string) {
    setDraft(text);
    setBlurred(false);
    // Empty clears the setting (null), so the default applies again.
    const value = text.trim() === '' ? null : parseDailyJobs(text);
    if ((value !== null || text.trim() === '') && value !== source.daily_jobs) change({ daily_jobs: value });
  }
  function leave() {
    setBlurred(true);
    // Empty or valid: show the saved value again. An invalid value stays so it can be corrected.
    if (draft === null || draft.trim() === '' || parseDailyJobs(draft) !== null) {
      setDraft(null);
      setBlurred(false);
    }
  }
  return (
    <div className="form-row">
      <span className="with-help">
        <label htmlFor={id}>Abrufe pro Tag (höchstens)</label>
        <Help label="Hilfe zu Abrufe pro Tag">
          Die Abrufe werden gleichmäßig über den Tag verteilt.
          {fallback !== undefined && ` Standard: ${fallback}${env ? ' (aus einer Umgebungsvariable)' : ''}; leer lassen für den Standard.`}
        </Help>
      </span>
      <input
        id={id}
        className="set-w-200"
        inputMode="numeric"
        autoComplete="off"
        value={shown}
        placeholder={fallback === undefined ? '' : String(fallback)}
        aria-invalid={invalid && blurred ? true : undefined}
        aria-describedby={invalid && blurred ? `${id}-hint` : undefined}
        disabled={!source.enabled}
        onChange={event => type(event.target.value)}
        onBlur={leave}
      />
      {invalid && blurred && (
        <span id={`${id}-hint`} className="hint bad">
          Bitte eine ganze Zahl von {DAILY_JOBS_MIN} bis {DAILY_JOBS_MAX} eingeben.
        </span>
      )}
    </div>
  );
}

/** How fees are treated (before 0.8.3 a dialog below the shops). */
function FeeHelp() {
  return (
    <Help label="Hilfe zu Gebühren">
      <span>
        Aufschlag in Prozent auf den Grundpreis. Daraus berechnete Preise werden als <b>geschätzt</b> gekennzeichnet; der tatsächliche Kaufpreis kann abweichen.
      </span>
      <span>
        <b>Je Bestellung</b> ist ein fester Betrag, der im Warenkorb einmal pro Shop zählt, egal wie viele Spiele du dort kaufst. Leer heißt: keiner.
      </span>
      <span>Ein niedriger Shoppreis enthält möglicherweise noch nicht alle Kosten. Ohne Schätzung bleibt der Gesamtpreis unbekannt.</span>
      <span>Ein Schätzwert ersetzt weder die Aktivierungsprüfung noch die Angaben des Shops.</span>
    </Help>
  );
}

function ShopPanel({
  source,
  status,
  feeText,
  orderText,
  edit,
  editFee,
}: {
  source: SourceSettings;
  status: FetchShopStatus | undefined;
  feeText: string;
  /** Text of the fixed fee per order (1.6.0). */
  orderText: string;
  edit: SettingsDraft['edit'];
  editFee: SettingsDraft['editFee'];
}) {
  const name = shopTitle(source.id, source.name);
  const [feeBlurred, setFeeBlurred] = useState(false);
  const change = (patch: Partial<SourceSettings>) =>
    edit(current => ({ ...current, sources: current.sources.map(s => (s.id === source.id ? { ...s, ...patch } : s)) }));
  const feeActive = source.enabled && source.fee_estimation_enabled;
  const feeInvalid = feeActive && parseFeePercent(feeText) === null;
  const [orderBlurred, setOrderBlurred] = useState(false);
  const orderInvalid = feeActive && parseOrderFee(orderText) === undefined;
  const intervalId = `${source.id}-interval`;
  // 1.5.0: the official Xbox Store of the target country, read like a shop; it has no fees and no product pages to map.
  const store = source.id === 'xbox';
  return (
    <div className="form-grid">
      <div className="set-actions">
        <Switch checked={source.enabled} onChange={enabled => change({ enabled })}>
          <span className="sr-only">{name} </span>Aktiv
        </Switch>
      </div>
      <div className="form-row">
        <span className="with-help">
          <label htmlFor={intervalId}>
            {source.mode === 'browser' ? 'Intervall für die Preisfrische' : store ? 'Store-Preise abfragen alle' : 'Produktseiten abfragen alle'}
          </label>
          {store ? (
            <Help label="Hilfe zum Intervall">
              <span>
                Empfohlen: 8 Stunden pro Spiel. KeyHunter fragt immer den Xbox Store deines Ziellands ab, über den offiziellen Microsoft-Katalog; nach einem
                Wechsel des Ziellands sofort neu.
              </span>
              <span>
                Der Store-Preis zählt wie ein Key-Angebot für dein Zielland, ohne Gebühren. Rabattaktionen erscheinen mit dem regulären Preis und ihrem Ende.
              </span>
            </Help>
          ) : (
            <Help label="Hilfe zum Intervall">
              Empfohlen: 8 Stunden pro Produktseite; neue Produkte und manuelle Abfragen kommen früher dran. Bei Fehlern oder einer Pausenbitte des Shops wartet
              KeyHunter automatisch. Ein Preis gilt als aktuell, bis er doppelt so alt ist wie sein Abfrageintervall, mindestens 24 Stunden lang.
            </Help>
          )}
        </span>
        <select
          id={intervalId}
          className="set-w-200"
          value={source.poll_interval_seconds}
          onChange={event => change({ poll_interval_seconds: Number(event.target.value) })}
        >
          {intervalOptions(source.poll_interval_seconds).map(option => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </select>
      </div>
      {source.mode === 'browser' ? <Bookmarklet /> : <DailyJobs source={source} status={status} change={change} />}
      {store ? (
        <p className="hint">Keine Gebühren: Der Xbox Store verkauft das Spiel selbst, der Preis zählt in „Mit Gebühren“ unverändert.</p>
      ) : (
        <div className="form-row" role="group" aria-labelledby={`${source.id}-fee-title`}>
          <span className="with-help">
            <span id={`${source.id}-fee-title`}>Geschätzte Gebühren</span>
            <FeeHelp />
          </span>
          <div className="set-fee">
            <Switch checked={source.fee_estimation_enabled} disabled={!source.enabled} onChange={on => change({ fee_estimation_enabled: on })}>
              <span className="sr-only">Geschätzte Gebühren berücksichtigen, </span>
              {source.fee_estimation_enabled ? 'an' : 'aus'}
            </Switch>
            <span className="field set-fee-input">
              <input
                inputMode="decimal"
                autoComplete="off"
                aria-label="Geschätzte Gebühren (%)"
                value={feeText}
                disabled={!feeActive}
                aria-invalid={feeInvalid && feeBlurred ? true : undefined}
                aria-describedby={feeInvalid && feeBlurred ? `${source.id}-fee-help` : undefined}
                onChange={event => editFee(source.id, event.target.value)}
                onBlur={() => setFeeBlurred(true)}
              />
              <span className="muted" aria-hidden="true">
                %
              </span>
            </span>
            <span className="set-order-fee">
              <span className="muted" aria-hidden="true">
                je Bestellung
              </span>
              <span className="field set-fee-input">
                <input
                  inputMode="decimal"
                  autoComplete="off"
                  aria-label="Feste Gebühr je Bestellung (€)"
                  placeholder="keine"
                  value={orderText}
                  disabled={!feeActive}
                  aria-invalid={orderInvalid && orderBlurred ? true : undefined}
                  aria-describedby={orderInvalid && orderBlurred ? `${source.id}-order-help` : undefined}
                  onChange={event => editFee(orderFeeKey(source.id), event.target.value)}
                  onBlur={() => setOrderBlurred(true)}
                />
                <span className="muted" aria-hidden="true">
                  €
                </span>
              </span>
            </span>
          </div>
          {feeInvalid && feeBlurred && (
            <span id={`${source.id}-fee-help`} className="hint bad">
              Bitte eine Zahl von 0 bis 100 mit höchstens zwei Nachkommastellen eingeben.
            </span>
          )}
          {orderInvalid && orderBlurred && (
            <span id={`${source.id}-order-help`} className="hint bad">
              Bitte einen Betrag von 0 bis 100 € eingeben oder das Feld leer lassen.
            </span>
          )}
        </div>
      )}
    </div>
  );
}

export default function Shops({
  settings,
  feeDraft,
  edit,
  editFee,
  status,
  onShopsChanged,
  settingsSaving,
}: {
  settings: Settings;
  feeDraft: Record<string, string>;
  edit: SettingsDraft['edit'];
  editFee: SettingsDraft['editFee'];
  status: FetchShopStatus[] | undefined;
  onShopsChanged: () => Promise<void>;
  settingsSaving: boolean;
}) {
  const shops = settings.sources.filter(s => s.kind === 'shop');
  // Opens on the first active shop; a shop that is off waits behind its tab.
  const [open, setOpen] = useState((shops.find(s => s.enabled) ?? shops[0])?.id ?? '');
  const current = shops.some(s => s.id === open) ? open : (shops[0]?.id ?? '');
  const [editor, setEditor] = useState<CustomShop | 'new' | null>(null);
  const [deleting, setDeleting] = useState<CustomShop | null>(null);
  const [waiting, setWaiting] = useState(false);
  const [error, setError] = useState('');
  const [needsReload, setNeedsReload] = useState(false);
  async function reload(id?: string) {
    try {
      await onShopsChanged();
      if (id) setOpen(id);
      setNeedsReload(false);
      setError('');
    } catch {
      setNeedsReload(true);
      setError('Änderung gespeichert. Die Shop-Liste konnte nicht neu geladen werden.');
    }
  }
  async function configure(id: string, remove: boolean) {
    setWaiting(true);
    setError('');
    try {
      const custom = await api<CustomShop[]>('/shops/custom');
      const shop = custom.find(row => row.id === id);
      if (!shop) throw new Error('Diesen eigenen Key-Shop gibt es nicht.');
      if (remove) setDeleting(shop);
      else setEditor(shop);
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Key-Shop konnte nicht geladen werden.');
    } finally {
      setWaiting(false);
    }
  }
  async function remove() {
    if (!deleting) return;
    setWaiting(true);
    setError('');
    try {
      await api('/shops/custom/' + encodeURIComponent(deleting.id), 'DELETE');
      await reload();
      setDeleting(null);
    } catch (error) {
      setError(error instanceof Error ? error.message : 'Key-Shop konnte nicht gelöscht werden.');
    } finally {
      setWaiting(false);
    }
  }
  return (
    <SettingsPanel
      title="Key-Shops"
      titleId="shops-title"
      aside={
        <Button
          disabled={waiting || settingsSaving}
          onClick={() => {
            setError('');
            setEditor('new');
          }}
        >
          Shop hinzufügen
        </Button>
      }
      tools={
        <Seg
          tabs="shops"
          label="Key-Shops"
          wrap
          value={current}
          onChange={setOpen}
          options={shops.map(source => ({
            value: source.id,
            label: source.enabled ? shopTitle(source.id, source.name) : `${shopTitle(source.id, source.name)} · aus`,
          }))}
        />
      }
    >
      {shops.map(source => (
        <TabPanel key={source.id} id="shops" tab={source.id} value={current}>
          {source.mode && (
            <div className="set-actions custom-shop-actions">
              <span className="muted">Abrufart: {source.mode === 'browser' ? 'Über deinen Browser' : 'Automatisch'}</span>
              <Button disabled={waiting || settingsSaving} onClick={() => void configure(source.id, false)}>
                Bearbeiten
              </Button>
              <Button disabled={waiting || settingsSaving} variant="danger" onClick={() => void configure(source.id, true)}>
                Löschen
              </Button>
            </div>
          )}
          <ShopPanel
            source={source}
            status={status?.find(s => s.source === source.id)}
            feeText={feeDraft[source.id] ?? ''}
            orderText={feeDraft[orderFeeKey(source.id)] ?? ''}
            edit={edit}
            editFee={editFee}
          />
        </TabPanel>
      ))}
      {error && !deleting && (
        <p className="hint bad" role="alert">
          {error}
        </p>
      )}
      {needsReload && (
        <Button disabled={settingsSaving} onClick={() => void reload()}>
          Shop-Liste neu laden
        </Button>
      )}
      {editor && (
        <Suspense fallback={<p>Shop-Dialog wird geladen …</p>}>
          <CustomShopEditor
            shop={editor === 'new' ? undefined : editor}
            countries={settings.countries}
            onClose={() => setEditor(null)}
            onSaved={async id => {
              await reload(id);
              setEditor(null);
            }}
          />
        </Suspense>
      )}
      {deleting && (
        <ConfirmDialog
          open
          danger
          title="Key-Shop löschen"
          confirmLabel="Shop löschen"
          busy={waiting}
          onCancel={() => {
            setDeleting(null);
            setError('');
          }}
          onConfirm={() => void remove()}
        >
          <p>
            „{deleting.name}“ mit {deleting.assignments} Zuordnungen und den gespeicherten Preisen löschen?
          </p>
          <p>Warenkorbeinträge mit fester Auswahl dieses Shops werden entfernt. Deine Wünsche bleiben auf der Wunschliste.</p>
          {error && (
            <p className="hint bad" role="alert">
              {error}
            </p>
          )}
        </ConfirmDialog>
      )}
    </SettingsPanel>
  );
}

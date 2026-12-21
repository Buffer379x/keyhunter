import { useCallback, useEffect, useRef, useState } from 'react';
import { api } from '../../api';
import type { Settings, SourceSettings } from '../../api';
import { formatFeePercent, formatOrderFee, parseFeePercent, parseOrderFee } from '../../fees';

type SaveState = 'clean' | 'dirty' | 'saving' | 'error';
import { shopTitle } from '../shop-names';
const feeError = (id: string) => `${shopTitle(id)}: Gebühren bitte als Zahl von 0 bis 100 mit höchstens zwei Nachkommastellen eingeben.`;
const orderFeeError = (id: string) => `${shopTitle(id)}: Gebühr je Bestellung bitte als Betrag von 0 bis 100 € eingeben oder leer lassen.`;
/** Key of the text of a shop's fixed fee per order (1.6.0) in the fee draft; the percentage has the plain id. */
export const orderFeeKey = (id: string) => `${id}#order`;
const feeDrafts = (data: Settings): Record<string, string> =>
  Object.fromEntries(
    data.sources.flatMap(source => [
      [source.id, formatFeePercent(source.fee_basis_points)],
      [orderFeeKey(source.id), formatOrderFee(source.order_fee_cents)],
    ]),
  );

/**
 * Settings that the owner saves by hand (0.6.5).
 * - edit(update) and editFee(id, text) change only the draft; nothing is sent.
 * - save() sends the draft (fees are checked first), discard() returns to the last saved state.
 * - A change made while saving is kept: the draft stays dirty with it.
 * `saved` is the last state the server confirmed; every other page reads only that.
 */
export function useSettingsDraft({ onSaved }: { onSaved: (saved: Settings) => void }) {
  const [settings, setSettingsState] = useState<Settings | null>(null);
  const [saved, setSavedState] = useState<Settings | null>(null);
  const [feeDraft, setFeeDraft] = useState<Record<string, string>>({});
  const [state, setState] = useState<SaveState>('clean');
  const [error, setError] = useState('');
  const draft = useRef<Settings | null>(null);
  const base = useRef<Settings | null>(null);
  const fees = useRef<Record<string, string>>({});
  const version = useRef(0);
  const savedVersion = useRef(0);
  const latest = useRef({ onSaved });
  latest.current = { onSaved };

  const adopt = useCallback((data: Settings) => {
    draft.current = data;
    base.current = data;
    fees.current = feeDrafts(data);
    setSettingsState(data);
    setFeeDraft(fees.current);
    setSavedState(data);
  }, []);
  /** Take the server state as it is (after sign-in, or after adding or removing a shop). Drops unsaved edits. */
  const reset = useCallback(
    (data: Settings) => {
      version.current = savedVersion.current = 0;
      adopt(data);
      setState('clean');
      setError('');
    },
    [adopt],
  );
  /** Shop management updates the source list without discarding unrelated drafts. */
  const syncSources = useCallback(
    (data: Settings) => {
      if (!draft.current || version.current === savedVersion.current) {
        reset(data);
        return;
      }
      const previous = draft.current.sources;
      const sources = data.sources.map(source => {
        const current = previous.find(row => row.id === source.id);
        const old = base.current?.sources.find(row => row.id === source.id);
        if (!old || !current) return source;
        const pick = <K extends keyof SourceSettings>(key: K) => (current[key] !== old[key] ? current[key] : source[key]);
        return {
          ...source,
          enabled: pick('enabled'),
          poll_interval_seconds: pick('poll_interval_seconds'),
          daily_jobs: pick('daily_jobs'),
          fee_estimation_enabled: pick('fee_estimation_enabled'),
        };
      });
      const newFees = feeDrafts(data);
      const oldFees = base.current ? feeDrafts(base.current) : {};
      fees.current = Object.fromEntries(
        Object.keys(newFees).map(key => {
          const text = fees.current[key];
          return [key, text !== undefined && text !== oldFees[key] ? text : newFees[key]];
        }),
      );
      draft.current = { ...draft.current, sources };
      base.current = data;
      setSettingsState(draft.current);
      setSavedState(data);
      setFeeDraft(fees.current);
    },
    [reset],
  );
  const touch = useCallback(() => {
    version.current += 1;
    setState('dirty');
    setError('');
  }, []);

  const edit = useCallback(
    (update: (current: Settings) => Settings) => {
      if (!draft.current) return;
      draft.current = update(draft.current);
      setSettingsState(draft.current);
      touch();
    },
    [touch],
  );
  const editFee = useCallback(
    (id: string, text: string) => {
      fees.current = { ...fees.current, [id]: text };
      setFeeDraft(fees.current);
      touch();
    },
    [touch],
  );

  const failed = useCallback((e: unknown) => {
    setError(e instanceof Error ? e.message : 'Einstellungen konnten nicht gespeichert werden.');
    setState('error');
  }, []);

  /** Sends the draft. Returns false when a fee is invalid or the server refused it. */
  const save = useCallback(async (): Promise<boolean> => {
    const snapshot = draft.current;
    const sentVersion = version.current;
    if (!snapshot || sentVersion === savedVersion.current) return true;
    const sources = [];
    for (const source of snapshot.sources) {
      const active = source.kind === 'shop' && source.enabled && source.fee_estimation_enabled;
      const value = active ? parseFeePercent(fees.current[source.id] ?? '') : source.fee_basis_points;
      const order = active ? parseOrderFee(fees.current[orderFeeKey(source.id)] ?? '') : source.order_fee_cents;
      if (value === null) {
        setError(feeError(source.id));
        setState('error');
        return false;
      }
      if (active && order === undefined) {
        setError(orderFeeError(source.id));
        setState('error');
        return false;
      }
      sources.push({ ...source, fee_basis_points: value, order_fee_cents: order });
    }
    setState('saving');
    setError('');
    try {
      const result = await api<Settings>('/settings', 'PUT', { ...snapshot, sources });
      savedVersion.current = sentVersion;
      base.current = result;
      setSavedState(result);
      if (version.current === sentVersion) {
        adopt(result);
        setState('clean');
      } else setState('dirty');
      latest.current.onSaved(result);
      return true;
    } catch (e) {
      failed(e);
      return false;
    }
  }, [adopt, failed]);

  const discard = useCallback(() => {
    if (!base.current) return;
    version.current = savedVersion.current;
    adopt(base.current);
    setState('clean');
    setError('');
  }, [adopt]);

  const dirty = state !== 'clean';
  // Warn when the tab is closed with unsaved changes; nothing is saved without the button.
  useEffect(() => {
    if (!dirty) return;
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault();
    };
    window.addEventListener('beforeunload', warn);
    return () => window.removeEventListener('beforeunload', warn);
  }, [dirty]);

  return { settings, saved, feeDraft, state, error, dirty, edit, editFee, save, discard, reset, syncSources };
}

export type SettingsDraft = ReturnType<typeof useSettingsDraft>;

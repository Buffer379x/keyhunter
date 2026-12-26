import { useId, useState } from 'react';
import { Button, Help, Icon, Label, Pill } from '../components';
import { BADGE_POLL_MS } from '../poll';
import { relativeTime } from '../time';
import { usePolled } from '../usePolled';
import { askForCheck } from './check-now';
import { asked, checkWaits, checkWhat, checkWhen, lively, planLine } from './check-plan';
import type { CheckPlan } from './check-plan';
import { dateTime } from './price-format';

/**
 * The line below the head of a game (1.6.3): when its next check is expected, "Jetzt prüfen", and on request the table of
 * all its checks. It waits for the offers (`ready`), and `restart` holds what changes the plan (a new price, a pause, a priority); `onAsked` reads the offers anew.
 */
export default function NextCheck({ id, ready, restart, onAsked }: { id: string; ready: boolean; restart: readonly unknown[]; onAsked: () => void }) {
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const tableId = useId();
  const plan = usePolled<CheckPlan>(ready ? `/wishlist/${encodeURIComponent(id)}/checks` : null, {
    every: BADGE_POLL_MS,
    fastWhen: lively,
    retry: 10_000,
    restart,
  });
  const line = plan && planLine(plan);
  const waiting = asked(plan).length > 0;

  async function check() {
    setBusy(true);
    if (await askForCheck(id)) onAsked();
    setBusy(false);
  }

  return (
    <div className="next-check">
      <div className="next-check-line">
        <Icon name="clock" />
        <p>
          <Label>Nächste Prüfung</Label>
          <b title={line?.at ? dateTime(line.at) : undefined}>{line ? line.when : '…'}</b>
          {line?.what && <span>{line.what}</span>}
          {line && <span className="muted">{line.last}</span>}
        </p>
        <Help label="Hilfe zur nächsten Prüfung">
          <span>Die Zeit ist eine Schätzung aus Fälligkeit, Warteschlange, Tagesbudget und Pausen der Shops.</span>
          <span>
            „Jetzt prüfen“ stellt alle Abfragen dieses Spiels ganz nach vorne, auch wenn es pausiert ist. Sie zählen zum Tagesbudget. Was in den letzten 15
            Minuten geprüft wurde, wird ausgelassen.
          </span>
        </Help>
        <span className="next-check-actions">
          {!!plan?.checks.length && (
            <Button size="sm" variant="ghost" aria-expanded={open} aria-controls={tableId} onClick={() => setOpen(!open)}>
              {open ? 'Termine ausblenden' : `Alle Termine (${plan.checks.length})`}
            </Button>
          )}
          <Button size="sm" loading={busy} disabled={waiting} onClick={() => void check()}>
            {!busy && <Icon name="refresh" />}
            {waiting ? 'Angefordert' : 'Jetzt prüfen'}
          </Button>
        </span>
      </div>
      {plan && open && plan.checks.length > 0 && (
        <div id={tableId} className="table-wrap next-check-table" tabIndex={0} role="region" aria-label="Termine der Abfragen">
          <table aria-label="Termine der Abfragen dieses Spiels">
            <thead>
              <tr>
                <th>Wann</th>
                <th>Shop</th>
                <th>Was</th>
                <th>Zuletzt</th>
              </tr>
            </thead>
            <tbody>
              {plan.checks.map(check => (
                <tr key={check.id}>
                  <td>
                    <span className="mono" title={check.at ? dateTime(check.at) : undefined}>
                      {checkWhen(check, plan.now)}
                    </span>{' '}
                    {check.requested && !check.hold && <Pill tone="hot">angefordert</Pill>}
                    {checkWaits(check) && <small className="muted">{checkWaits(check)}</small>}
                  </td>
                  <td>{check.name}</td>
                  <td>{checkWhat(check)}</td>
                  <td className="muted" title={check.checked_at ? dateTime(check.checked_at) : undefined}>
                    {check.checked_at ? relativeTime(check.checked_at, plan.now * 1000) : 'noch nie'}
                    {check.last_error && <small>ohne Ergebnis</small>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

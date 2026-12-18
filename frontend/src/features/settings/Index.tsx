import IgdbAccess from '../IgdbAccess';
import type { Settings } from '../../api';
import { Help, Switch } from '../../components';
import { SettingsPanel } from './parts';
import type { SettingsDraft } from './draft';

export default function Index({
  settings,
  edit,
  igdbState,
  igdbConfigured,
  onChanged,
}: {
  settings: Settings;
  edit: SettingsDraft['edit'];
  igdbState: string | undefined;
  igdbConfigured: boolean | undefined;
  onChanged: () => void;
}) {
  const igdb = settings.sources.find(s => s.id === 'igdb');
  return (
    <>
      <IgdbAccess
        state={igdbState}
        configured={igdbConfigured}
        enabled={igdb?.enabled ?? true}
        onEnabledChange={enabled => edit(current => ({ ...current, sources: current.sources.map(s => (s.id === 'igdb' ? { ...s, enabled } : s)) }))}
        onChanged={onChanged}
      />
      <SettingsPanel
        title="Editionen vergleichen"
        titleId="editions-title"
        aside={
          <Help label="Hilfe zum Editionsvergleich">
            <span>
              Zu jedem Spiel der Wunschliste beobachtet KeyHunter auch die anderen Editionen und zeigt im Reiter „Editionen“ ihre Preise und die offiziellen
              Inhalte von Microsoft / Xbox.
            </span>
            <span>
              Aus: Der Reiter entfällt, und für andere Editionen laufen keine Abrufe mehr. Das lässt mehr vom Tagesbudget für deine gemerkten Spiele. Deine
              gemerkte Edition wird weiter geprüft, bisherige Preise der anderen bleiben gespeichert.
            </span>
          </Help>
        }
      >
        <div className="form-grid">
          <Switch checked={settings.editions_enabled !== false} onChange={on => edit(current => ({ ...current, editions_enabled: on }))}>
            Andere Editionen beobachten und vergleichen
          </Switch>
        </div>
      </SettingsPanel>
    </>
  );
}

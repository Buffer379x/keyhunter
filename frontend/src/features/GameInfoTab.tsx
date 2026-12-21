import { useEffect, useState } from 'react';
import type { ReactNode } from 'react';
import { api, sessionEnded } from '../api';
import type { CatalogGame, GameInfo, WishlistItem } from '../api';
import { Button, Icon, Inset, Label, Notice, Panel, PanelHead } from '../components';
import { kindName, platformName } from './catalog-ui';
import { genreName, linkName, modeName, themeName } from './game-info';

const longDate = (seconds: number, timeZone?: string) => new Intl.DateTimeFormat('de-DE', { dateStyle: 'long', timeZone }).format(seconds * 1000);

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt>{label}</dt>
      <dd>{children}</dd>
    </>
  );
}
function Score({ label, value }: { label: string; value: GameInfo['critics'] }) {
  if (!value) return null;
  return (
    <div className="info-score">
      <Label>{label}</Label>
      <span>
        <b>{value.score}</b> von 100
      </span>
      <small>{value.count === 1 ? '1 Wertung' : `${value.count.toLocaleString('de-DE')} Wertungen`}</small>
    </div>
  );
}

/**
 * Info (1.6.0): what IGDB knows about the game, with its description; both stood on the tab Zuordnungen before, without the
 * facts. Ratings, genres, companies and links are read only here (`GET /catalog/games/{id}`). What is unknown is left out.
 */
export default function GameInfoTab({ item, game: saved }: { item: WishlistItem; game: CatalogGame | null }) {
  const id = saved?.igdb_id ?? null;
  const [read, setRead] = useState<{ id: number; game: (CatalogGame & { info?: GameInfo | null }) | null; error: string } | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    if (id === null) return;
    const controller = new AbortController();
    setRead(null);
    void api<CatalogGame & { info?: GameInfo | null }>(`/catalog/games/${id}?platform=${item.platform_id}`, 'GET', undefined, controller.signal)
      .then(answer => setRead({ id, game: answer, error: '' }))
      .catch((e: unknown) => {
        if (controller.signal.aborted || sessionEnded(e)) return;
        setRead({ id, game: null, error: e instanceof Error ? e.message : 'Die Spieldaten konnten nicht geladen werden.' });
      });
    return () => controller.abort();
  }, [id, item.platform_id, attempt]);
  const current = read?.id === id ? read : null;
  // The answer is newer than the game the list was loaded with; that one serves until then and when the read fails.
  const game = current?.game ?? saved;
  const info = current?.game?.info ?? null;
  const list = (label: string, values: string[] | undefined) => (values?.length ? <Fact label={label}>{values.join(', ')}</Fact> : null);
  // One company in both roles needs one line.
  const same = !!info && info.developers.length > 0 && info.developers.join() === info.publishers.join();
  return (
    <div className="game-info">
      <Panel aria-labelledby="info-title">
        <PanelHead>
          <Label id="info-title">Über das Spiel</Label>
        </PanelHead>
        <Inset>
          {(info?.critics || info?.users) && (
            <div className="info-scores">
              <Score label="Kritiker" value={info.critics} />
              <Score label="Nutzer" value={info.users} />
            </div>
          )}
          {game?.summary ? (
            <p className="about">{game.summary}</p>
          ) : (
            <p className="muted">{game ? 'IGDB hat keine Beschreibung.' : 'Manueller Titel: Dafür gibt es keine Spieldaten von IGDB.'}</p>
          )}
          {info && info.links.length > 0 && (
            <ul className="info-links" aria-label="Links">
              {info.links.map(link => (
                <li key={link.url}>
                  <a href={link.url} target="_blank" rel="noopener noreferrer">
                    {linkName(link.kind)}
                    <Icon name="ext" size={12} />
                  </a>
                </li>
              ))}
            </ul>
          )}
        </Inset>
      </Panel>
      <Panel aria-labelledby="facts-title">
        <PanelHead>
          <Label id="facts-title">Fakten</Label>
        </PanelHead>
        <Inset>
          {id !== null && !current && (
            <p role="status" className="muted">
              Spieldaten werden geladen …
            </p>
          )}
          {current?.error && (
            <Notice error>
              {current.error}
              <Button size="sm" onClick={() => setAttempt(n => n + 1)}>
                Erneut laden
              </Button>
            </Notice>
          )}
          <dl className="info-facts">
            {list('Genres', info?.genres.map(genreName))}
            {list('Themen', info?.themes.map(themeName))}
            {list('Spielmodi', info?.modes.map(modeName))}
            {same ? (
              list('Entwickler und Publisher', info.developers)
            ) : (
              <>
                {list('Entwickler', info?.developers)}
                {list('Publisher', info?.publishers)}
              </>
            )}
            {game?.first_release_date ? <Fact label="Erschienen">{longDate(game.first_release_date, 'UTC')}</Fact> : null}
            {info && info.age_ratings.length > 0 && <Fact label="Altersfreigabe">{info.age_ratings.join(' · ')}</Fact>}
            {list('Spielreihe', info?.series)}
            <Fact label="Plattformen">{game?.platforms.map(platform => platform.name).join(', ') || platformName(item.platform_id)}</Fact>
            {game && <Fact label="Typ">{kindName(game)}</Fact>}
            {list('Auch bekannt als', game?.aliases)}
            <Fact label="Auf der Wunschliste seit">{longDate(item.created_at)}</Fact>
            {game && (
              <Fact label="Spieldaten">
                {game.slug ? (
                  <a href={`https://www.igdb.com/games/${game.slug}`} target="_blank" rel="noopener noreferrer">
                    IGDB · {game.igdb_id}
                    <Icon name="ext" size={12} />
                  </a>
                ) : (
                  `IGDB · ${game.igdb_id}`
                )}
              </Fact>
            )}
          </dl>
        </Inset>
      </Panel>
    </div>
  );
}

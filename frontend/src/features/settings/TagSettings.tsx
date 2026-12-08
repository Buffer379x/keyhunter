import { useCallback, useEffect, useState } from 'react';
import type { FormEvent } from 'react';
import { api, TAG_COLORS, TAGS_CHANGED } from '../../api';
import type { Tag, TagColor } from '../../api';
import { Button, ConfirmDialog, Help, Icon, IconButton, TagChip } from '../../components';
import { notify, notifyError } from '../../notify';
import { SettingsPanel } from './parts';

const colorNames: Record<TagColor, string> = {
  blue: 'Blau',
  teal: 'Türkis',
  green: 'Grün',
  yellow: 'Gelb',
  orange: 'Orange',
  pink: 'Rosa',
  purple: 'Lila',
  grey: 'Grau',
};
const games = (count: number) => (count === 1 ? '1 Spiel' : `${count} Spiele`);

/** One tag: its name (renamed on Enter or when the field is left), its colour, the games carrying it and delete. */
function TagRow({ tag, onChanged, onDelete }: { tag: Tag; onChanged: () => void; onDelete: (tag: Tag) => void }) {
  const [name, setName] = useState(tag.name);
  const [busy, setBusy] = useState(false);
  useEffect(() => setName(tag.name), [tag.name]);
  async function save(next: { name?: string; color?: TagColor }) {
    const clean = (next.name ?? tag.name).split(/\s+/).filter(Boolean).join(' ');
    if (!clean) {
      setName(tag.name);
      return;
    }
    if (clean === tag.name && (next.color ?? tag.color) === tag.color) return;
    setBusy(true);
    try {
      await api(`/tags/${tag.id}`, 'PUT', { name: clean, color: next.color ?? tag.color });
      window.dispatchEvent(new Event(TAGS_CHANGED));
      onChanged();
    } catch (error) {
      setName(tag.name);
      notifyError(error);
    } finally {
      setBusy(false);
    }
  }
  return (
    <li className="tag-row">
      <TagChip tag={{ ...tag, name: name || tag.name }} />
      <input
        type="text"
        aria-label={`Name des Tags ${tag.name}`}
        maxLength={30}
        value={name}
        disabled={busy}
        onChange={event => setName(event.target.value)}
        onBlur={() => void save({ name })}
        onKeyDown={event => {
          if (event.key === 'Enter') void save({ name });
          if (event.key === 'Escape') setName(tag.name);
        }}
      />
      <span className="tag-colors" role="group" aria-label={`Farbe des Tags ${tag.name}`}>
        {TAG_COLORS.map(color => (
          <button
            key={color}
            type="button"
            className={`swatch tag-${color}`}
            aria-pressed={tag.color === color}
            aria-label={colorNames[color]}
            title={colorNames[color]}
            disabled={busy}
            onClick={() => void save({ color })}
          />
        ))}
      </span>
      <span className="muted tag-games">{games(tag.count)}</span>
      <IconButton label={`Tag ${tag.name} löschen`} onClick={() => onDelete(tag)}>
        <Icon name="trash" />
      </IconButton>
    </li>
  );
}

/**
 * Own tags (1.3.0): every tag with its games, renamed, recoloured, deleted or created here; the game page gives them
 * to a game. These changes apply at once, without "Speichern".
 */
export default function TagSettings() {
  const [tags, setTags] = useState<Tag[] | null>(null);
  const [name, setName] = useState('');
  const [creating, setCreating] = useState(false);
  const [deleting, setDeleting] = useState<Tag | null>(null);
  const [busy, setBusy] = useState(false);
  const load = useCallback(() => {
    api<Tag[]>('/tags').then(setTags, error => {
      setTags([]);
      notifyError(error);
    });
  }, []);
  useEffect(() => {
    load();
    window.addEventListener(TAGS_CHANGED, load);
    return () => window.removeEventListener(TAGS_CHANGED, load);
  }, [load]);
  async function create(event: FormEvent) {
    event.preventDefault();
    if (!name.trim()) return;
    setCreating(true);
    try {
      await api('/tags', 'POST', { name });
      setName('');
      window.dispatchEvent(new Event(TAGS_CHANGED));
    } catch (error) {
      notifyError(error);
    } finally {
      setCreating(false);
    }
  }
  async function remove() {
    if (!deleting) return;
    setBusy(true);
    try {
      await api(`/tags/${deleting.id}`, 'DELETE');
      notify(`Tag „${deleting.name}“ gelöscht.`);
      setDeleting(null);
      window.dispatchEvent(new Event(TAGS_CHANGED));
    } catch (error) {
      notifyError(error);
    } finally {
      setBusy(false);
    }
  }
  return (
    <SettingsPanel
      title="Tags"
      titleId="general-tags-title"
      aside={
        <Help label="Hilfe zu Tags">
          <span>
            Eigene Tags vergibst du auf der Spieleseite über „Tags“ neben „Priorität“. Die Wunschliste zeigt sie unter jedem Spiel und filtert danach.
          </span>
          <span>Hier benennst du Tags um, gibst ihnen eine Farbe oder löschst sie. Das gilt sofort, ohne Speichern.</span>
        </Help>
      }
    >
      <div className="tag-settings">
        {tags === null ? (
          <p className="muted" role="status">
            Tags werden geladen …
          </p>
        ) : tags.length === 0 ? (
          <p className="muted">Noch keine Tags. Lege hier einen an oder vergib ihn auf der Spieleseite.</p>
        ) : (
          <ul className="tag-rows">
            {tags.map(tag => (
              <TagRow key={tag.id} tag={tag} onChanged={load} onDelete={setDeleting} />
            ))}
          </ul>
        )}
        <form className="tag-create" onSubmit={event => void create(event)}>
          <input type="text" aria-label="Neuer Tag" placeholder="Neuer Tag …" maxLength={30} value={name} onChange={event => setName(event.target.value)} />
          <Button type="submit" size="sm" loading={creating} disabled={!name.trim()}>
            <Icon name="plus" />
            Anlegen
          </Button>
        </form>
      </div>
      <ConfirmDialog
        open={!!deleting}
        title="Tag löschen?"
        confirmLabel="Löschen"
        danger
        busy={busy}
        onCancel={() => setDeleting(null)}
        onConfirm={() => void remove()}
      >
        {deleting && (
          <p>
            „{deleting.name}“ wird gelöscht{deleting.count ? ` und von ${games(deleting.count)} entfernt` : ''}. Die Spiele selbst bleiben.
          </p>
        )}
      </ConfirmDialog>
    </SettingsPanel>
  );
}

import { useEffect, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { api, TAGS_CHANGED } from '../api';
import type { Tag, TagRef } from '../api';
import { Button, Icon, TagChip } from '../components';
import Popover from './Popover';

/** Tags of one game at most (the server refuses more). */
const TAGS_PER_WISH = 10;

/** A change of a game's tags: new names, existing tags by id, tags to take off by id. */
export type TagChange = { add?: string[]; add_ids?: number[]; remove?: number[] };

/**
 * "Tags" among the actions of the game page (1.3.1, next to the priority): a box with every existing tag to tick or untick,
 * and a field whose name becomes a new tag (its colour comes from the palette, the settings change it). The head of the page
 * shows the game's tags in the size of the pills. One change at a time, also across closing and opening the box, so an
 * older answer never overwrites a newer one.
 */
export default function TagEditor({ tags, onSave }: { tags: TagRef[]; onSave: (change: TagChange) => Promise<boolean> }) {
  const [busy, setBusy] = useState(false);
  // The tick the owner just set, shown until the server answers (taken back when it refuses).
  const [ticking, setTicking] = useState<{ id: number; on: boolean } | null>(null);
  const saving = useRef(false);
  async function save(change: TagChange) {
    if (saving.current) return false;
    saving.current = true;
    setBusy(true);
    try {
      return await onSave(change);
    } finally {
      saving.current = false;
      setBusy(false);
      setTicking(null);
    }
  }
  function tick(tag: TagRef, on: boolean) {
    if (saving.current) return;
    setTicking({ id: tag.id, on });
    void save(on ? { add_ids: [tag.id] } : { remove: [tag.id] });
  }
  return (
    <Popover
      align="end"
      triggerLabel={tags.length ? `Tags, ${tags.length} vergeben` : 'Tags'}
      triggerClassName="btn"
      panelClassName="tag-menu"
      trigger={
        <>
          <Icon name="tag" />
          Tags
        </>
      }
    >
      {() => <TagMenu tags={tags} busy={busy} ticking={ticking} onTick={tick} onSave={save} />}
    </Popover>
  );
}

function TagMenu({
  tags,
  busy,
  ticking,
  onTick,
  onSave,
}: {
  tags: TagRef[];
  busy: boolean;
  ticking: { id: number; on: boolean } | null;
  onTick: (tag: TagRef, on: boolean) => void;
  onSave: (change: TagChange) => Promise<boolean>;
}) {
  const [known, setKnown] = useState<Tag[] | null>(null);
  const [name, setName] = useState('');
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    let alive = true;
    const load = () =>
      api<Tag[]>('/tags').then(
        all => alive && setKnown(all),
        () => alive && setKnown(current => current ?? []),
      );
    void load();
    window.addEventListener(TAGS_CHANGED, load);
    return () => {
      alive = false;
      window.removeEventListener(TAGS_CHANGED, load);
    };
  }, []);
  useEffect(() => {
    if (known && known.length === 0) input.current?.focus();
  }, [known]);

  async function create(event: FormEvent) {
    event.preventDefault();
    const clean = name.split(/\s+/).filter(Boolean).join(' ');
    if (!clean || busy) return;
    if (tags.some(tag => tag.name.toLowerCase() === clean.toLowerCase())) {
      setName('');
      return;
    }
    if (await onSave({ add: [clean] })) setName('');
  }
  const full = tags.length >= TAGS_PER_WISH;
  // Every tag that exists, plus the game's own ones the list has not loaded yet; by name.
  const all = [...(known ?? []), ...tags.filter(own => !known?.some(tag => tag.id === own.id))].sort((a, b) =>
    a.name.localeCompare(b.name, 'de', { sensitivity: 'base' }),
  );

  // While a change is saved the boxes and the field stay focusable (a disabled control would drop the focus and with it
  // Escape); a further change waits until the answer is there.
  return (
    <>
      <span className="label pause-menu-head">Tags dieses Spiels</span>
      {all.length > 0 && (
        <div className="tag-menu-list" aria-busy={busy}>
          {all.map(tag => {
            const own = tags.some(mine => mine.id === tag.id);
            const on = ticking?.id === tag.id ? ticking.on : own;
            return (
              <label key={tag.id} className="tag-menu-item">
                <input type="checkbox" checked={on} disabled={!on && full} onChange={() => onTick(tag, !own)} />
                <TagChip tag={tag} />
              </label>
            );
          })}
        </div>
      )}
      <form className="tag-menu-new" onSubmit={event => void create(event)}>
        <input
          ref={input}
          type="text"
          aria-label="Neuer Tag"
          placeholder={full ? 'Höchstens 10 Tags' : 'Neuer Tag …'}
          maxLength={30}
          value={name}
          readOnly={busy || full}
          aria-disabled={full || undefined}
          onChange={event => setName(event.target.value)}
        />
        <Button type="submit" size="sm" disabled={full || !name.trim()}>
          <Icon name="plus" />
          Anlegen
        </Button>
      </form>
      {full && <p className="menu-note">Ein Spiel hat höchstens 10 Tags.</p>}
    </>
  );
}

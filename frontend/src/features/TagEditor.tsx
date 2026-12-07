import { useEffect, useId, useRef, useState } from 'react';
import type { FormEvent } from 'react';
import { api, TAGS_CHANGED } from '../api';
import type { Tag, TagRef } from '../api';
import { Button, Icon, TagChip } from '../components';

/** Tags of one game at most (the server refuses more). */
const TAGS_PER_WISH = 10;

/**
 * The own tags of a game on its page (1.3.0): each with a × to take it off, and "Tag" opens a field with the existing
 * tags as suggestions; a new name becomes a new tag (its colour comes from the palette, the settings change it).
 */
export default function TagEditor({ tags, onSave }: { tags: TagRef[]; onSave: (change: { add?: string[]; remove?: number[] }) => Promise<boolean> }) {
  const [adding, setAdding] = useState(false);
  const [name, setName] = useState('');
  const [busy, setBusy] = useState(false);
  const [known, setKnown] = useState<Tag[]>([]);
  const input = useRef<HTMLInputElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const listId = useId();
  useEffect(() => {
    if (!adding) return;
    let alive = true;
    api<Tag[]>('/tags')
      .then(all => alive && setKnown(all))
      .catch(() => {
        /* Suggestions only; a new name still works. */
      });
    input.current?.focus();
    return () => {
      alive = false;
    };
  }, [adding]);
  useEffect(() => {
    const reload = () => adding && api<Tag[]>('/tags').then(setKnown, () => undefined);
    window.addEventListener(TAGS_CHANGED, reload);
    return () => window.removeEventListener(TAGS_CHANGED, reload);
  }, [adding]);

  async function save(change: { add?: string[]; remove?: number[] }) {
    setBusy(true);
    const ok = await onSave(change);
    setBusy(false);
    return ok;
  }
  async function add(event: FormEvent) {
    event.preventDefault();
    const clean = name.split(/\s+/).filter(Boolean).join(' ');
    if (!clean) return;
    if (tags.some(tag => tag.name.toLowerCase() === clean.toLowerCase())) {
      setName('');
      return;
    }
    if (await save({ add: [clean] })) {
      setName('');
      input.current?.focus();
    }
  }
  function close() {
    setAdding(false);
    setName('');
    window.setTimeout(() => opener.current?.focus());
  }
  const full = tags.length >= TAGS_PER_WISH;
  const suggestions = known.filter(tag => !tags.some(own => own.id === tag.id));

  return (
    <div className="tag-editor" role="group" aria-label="Tags">
      {tags.map(tag => (
        <TagChip key={tag.id} tag={tag} disabled={busy} onRemove={() => void save({ remove: [tag.id] })} />
      ))}
      {adding ? (
        <form className="tag-add" onSubmit={event => void add(event)}>
          <input
            ref={input}
            type="text"
            aria-label="Tag hinzufügen"
            placeholder={full ? 'Höchstens 10 Tags' : 'Tag eingeben …'}
            list={listId}
            maxLength={30}
            value={name}
            disabled={busy || full}
            onChange={event => setName(event.target.value)}
            onKeyDown={event => {
              if (event.key === 'Escape') {
                event.stopPropagation();
                close();
              }
            }}
          />
          <datalist id={listId}>
            {suggestions.map(tag => (
              <option key={tag.id} value={tag.name} />
            ))}
          </datalist>
          <Button type="submit" size="sm" disabled={busy || full || !name.trim()}>
            Hinzufügen
          </Button>
          <Button size="sm" variant="ghost" onClick={close}>
            Fertig
          </Button>
        </form>
      ) : (
        <button ref={opener} type="button" className="tag-open" disabled={full} onClick={() => setAdding(true)} title={full ? 'Höchstens 10 Tags' : undefined}>
          <Icon name="tag" size={13} />
          {tags.length ? 'Tag' : 'Tag hinzufügen'}
        </button>
      )}
    </div>
  );
}

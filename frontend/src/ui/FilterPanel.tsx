import { useId, useLayoutEffect, useRef, useState } from 'react';
import type { ReactNode } from 'react';
import type { TagColor } from '../api';
import { Button, IconButton } from './Button';
import { Icon } from './Icon';
import '../styles/filter-panel.css';

type Choice = string | number;
interface Option<T extends Choice> {
  value: T;
  label: string;
  color?: TagColor;
  count?: number;
  detail?: string;
}
interface ActiveFilter {
  id: string;
  label: string;
  color?: TagColor;
  remove: () => void;
}

function Dot({ color }: { color: TagColor }) {
  return <span className={`filter-dot tag-${color}`} />;
}

/** Shared live filters (1.5.0). The native modal makes the rest of the app inert, including shell shortcuts. */
export function FilterPanel({
  page,
  title = 'Filter',
  chips,
  results,
  reset,
  children,
}: {
  page: string;
  title?: string;
  chips: ActiveFilter[];
  results: number;
  reset: () => void;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const dialog = useRef<HTMLDialogElement>(null);
  const first = useRef<HTMLButtonElement>(null);
  const last = useRef<HTMLButtonElement>(null);
  const heading = useId();
  const active = chips.length;
  useLayoutEffect(() => {
    if (open) {
      dialog.current?.showModal();
      first.current?.focus();
    }
  }, [open]);
  const close = () => {
    dialog.current?.close();
    setOpen(false);
    trigger.current?.focus({ preventScroll: true });
  };
  return (
    <>
      <Button
        ref={trigger}
        className={`filter-trigger${active ? ' on' : ''}`}
        aria-haspopup="dialog"
        aria-label={active ? `Filter, ${active} aktiv` : 'Filter'}
        aria-expanded={open}
        onClick={() => setOpen(true)}
      >
        <Icon name="sliders" /> Filter
        {/* The space keeps the visible text "Filter 1" inside the accessible name "Filter, 1 aktiv" (axe label-content-name-mismatch). */}
        {active > 0 && (
          <>
            {' '}
            <span className="filter-badge">{active}</span>
          </>
        )}
      </Button>
      {chips.map(chip => (
        <span className="filter-chip" key={chip.id}>
          {chip.color && <Dot color={chip.color} />}
          <span>{chip.label}</span>
          <IconButton
            label={`${chip.label} entfernen`}
            variant="ghost"
            onClick={() => {
              chip.remove();
              trigger.current?.focus();
            }}
          >
            <Icon name="x" size={13} />
          </IconButton>
        </span>
      ))}
      {active > 0 && (
        <button
          type="button"
          className="text-button"
          onClick={() => {
            reset();
            trigger.current?.focus();
          }}
        >
          Alle zurücksetzen
        </button>
      )}
      {open && (
        <dialog
          ref={dialog}
          className="filter-panel"
          aria-modal="true"
          aria-labelledby={heading}
          onCancel={event => {
            event.preventDefault();
            close();
          }}
          onClick={event => {
            if (event.target === event.currentTarget && event.clientX < event.currentTarget.getBoundingClientRect().left) close();
          }}
          onKeyDown={event => {
            if (event.key === 'Escape') event.stopPropagation();
            if (event.key !== 'Tab') return;
            const [from, to] = event.shiftKey ? [first, last] : [last, first];
            if (event.target === from.current) {
              event.preventDefault();
              to.current?.focus();
            }
          }}
        >
          <header>
            <div>
              <h2 id={heading}>{title}</h2>
              <span className="muted">
                {page} · {active} aktiv
              </span>
            </div>
            <IconButton ref={first} label="Filter schließen" variant="ghost" onClick={close}>
              <Icon name="x" />
            </IconButton>
          </header>
          <div className="filter-body">{children}</div>
          <footer>
            <Button variant="ghost" onClick={reset}>
              Zurücksetzen
            </Button>
            <Button ref={last} variant="primary" onClick={close} aria-live="polite">
              {results} {results === 1 ? 'Spiel' : 'Spiele'} anzeigen
            </Button>
          </footer>
        </dialog>
      )}
    </>
  );
}

export function FilterSection({
  title,
  kind,
  hint,
  children,
}: {
  title: string;
  kind: 'eine Auswahl' | 'mehrere' | 'Ein/Aus' | 'eine von zwei';
  hint?: string;
  children: ReactNode;
}) {
  return (
    <section className="filter-section">
      <div className="filter-heading">
        <h3 className="label soft">{title}</h3>
        <span>{kind}</span>
      </div>
      {hint && <p className="hint">{hint}</p>}
      {children}
    </section>
  );
}

type Selection<T extends Choice> = { options: Option<T>[]; chosen: T[]; onChange: (next: T[]) => void };

/** Derive removable chips from the same labels and selection as the checkbox rows. */
export function selectionChips<T extends Choice>(prefix: string, { options, chosen, onChange }: Selection<T>): ActiveFilter[] {
  return options
    .filter(option => chosen.includes(option.value))
    .map(({ value, label, color }) => ({
      id: `${prefix}-${value}`,
      label,
      color,
      remove: () => onChange(chosen.filter(id => id !== value)),
    }));
}

export function CheckList<T extends Choice>({ title, hint, options, chosen, onChange }: Selection<T> & { title: string; hint?: string }) {
  const group = useId();
  return (
    <FilterSection title={title} kind="mehrere" hint={hint}>
      <div role="group" aria-label={title}>
        {options.map(({ value, label, count, color }, index) => (
          <label key={value} className="filter-row">
            <input
              type="checkbox"
              aria-label={label}
              aria-describedby={`${group}-${index}`}
              checked={chosen.includes(value)}
              onChange={event => onChange(event.target.checked ? [...chosen, value] : chosen.filter(id => id !== value))}
            />
            {color && <Dot color={color} />}
            <span>{label}</span>
            <span className="mono" id={`${group}-${index}`}>
              {count}
            </span>
          </label>
        ))}
      </div>
    </FilterSection>
  );
}

interface RadioOptions<T extends string> {
  title: string;
  options: Option<T>[];
  value: T;
  onChange: (next: T) => void;
  segments?: boolean;
}

export function RadioList<T extends string>({ hint, children, ...options }: RadioOptions<T> & { hint?: string; children?: ReactNode }) {
  return (
    <FilterSection title={options.title} kind={options.segments ? 'eine von zwei' : 'eine Auswahl'} hint={hint}>
      <RadioGroup {...options} />
      {children}
    </FilterSection>
  );
}

export function RadioGroup<T extends string>({ title, options, value, onChange, segments }: RadioOptions<T>) {
  const name = useId();
  return (
    <div role="radiogroup" aria-label={title} className={segments ? 'filter-segments' : undefined}>
      {options.map(option => (
        <label key={option.value} className="filter-row">
          <input
            type="radio"
            name={name}
            aria-label={option.label}
            aria-describedby={option.count !== undefined ? `${name}-${option.value}` : undefined}
            checked={value === option.value}
            onChange={() => onChange(option.value)}
          />
          <span>
            {option.label}
            {option.detail && <small>{option.detail}</small>}
          </span>
          {option.count !== undefined && (
            <span className="mono" id={`${name}-${option.value}`}>
              {option.count}
            </span>
          )}
        </label>
      ))}
    </div>
  );
}

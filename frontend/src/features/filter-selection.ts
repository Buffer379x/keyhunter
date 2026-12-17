import { useState } from 'react';

/** 1.5.0 stores arrays. A former single priority or numeric platform id is a one-element selection. */
export function parseSelection<T extends string | number>(raw: string | null, valid: (value: unknown) => value is T): T[] {
  if (!raw || raw === 'all') return [];
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    // The radar used raw priority names. Ignore damaged array data.
    if (!/^[a-z]+$/.test(raw)) return [];
    value = raw;
  }
  return [...new Set((Array.isArray(value) ? value : [value]).filter(valid))];
}

export const numericId = (id: unknown): id is number => Number.isInteger(id);

export function useSelection<T extends string | number>(key: string, valid: (value: unknown) => value is T, onChange?: () => void) {
  const [values, setValues] = useState<T[]>(() => {
    try {
      return parseSelection(localStorage.getItem(key), valid);
    } catch {
      return [];
    }
  });
  const choose = (next: T[]) => {
    setValues(next);
    onChange?.();
    try {
      localStorage.setItem(key, JSON.stringify(next));
    } catch {
      /* Kept for this visit. */
    }
  };
  return [values, choose] as const;
}

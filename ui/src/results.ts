export interface ResultRow {
  id: string;
  title: string;
  detail?: string;
  shortcut?: string;
  alias?: string;
  layout?: 'command' | 'task' | 'search';
  generation?: number;
  icon?: { name: string; className?: string };
  marked?: boolean;
  disabled?: boolean;
}

// Undefined chooses the first available row. Null requires a fresh choice.
export type Selection = string | null | undefined;

export function selected<Row extends ResultRow>(rows: readonly Row[], selection: Selection) {
  return selection === undefined
    ? rows.find((row) => !row.disabled)
    : rows.find((row) => row.id === selection && !row.disabled);
}

export function keepSelection(
  previous: readonly ResultRow[],
  next: readonly ResultRow[],
  selection: Selection,
): Selection {
  const id = selected(previous, selection)?.id;
  if (id === undefined && selection === undefined) return undefined;
  return id !== undefined && selected(next, id) ? id : null;
}

export function moveSelection(
  rows: readonly ResultRow[],
  selection: Selection,
  step: 1 | -1,
): Selection {
  const available = rows.filter((row) => !row.disabled);
  if (!available.length) return selection;
  const id = selected(available, selection)?.id;
  const index = available.findIndex((row) => row.id === id);
  const next = index < 0 ? (step === 1 ? 0 : available.length - 1) : index + step;
  return available[(next + available.length) % available.length].id;
}

export function optionId(list: string, id: string | undefined) {
  return id === undefined ? undefined : list + '-' + encodeURIComponent(id);
}

export interface Key {
  key: string;
  ctrlKey?: boolean;
  shiftKey?: boolean;
  altKey?: boolean;
  metaKey?: boolean;
  isComposing?: boolean;
  keyCode?: number;
  repeat?: boolean;
}

export function composing(key: Key) {
  return key.isComposing || key.keyCode === 229;
}

export function listKey(key: Key, acceptsTab = false) {
  if (composing(key) || key.altKey || key.metaKey) return undefined;
  const k = key.key.toLowerCase();
  if (k === 'arrowdown' || (key.ctrlKey && k === 'n')) return 'next';
  if (k === 'arrowup' || (key.ctrlKey && k === 'p')) return 'previous';
  if (!key.shiftKey && k === 'enter') return key.repeat ? 'ignore' : 'activate';
  if (acceptsTab && !key.shiftKey && !key.ctrlKey && k === 'tab')
    return key.repeat ? 'ignore' : 'choose';
  if (k === 'escape') return key.repeat ? 'ignore' : 'dismiss';
}

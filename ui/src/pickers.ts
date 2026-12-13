import type { Catalog } from './launcher-types.ts';
import { invoke } from '@tauri-apps/api/core';
import { fuzzy } from './match.ts';
import type { ResultRow } from './results.ts';
import type { ChooserKind, WorkspaceChoice, WorkspaceId } from './types.ts';

export type PickerMode = ChooserKind | 'model';
export type PickerScope = Pick<Catalog, 'workspace' | 'workspaceId' | 'workspaceRevision'> & { epoch: number };

export type PickerRow = ResultRow & (
  | { kind: 'workspace'; workspaceId: WorkspaceId }
  | { kind: 'add' }
  | { kind: 'model'; model: string | null }
  | { kind: 'exec'; action: string; search: string[] }
  | { kind: 'history'; thread: string }
);

export function filterPickerRows(rows: readonly PickerRow[], query: string) {
  const q = query.trim().toLowerCase();
  if (!q) return [...rows];
  const score = (row: PickerRow) => {
    if (row.kind === 'add') return -1;
    if (row.kind === 'exec' && row.search.some((term) => term.toLowerCase() === q)) return 40000;
    const title = row.title.toLowerCase();
    if (title === q) return 30000;
    if (title.startsWith(q)) return 20000;
    const titleMatch = fuzzy(q, title);
    if (titleMatch !== null) return 10000 + titleMatch;
    const detail = fuzzy(q, row.detail ?? '');
    if (row.kind === 'exec') {
      const scores = row.search.map((term) => fuzzy(q, term)).filter((score) => score !== null);
      if (scores.length) return Math.max(detail ?? 0, ...scores);
    }
    return detail;
  };
  return rows
    .map((row) => ({ row, score: score(row) }))
    .filter((item) => item.score !== null)
    .sort((a, b) => b.score! - a.score!)
    .map((item) => item.row);
}

export async function loadPicker(kind: PickerMode, catalog: Catalog): Promise<PickerRow[]> {
  const { workspace, workspaceId, model } = catalog;
  if (kind === 'exec') return catalog.actions.filter((action) => action.command?.kind === 'app')
    .map((action) => ({
      id: 'exec:' + action.id, kind: 'exec', action: action.id, title: action.title, detail: action.description,
      icon: { name: action.icon }, alias: action.aliases[0], search: [...action.aliases, ...action.keywords],
    }));
  if (kind === 'workspace') {
    // The host lists these in most recently used order.
    const choices = await invoke<WorkspaceChoice[]>('workspace_list');
    return [
      ...choices.map((w): PickerRow => ({
        id: 'workspace:' + w.id,
        kind: 'workspace', workspaceId: w.id,
        title: w.name, detail: w.path, marked: w.id === workspaceId,
      })),
      { id: 'workspace:add', kind: 'add', title: 'Add folder…' },
    ];
  }
  if (kind === 'model') {
    const choices = await invoke<{ id: string; name: string }[]>('list_models', { workspaceId, workspace });
    return [
      { id: 'model:default', kind: 'model', model: null, title: 'Use workspace default', marked: !model },
      ...choices.map((m): PickerRow => ({
        id: 'model:choice:' + m.id,
        kind: 'model', model: m.id,
        title: m.name, detail: m.name === m.id ? undefined : m.id,
        marked: m.id === model,
      })),
    ];
  }
  const threads = await invoke<{ id: string; title: string; workspace: string; updated: number }[]>(
    'history_list',
  );
  return threads.map((t) => ({
    id: 'thread:' + t.id, kind: 'history', thread: t.id,
    title: t.title, detail: t.workspace + ' · ' + new Date(t.updated).toLocaleString(),
  }));
}

export async function applyPicker(row: PickerRow, scope: PickerScope) {
  const { workspace, workspaceId, ...context } = scope;
  switch (row.kind) {
    case 'exec':
      return false;
    case 'add':
      return (await invoke<string | null>('add_workspace', context)) !== null;
    case 'workspace':
      await invoke('select_workspace', { ...context, id: row.workspaceId });
      return true;
    case 'model':
      await invoke('select_model', { ...context, workspaceId, workspace, model: row.model });
      return true;
    case 'history':
      await invoke('history_open', { id: row.thread, epoch: context.epoch });
      return true;
  }
}

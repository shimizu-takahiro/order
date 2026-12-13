import { rows } from './match.ts';
import { keepSelection, selected, type ResultRow } from './results.ts';
import { searchMode, searchRows } from './search-results.ts';
import type { SearchView } from './search-feed.ts';
import type { TaskRow } from './types.ts';
import type { Catalog } from './launcher-types.ts';
import { calculation, calculationRows, doneRows, selectedAction, type Model } from './draft-model.ts';
import { commands } from './state.ts';

export function resultRows(m: Model, c: Catalog, hasSavedDraft = false): ResultRow[] {
  if (m.panel) return commands(m, c, hasSavedDraft);
  if (!m.action) return rows(c, m.input);
  const action = selectedAction(m, c);
  if (action?.input === 'tasks') return doneRows(m);
  if (searchMode(action)) return searchRows(m.search);
  return calculationRows(action, calculation(m, action));
}
export function selectedResult(m: Model, c: Catalog, hasSavedDraft = false) {
  return selected(resultRows(m, c, hasSavedDraft), m.panel ? m.panel.selection : m.selection);
}
function keepPanelSelection(
  previous: Model,
  next: Model,
  before: Catalog,
  after: Catalog,
  hasSavedDraft: boolean,
) {
  if (!previous.panel || !next.panel) return next.panel;
  return {
    ...next.panel,
    selection: keepSelection(
      commands(previous, before, hasSavedDraft),
      commands(next, after, hasSavedDraft),
      previous.panel.selection,
    ),
  };
}
export function withCatalog(m: Model, before: Catalog, after: Catalog, hasSavedDraft = false): Model {
  let next = m;
  if (!m.action)
    next = { ...next, selection: keepSelection(rows(before, m.input), rows(after, m.input), m.selection) };
  if (before.workspaceRevision !== after.workspaceRevision && selectedAction(m, before)?.input === 'tasks')
    next = { ...next, tasks: null, selection: undefined };
  if (searchMode(selectedAction(m, before)) && (before.workspaceRevision !== after.workspaceRevision ||
      searchMode(selectedAction(m, before)) !== searchMode(selectedAction(m, after))))
    next = { ...next, search: null, selection: undefined };
  if (m.panel) next = { ...next, panel: keepPanelSelection(m, next, before, after, hasSavedDraft) };
  return next;
}

export function withSearch(m: Model, view: SearchView | null, c: Catalog, hasSavedDraft = false): Model {
  if (view && (view.request.mode !== searchMode(selectedAction(m, c)) || view.request.text !== m.input ||
      view.request.workspaceRevision !== c.workspaceRevision)) return m;
  const next = { ...m, search: view };
  if (view) {
    const rows = searchRows(view);
    if (m.selection === undefined) next.selection = selected(rows, undefined)?.id;
    else if (m.selection !== null && view.status !== 'running' && !rows.some((row) => row.id === m.selection))
      next.selection = null;
  }
  if (m.panel) next.panel = keepPanelSelection(m, next, c, c, hasSavedDraft);
  return next;
}

export function withTasks(m: Model, tasks: TaskRow[], catalog?: Catalog, hasSavedDraft = false): Model {
  const next = { ...m, tasks };
  const before = doneRows(m), after = doneRows(next);
  next.selection = !m.tasks && typeof m.selection === 'string'
    ? selected(after, m.selection)?.id ?? null : keepSelection(before, after, m.selection);
  if (m.panel && catalog)
    next.panel = keepPanelSelection(m, next, catalog, catalog, hasSavedDraft);
  return next;
}

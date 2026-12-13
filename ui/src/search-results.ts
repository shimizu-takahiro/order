import { actionRoute, type Action } from './launcher-types.ts';
import { matchesSearch, type SearchView } from './search-feed.ts';
import { selected, type ResultRow, type Selection } from './results.ts';
import type { SearchMode, SearchRow, SearchSelection, SearchVerb } from './types.ts';

export function searchMode(action: Action | undefined): SearchMode | undefined {
  const route = actionRoute(action);
  return route?.kind === 'search' ? route.mode : undefined;
}

export const searchLocation = (row: SearchRow) => row.line === null ? row.path : `${row.path}:${row.line}`;

export interface SearchResultRow extends ResultRow {
  hit: SearchRow;
}

export function searchRows(view: SearchView | null): SearchResultRow[] {
  if (!view) return [];
  const disabled = view.status === 'failed' || view.status === 'cancelled';
  return view.rows.map((hit) => {
    const name = hit.path.split(/[\\/]/).at(-1) ?? hit.path;
    const extension = /[^.]\.([^.]+)$/.exec(name)?.[1];
    return {
      // Retain selection by path and line across a restart of the same scope.
      id: JSON.stringify([hit.path, hit.line]),
      generation: view.request.generation,
      title: hit.line === null ? name : searchLocation(hit),
      detail: hit.line === null ? `${hit.path} · ${extension ? '.' + extension : 'File'}` : hit.snippet ?? '',
      icon: { name: hit.line === null ? 'open' : 'code' },
      layout: 'search',
      hit,
      disabled: disabled || !hit.verbs.length,
    };
  });
}

export type SearchTarget = Omit<SearchSelection, 'verb'>;

export function selectedSearch(view: SearchView | null, selection: Selection) {
  const row = selected(searchRows(view), selection);
  if (!row || !view) return;
  const { epoch, generation, workspaceRevision } = view.request;
  return { row, target: { epoch, generation, workspaceRevision, rowId: row.hit.id } };
}

export function searchTarget(view: SearchView | null, target: SearchTarget) {
  if (!view || !matchesSearch(view, target)) return;
  return searchRows(view).find((row) => row.hit.id === target.rowId && !row.disabled);
}

const verbLabels: Record<SearchVerb, string> = {
  open: 'Open file',
  reveal: 'Reveal in File Explorer',
  code: 'Open in Visual Studio Code',
  copy: 'Copy location',
  attach: 'Attach to chat draft',
};

export const searchVerbLabel = (verb: SearchVerb, row: SearchRow) =>
  verb === 'code' && row.line !== null ? 'Go to line in Visual Studio Code' : verbLabels[verb];

export function searchStatus(view: SearchView | null, text: string, invalid: boolean, composing: boolean, selection: Selection) {
  if (invalid || composing) return '';
  if (!text.trim()) return 'Type to search the workspace.';
  if (!view) return 'Searching…';
  const count = view.rows.length;
  const results = `${count} ${count === 1 ? 'result' : 'results'}`;
  const skipped = view.skipped > 0 ? ` · ${view.skipped} skipped` : '';
  const chooseAgain = count && selection === null ? '. Choose a result again.' : '';
  switch (view.status) {
    case 'running': return count ? `Searching… ${results}${skipped}` : 'Searching…';
    case 'complete': return (count ? results : 'No matching results') + skipped + chooseAgain;
    case 'truncated': return `Partial results · ${results}${skipped}. ${view.message ?? 'Refine the search to see more'}${chooseAgain}`;
    case 'cancelled': return 'Search cancelled.';
    case 'failed': return count ? `Partial results · ${results}${skipped}` : '';
  }
}

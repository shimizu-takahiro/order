import type { Action, Catalog } from './launcher-types.ts';
import type { ResultRow } from './results.ts';


// Higher scores favour consecutive letters and word starts; null means no match.
export function fuzzy(query: string, value: string): number | null {
  const text = value.toLowerCase();
  let previous = -1,
    score = 0;
  for (const char of query.trim().toLowerCase()) {
    const index = text.indexOf(char, previous + 1);
    if (index === -1) return null;
    score +=
      12 + (index === previous + 1 ? 6 : 0) + (index === 0 || /\s/.test(text[index - 1]) ? 4 : 0);
    score -= Math.min(8, index - previous - 1);
    previous = index;
  }
  return score;
}

export type HighlightSegment = { text: string; hit: boolean };

/** Splits `value` into highlighted and plain runs matching the fuzzy query. */
export function matchRanges(query: string, value: string): HighlightSegment[] {
  const q = query.trim().toLowerCase();
  if (!q || !value) return [{ text: value, hit: false }];
  const lower = value.toLowerCase();
  const hits: number[] = [];
  let previous = -1;
  for (const char of q) {
    const index = lower.indexOf(char, previous + 1);
    if (index === -1) return [{ text: value, hit: false }];
    hits.push(index);
    previous = index;
  }
  const hitSet = new Set(hits);
  const segments: HighlightSegment[] = [];
  let cursor = 0;
  while (cursor < value.length) {
    const hit = hitSet.has(cursor);
    let end = cursor + 1;
    while (end < value.length && hitSet.has(end) === hit) end++;
    segments.push({ text: value.slice(cursor, end), hit });
    cursor = end;
  }
  return segments;
}
function relevance(a: Action, query: string) {
  if (!query) return 0;
  const aliases = a.aliases.map((s) => s.toLowerCase());
  if (aliases.includes(query)) return 10000;
  if (aliases.some((s) => s.startsWith(query))) return 9000;
  const title = fuzzy(query, a.title);
  if (title !== null) return 6000 + title;
  const scores = [...aliases, ...a.keywords].map((k) => fuzzy(query, k)).filter((s) => s !== null);
  return scores.length ? 3000 + Math.max(...scores) : null;
}
export interface Row extends ResultRow {
  action: Action;
  fallback: boolean;
}
export function rows(c: Catalog, input: string): Row[] {
  const q = input.trim().toLowerCase();
  const pin = (a: Action) => {
    const i = c.pinned.indexOf(a.id);
    return i < 0 ? c.pinned.length : i;
  };
  const usage = (a: Action) => c.ranking[q]?.[a.id] ?? { uses: 0, last: 0 };
  const sorted = c.actions
    .map((action) => ({ action, score: relevance(action, q) }))
    .filter((r) => r.score !== null)
    .sort(
      (a, b) =>
        (!q ? pin(a.action) - pin(b.action) : 0) ||
        b.score! - a.score! ||
        usage(b.action).uses - usage(a.action).uses ||
        usage(b.action).last - usage(a.action).last,
    );
  const result: Row[] = sorted.map(({ action }) => ({
    id: 'action:' + action.id,
    action,
    fallback: false,
    title: action.title,
    detail: action.description,
    icon: { name: action.icon, className: 'action-pill--' + action.icon },
    alias: action.aliases.at(-1),
  }));
  const fallback = c.actions.find((a) => a.id === c.defaultAction);
  if (q && fallback?.fallbackLabel) result.push({
    id: 'fallback:' + fallback.id,
    action: fallback,
    fallback: true,
    title: fallback.fallbackLabel,
    detail: input,
    icon: { name: fallback.icon, className: 'action-pill--' + fallback.icon },
  });
  return result;
}

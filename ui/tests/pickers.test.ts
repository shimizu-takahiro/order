import test from 'node:test';
import assert from 'node:assert/strict';
import { filterPickerRows, type PickerRow } from '../src/pickers.ts';
import { keepSelection, listKey, moveSelection, optionId, selected } from '../src/results.ts';
import { TaskFeed } from '../src/task-feed.ts';
import type { TaskRow } from '../src/types.ts';

const workspaces: PickerRow[] = [
  { id: 'first', kind: 'workspace', workspaceId: 'first', title: 'Home', detail: 'C:\\Users\\Docs' },
  { id: 'next', kind: 'workspace', workspaceId: 'next', title: 'Research', detail: 'D:\\Papers' },
  { id: 'last', kind: 'workspace', workspaceId: 'last', title: 'Review', detail: 'D:\\Review' },
  { id: 'add', kind: 'add', title: 'Add folder…' },
];

test('SWITCH preserves recency, ranks names before paths, and always offers adding a folder', () => {
  const ids = (query: string) => filterPickerRows(workspaces, query).map((row) => row.id);
  assert.deepEqual(ids(''), ['first', 'next', 'last', 'add']);
  assert.deepEqual(ids('Research'), ['next', 'add']);
  assert.deepEqual(ids('D:\\'), ['next', 'last', 'add']);
  assert.deepEqual(ids('paPers'), ['next', 'add']);
  assert.deepEqual(ids('unmatched'), ['add']);
});

test('shared picker navigation wraps, skips unavailable rows, and does not replace vanished choices', () => {
  const first = selected(workspaces, undefined)?.id;
  assert.equal(first, 'first');
  const disabled = [{ ...workspaces[1], disabled: true }, ...workspaces.slice(2)];
  assert.equal(keepSelection(workspaces, disabled, 'next'), null);
  assert.equal(keepSelection(workspaces, [...workspaces].reverse(), undefined), first);
  assert.equal(keepSelection(workspaces, workspaces, null), null);
  assert.equal(moveSelection(disabled, null, 1), 'last');
  assert.equal(moveSelection(disabled, 'last', -1), 'add');
  assert.equal(moveSelection(disabled, 'add', 1), 'last');
  assert.notEqual(optionId('results', 'task: hello'), optionId('picker-results', 'task: hello'));
});

test('shared list input rejects IME confirmation and repeat activation', () => {
  assert.equal(listKey({ key: 'Enter', isComposing: true }), undefined);
  assert.equal(listKey({ key: 'ArrowDown', keyCode: 229 }), undefined);
  assert.equal(listKey({ key: 'Enter', repeat: true }), 'ignore');
  assert.equal(listKey({ key: 'Escape', repeat: true }), 'ignore');
  assert.equal(listKey({ key: 'Enter', shiftKey: true }), undefined);
  assert.equal(listKey({ key: 'Tab' }, true), 'choose');
  assert.equal(listKey({ key: 'Tab' }), undefined);
  assert.equal(listKey({ key: 'p', ctrlKey: true }), 'previous');
});

test('DONE releases on scope change and drops a late load and failure', async (t) => {
  const loads: { epoch: number; generation: number; workspaceRevision: string;
    resolve: (rows: TaskRow[]) => void; reject: (error: Error) => void }[] = [];
  const releases: { epoch: number; generation: number }[] = [];
  const publications: { loading: boolean; rows?: TaskRow[]; error?: string }[] = [];
  const feed = new TaskFeed(
    (request) => new Promise((resolve, reject) => loads.push({ ...request, resolve, reject })),
    async (request) => { releases.push(request); },
    (state) => publications.push(state),
  );
  t.after(() => feed.setScope(null));
  feed.setScope({ epoch: 10, workspaceRevision: 'home' });
  feed.setScope({ epoch: 10, workspaceRevision: 'research' });
  feed.setScope({ epoch: 11, workspaceRevision: 'research' });
  assert.deepEqual(releases, [{ epoch: 10, generation: 1 }, { epoch: 10, generation: 2 }]);
  assert.equal(loads[2].workspaceRevision, 'research');

  const row = { id: 'id', text: 'new', line: 2, recurring: false, date: '2026-12-12' };
  loads[2].resolve([row]);
  loads[1].reject(new Error('late'));
  loads[0].resolve([{ ...row, text: 'old' }]);
  await new Promise<void>((resolve) => setImmediate(resolve));
  assert.deepEqual(publications.filter((state) => !state.loading), [{ loading: false, rows: [row] }]);
  feed.setScope(null);
  assert.deepEqual(releases[2], { epoch: 11, generation: 3 });
});

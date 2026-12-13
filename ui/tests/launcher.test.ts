import test from 'node:test';
import assert from 'node:assert/strict';
import { matchRanges, rows } from '../src/match.ts';
import {
  empty,
  input,
  keydown,
  keyup,
  primary,
  command,
  commands,
  hidden,
  recoverEditing,
  restored,
  activateResult,
  calculation,
  selectedResult,
  withCatalog,
  withTasks,
  withSearch,
  searchAttachmentDraft,
  doneRows,
  openActions,
  actionClass,
  pickerFor,
  selectedAction,
  canSubmit,
  inputProblem,
} from '../src/state.ts';
import { failedSubmission, noteRetryKey } from '../src/requests.ts';
import { droppedWebTarget } from '../src/intake.ts';
import { searchStatus } from '../src/search-results.ts';
import type { SearchView } from '../src/search-feed.ts';
import type { Action, Attachment, Catalog, SearchMode, SearchRow } from '../src/types.ts';

test('attachment-only entries, DONE fallback, draft navigation and expiry', () => {
  const chip = {
    id: 'one',
    name: 'one.png',
    mediaType: 'image/png',
    size: 8,
    directory: false,
    thumbnail: null,
  };
  const draft = { ...empty(), attachments: [chip] };
  const todo = input(draft, 't ', catalog, true);
  assert.equal(primary(todo, catalog).effect?.kind, 'submit');
  const back = command(todo, catalog, 'back').model;
  assert.deepEqual(back.attachments, [chip]);
  const done = input(back, 'd ', catalog, true);
  assert.deepEqual(doneRows(done).map((row) => row.kind), ['log']);
  assert.deepEqual(primary(done, catalog).effect, {
    kind: 'submit',
    id: 'done',
    text: '',
    filter: 'd',
    task: null,
    verb: 'logDone',
  });
  const fallback = primary({ ...back, input: 'zzzzz' }, { ...catalog, defaultAction: 'done' });
  assert.equal(fallback.effect?.kind, 'submit');
  assert.deepEqual(restored(hidden(done, 100), 101, 5).attachments, [chip]);
  assert.deepEqual(restored(hidden(done, 100), 5100, 5).attachments, []);
  assert.deepEqual(command(done, catalog, 'clear').model.attachments, []);
});

const catalog: Catalog = {
  workspace: 'home',
  workspaceRevision: 'home/1',
  model: null,
  actions: [
    {
      id: 'todo',
      title: 'TODO',
      description: 'Add a task',
      aliases: ['todo', 't'],
      keywords: ['task', 'notes'],
      placeholder: 'Task',
      input: 'content',
      icon: 'todo',
      primary: { verb: 'addTask', label: 'Add task' },
      secondary: { verb: 'saveAndOpen', label: 'Save and open note' },
      attachmentPolicy: 'any',
      fallbackLabel: 'TODO',
    },
    {
      id: 'done',
      title: 'DONE',
      description: 'Log completion',
      aliases: ['done', 'd'],
      keywords: ['task', 'complete'],
      placeholder: 'Done',
      input: 'tasks',
      icon: 'done',
      primary: { verb: 'logDone', label: 'Log completion' },
      secondary: { verb: 'saveAndOpen', label: 'Save and open note' },
      attachmentPolicy: 'any',
      fallbackLabel: 'DONE',
    },
    {
      id: 'ask',
      title: 'ASK',
      description: 'Ask Copilot',
      aliases: ['ask', 'a'],
      keywords: ['question', 'ai'],
      placeholder: 'Ask',
      input: 'content',
      icon: 'ask',
      primary: { verb: 'ask', label: 'Ask Copilot' },
      secondary: { verb: 'continueLatest', label: 'Continue last conversation' },
      attachmentPolicy: 'any',
      fallbackLabel: 'Ask Copilot',
    },
  ],
  pinned: ['todo', 'done', 'ask'],
  defaultAction: 'ask',
  provider: 'Copilot',
  ranking: {},
  hideOnBlur: 'when-empty',
  draftKeepSeconds: 120,
  refraction: true,
  hotkey: 'Alt+Space',
};

const searchCatalog: Catalog = {
  ...catalog,
  actions: [...catalog.actions, ...(['find', 'grep'] as const).map((mode): Action => ({
    id: 'builtin:' + mode, title: mode.toUpperCase(), description: 'Search the workspace',
    aliases: [mode], keywords: ['search'], placeholder: '', input: 'search', icon: mode,
    primary: { verb: mode, label: 'Search' }, secondary: null, attachmentPolicy: 'none', fallbackLabel: null,
  }))],
};
const grepHit: SearchRow = {
  id: '1', path: 'notes/契約.md', line: 14, snippet: 'tax expense', verbs: ['code', 'reveal', 'copy', 'attach'],
};
const findHit: SearchRow = { id: '1', path: 'tax.md', line: null, snippet: null, verbs: ['open', 'copy'] };
function searchView(mode: SearchMode, hits: SearchRow[], generation = 1, status: SearchView['status'] = 'running'): SearchView {
  return {
    request: { epoch: 3, generation, mode, text: 'tax', workspaceRevision: searchCatalog.workspaceRevision },
    rows: hits, status, skipped: 0, message: null,
  };
}

test('search Enter uses the clicked or highlighted row and its first allowed verb', () => {
  const c = searchCatalog;
  const draft = input(empty(), 'grep tax', c, true);
  assert.equal(draft.action, 'builtin:grep');
  assert.equal(primary(draft, c).effect, undefined);
  const searching = withSearch(draft, searchView('grep', [grepHit]), c);
  const row = selectedResult(searching, c)!;
  const result = keydown(searching, { key: 'Enter' }, c);
  assert.deepEqual(result.effect, {
    kind: 'search-action', location: 'notes/契約.md:14',
    request: { epoch: 3, generation: 1, workspaceRevision: c.workspaceRevision, rowId: '1', verb: 'code' },
  });
  assert.deepEqual(activateResult(searching, c, row.id).effect, result.effect);
  assert.equal(keydown(searching, { key: 'Enter', ctrlKey: true }, c).effect, undefined);
  assert.equal(keydown(searching, { key: 'Enter', repeat: true }, c).effect, undefined);
  assert.equal(keydown(searching, { key: 'Enter', isComposing: true }, c).effect, undefined);
  assert.equal(keydown(searching, { key: 'Enter', keyCode: 229 }, c).effect, undefined);

  const find = input(empty(), 'find tax', c, true);
  const found = withSearch(find, searchView('find', [findHit]), c);
  const open = primary(found, c).effect;
  assert.equal(open?.kind === 'search-action' && open.request.verb, 'open');
  const revealOnly: SearchRow = { ...findHit, verbs: ['reveal'] };
  const activate = primary(withSearch(find, searchView('find', [revealOnly]), c), c).effect;
  assert.equal(activate?.kind === 'search-action' && activate.request.verb, 'reveal');
});

test('Ctrl+K pins the presented match and produces an attachment effect for a draft review', () => {
  const c = searchCatalog;
  const draft = input(empty(), 'grep tax', c, true);
  const searching = withSearch(draft, searchView('grep', [grepHit]), c);
  const unopened = keydown(searching, { key: 'k', ctrlKey: true }, c, false, false).model;
  assert.ok(commands(unopened, c).every((option) => !option.id.startsWith('search-')));
  const opened = keydown(searching, { key: 'k', ctrlKey: true }, c).model;
  const second = { ...grepHit, id: '2', line: 15 };
  const progressive = withSearch(opened, searchView('grep', [second, grepHit]), c);
  assert.equal(commands(progressive, c).find((row) => row.id === 'search-copy')?.detail, 'notes/契約.md:14');
  const copy = command(progressive, c, 'search-copy').effect;
  assert.equal(copy?.kind === 'search-action' && copy.request.verb, 'copy');
  const reveal = command(progressive, c, 'search-reveal').effect;
  assert.equal(reveal?.kind === 'search-action' && reveal.request.verb, 'reveal');
  assert.equal(command(progressive, c, 'search-open').effect, undefined);
  const filtered = input(progressive, 'attach to chat', c, false);
  const result = keydown(filtered, { key: 'Enter' }, c);
  assert.equal(result.model.input, 'tax');
  assert.deepEqual(result.effect, {
    kind: 'search-action', location: 'notes/契約.md:14',
    request: { epoch: 3, generation: 1, workspaceRevision: c.workspaceRevision, rowId: '1', verb: 'attach' },
  });
  const chip: Attachment = {
    id: 'chip', name: '契約.md', mediaType: 'text/markdown', size: 102, directory: false, thumbnail: null,
  };
  const chat = searchAttachmentDraft(c, chip, 'notes/契約.md:14')!;
  assert.equal(chat.action, 'ask');
  assert.deepEqual(chat.attachments, [chip]);
  assert.equal(chat.input, 'notes/契約.md:14\n');
  assert.equal(keydown(chat, { key: 'Enter' }, c).effect?.kind, 'submit');
});

test('input parity: opening mouse actions targets the second row without performing its primary action', () => {
  const c = searchCatalog;
  const draft = input(empty(), 'grep tax', c, true);
  const second = { ...grepHit, id: 'b', path: 'other.md', line: 6 };
  const searching = withSearch(draft, searchView('grep', [grepHit, second]), c);
  const next = keydown(searching, { key: 'ArrowDown' }, c).model;
  const focused = selectedResult(next, c)!;
  const panel = openActions(searching, true, focused.id);
  assert.equal(panel.effect, undefined);
  assert.equal(panel.model.selection, focused.id);
  const copy = command(panel.model, c, 'search-copy').effect;
  assert.equal(copy?.kind === 'search-action' && copy.request.rowId, 'b');
  assert.deepEqual(panel, keydown(next, { key: 'k', ctrlKey: true }, c));

  const task = { id: 'first', text: 'first', date: '2026-12-12', line: 1, recurring: false };
  const done = withTasks(input(empty(), 'done ', c, true), [task, { ...task, id: 'second' }]);
  const taskActions = openActions(done, false, 'task:second');
  assert.equal(taskActions.effect, undefined);
  const comment = command(taskActions.model, c, 'complete-with-comment');
  assert.equal(comment.model.completion?.task.id, 'second');
  assert.equal(comment.effect?.kind, 'focus-completion');
});

test('input parity: explicit fallback alternatives and one-shot keyboard shortcuts', () => {
  const draft = input(empty(), 'unmatched question', catalog, false);
  const panel = openActions(draft, false).model;
  const paste = commands(panel, catalog).find(({ id }) => id === 'paste');
  assert.ok(paste);
  assert.equal(activateResult(panel, catalog, 'paste').effect?.kind, 'paste');
  assert.equal(commands(panel, catalog).find(({ id }) => id === 'secondary')?.title, 'Continue last conversation');
  assert.deepEqual(command(panel, catalog, 'secondary').effect,
    keydown(draft, { key: 'Enter', ctrlKey: true }, catalog).effect);
  for (const key of ['k', 'o', 'w', ',', 's', 'Backspace']) {
    const repeated = keydown(panel, { key, ctrlKey: true, shiftKey: true, repeat: true }, catalog);
    assert.equal(repeated.model, panel);
    assert.equal(repeated.effect, undefined);
    assert.equal(keydown(panel, { key, ctrlKey: true, altKey: true }, catalog).handled, false);
  }
});

test('input parity: reviewed prompt test uses exact input and only runs for its original revision', () => {
  const text = '  sample\r\n文字  ';
  const testDraft = { ...empty(), action: 'ask', input: text, testRevision: catalog.workspaceRevision };
  assert.equal(recoverEditing(hidden(testDraft, 10)).testRevision, catalog.workspaceRevision);
  assert.equal(primary(testDraft, catalog).effect?.kind, 'submit');
  const effect = primary(testDraft, catalog).effect;
  assert.equal(effect?.kind === 'submit' && effect.text, text);
  assert.equal(keydown(testDraft, { key: 'Enter', ctrlKey: true }, catalog).effect, undefined);
  assert.equal(primary(testDraft, { ...catalog, workspaceRevision: 'changed' }).effect, undefined);
});

test('refresh restores matching identity and requires a new choice if it disappears', () => {
  const c = searchCatalog;
  const draft = input(empty(), 'grep tax', c, true);
  const second = { ...grepHit, id: '2', line: 15 };
  const searching = withSearch(draft, searchView('grep', [grepHit, second]), c);
  const moved = keydown(searching, { key: 'ArrowDown' }, c).model;
  const refresh = withSearch(withSearch(moved, null, c), searchView('grep', [grepHit], 2), c);
  assert.equal(primary(refresh, c).effect, undefined);
  const refreshed = withSearch(refresh, searchView('grep', [grepHit, { ...second, id: '3' }], 2, 'complete'), c);
  const selected = primary(refreshed, c).effect;
  assert.equal(selected?.kind === 'search-action' && selected.request.rowId, '3');
  const changed = withSearch(refresh, searchView('grep', [grepHit], 2, 'complete'), c);
  assert.equal(changed.selection, null);
  assert.equal(primary(changed, c).effect, undefined);
  assert.equal(primary(keydown(changed, { key: 'ArrowDown' }, c).model, c).effect?.kind, 'search-action');

  const c2 = { ...c, workspaceRevision: 'new workspace' };
  const panel = keydown(moved, { key: 'k', ctrlKey: true }, c).model;
  assert.equal(command(withCatalog(panel, c, c2), c2, 'search-copy').effect, undefined);
  const edited = input(moved, 'receipt', c, true);
  assert.equal(withSearch(edited, searching.search, c).search, null);
  assert.equal(primary(restored(hidden(searching, 10), 11, 12), c).effect, undefined);
});

test('search progress and terminal status keep partial counts visible and failed rows inactive', () => {
  assert.equal(searchStatus(null, 'tax', false, true, undefined), '');
  assert.equal(searchStatus(null, 'tax', false, false, undefined), 'Searching…');
  const view = searchView('find', [findHit], 1, 'truncated');
  assert.match(searchStatus({ ...view, skipped: 4 }, 'tax', false, false, undefined),
    /^Partial results · 1 result · 4 skipped/);
  const draft = input(empty(), 'find tax', searchCatalog, true);
  const failed = withSearch(draft, { ...view, status: 'failed' }, searchCatalog);
  assert.equal(selectedResult(failed, searchCatalog), undefined);
  assert.equal(primary(failed, searchCatalog).effect, undefined);
});
test('fast alias entry preserves every parameter character', () => {
  let m = empty();
  for (const c of 't buy milk') m = input(m, m.input + c, catalog, true);
  assert.equal(m.action, 'todo');
  assert.equal(m.input, 'buy milk');
  assert.deepEqual(keydown(m, { key: 'Enter' }, catalog).effect, {
    kind: 'submit',
    id: 'todo',
    text: 'buy milk',
    verb: 'addTask',
    task: null,
    filter: 't',
  });
  assert.equal(input(empty(), 'todo two words', catalog, true).input, 'two words');
});
test('root offers fuzzy results and a final fallback with the original text', () => {
  const editing = keydown(input(empty(), 'xyz', catalog, false), { key: 'Tab' }, catalog);
  assert.equal(editing.model.action, 'ask');
  assert.equal(editing.model.input, 'xyz');
  assert.equal(editing.effect, undefined);
  assert.equal(rows(catalog, 'td')[0].action.id, 'todo');
  assert.deepEqual(
    rows(catalog, 'xyz').map((r) => [r.action.id, r.fallback]),
    [['ask', true]],
  );
  assert.deepEqual(primary(input(empty(), 'xyz', catalog, false), catalog).effect, {
    kind: 'submit',
    id: 'ask',
    text: 'xyz',
    verb: 'ask',
    task: null,
    filter: '',
  });
});
test('pinned order, usage tie-breaks and user aliases', () => {
  const c: Catalog = {
    ...catalog,
    pinned: ['ask'],
    ranking: { task: { done: { uses: 2, last: 100 } } },
  };
  assert.equal(rows(c, '')[0].action.id, 'ask');
  assert.equal(rows(c, 'task')[0].action.id, 'done');
  c.actions = c.actions.map((a) => (a.id === 'todo' ? { ...a, aliases: ['work'] } : a));
  assert.equal(input(empty(), 'WORK ', c, true).action, 'todo');
});
test('action selection, multiline entry and removal of empty pill', () => {
  const m = keydown(empty(), { key: 'Tab' }, catalog).model;
  assert.equal(m.action, 'todo');
  assert.equal(keydown(m, { key: 'Backspace' }, catalog).model.action, null);
  assert.equal(keydown(m, { key: 'Enter' }, catalog).effect, undefined);
  assert.equal(keydown(m, { key: 'Enter', shiftKey: true }, catalog).handled, false);
});
test('IME owns confirm, navigation and escape while composing', () => {
  let m = input(empty(), 'a ', catalog, false);
  assert.equal(input(m, 'a 日本語', catalog, true).action, null);
  assert.equal(m.action, null);
  for (const key of ['Enter', 'Tab', 'Escape', ' ', 'ArrowDown', 'Backspace']) {
    assert.equal(keydown(m, { key, isComposing: true }, catalog).handled, false);
    assert.equal(keydown(m, { key, keyCode: 229 }, catalog).handled, false);
  }
  assert.equal(keyup(m, { key: 'Escape' }).effect, undefined);
  m = input(primary(empty(), catalog).model, 'かな', catalog, false);
  assert.equal(keydown(m, { key: 'Enter', isComposing: true }, catalog).effect, undefined);
  assert.equal(keydown(m, { key: 'Enter' }, catalog).effect?.kind, 'submit');
});
test('panel filtering, execution and Escape do not discard the underlying draft', () => {
  const draft = input(empty(), 't buy milk', catalog, true);
  const panel = keydown(draft, { key: 'k', ctrlKey: true }, catalog).model;
  const filtered = input(panel, 'reset window', catalog, true);
  assert.deepEqual(
    commands(filtered, catalog).map((o) => o.id),
    ['position'],
  );
  const executed = keydown(filtered, { key: 'Enter' }, catalog);
  assert.equal(executed.effect?.kind, 'position');
  assert.deepEqual(executed.model, draft);
  const closed = keydown(filtered, { key: 'Escape' }, catalog);
  assert.equal(keyup(closed.model, { key: 'Escape' }).effect, undefined);
  assert.equal(closed.model.input, 'buy milk');
});
test('Escape hides on release, and a hidden draft expires at the configured boundary', () => {
  const m = input(empty(), 't buy milk', catalog, true);
  const press = keydown(m, { key: 'Escape' }, catalog);
  assert.equal(press.effect, undefined);
  assert.equal(keyup(press.model, { key: 'Escape' }).effect?.kind, 'hide');
  const h = hidden(m, 1000);
  assert.equal(restored(h, 120999, 120).input, 'buy milk');
  assert.deepEqual(restored(h, 121000, 120), empty());
  assert.deepEqual(restored(h, 1000, 0), empty());
});

test('DONE selects a task by identity and the last row logs only an explicit choice', () => {
  const first = { id: 'a', date: '2026-12-10', text: 'Ship feature', line: 8, recurring: false };
  const second = { ...first, id: 'b', text: 'Ship docs', line: 5 };
  let m = input(empty(), 'done ', catalog, true);
  assert.equal(keydown(m, { key: 'Enter' }, catalog).effect, undefined);
  assert.equal(keydown(m, { key: 'Enter', ctrlKey: true }, catalog).effect, undefined);
  m = withTasks(m, [first, second]);
  assert.deepEqual(primary(m, catalog).effect, {
    kind: 'submit',
    id: 'done',
    filter: 'done',
    text: '',
    task: 'a',
    verb: 'logDone',
  });
  m = keydown(m, { key: 'ArrowDown' }, catalog).model;
  const reordered = withTasks(m, [second, first]);
  assert.equal(selectedResult(reordered, catalog)?.id, 'task:b');
  assert.equal(doneRows(reordered)[0].id, 'task:b');
  const stale = withTasks(m, [first]);
  assert.equal(stale.selection, null);
  assert.equal(keydown(stale, { key: 'Enter' }, catalog).effect, undefined);
  assert.equal(activateResult(stale, catalog, 'task:b').effect, undefined);
  m = input(m, 'Ship docs', catalog, true);
  assert.equal(doneRows(m).length, 2);
  m = keydown(m, { key: 'ArrowDown' }, catalog).model;
  assert.deepEqual(keydown(m, { key: 'Enter', ctrlKey: true }, catalog).effect, {
    kind: 'submit',
    id: 'done',
    filter: 'done',
    text: 'Ship docs',
    task: null,
    verb: 'saveAndOpen',
  });
  m = input(m, 'No matching task', catalog, true);
  assert.deepEqual(doneRows(m).map((row) => row.kind), ['log']);
});
test('Ctrl+Enter requests note opening and Shift+Enter stays in the composer', () => {
  const m = input(empty(), 'todo follow up', catalog, true);
  assert.deepEqual(keydown(m, { key: 'Enter', ctrlKey: true }, catalog).effect, {
    kind: 'submit',
    id: 'todo',
    filter: 'todo',
    text: 'follow up',
    task: null,
    verb: 'saveAndOpen',
  });
  assert.equal(keydown(m, { key: 'Enter', shiftKey: true }, catalog).handled, false);
});

test('prompt aliases and styles are independent of user-chosen IDs', () => {
  const prompt: Action = {
    ...catalog.actions[2],
    id: 'find',
    aliases: ['find', 'f'],
    input: 'optional',
    icon: 'prompt',
  };
  const c = { ...catalog, actions: [prompt] };
  const m = input(empty(), 'f ', c, true);
  assert.equal(actionClass(catalog.actions[0]), 'action-pill--todo');
  assert.equal(actionClass(prompt), 'action-pill--prompt');
  assert.equal(primary(m, c).effect?.kind, 'submit');
  assert.deepEqual(keydown(m, { key: 'Enter', ctrlKey: true }, c).effect, {
    kind: 'submit', id: 'find', text: '', task: null, verb: 'continueLatest', filter: 'f',
  });
  assert.equal(commands(m, c).find((v) => v.id === 'secondary')?.title, prompt.secondary?.label);
});

test('a synthetic FIND action inherits no model or secondary command by ID', () => {
  // A future host can expose a new primary verb without a client-side action list.
  const find = {
    ...catalog.actions[0], id: 'find', title: 'Find', icon: 'search', aliases: ['find'],
    primary: { verb: 'openResult', label: 'Open file' }, secondary: null,
    attachmentPolicy: 'none', fallbackLabel: null,
  } as unknown as Action;
  const c = { ...catalog, actions: [find], defaultAction: 'find' };
  const fromAlias = input(empty(), 'find report', c, true);
  const fromRow = input(primary(empty(), c).model, 'report', c, false);
  for (const draft of [fromRow, fromAlias]) {
    assert.deepEqual(commands(draft, c).filter((o) => ['primary','secondary','model','pick','snip'].includes(o.id))
      .map(({ id, title, shortcut }) => ({ id, title, shortcut })),
      [{ id: 'primary', title: 'Open file', shortcut: 'Enter' }]);
    assert.equal(keydown(draft, { key: 'Enter', ctrlKey: true }, c).effect, undefined);
    assert.equal(keydown(draft, { key: 'o', ctrlKey: true }, c).effect, undefined);
    assert.equal(primary(draft, c).effect?.kind, 'submit');
  }
  assert.equal(rows(c, 'unmatched').length, 0);
});

test('removing an action keeps text and attachments and disables all submission routes', () => {
  const attachments = [{ id: 'chip', name: 'a.txt', size: 5, directory: false, thumbnail: null, mediaType: 'text/plain' }];
  const draft = { ...empty(), action: 'removed', input: 'a draft', attachments };
  assert.deepEqual(primary(draft, catalog).model, draft);
  assert.equal(primary(draft, catalog).effect, undefined);
  assert.equal(command(draft, catalog, 'secondary').effect, undefined);
  assert.ok(!commands(draft, catalog).some((o) => ['primary', 'secondary', 'model'].includes(o.id)));
  const back = command(draft, catalog, 'back').model;
  assert.equal(back.input, draft.input);
  assert.equal(back.attachments, attachments);
});

test('picker selection follows the declared operation both by alias and row', () => {
  const action: Action = {
    ...catalog.actions[0], id: 'projects', aliases: ['projects'], input: 'picker',
    primary: { verb: 'workspace', label: 'Switch workspace' }, secondary: null,
    attachmentPolicy: 'none', fallbackLabel: null,
  };
  const c = { ...catalog, actions: [action] };
  assert.equal(primary(empty(), c).effect?.kind, 'workspace');
  assert.equal(pickerFor(selectedAction(input(empty(), 'projects abc', c, true), c)), 'workspace');
});

const nativeActions: Action[] = (['show', 'code', 'open'] as const).map((name) => ({
  ...catalog.actions[0],
  id: 'builtin:' + name,
  title: name.toUpperCase(),
  icon: name,
  aliases: [name],
  input: name === 'open' ? 'open' : 'none',
  attachmentPolicy: name === 'open' ? 'oneFile' : 'none',
  primary: { verb: name, label: name.toUpperCase() },
  secondary: null,
  fallbackLabel: null,
}));
const nativeCatalog = { ...catalog, actions: [...catalog.actions, ...nativeActions] };
const localDocument = {
  id: 'document', name: '資料.txt', mediaType: 'text/plain', size: 8,
  directory: false, thumbnail: null,
};

test('SHOW and CODE run only after an explicit activation and keep invalid inputs visible', () => {
  for (const action of nativeActions.slice(0, 2)) {
    const name = action.primary.verb;
    const root = input(empty(), name, nativeCatalog, false);
    const tab = keydown(root, { key: 'Tab' }, nativeCatalog);
    assert.equal(tab.model.action, action.id);
    assert.equal(tab.effect, undefined);
    for (const m of [root, tab.model, input(empty(), name + ' ', nativeCatalog, true)]) {
      assert.equal(keydown(m, { key: 'Enter', repeat: true }, nativeCatalog).effect, undefined);
      assert.equal(keydown(m, { key: 'Enter', ctrlKey: true }, nativeCatalog).effect, undefined);
      assert.equal(keydown(m, { key: 'Enter' }, nativeCatalog).effect?.kind, 'submit');
      assert.equal(primary(m, nativeCatalog).effect?.kind, 'submit');
    }
    const text = input(empty(), name + " don't lose this", nativeCatalog, true);
    assert.match(inputProblem(text, action) ?? '', /Clear the text/);
    assert.equal(primary(text, nativeCatalog).effect, undefined);
    assert.equal(command(text, nativeCatalog, 'back').model.input, "don't lose this");
    const chips = { ...tab.model, attachments: [localDocument] };
    assert.equal(primary(chips, nativeCatalog).effect, undefined);
    assert.deepEqual(primary({ ...root, attachments: chips.attachments }, nativeCatalog).model.attachments,
      chips.attachments);
    assert.equal(input(empty(), name + ' ', nativeCatalog, false).action, null);
  }
});

test('OPEN reviews one text target or local document and requires a separate confirmation', () => {
  const selected = primary(input(empty(), 'open', nativeCatalog, false), nativeCatalog);
  const action = nativeActions[2];
  assert.equal(selected.effect, undefined);
  assert.equal(primary(selected.model, nativeCatalog).effect, undefined);
  const m = input(selected.model, 'docs/資料.txt', nativeCatalog, false);
  assert.equal(primary(m, nativeCatalog).effect?.kind, 'preview-open');
  const reviewed = { ...m, openTarget: 'C:\\Workspace\\docs\\資料.txt' };
  assert.deepEqual(primary(reviewed, nativeCatalog).effect, {
    kind: 'submit', id: 'builtin:open', verb: 'open', text: m.input, filter: 'open',
    task: null, confirmedTarget: reviewed.openTarget,
  });
  assert.equal(primary(input(reviewed, 'different.txt', nativeCatalog, false), nativeCatalog)
    .effect?.kind, 'preview-open');
  assert.equal(hidden(reviewed, 12).openTarget, null);
  assert.equal(keydown(reviewed, { key: 'Enter', repeat: true }, nativeCatalog).effect, undefined);
  assert.equal(keydown(reviewed, { key: 'Enter', isComposing: true }, nativeCatalog).effect, undefined);
  assert.equal(canSubmit({ ...m, attachments: [localDocument] }, action), false);
  const attachment = { ...selected.model, attachments: [localDocument] };
  assert.equal(primary(attachment, nativeCatalog).effect?.kind, 'preview-open');
  assert.equal(canSubmit({ ...attachment, attachments: [localDocument, localDocument] }, action), false);
  assert.equal(canSubmit({ ...attachment, attachments: [{ ...localDocument, directory: true }] }, action), false);
  assert.equal(command(attachment, nativeCatalog, 'snip').effect, undefined);
});

test('an OPEN drop uses a web target from the browser before image staging', () => {
  assert.equal(droppedWebTarget('https://example.com/sample.png', 'https://example.com'),
    'https://example.com/sample.png');
  assert.equal(droppedWebTarget('blob:https://example.com/image', ' https://example.com/sample.png '),
    'https://example.com/sample.png');
  assert.equal(droppedWebTarget('data:image/png;base64,AAA=', 'a link to https://example.com'),
    undefined);
});

test('a late accepted failure is offered for explicit recovery without changing the newer draft', () => {
  const model = input(empty(), 'show ', nativeCatalog, true);
  const attempt = { epoch: 10, model, accepted: true };
  const newer = { epoch: 11, model: { ...empty(), input: 'newer draft' }, active: false, visible: true };
  assert.equal(failedSubmission(attempt, newer, false), 'recover');
  assert.equal(failedSubmission(attempt, newer, true), 'recover');
  const acceptedHide = { epoch: 10, model: empty(), active: false, visible: false };
  assert.equal(failedSubmission(attempt, acceptedHide, false), 'recover');
  assert.equal(failedSubmission(attempt, acceptedHide, true), 'reopen');
  assert.equal(failedSubmission({ ...attempt, accepted: false },
    { epoch: 10, model, active: true, visible: true }, false), 'inline');
  const panel = keydown(newer.model, { key: 'k', ctrlKey: true }, nativeCatalog).model;
  const filter = input(panel, 'restore latest', nativeCatalog, true);
  assert.equal(keydown(filter, { key: 'Enter' }, nativeCatalog, true).effect?.kind, 'restore-draft');
});

test('action and command selection survives refresh by ID and requires a choice after removal', () => {
  const reordered = { ...catalog, pinned: ['ask', 'done', 'todo'] };
  const root = withCatalog(empty(), catalog, reordered);
  assert.equal(selectedResult(root, reordered)?.id, 'action:todo');
  const missing = { ...reordered, actions: reordered.actions.filter((item) => item.id !== 'todo') };
  const stale = withCatalog(root, reordered, missing);
  assert.equal(selectedResult(stale, missing), undefined);
  assert.equal(keydown(stale, { key: 'Enter' }, missing).model.action, null);
  assert.equal(activateResult(stale, missing, 'action:todo').model.action, null);
  assert.equal(selectedResult(keydown(stale, { key: 'ArrowDown' }, missing).model, missing)?.id, 'action:ask');

  const draft = input(empty(), 'a retain the draft', catalog, true);
  const panel = keydown(draft, { key: 'k', ctrlKey: true }, catalog).model;
  assert.equal(selectedResult(panel, catalog)?.id, 'primary');
  const unavailable = { ...catalog, actions: catalog.actions.filter(({ id }) => id !== 'ask') };
  const refreshed = withCatalog(panel, catalog, unavailable);
  assert.equal(selectedResult(refreshed, unavailable), undefined);
  assert.equal(keydown(refreshed, { key: 'Enter' }, unavailable).effect, undefined);
  assert.equal(keydown(refreshed, { key: 'Escape' }, unavailable).model.input, draft.input);
});

test('a task is submitted without the filter and a new workspace needs a new task snapshot', () => {
  const task = { id: 'host-task', date: '2026-12-10', text: 'Ship feature', line: 8, recurring: false };
  const draft = withTasks(input(empty(), 'done Ship', catalog, true), [task]);
  assert.deepEqual(primary(draft, catalog).effect, {
    kind: 'submit', id: 'done', text: '', filter: 'done', task: task.id, verb: 'logDone',
  });
  const changed = { ...catalog, workspace: 'research', workspaceRevision: 'research/2' };
  const fresh = withCatalog(draft, catalog, changed);
  assert.equal(fresh.input, 'Ship');
  assert.equal(primary(fresh, changed).effect, undefined);
  assert.equal(primary(hidden(draft, 100), catalog).effect, undefined);
});

test('NOTE previews only on request, stages an editable excerpt and saves after explicit Enter', () => {
  const note: Action = {
    ...catalog.actions[0], id: 'builtin:note', icon: 'note', title: 'NOTE', aliases: ['note', 'n'],
    primary: { verb: 'saveNote', label: 'Save note' }, fallbackLabel: null,
  };
  const c = { ...catalog, actions: [...catalog.actions, note] };
  const url = 'https://example.test/引用#part';
  const attachment = { ...localDocument, id: 'note-file' };
  const editing = input({ ...empty(), attachments: [attachment] }, 'n ' + url, c, true);
  const panel = keydown(editing, { key: 'k', ctrlKey: true }, c).model;
  assert.equal(commands(panel, c).find(({ id }) => id === 'preview-page')?.title, 'Include page text…');
  assert.deepEqual(command(panel, c, 'preview-page').effect, { kind: 'preview-page', url });
  assert.equal(primary(editing, c).effect?.kind, 'submit');
  const review = { ...editing, pageReview: { kind: 'ready', url, page: {
    source: 'https://example.test/引用#part', text: 'One useful paragraph',
  } } as const };
  assert.equal(primary(review, c).effect, undefined);
  assert.equal(keydown(review, { key: 'Escape' }, c).model.input, url);
  assert.equal(command(review, c, 'keep-link').model.input, url);
  const staged = command(review, c, 'include-page');
  assert.equal(staged.effect, undefined);
  assert.equal(staged.model.input, url + '\n\n> One useful paragraph');
  assert.deepEqual(staged.model.attachments, [attachment]);
  assert.equal(staged.model.pageReview, null);
  assert.equal(keydown(staged.model, { key: 'Enter', isComposing: true }, c).effect, undefined);
  assert.equal(keydown(staged.model, { key: 'Enter', shiftKey: true }, c).handled, false);
  const verb = (ctrlKey: boolean) => keydown(staged.model, { key: 'Enter', ctrlKey }, c).effect;
  const save = verb(false), open = verb(true);
  assert.equal(save?.kind, 'submit');
  assert.equal(open?.kind, 'submit');
  if (save?.kind !== 'submit' || open?.kind !== 'submit') return;
  assert.equal(save.verb, 'saveNote');
  assert.equal(open.verb, 'saveAndOpen');
  assert.equal(save.text, staged.model.input);
  assert.equal(noteRetryKey(save, [attachment.id]), noteRetryKey(open, [attachment.id]));
  assert.notEqual(noteRetryKey(save, [attachment.id]), noteRetryKey(save, []));
  const attempt = { epoch: 7, model: staged.model, accepted: true };
  assert.equal(failedSubmission(attempt, { epoch: 7, model: empty(), active: false, visible: false }, true), 'reopen');
  assert.equal(failedSubmission(attempt,
    { epoch: 8, model: input(empty(), 'newer draft', c, false), active: false, visible: true }, true), 'recover');
  assert.equal(recoverEditing(attempt.model).input, staged.model.input);
  assert.equal(primary(input({ ...empty(), attachments: [attachment] }, 'note ', c, true), c).effect?.kind, 'submit');
});

test('DONE scopes the separate completion comment to the selected nonrecurring task', () => {
  const task = { id: 'review-task', text: 'Review report', recurring: false, line: 5, date: '2026-12-10' };
  const recurring = { ...task, id: 'recurring-report', recurring: true };
  const other = { ...task, id: 'other-report', text: 'Another report' };
  const draft = withTasks(input(empty(), 'done report', catalog, true), [task, recurring, other]);
  const start = command(draft, catalog, 'complete-with-comment');
  assert.equal(start.effect?.kind, 'focus-completion');
  const text = 'Sent to Alice\nUploaded a copy';
  const commenting = { ...start.model, completion: { task, text } };
  assert.equal(commenting.input, 'report');
  assert.deepEqual(primary(commenting, catalog).effect, {
    kind: 'submit', id: 'done', filter: 'done', text: '', task: task.id, verb: 'logDone', completionComment: text,
  });
  const first = primary(commenting, catalog).effect;
  const second = primary({ ...commenting, completion: { task, text: text + '.' } }, catalog).effect;
  assert.equal(first?.kind, 'submit');
  assert.equal(second?.kind, 'submit');
  if (first?.kind === 'submit' && second?.kind === 'submit')
    assert.notEqual(noteRetryKey(first, []), noteRetryKey(second, []));
  assert.equal(primary(withTasks(commenting, [other]), catalog).effect, undefined);
  assert.equal(activateResult(commenting, catalog, 'task:' + other.id).effect, undefined);
  assert.equal(primary(recoverEditing(commenting), catalog).effect, undefined);
  assert.equal(primary(withTasks(recoverEditing(commenting), [other, task]), catalog).effect?.kind, 'submit');
  assert.equal(command({ ...draft, selection: 'task:' + recurring.id }, catalog, 'complete-with-comment').effect, undefined);
  assert.equal(command({ ...draft, selection: 'done:log' }, catalog, 'complete-with-comment').effect, undefined);
  assert.equal(command(commenting, catalog, 'cancel-comment').model.input, 'report');
  assert.equal(command(commenting, catalog, 'cancel-comment').model.completion, null);
});

test('CALC previews locally, copies only explicitly, and preserves invalid expressions or chips', () => {
  const calc: Action = {
    ...catalog.actions[0], id: 'builtin:calc', title: 'CALC', icon: 'calc', aliases: ['calc'],
    input: 'calculation', attachmentPolicy: 'none', fallbackLabel: null, secondary: null,
    primary: { verb: 'copyResult', label: 'Copy result' },
  };
  const c = { ...catalog, actions: [...catalog.actions, calc] };
  const chooseCalc = primary(input(empty(), 'calc', c, false), c);
  assert.equal(chooseCalc.model.action, calc.id);
  assert.equal(chooseCalc.effect, undefined);
  const draft = input(empty(), 'calc 2*(3 + 4)', c, true);
  assert.equal(selectedResult(draft, c)?.title, '14');
  assert.equal(activateResult(draft, c, 'calculation:7').effect, undefined);
  assert.deepEqual(primary(draft, c).effect, { kind: 'copy-result', text: '14' });
  const panel = keydown(draft, { key: 'k', ctrlKey: true }, c).model;
  assert.deepEqual(keydown(panel, { key: 'Enter' }, c).effect, { kind: 'copy-result', text: '14' });
  for (const key of [
    { key: 'Enter', ctrlKey: true }, { key: 'Enter', shiftKey: true },
    { key: 'Enter', isComposing: true }, { key: 'Enter', repeat: true },
  ]) assert.equal(keydown(draft, key, c).effect, undefined);
  const invalid = input(draft, '5/0', c, true);
  assert.equal(calculation(invalid, calc)?.ok, false);
  assert.equal(primary(invalid, c).effect, undefined);
  const withChip = { ...draft, attachments: [localDocument] };
  assert.equal(calculation(withChip, calc), undefined);
  assert.deepEqual(primary(withChip, c).model.attachments, [localDocument]);
});

test('matchRanges highlights matched fuzzy characters and preserves original text', () => {
  assert.deepEqual(matchRanges('ws', 'Workspace'), [
    { text: 'W', hit: true },
    { text: 'ork', hit: false },
    { text: 's', hit: true },
    { text: 'pace', hit: false },
  ]);
  assert.deepEqual(matchRanges('', 'Workspace'), [{ text: 'Workspace', hit: false }]);
  assert.deepEqual(matchRanges('zzz', 'Workspace'), [{ text: 'Workspace', hit: false }]);
});

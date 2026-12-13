import { fuzzy, rows } from './match.ts';
import { requiresCommandReview } from './command-draft.ts';
import { appendPageExcerpt, noteAction, pageTarget } from './note-draft.ts';
import { composing, listKey, moveSelection, selected, type Key, type ResultRow, type Selection } from './results.ts';
import { searchLocation, searchTarget, searchVerbLabel, selectedSearch, type SearchTarget } from './search-results.ts';
import type { Attachment, SearchSelection, SearchVerb } from './types.ts';
import { actionRoute, type Catalog, type Submission } from './launcher-types.ts';
import {
  calculation, calculationRows, canAttach, canCapture, canSubmit, commandDefinitionChanged, doneRows,
  empty, inputProblem, pickerFor, primaryTitle, selectedAction, type Model,
} from './draft-model.ts';
import { resultRows } from './launcher-results.ts';

export * from './draft-model.ts';
export { resultRows, selectedResult, withCatalog, withSearch, withTasks } from './launcher-results.ts';

const searchCommands = {
  'search-open': 'open',
  'search-reveal': 'reveal',
  'search-code': 'code',
  'search-copy': 'copy',
  'search-attach': 'attach',
} as const satisfies Record<`search-${SearchVerb}`, SearchVerb>;
type SearchCommandId = keyof typeof searchCommands;
function isSearchCommand(id: CommandId): id is SearchCommandId {
  return Object.hasOwn(searchCommands, id);
}

export type CommandId =
  | SearchCommandId
  | 'workspace'
  | 'history'
  | 'conversations'
  | 'model'
  | 'primary'
  | 'secondary'
  | 'preview-page'
  | 'include-page'
  | 'keep-link'
  | 'complete-with-comment'
  | 'cancel-comment'
  | 'pick'
  | 'paste'
  | 'newline'
  | 'snip'
  | 'back'
  | 'clear'
  | 'restore-draft'
  | 'discard-draft'
  | 'command-activity'
  | 'settings'
  | 'move'
  | 'reload'
  | 'position'
  | 'ranking'
  | 'debug'
  | 'hide'
  | 'quit';
export interface PanelCommand extends ResultRow {
  id: CommandId;
  title: string;
  shortcut?: string;
}
export function commands(m: Model, c: Catalog, hasSavedDraft = false): PanelCommand[] {
  const action = selectedAction(m, c);
  const row = m.action === null ? selected(rows(c, m.input), m.selection) : undefined;
  const options: PanelCommand[] = [];
  if (actionRoute(action)?.kind === 'search') {
    const result = m.panel?.search && searchTarget(m.search, m.panel.search);
    if (result) result.hit.verbs.forEach((verb, index) => {
      options.push({
        id: `search-${verb}`, title: searchVerbLabel(verb, result.hit),
        generation: result.generation, shortcut: index === 0 ? 'Enter' : undefined,
        detail: searchLocation(result.hit),
      });
    });
  } else if (action && canSubmit(m, action) && (!m.testRevision || m.testRevision === c.workspaceRevision)) {
    const task = action.input === 'tasks' ? selected(doneRows(m), m.selection) : undefined;
    const detail = task?.title;
    options.push({ id: 'primary', title: m.testRevision && !action.command ? 'Send test' : primaryTitle(m, action), shortcut: 'Enter', detail });
    if (!m.testRevision && action.secondary && !(task?.kind === 'task' && task.task.recurring)) {
      options.push({ id: 'secondary', title: action.secondary.label, shortcut: 'Ctrl Enter', detail });
    }
    if (task?.kind === 'task' && !task.task.recurring && !m.completion)
      options.push({ id: 'complete-with-comment', title: 'Complete with comment…', detail });
  } else if (row) {
    options.push({
      id: 'primary',
      title: row.fallback ? 'Run fallback action' : row.action.input === 'none'
        ? row.action.primary.label : 'Choose selected action',
      shortcut: 'Enter',
    });
    if (row.fallback && row.action.secondary && primary(m, c, m.selection, true).effect)
      options.push({ id: 'secondary', title: row.action.secondary.label, shortcut: 'Ctrl Enter' });
  }
  if (noteAction(action) && pageTarget(m.input)) {
    if (!m.pageReview) options.push({ id: 'preview-page', title: 'Include page text…' });
    else {
      if (m.pageReview.kind === 'ready') options.push({ id: 'include-page', title: 'Include excerpt' });
      options.push({ id: 'keep-link', title: 'Keep link only' });
    }
  }
  if (m.completion) options.push({ id: 'cancel-comment', title: 'Cancel comment' });
  options.push(
    { id: 'workspace', title: 'Switch workspace', shortcut: 'Ctrl W' },
    { id: 'history', title: 'Open conversation history' },
    { id: 'conversations', title: 'Conversations and pending requests' },
    { id: 'command-activity', title: 'Command activity' },
  );
  if (!m.action || action?.primary.verb === 'ask')
    options.push({ id: 'model', title: 'Choose AI model' });
  if (m.action) options.push({ id: 'back', title: 'Choose another action' });
  if (canAttach(m, action))
    options.push({ id: 'pick', title: 'Attach files…', shortcut: 'Ctrl O' });
  if (!m.completion) options.push({ id: 'paste', title: 'Paste from clipboard' });
  if (!m.completion && (action?.input === 'content' || action?.input === 'optional'))
    options.push({ id: 'newline', title: 'Insert line break', shortcut: 'Shift Enter' });
  if (canCapture(m, action))
    options.push({ id: 'snip', title: 'Capture screen area', shortcut: 'Ctrl Shift S' });
  if (m.input || m.action || m.attachments.length)
    options.push({ id: 'clear', title: 'Clear draft', shortcut: 'Ctrl Shift Backspace' });
  if (hasSavedDraft)
    options.push(
      { id: 'restore-draft', title: 'Restore latest saved draft' },
      { id: 'discard-draft', title: 'Discard latest saved draft' },
    );
  options.push(
    { id: 'settings', title: 'Open settings', shortcut: 'Ctrl ,' },
    { id: 'reload', title: 'Reload settings' },
    { id: 'move', title: 'Move launcher with arrow keys' },
    { id: 'position', title: 'Reset window position' },
    { id: 'ranking', title: 'Reset action ranking' },
    { id: 'debug', title: 'Toggle latency overlay' },
    { id: 'hide', title: 'Hide launcher', shortcut: 'Esc' },
    { id: 'quit', title: 'Quit Order' },
  );
  return options
    .filter((o) => fuzzy(m.panel?.query ?? '', o.title) !== null)
    .map((option) => ({ ...option, layout: 'command' }));
}
export type SearchEffect = { kind: 'search-action'; request: SearchSelection; location: string };
export type Effect =
  | ({ kind: 'submit' | 'preview-open' } &
      Pick<Submission, 'id' | 'verb' | 'text' | 'filter' | 'task' | 'confirmedTarget' | 'completionComment'>)
  | { kind: 'preview-page'; url: string }
  | { kind: 'cancel-page-review' | 'focus-completion' }
  | { kind: 'copy-result'; text: string }
  | SearchEffect
  | {
      kind:
        | 'hide'
        | 'settings'
        | 'reload'
        | 'move'
        | 'position'
        | 'ranking'
        | 'debug'
        | 'quit'
        | 'pick'
        | 'paste'
        | 'newline'
        | 'snip'
        | 'restore-draft'
        | 'discard-draft';
    }
  | { kind: 'run-command' | 'review-command'; continueLatest?: boolean }
  | { kind: 'workspace' | 'history' | 'model' | 'conversations' | 'exec' | 'command-activity' };
export type Change = { model: Model; handled: boolean; effect?: Effect };
const change = (model: Model, effect?: Effect): Change => ({ model, handled: true, effect });
export function input(m: Model, value: string, c: Catalog, allowAlias: boolean): Model {
  if (m.panel) {
    if (m.panel.query === value) return m;
    return { ...m, panel: { ...m.panel, query: value, selection: undefined } };
  }
  if (value === m.input) return m;
  if (!m.action && allowAlias) {
    const space = value.indexOf(' ');
    if (space > 0) {
      const prefix = value.slice(0, space).toLowerCase();
      const action = c.actions.find((a) => a.aliases.some((alias) => alias.toLowerCase() === prefix));
      if (action && !m.input.toLowerCase().startsWith(prefix + ' '))
        return { ...m, action: action.id, input: value.slice(space + 1), chosenFrom: prefix, selection: undefined,
          search: null, commandDefinition: action.command };
    }
  }
  return { ...m, input: value, selection: m.completion ? m.selection : undefined,
    openTarget: null, search: null, pageReview: null };
}
export function primary(
  m: Model,
  c: Catalog,
  selection: Selection = m.selection,
  secondary = false,
  selectOnly = false,
): Change {
  if (m.testRevision && (m.testRevision !== c.workspaceRevision || secondary)) return change(m);
  if (m.action === null) {
    const row = selected(rows(c, m.input), selection);
    if (!row) return change(m);
    const picker = pickerFor(row.action);
    if (picker) return change({ ...m, input: '', selection: undefined }, { kind: picker });
    const draft = {
      ...m,
      action: row.action.id,
      input: row.fallback ? m.input : '',
      chosenFrom: row.fallback ? '' : m.input.trim().toLowerCase(),
      selection: undefined,
      tasks: null,
      search: null,
      commandDefinition: row.action.command,
    };
    const run = !selectOnly && (row.fallback || (row.action.input === 'none' && !secondary));
    if (run && row.fallback && row.action.input === 'tasks' && !inputProblem(draft, row.action)) {
      const operation = secondary ? row.action.secondary : row.action.primary;
      if (operation) return change(draft, {
        kind: 'submit', id: row.action.id, verb: operation.verb, text: draft.input,
        filter: draft.chosenFrom, task: null,
      });
    }
    return run ? primary(draft, c, undefined, secondary) : change(draft);
  }
  const action = selectedAction(m, c);
  if (!action || commandDefinitionChanged(m, action)) return change(m);
  const operation = secondary ? action.secondary : action.primary;
  if (!operation) return change(m);
  const route = actionRoute(action)?.kind;
  if (route === 'command') {
    if (!action.command || selectOnly || !canSubmit(m, action) || (secondary && action.command.kind !== 'prompt')) return change(m);
    const kind = requiresCommandReview(action.command, m.attachments.length, !!m.testRevision) ? 'review-command' : 'run-command';
    return change(m, secondary ? { kind, continueLatest: true } : { kind });
  }
  if (route === 'search') {
    if (secondary || selectOnly || inputProblem(m, action)) return change(m);
    const result = selectedSearch(m.search, selection);
    if (!result) return change(m);
    const draft = { ...m, selection: result.row.id };
    return runSearch(draft, result.target, result.row.hit.verbs[0]);
  }
  if (route === 'calculator') {
    const result = calculation(m, action);
    return !secondary && result?.ok &&
      selected(calculationRows(action, result), selection)
      ? change(m, { kind: 'copy-result', text: result.result }) : change(m);
  }
  const draft = { ...m, selection };
  if (route !== 'submit' || !canSubmit(draft, action)) return change(m);
  const row = action.input === 'tasks' ? selected(doneRows(draft), selection) : undefined;
  return change(row?.kind === 'task' ? { ...draft, selection: row.id } : draft, {
    kind: action.input === 'open' && draft.openTarget === null ? 'preview-open' : 'submit',
    id: action.id,
    verb: operation.verb,
    text: row?.kind === 'task' ? '' : m.input,
    filter: m.chosenFrom,
    task: row?.kind === 'task' ? row.task.id : null,
    ...(row?.kind === 'task' && m.completion?.text.trim() ? { completionComment: m.completion.text } : {}),
    ...(action.input === 'open' && draft.openTarget !== null
      ? { confirmedTarget: draft.openTarget }
      : {}),
  });
}
export function command(m: Model, c: Catalog, id: CommandId): Change {
  const next = { ...m, panel: null };
  if (id === 'complete-with-comment') {
    const row = selectedAction(m, c)?.input === 'tasks' && selected(doneRows(m), m.selection);
    return !m.completion && row && row.kind === 'task' && !row.task.recurring
      ? change({ ...next, selection: row.id, completion: { task: row.task, text: '' } }, { kind: 'focus-completion' })
      : change(m);
  }
  if (id === 'cancel-comment') return change({ ...next, completion: null });
  if (id === 'preview-page') {
    const url = noteAction(selectedAction(m, c)) && pageTarget(m.input);
    return !m.pageReview && url ? change(next, { kind: id, url }) : change(m);
  }
  if (id === 'include-page') {
    const value = m.pageReview && appendPageExcerpt(m.input, m.pageReview);
    return value ? change({ ...next, input: value, pageReview: null }) : change(m);
  }
  if (id === 'keep-link') return change({ ...next, pageReview: null }, { kind: 'cancel-page-review' });
  if (isSearchCommand(id)) return m.panel?.search
    ? runSearch(next, m.panel.search, searchCommands[id]) : change(m);
  if (id === 'primary') return primary(next, c);
  if (id === 'secondary') return primary(next, c, next.selection, true);
  if (id === 'back')
    return change({
      ...empty(),
      attachments: m.attachments,
      input: !selectedAction(m, c) || selectedAction(m, c)?.input === 'none' ? m.input : '',
    });
  if ((id === 'pick' && !canAttach(m, selectedAction(m, c))) ||
      (id === 'snip' && !canCapture(m, selectedAction(m, c))))
    return change(m);
  if (id === 'clear') return change(empty());
  return change(next, { kind: id });
}

function runSearch(m: Model, target: SearchTarget, verb: SearchVerb): Change {
  const row = searchTarget(m.search, target);
  return row?.hit.verbs.includes(verb) ? change(m, {
    kind: 'search-action', request: { ...target, verb }, location: searchLocation(row.hit),
  }) : change(m);
}

export function searchAttachmentDraft(c: Catalog, attachment: Attachment, location: string): Model | undefined {
  const chat = c.actions.find((action) => (action.kind === undefined || action.kind === 'builtin') && action.primary.verb === 'ask' &&
    action.attachmentPolicy === 'any');
  if (chat) return { ...empty(), action: chat.id, attachments: [attachment], input: location + '\n' };
}

export function activateResult(m: Model, c: Catalog, id: string, hasSavedDraft = false): Change {
  if (m.panel) {
    const row = selected(commands(m, c, hasSavedDraft), id);
    return row ? command(m, c, row.id) : change(m);
  }
  return primary(m, c, id);
}
export function keydown(m: Model, k: Key, c: Catalog, hasSavedDraft = false, searchRowRendered = true): Change {
  const pass: Change = { model: m, handled: false };
  if (composing(k) || k.altKey || k.metaKey) return pass;
  const key = k.key.toLowerCase();
  const intent = listKey(k, !m.action && !m.panel);
  if (intent === 'ignore') return change(m);
  if (intent === 'dismiss') {
    return m.panel
      ? change({ ...m, panel: null, escapeArmed: false })
      : m.pageReview ? command(m, c, 'keep-link')
      : change({ ...m, escapeArmed: true });
  }
  if (k.ctrlKey && key === 'k')
    return k.repeat ? change(m) : m.panel ? change({ ...m, panel: null }) : openActions(m, searchRowRendered);
  if (k.repeat && k.ctrlKey && (['w', ',', 'o'].includes(key) ||
      k.shiftKey && (key === 's' || key === 'backspace'))) return change(m);
  if (k.ctrlKey && key === 'w') return command(m, c, 'workspace');
  if (k.ctrlKey && key === ',') return command(m, c, 'settings');
  if (k.ctrlKey && key === 'o') return command(m, c, 'pick');
  if (k.ctrlKey && k.shiftKey && key === 's') return command(m, c, 'snip');
  if (k.ctrlKey && k.shiftKey && key === 'backspace') return command(m, c, 'clear');
  // Only a deliberate press removes the pill, not auto-repeat that just emptied the text.
  if (!m.panel && m.action && !m.input && key === 'backspace')
    return k.repeat ? change(m) : command(m, c, 'back');
  if (intent === 'activate' || intent === 'choose') {
    if (m.panel) {
      const item = selected(commands(m, c, hasSavedDraft), m.panel.selection);
      return item ? command(m, c, item.id) : change(m);
    }
    return primary(m, c, m.selection, !!k.ctrlKey, intent === 'choose');
  }
  if ((intent === 'next' || intent === 'previous') &&
      (m.panel || !m.action || ['tasks', 'search'].includes(selectedAction(m, c)?.input ?? ''))) {
    const selection = moveSelection(
      resultRows(m, c, hasSavedDraft),
      m.panel ? m.panel.selection : m.selection,
      intent === 'next' ? 1 : -1,
    );
    return change(m.panel ? { ...m, panel: { ...m.panel, selection } } : { ...m, selection });
  }
  return pass;
}
export function keyup(m: Model, k: Key): Change {
  if (k.key !== 'Escape' || !m.escapeArmed) return { model: m, handled: false };
  return change(
    { ...m, escapeArmed: false },
    composing(k) ? undefined : { kind: 'hide' },
  );
}
export function openActions(m: Model, searchRowRendered: boolean, row?: string): Change {
  const selection = row ?? m.selection;
  return change({ ...m, selection, panel: {
    query: '', selection: undefined,
    search: searchRowRendered ? selectedSearch(m.search, selection)?.target : undefined,
  } });
}

import { evaluateCalculation } from './calc.ts';
import { commandAttachmentProblem, hasUnplacedCommandText, requiresCommandReview, type CommandFields } from './command-draft.ts';
import { fuzzy } from './match.ts';
import type { CompletionDraft, PageReview } from './note-draft.ts';
import { selected, type ResultRow, type Selection } from './results.ts';
import type { SearchView } from './search-feed.ts';
import { selectedSearch, searchVerbLabel, type SearchTarget } from './search-results.ts';
import type { Attachment, CommandDefinition, TaskRow } from './types.ts';
import { actionRoute, type Action, type Catalog } from './launcher-types.ts';

export interface Model {
  attachments: Attachment[];
  action: string | null;
  input: string;
  chosenFrom: string;
  selection: Selection;
  panel: { query: string; selection: Selection; search?: SearchTarget } | null;
  hiddenAt: number | null;
  escapeArmed: boolean;
  tasks: TaskRow[] | null;
  search: SearchView | null;
  openTarget: string | null;
  pageReview: PageReview | null;
  completion: CompletionDraft | null;
  testRevision?: string;
  commandFields?: CommandFields;
  commandDefinition?: CommandDefinition;
}
export const empty = (): Model => ({
  attachments: [],
  action: null,
  input: '',
  chosenFrom: '',
  selection: undefined,
  panel: null,
  hiddenAt: null,
  escapeArmed: false,
  tasks: null,
  search: null,
  openTarget: null,
  pageReview: null,
  completion: null,
});
export type DoneRow = ResultRow & ({ kind: 'task'; task: TaskRow } | { kind: 'log' });
const doneIcon = { name: 'done', className: 'action-pill--done' };
export function doneRows(m: Model): DoneRow[] {
  if (!m.tasks && !m.attachments.length) return [];
  const tasks = m.attachments.length ? [] : m.tasks ?? [];
  return [
    ...tasks
      .filter((t) => fuzzy(m.input, t.text) !== null)
      .map((task): DoneRow => ({
        id: 'task:' + task.id, kind: 'task', task, layout: 'task', icon: doneIcon,
        title: task.text,
        detail: (task.recurring ? 'Recurring · ' : '') + task.date + ' · L' + task.line,
      })),
    {
      id: 'done:log', kind: 'log', layout: 'task', icon: doneIcon,
      title: m.input.trim() ? 'Log as done: ' + m.input
        : m.attachments.length ? 'Log attachments as done' : 'Type to log completed work',
      disabled: !m.input.trim() && !m.attachments.length,
    },
  ];
}
export function calculation(m: Model, action: Action | undefined) {
  if (action && isCalculator(action) && m.input.length && !inputProblem(m, action))
    return evaluateCalculation(m.input);
}
export function isCalculator(action: Action | undefined) {
  return actionRoute(action)?.kind === 'calculator';
}
export function calculationRows(action: Action | undefined, value: ReturnType<typeof calculation>): ResultRow[] {
  return action && value?.ok ? [{
    id: 'calculation:' + value.result,
    title: value.result,
    detail: action.primary.label,
    icon: { name: action.icon },
  }] : [];
}
export function selectedAction(m: Model, c: Catalog): Action | undefined {
  return m.action === null ? undefined : c.actions.find((a) => a.id === m.action);
}
export function pickerFor(action: Action | undefined) {
  const route = actionRoute(action);
  return route?.kind === 'chooser' ? route.chooser : undefined;
}
export function primaryTitle(m: Model, action: Action): string {
  if (action.command) {
    const review = requiresCommandReview(action.command, m.attachments.length, !!m.testRevision);
    if (action.command.kind === 'prompt') return review ? 'Review prompt' : action.primary.label;
    return review ? 'Review launch' : action.primary.label;
  }
  if (action.input === 'open' && m.openTarget !== null) return 'Open target';
  if (actionRoute(action)?.kind === 'search') {
    const row = selectedSearch(m.search, m.selection)?.row.hit;
    if (row) return searchVerbLabel(row.verbs[0], row);
  }
  const row = action.input === 'tasks' ? selected(doneRows(m), m.selection) : undefined;
  return row?.kind === 'task'
    ? row.task.recurring
      ? 'Open in note app'
      : 'Complete task'
    : action.primary.label;
}
// Only host-defined icons become style classes. A prompt's ID is user input.
export function actionClass(action: Action): string {
  return 'action-pill--' + action.icon;
}
export function canSubmit(m: Model, action: Action | undefined): boolean {
  const route = actionRoute(action)?.kind;
  if (!action || route === 'chooser' || m.pageReview) return false;
  if (commandDefinitionChanged(m, action)) return false;
  if (inputProblem(m, action)) return false;
  if (hasUnplacedCommandText(action.command, m.input)) return false;
  if (action.input === 'command') return !!action.command;
  if (route === 'calculator') return calculation(m, action)?.ok === true;
  if (route === 'search') return !!selectedSearch(m.search, m.selection);
  if (action.input === 'none') return true;
  if (action.input === 'open') return !!m.input.trim() || m.attachments.length === 1;
  if (m.attachments.length && !m.completion) return true;
  if (action.input === 'optional') return true;
  if (action.input === 'content') return !!m.input.trim();
  if (action.input !== 'tasks') return false;
  const row = selected(doneRows(m), m.selection);
  if (m.completion) return row?.kind === 'task' && !row.task.recurring && row.task.id === m.completion.task.id;
  return row?.kind === 'task' || (row?.kind === 'log' && !!m.input.trim());
}
export function inputProblem(m: Model, action: Action | undefined): string | undefined {
  if (action?.command)
    return commandAttachmentProblem(action.command, m.attachments);
  if (action?.attachmentPolicy === 'none' && m.attachments.length)
    return 'Remove the attachments or choose another action.';
  if (action?.input === 'none' && m.input.trim())
    return 'Clear the text to run this action, or choose another action.';
  if (action?.attachmentPolicy === 'oneFile' && m.attachments.length) {
    if (m.attachments.length > 1 || m.attachments[0].directory)
      return 'Use one local document. Remove extra attachments or folders.';
    if (m.input.trim()) return 'Use the URL or path, or remove the text to open the attachment.';
  }
}
export function canAttach(m: Model, action: Action | undefined): boolean {
  if (commandDefinitionChanged(m, action)) return false;
  if (action?.command) return action.command.acceptsFiles;
  return !m.completion && (!m.action || action?.attachmentPolicy === 'any' ||
    (action?.attachmentPolicy === 'oneFile' && !m.attachments.length && !m.input.trim()));
}
export function canCapture(m: Model, action: Action | undefined): boolean {
  if (commandDefinitionChanged(m, action)) return false;
  if (action?.command) return action.command.acceptsFiles;
  return !m.completion && (!m.action || action?.attachmentPolicy === 'any');
}
export function sameDraft(a: Model, b: Model): boolean {
  return a.action === b.action && a.input === b.input && a.attachments === b.attachments &&
    a.completion === b.completion && a.testRevision === b.testRevision && a.commandFields === b.commandFields &&
    a.commandDefinition === b.commandDefinition;
}
export function commandDefinitionChanged(m: Model, action: Action | undefined): boolean {
  return !!m.action && JSON.stringify(m.commandDefinition) !== JSON.stringify(action?.command ?? undefined);
}
export function hidden(m: Model, at: number): Model {
  return { ...m, panel: null, escapeArmed: false, hiddenAt: at, openTarget: null, search: null, pageReview: null,
    ...(m.tasks || m.search ? { tasks: null, selection: m.completion ? 'task:' + m.completion.task.id : undefined } : {}) };
}
export function recoverEditing(m: Model): Model {
  return { ...hidden(m, 0), hiddenAt: null, tasks: null,
    selection: m.selection?.startsWith('task:') ? m.selection : undefined };
}
export function restored(m: Model, now: number, lifetime: number): Model {
  if (m.hiddenAt !== null && now - m.hiddenAt >= lifetime * 1000) return empty();
  return { ...m, hiddenAt: null, escapeArmed: false };
}

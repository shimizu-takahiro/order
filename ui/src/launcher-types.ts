import { invoke } from '@tauri-apps/api/core';
import type {
  ActionId, ActionRoute, CommandAccepted, CommandConfirmation, CommandRequest as WireCommandRequest,
  CommandTestDraft as WireCommandTestDraft, SettingsTestDraft as WireSettingsTestDraft,
  NoteHandoff, Submission as WireSubmission, SubmissionAction, SubmissionOutcome, Verb, WireAction, WireCatalog,
} from './types.ts';

// The reducer uses opaque string keys for matching, selection and restored drafts.
// Only tagged catalog entries can supply an identity for an IPC request.
export type Action = Omit<WireAction, 'id' | 'kind' | 'route'> & {
  id: string;
  kind?: WireAction['kind'];
  route?: WireAction['route'];
  wireId?: ActionId;
};
export type Catalog = Omit<WireCatalog, 'actions' | 'defaultAction' | 'pinned' | 'hideOnBlur' | 'tintStrength' | 'workspaceId'> & {
  actions: Action[];
  defaultAction: string;
  pinned: string[];
  hideOnBlur: 'when-empty' | 'always' | 'never';
  tintStrength?: number;
  workspaceId?: string;
};
export type Submission = {
  id: string;
  verb: Verb;
  text: string;
  filter: string;
  task: string | null;
  completionComment?: string | null;
  confirmedTarget?: string | null;
  submissionId: string;
  attachments: string[];
  workspace?: string;
  workspaceRevision?: string;
};
export type CommandRequest = Omit<WireCommandRequest, 'action'> & { action: string };
export type SettingsTestDraft = Omit<WireSettingsTestDraft, 'action'> & { action: string };
export type CommandTestDraft = Omit<WireCommandTestDraft, 'action'> & { action: string };

export function actionKey(id: ActionId): string {
  return 'builtin' in id ? id.builtin : 'custom:' + id.custom;
}

export function actionRoute(action: Action | undefined): ActionRoute | undefined {
  if (!action || action.route || action.wireId) return action?.route;
  // Reducer-only action descriptions carry the operation and input independently.
  if (action.command) return { kind: 'command' };
  if (action.input === 'calculation') return { kind: 'calculator' };
  const { verb } = action.primary;
  if (action.input === 'search' && (verb === 'find' || verb === 'grep')) return { kind: 'search', mode: verb };
  if (action.input === 'picker' && (verb === 'workspace' || verb === 'history' || verb === 'exec'))
    return { kind: 'chooser', chooser: verb };
  return { kind: 'submit' };
}

export function decodeCatalog(wire: WireCatalog): Catalog {
  const actions = wire.actions.map((action) => ({
    ...action, id: actionKey(action.id), wireId: action.id,
  }));
  return {
    ...wire, actions, defaultAction: actionKey(wire.defaultAction), pinned: wire.pinned.map(actionKey),
    hideOnBlur: wire.hideOnBlur === 'whenEmpty' ? 'when-empty' : wire.hideOnBlur,
  };
}

export function decodeTest(test: WireSettingsTestDraft): SettingsTestDraft {
  return { ...test, action: actionKey(test.action) };
}

export function decodeCommandTest(test: WireCommandTestDraft): CommandTestDraft {
  return { ...test, action: actionKey(test.action) };
}

function wireId(catalog: Catalog, key: string): ActionId {
  const action = catalog.actions.find((item) => item.id === key);
  if (!action?.wireId) throw new Error('Action unavailable. Choose the action again.');
  return action.wireId;
}

export function encodeSubmission(catalog: Catalog, draft: Submission): WireSubmission {
  const selected = catalog.actions.find(({ id }) => id === draft.id);
  if (!selected?.wireId || !('builtin' in selected.wireId) || selected.route?.kind !== 'submit')
    throw new Error('Action unavailable. Choose the action again.');
  const verb = selected.primary.verb;
  if (draft.verb !== verb && draft.verb !== selected.secondary?.verb)
    throw new Error('This command is unavailable for the selected action.');
  const { submissionId, filter, workspace, workspaceRevision, text, attachments, task } = draft;
  const content = { text, attachments };
  const handoff: NoteHandoff = draft.verb === 'saveAndOpen' ? 'saveAndOpen' : 'save';
  let action: SubmissionAction;
  switch (verb) {
    case 'addTask':
      action = { kind: 'note', mutation: { kind: 'addTask', content }, handoff };
      break;
    case 'logDone':
      if (task !== null && attachments.length) throw new Error('Remove attachments to complete a selected task.');
      action = { kind: 'note', handoff, mutation: task === null ? { kind: 'logDone', content }
        : { kind: 'completeTask', task, comment: draft.completionComment ?? undefined } };
      break;
    case 'saveNote':
      action = { kind: 'note', mutation: { kind: 'capture', content }, handoff };
      break;
    case 'ask':
      action = { kind: 'ask', content, continueLatest: draft.verb === 'continueLatest' };
      break;
    case 'show':
    case 'code':
      if (text.trim() || attachments.length) throw new Error('This command does not take text or attachments.');
      action = { kind: verb };
      break;
    case 'open':
      if (attachments.length > 1 || (!!text.trim() === !!attachments.length))
        throw new Error('Enter a web URL or workspace file path, or attach one local document.');
      action = { kind: 'open', confirmedTarget: draft.confirmedTarget ?? undefined,
        target: attachments.length ? { kind: 'attachment', attachment: attachments[0] } : { kind: 'text', text } };
      break;
    default:
      throw new Error('This command is unavailable for the selected action.');
  }
  return { action, submissionId, filter, workspace, workspaceRevision };
}

export function submit(catalog: Catalog, epoch: number, draft: Submission) {
  return invoke<SubmissionOutcome>('submit', { epoch, request: encodeSubmission(catalog, draft) });
}

export function previewOpen(catalog: Catalog, epoch: number, draft: Submission) {
  return invoke<string>('preview_open', { epoch, request: encodeSubmission(catalog, draft) });
}

export function previewCommand(catalog: Catalog, draft: CommandRequest) {
  const request: WireCommandRequest = { ...draft, action: wireId(catalog, draft.action) };
  return invoke<CommandConfirmation>('preview_command', { request });
}

export function confirmCommand(catalog: Catalog, draft: CommandRequest, confirmationId: string) {
  const request: WireCommandRequest = { ...draft, action: wireId(catalog, draft.action) };
  return invoke<CommandAccepted>('confirm_command', { request, confirmationId });
}

export function runCommand(catalog: Catalog, draft: CommandRequest) {
  const request: WireCommandRequest = { ...draft, action: wireId(catalog, draft.action) };
  return invoke<CommandAccepted>('run_command', { request });
}

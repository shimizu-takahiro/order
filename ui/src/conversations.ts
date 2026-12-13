import { keepSelection, type ResultRow, type Selection } from './results.ts';
import type { Transfer } from './intake.ts';
import type {
  Attachment,
  BarRequest as PendingRequest,
  BarThread as ConversationThread,
  ChatBarState as ConversationSnapshot,
} from './types.ts';

export type { ConversationSnapshot, ConversationThread, PendingRequest };

export type ConversationMode =
  | { kind: 'picker'; returnToReply?: string }
  | { kind: 'reply'; id: string }
  | { kind: 'request'; id: string; request: string; returnToReply?: string };
export type Caret = [start: number, end: number, direction: 'forward' | 'backward' | 'none'];

export interface ReplyDraft {
  text: string;
  caret: Caret;
  chips: Attachment[];
  pending: number;
  sending: boolean;
}

export function emptyReply(): ReplyDraft {
  return { text: '', caret: [0, 0, 'none'], chips: [], pending: 0, sending: false };
}

export function readCaret(field: HTMLTextAreaElement): Caret {
  return [field.selectionStart, field.selectionEnd, field.selectionDirection];
}

export function updateReply(
  drafts: ReadonlyMap<string, ReplyDraft>,
  id: string,
  patch: Partial<ReplyDraft>,
): ReadonlyMap<string, ReplyDraft> {
  return new Map(drafts).set(id, { ...(drafts.get(id) ?? emptyReply()), ...patch });
}

/** Apply intake to the owning draft even when another thread currently has focus. */
export function receiveReply(draft: ReplyDraft, { chips, text }: Transfer): Partial<ReplyDraft> {
  const [start, end] = draft.caret;
  const next: Partial<ReplyDraft> = { chips: [...draft.chips, ...chips] };
  if (text) {
    next.text = draft.text.slice(0, start) + text + draft.text.slice(end);
    next.caret = [start + text.length, start + text.length, 'none'];
  }
  return next;
}

export function requestTitle(request: PendingRequest) {
  return request.kind === 'permission' ? request.tool.title || 'Permission requested'
    : request.form.title || request.form.message || 'Question';
}

export type ConversationRow = ResultRow & { thread: string; request?: string };

export function conversationRows(snapshot: ConversationSnapshot): ConversationRow[] {
  const details = (thread: ConversationThread) => [thread.workspace, thread.provider, thread.model].filter(Boolean).join(' · ');
  const pending = snapshot.threads.flatMap((thread) => thread.pending.map((request) => ({
    id: 'request:' + JSON.stringify([thread.id, request.id]),
    thread: thread.id,
    request: request.id,
    title: requestTitle(request),
    detail: [thread.title, details(thread)].filter(Boolean).join(' · '),
    icon: { name: request.kind === 'permission' ? 'warning' : 'ask' },
  })));
  const replies = snapshot.threads.map((thread) => ({
    id: 'reply:' + thread.id,
    thread: thread.id,
    title: thread.title || 'Conversation',
    detail: details(thread),
    marked: snapshot.selected === thread.id,
    icon: { name: 'ask' },
  }));
  return [...pending, ...replies];
}

/** Enter stays bound to the previous row across incoming requests and disappearances. */
export function keepConversationSelection(
  previous: ConversationRow[] | undefined,
  next: ConversationRow[],
  selection: Selection,
): Selection {
  return previous ? keepSelection(previous, next, selection) ?? null : selection;
}

export function liveRequest(thread: ConversationThread | undefined, mode: ConversationMode | null) {
  if (mode?.kind !== 'request' || thread?.id !== mode.id || !thread.turn) return undefined;
  const request = thread.pending.find((entry) => entry.id === mode.request);
  if (request) return { request, thread: thread.id, turn: thread.turn };
}

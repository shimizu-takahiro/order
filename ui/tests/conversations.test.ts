import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  conversationRows,
  emptyReply,
  keepConversationSelection,
  liveRequest,
  receiveReply,
  updateReply,
  type ConversationSnapshot,
  type ConversationThread,
  type ReplyDraft,
} from '../src/conversations.ts';
import { selected } from '../src/results.ts';
import type { Attachment } from '../src/types.ts';

const task: Attachment = {
  id: 'attached', name: 'task.txt', mediaType: 'text/plain', size: 3, thumbnail: null, directory: false,
};
const form = { title: 'Pick a project', message: 'Where should work start?', fields: [] };
const thread = (id: string): ConversationThread => ({
  id, title: id, workspace: id + ' space', provider: 'Test provider', model: 'Test model',
  turn: id + ' turn', status: 'working', savable: null, pending: [],
});
const question = (id: string) => ({ kind: 'form' as const, id, form });
const state = (...threads: ConversationThread[]): ConversationSnapshot => ({
  selected: threads[0]?.id ?? null, threads, shortcut: 'Alt+Shift+Space', writerError: null, opened: null, authority: null,
});

test('a delayed intake retains the owning text selection, attachment and pending state', () => {
  let drafts: ReadonlyMap<string, ReplyDraft> = new Map();
  drafts = updateReply(drafts, 'a', { text: 'left removed right', caret: [5, 12, 'backward'], pending: 1 });
  drafts = updateReply(drafts, 'b', { text: 'different draft', caret: [2, 5, 'forward'] });
  const before = drafts.get('b');
  const patch = receiveReply(drafts.get('a')!, { text: 'added', chips: [task] });
  drafts = updateReply(drafts, 'a', { ...patch, pending: 0 });
  assert.equal(drafts.get('b'), before);
  assert.deepEqual(drafts.get('a'), { ...emptyReply(), text: 'left added right', caret: [10, 10, 'none'], chips: [task] });
});

test('pending requests on either thread cannot replace the current Enter target', () => {
  const a = thread('a');
  const b = thread('b');
  const before = conversationRows(state(a, b));
  const incoming = conversationRows(state({ ...a, pending: [question('one'), question('two')] }, {
    ...b, pending: [question('three')],
  }));
  const selection = keepConversationSelection(before, incoming, undefined);
  assert.equal(selected(incoming, selection)?.id, 'reply:a');
  assert.deepEqual(incoming.filter((row) => row.request).map((row) => [row.thread, row.request]), [
    ['a', 'one'], ['a', 'two'], ['b', 'three'],
  ]);

  const firstPending = incoming[0].id;
  const resolved = conversationRows(state(a, b));
  assert.equal(selected(resolved, keepConversationSelection(incoming, resolved, firstPending)), undefined);
  assert.equal(selected(incoming, keepConversationSelection([], incoming, undefined)), undefined);
});

test('an explicit request is scoped to its owning thread and turn and expires when it is withdrawn', () => {
  const a = { ...thread('a'), pending: [question('one'), question('two')] };
  const b = { ...thread('b'), pending: [question('one')] };
  const requestMode = { kind: 'request' as const, id: a.id, request: 'one' };
  assert.equal(liveRequest(a, requestMode)?.turn, a.turn);
  assert.equal(liveRequest(b, requestMode), undefined);
  assert.equal(liveRequest(a, { kind: 'reply', id: a.id }), undefined);
  assert.equal(liveRequest({ ...a, turn: 'next', pending: [question('two')] }, requestMode), undefined);
});

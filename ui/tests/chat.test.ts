import { test } from 'node:test';
import assert from 'node:assert/strict';
import { finished, mergeTurns } from '../src/chat.ts';

test('cached turns come from the previous view and new ones replace it', () => {
  const old = [
    { id: 'a', ended: 1, text: 'first' },
    { id: 'b', ended: null, text: 'stream' },
  ];
  assert.deepEqual(finished(old), ['a']);
  const merged = mergeTurns(old, [
    { id: 'a', cached: true },
    { id: 'b', ended: 2, text: 'stream done' },
  ]);
  assert.deepEqual(merged, [old[0], { id: 'b', ended: 2, text: 'stream done' }]);
  assert.equal(merged?.[0], old[0]);
});

test('an unknown cached turn asks for a complete snapshot', () => {
  assert.equal(mergeTurns([], [{ id: 'x', cached: true }]), null);
});

import { applyEvents, elapsed, restoredNote } from '../src/chat.ts';

const turn = (id: string) => ({
  id,
  text: 'q',
  attachments: [],
  answer: { blocks: [], tail: '' },
  restored: null,
  thought: '',
  tools: [],
  approvals: [],
  forms: [],
  decisions: [],
  status: 'working',
  error: null,
  started: 0,
  ended: null,
});
const base = { id: 't', workspace: 'w', provider: 'p', model: '', turns: [turn('a')] };

test('streamed events apply in order and skip what the snapshot holds', () => {
  const r = applyEvents(base, 4, [
    { thread: 't', seq: 4, kind: 'tail', turn: 'a', html: 'old' },
    { thread: 'other', seq: 5, kind: 'model', model: 'x' },
    { thread: 't', seq: 5, kind: 'block', turn: 'a', index: 0, html: '<p>one</p>' },
    { thread: 't', seq: 6, kind: 'tail', turn: 'a', html: '<p>tw</p>' },
    { thread: 't', seq: 7, kind: 'tool', turn: 'a', tool: { id: 'x', kind: null, paths: [], title: 'Read', detail: null, status: 'pending' } },
    { thread: 't', seq: 8, kind: 'tool', turn: 'a', tool: { id: 'x', kind: null, paths: [], title: 'Read', detail: null, status: 'completed' } },
    { thread: 't', seq: 9, kind: 'status', turn: 'a', status: 'complete', error: null, ended: 5 },
  ]);
  assert.equal(r.resync, false);
  assert.equal(r.seq, 9);
  const a = r.thread!.turns[0];
  assert.deepEqual(a.answer, { blocks: ['<p>one</p>'], tail: '<p>tw</p>' });
  assert.equal(a.tools.length, 1);
  assert.equal(a.tools[0].status, 'completed');
  assert.equal(a.ended, 5);
  assert.equal(base.turns[0].answer.blocks.length, 0, 'the old view is not mutated');
});

test('events repeating what the snapshot already rendered change nothing', () => {
  const rendered = {
    ...base,
    turns: [{ ...turn('a'), answer: { blocks: ['<p>one</p>', '<p>two</p>'], tail: '<p>th</p>' } }],
  };
  const r = applyEvents(rendered, 2, [
    { thread: 't', seq: 3, kind: 'block', turn: 'a', index: 0, html: '<p>one</p>' },
    { thread: 't', seq: 4, kind: 'block', turn: 'a', index: 1, html: '<p>two</p>' },
    { thread: 't', seq: 5, kind: 'tail', turn: 'a', html: '<p>th</p>' },
  ]);
  assert.equal(r.resync, false);
  assert.deepEqual(r.thread!.turns[0].answer, rendered.turns[0].answer);
  // A stream that resumes behind the snapshot keeps the later blocks it holds.
  const partial = applyEvents(rendered, 2, [
    { thread: 't', seq: 3, kind: 'block', turn: 'a', index: 0, html: '<p>one</p>' },
  ]);
  assert.deepEqual(partial.thread!.turns[0].answer.blocks, ['<p>one</p>', '<p>two</p>']);
});

test('a gap or an unknown turn asks for a snapshot', () => {
  assert.equal(applyEvents(base, 1, [{ thread: 't', seq: 3, kind: 'model', model: 'x' }]).resync, true);
  assert.equal(
    applyEvents(base, 1, [{ thread: 't', seq: 2, kind: 'tail', turn: 'zzz', html: '' }]).resync,
    true,
  );
  const retried = applyEvents(base, 1, [{ thread: 't', seq: 2, kind: 'turn', turn: turn('b'), replaces: 'a' }]);
  assert.deepEqual(
    retried.thread!.turns.map((t) => t.id),
    ['b'],
  );
});

test('a restored turn records what was restored and names it', () => {
  const r = applyEvents(base, 1, [
    { thread: 't', seq: 2, kind: 'restored', turn: 'a', restored: { turns: 3, omitted: 1 } },
  ]);
  assert.deepEqual(r.thread!.turns[0].restored, { turns: 3, omitted: 1 });
  assert.equal(
    restoredNote('Claude', { turns: 3, omitted: 1 }),
    'New Claude session · 3 earlier turns restored from history (1 older left out)',
  );
  assert.equal(restoredNote('Copilot', { turns: 1, omitted: 0 }), 'New Copilot session · 1 earlier turn restored from history');
});

test('form events show pending questions without changing approvals or transcript content', () => {
  const form = { title: 'Question', message: 'Pick a group.', fields: [] };
  const pending = applyEvents(base, 4, [
    { thread: 't', seq: 5, kind: 'forms', turn: 'a', forms: [{ id: 'request', form }] },
  ]);
  assert.equal(pending.resync, false);
  assert.deepEqual(pending.thread?.turns[0].forms, [{ id: 'request', form }]);
  assert.equal(pending.thread?.turns[0].approvals, base.turns[0].approvals);
  assert.equal(pending.thread?.turns[0].answer, base.turns[0].answer);
  const answered = applyEvents(pending.thread, 5, [{ thread: 't', seq: 6, kind: 'forms', turn: 'a', forms: [] }]);
  assert.deepEqual(answered.thread?.turns[0].forms, []);
});

test('elapsed time reads as seconds, then minutes', () => {
  assert.equal(elapsed(4200), '4.2 s');
  assert.equal(elapsed(65_000), '1:05');
});

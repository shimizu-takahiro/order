import assert from 'node:assert/strict';
import test from 'node:test';
import { SearchFeed, type SearchScope, type SearchView } from '../src/search-feed.ts';
import type { SearchBatch, SearchRequest, SearchRow } from '../src/types.ts';

const scope: SearchScope = { epoch: 2, workspaceRevision: '7', mode: 'grep', text: 'invoice' };
const row = (id: string): SearchRow => ({ id, path: `${id}.md`, line: 2, snippet: 'invoice', verbs: ['code'] });
function batch(request: SearchRequest, seq: number, options: Partial<SearchBatch> = {}): SearchBatch {
  const { epoch, generation, workspaceRevision } = request;
  return { epoch, generation, workspaceRevision, seq, rows: [], status: 'running', skipped: 0, message: null, ...options };
}

test('debounces committed text, cancels an issued request immediately and rejects old workspace batches', async (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const issued: SearchRequest[] = [];
  const cancelled: number[] = [];
  const published: (SearchView | null)[] = [];
  let failOld!: (error: Error) => void;
  const feed = new SearchFeed(
    (request) => {
      issued.push(request);
      return issued.length === 1 ? new Promise((_, reject) => { failOld = reject; }) : Promise.resolve();
    },
    async ({ generation }) => { cancelled.push(generation); },
    (view) => published.push(view),
  );

  feed.setScope({ ...scope, text: 'inv' });
  t.mock.timers.tick(59);
  feed.setScope(scope);
  t.mock.timers.tick(59);
  assert.equal(issued.length, 0);
  t.mock.timers.tick(1);
  assert.equal(issued[0].text, 'invoice');

  const next = { ...scope, workspaceRevision: '8', text: 'tax' };
  feed.setScope(next);
  assert.deepEqual(cancelled, [issued[0].generation]);
  t.mock.timers.tick(60);
  const tax = issued[1];
  failOld(Error('stale failure'));
  await Promise.resolve();
  feed.accept(batch(tax, 1, { rows: [row('tax')], status: 'complete' }));
  feed.accept(batch(issued[0], 1, { rows: [row('invoice')], status: 'complete' }));
  assert.deepEqual(published.at(-1)?.rows.map((hit) => hit.id), ['tax']);
  assert.equal(published.at(-1)?.status, 'complete');

  feed.setScope(null);
  assert.equal(published.at(-1), null);
  assert.deepEqual(cancelled, [issued[0].generation, tax.generation]);
  feed.setScope({ ...next, epoch: 3 });
  feed.accept(batch(tax, 2, { rows: [row('old-tax')], status: 'truncated' }));
  assert.deepEqual(published.at(-1)?.rows, []);
  feed.setScope(null);
});

test('publishes progressive batches with a single terminal state despite reversed delivery', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const published: (SearchView | null)[] = [];
  const feed = new SearchFeed(async () => {}, async () => {}, (view) => published.push(view));
  feed.setScope(scope);
  const request = published[0]!.request;
  t.mock.timers.tick(60);

  feed.accept(batch(request, 1, { rows: [row('a')] }));
  assert.deepEqual(published.at(-1)?.rows.map((hit) => hit.id), ['a']);
  feed.accept(batch(request, 3, { rows: [row('c')], status: 'truncated', skipped: 4 }));
  feed.accept(batch(request, 1, { rows: [row('stale-duplicate')] }));
  assert.equal(published.at(-1)?.status, 'running');
  feed.accept(batch(request, 2, { rows: [row('b')] }));
  feed.accept(batch(request, 4, { rows: [row('late')], status: 'complete' }));
  assert.deepEqual(published.at(-1)?.rows.map((hit) => hit.id), ['a', 'b', 'c']);
  assert.equal(published.at(-1)?.status, 'truncated');
  assert.equal(published.at(-1)?.skipped, 4);
});

test('a persistent gap makes the partial results non-current and releases the request', (t) => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const cancelled: number[] = [];
  const published: (SearchView | null)[] = [];
  const feed = new SearchFeed(async () => {}, async ({ generation }) => { cancelled.push(generation); },
    (view) => published.push(view));
  feed.setScope(scope);
  const request = published[0]!.request;
  t.mock.timers.tick(60);
  feed.accept(batch(request, 1, { rows: [row('a')] }));
  feed.accept(batch(request, 3, { status: 'complete' }));
  t.mock.timers.tick(10000);
  assert.equal(published.at(-1)?.status, 'running');
  t.mock.timers.tick(2000);
  assert.equal(published.at(-1)?.status, 'failed');
  assert.match(published.at(-1)?.message ?? '', /did not arrive/);
  assert.deepEqual(cancelled, [request.generation]);
  assert.equal(feed.matches(request), false);
});

import test from 'node:test';
import assert from 'node:assert/strict';
import { appendPageExcerpt, pageTarget, PagePreviewFeed, type PageReview } from '../src/note-draft.ts';
import type { PagePreview } from '../src/types.ts';

test('only a standalone HTTPS URL can be previewed and fetched text becomes literal Markdown', () => {
  const url = 'https://example.test/日本語?q=a#section';
  assert.equal(pageTarget(' ' + url), url);
  for (const value of ['http://example.test', 'https://alice@example.test', url + '\nMore words',
    'https://example.test/<' + 'script>', 'https://example.test\\path'])
    assert.equal(pageTarget(value), undefined);
  const review = { kind: 'ready', url, page: {
    source: 'https://elsewhere.test/result',
    text: '[Link](https://example.test)\r\n<img src=x>\n![[other file]]\n::: directive\n```',
  } } as const;
  assert.equal(appendPageExcerpt(url, review), [
    url, '', 'Page source: <https://elsewhere.test/result>', '',
    String.raw`> \[Link\]\(https\:\/\/example\.test\)`,
    String.raw`> \<img src\=x\>`,
    String.raw`> \!\[\[other file\]\]`,
    String.raw`> \:\:\: directive`,
    '> \\`\\`\\`',
  ].join('\n'));
  assert.equal(appendPageExcerpt(url + ' changed', review), undefined);
  assert.equal(appendPageExcerpt(url, { ...review, page: { ...review.page, source: 'http://elsewhere.test' } }), undefined);
});

test('late page results cannot replace a newer request or a cancelled review', async () => {
  const review: PageReview[] = [];
  const complete = new Map<number, (page: PagePreview) => void>();
  const feed = new PagePreviewFeed((epoch) => new Promise((resolve) => complete.set(epoch, resolve)),
    (item) => review.push(item));
  const url = 'https://old.test', nextUrl = 'https://new.test';
  assert.equal(complete.size, 0, 'no request runs until explicitly started');
  const first = feed.start(1, url);
  const second = feed.start(2, nextUrl);
  complete.get(1)!({ source: url, text: 'Late' });
  await first;
  assert.deepEqual(review.at(-1), { kind: 'loading', url: nextUrl });
  feed.cancel();
  complete.get(2)!({ source: nextUrl, text: 'Cancelled' });
  await second;
  assert.deepEqual(review.map(({ kind }) => kind), ['loading', 'loading']);
  const broken = new PagePreviewFeed(async () => { throw Error('Unavailable'); }, (item) => review.push(item));
  await broken.start(3, url);
  assert.deepEqual(review.at(-1), { kind: 'failed', url, error: 'Error: Unavailable' });
});

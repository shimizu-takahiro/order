import type { Action } from './launcher-types.ts';
import type { PagePreview, TaskRow } from './types.ts';

export type CompletionDraft = { task: TaskRow; text: string };

export function noteAction(action: Action | undefined) {
  return action?.primary.verb === 'saveNote';
}

export function pageTarget(value: string): string | undefined {
  const candidate = value.trim();
  if (!/^https:\/\/[^\s<>\\]+$/i.test(candidate)) return;
  try {
    const url = new URL(candidate);
    if (url.protocol === 'https:' && !url.username && !url.password) return candidate;
  } catch {
    // Ordinary Markdown can be saved without fetching a page.
  }
}

export type PageReview =
  | { kind: 'loading'; url: string }
  | { kind: 'ready'; url: string; page: PagePreview }
  | { kind: 'failed'; url: string; error: string };

export class PagePreviewFeed {
  private request: object | undefined;
  private readonly load: (epoch: number, url: string) => Promise<PagePreview>;
  private readonly publish: (review: PageReview) => void;

  constructor(load: PagePreviewFeed['load'], publish: PagePreviewFeed['publish']) {
    this.load = load;
    this.publish = publish;
  }

  cancel() {
    this.request = undefined;
  }

  async start(epoch: number, url: string) {
    const request = {};
    this.request = request;
    this.publish({ kind: 'loading', url });
    try {
      const page = await this.load(epoch, url);
      if (this.request === request) this.publish({ kind: 'ready', url, page });
    } catch (error) {
      if (this.request === request) this.publish({ kind: 'failed', url, error: String(error) });
    } finally {
      if (this.request === request) this.cancel();
    }
  }
}

export function appendPageExcerpt(markdown: string, review: PageReview): string | undefined {
  if (review.kind !== 'ready' || pageTarget(markdown) !== review.url) return;
  const source = pageTarget(review.page.source);
  if (!source) return;
  const finalUrl = new URL(source).href;
  // Escape ASCII punctuation so fetched text stays literal, including Obsidian embeds.
  const excerpt = review.page.text.replace(/\r\n?/g, '\n').split('\n')
    .map((line) => '> ' + line.trim().replace(/[!-/:-@\[-`{-~]/g, '\\$&'))
    .join('\n');
  const attribution = finalUrl === new URL(review.url).href ? '' : `Page source: <${finalUrl}>\n\n`;
  return markdown + '\n\n' + attribution + excerpt;
}

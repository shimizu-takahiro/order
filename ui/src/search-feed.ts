import type { SearchBatch, SearchRequest, SearchRow, SearchSelection } from './types.ts';

export type SearchScope = Omit<SearchRequest, 'generation'>;
export interface SearchView {
  request: SearchRequest;
  rows: readonly SearchRow[];
  status: SearchBatch['status'];
  skipped: number;
  message: string | null;
}

const sameScope = (a: SearchScope, b: SearchScope) =>
  a.epoch === b.epoch && a.workspaceRevision === b.workspaceRevision &&
  a.mode === b.mode && a.text === b.text;

// The host permits at most 1,000 hits, plus a terminal batch.
const maxSequence = 1001;

interface Stream {
  view: SearchView;
  next: number;
  pending: Map<number, SearchBatch>;
  rows: Map<string, SearchRow>;
  started: boolean;
}

// The page allocates increasing generations. A completed search stays current
// until its rows have been retired, since activating one needs its ID.
export class SearchFeed {
  private stream: Stream | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private watchdog: ReturnType<typeof setTimeout> | undefined;
  private generation = 0;
  private readonly start: (request: SearchRequest) => Promise<unknown>;
  private readonly cancel: (request: Pick<SearchRequest, 'epoch' | 'generation'>) => Promise<unknown>;
  private readonly publish: (view: SearchView | null) => void;
  private readonly debounceMs: number;

  constructor(start: SearchFeed['start'], cancel: SearchFeed['cancel'], publish: SearchFeed['publish'], debounceMs = 60) {
    this.start = start;
    this.cancel = cancel;
    this.publish = publish;
    this.debounceMs = debounceMs;
  }

  setScope(scope: SearchScope | null) {
    const previous = this.stream;
    if (previous && scope && sameScope(previous.view.request, scope)) return;
    if (!previous && !scope) return;
    this.stream = null;
    clearTimeout(this.timer);
    clearTimeout(this.watchdog);
    if (previous) this.release(previous);
    if (!scope) {
      this.publish(null);
      return;
    }
    const request = { ...scope, generation: ++this.generation };
    const view: SearchView = { request, rows: [], status: 'running', skipped: 0, message: null };
    const stream: Stream = { view, next: 1, pending: new Map(), rows: new Map(), started: false };
    this.stream = stream;
    this.timer = setTimeout(() => void this.run(stream), this.debounceMs);
    this.publish(view);
  }

  private release(stream: Stream) {
    if (!stream.started) return;
    stream.started = false;
    const { epoch, generation } = stream.view.request;
    void this.cancel({ epoch, generation }).catch(console.error);
  }

  private async run(stream: Stream) {
    if (this.stream !== stream) return;
    stream.started = true;
    this.watch(stream);
    try {
      await this.start(stream.view.request);
    } catch (error) {
      if (this.stream === stream && stream.view.status === 'running')
        this.fail(stream, String(error));
    }
  }

  private fail(stream: Stream, message: string) {
    stream.pending.clear();
    clearTimeout(this.watchdog);
    this.release(stream);
    stream.view = { ...stream.view, status: 'failed', message };
    this.publish(stream.view);
  }

  private watch(stream: Stream) {
    clearTimeout(this.watchdog);
    if (stream.view.status !== 'running') return;
    // Allow the configured host budget of up to ten seconds plus IPC time.
    this.watchdog = setTimeout(() => {
      if (this.stream === stream)
        this.fail(stream, stream.pending.size
          ? 'Some search results did not arrive. Edit the query to retry.'
          : 'Search stopped responding. Edit the query to retry.');
    }, 12000);
  }

  accept(batch: SearchBatch) {
    const stream = this.stream;
    if (!stream?.started || stream.view.status !== 'running' ||
        !this.matches(batch) || batch.seq < stream.next || stream.pending.has(batch.seq)) return;
    // A gap must stay bounded even if the producer or transport is faulty.
    if (!Number.isSafeInteger(batch.seq) || batch.seq > maxSequence) {
      this.fail(stream, 'Search results arrived out of sequence. Edit the query to retry.');
      return;
    }
    stream.pending.set(batch.seq, batch);
    let latest: SearchBatch | undefined;
    while (stream.pending.has(stream.next)) {
      latest = stream.pending.get(stream.next)!;
      stream.pending.delete(stream.next++);
      for (const row of latest.rows) stream.rows.set(row.id, row);
      if (latest.status !== 'running') {
        stream.pending.clear();
        break;
      }
    }
    if (!latest) return;
    stream.view = {
      request: stream.view.request,
      rows: [...stream.rows.values()],
      status: latest.status,
      skipped: latest.skipped,
      message: latest.message,
    };
    this.watch(stream);
    this.publish(stream.view);
  }

  matches(key: Pick<SearchSelection, 'epoch' | 'generation' | 'workspaceRevision'>) {
    return !!this.stream?.started && this.stream.view.status !== 'failed' &&
      this.stream.view.status !== 'cancelled' && matchesSearch(this.stream.view, key);
  }
}

export function matchesSearch(view: SearchView, key: Pick<SearchSelection, 'epoch' | 'generation' | 'workspaceRevision'>) {
  const request = view.request;
  return request.epoch === key.epoch && request.generation === key.generation &&
    request.workspaceRevision === key.workspaceRevision;
}

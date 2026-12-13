import type { CommandActivity, CommandActivitySnapshot, CommandRun } from './types.ts';

// The listener is installed before reading the snapshot. Gaps can occur when
// workers commit in order and send their events from different threads.
export class CommandActivityFeed {
  private revision?: number;
  private queued = new Map<number, CommandRun>();
  private runs: CommandRun[] = [];

  get behind() { return this.queued.size > 0; }

  accept({ revision, run }: CommandActivity) {
    if (this.revision !== undefined && revision <= this.revision) return;
    this.queued.set(revision, run);
    if (this.revision !== undefined) return this.drain();
  }

  hydrate({ revision, runs }: CommandActivitySnapshot) {
    if (this.revision !== undefined && revision < this.revision) return;
    this.revision = revision;
    this.runs = runs;
    for (const queued of this.queued.keys()) if (queued <= revision) this.queued.delete(queued);
    this.drain();
    return this.runs;
  }

  private drain() {
    if (this.revision === undefined) return;
    const before = this.revision;
    for (let run = this.queued.get(this.revision + 1); run; run = this.queued.get(this.revision + 1)) {
      this.queued.delete(++this.revision);
      const others = this.runs.filter(({ runId }) => runId !== run.runId);
      const running = others.filter((item) => item.state === 'running');
      const finished = others.filter((item) => item.state !== 'running');
      // Mirror the native snapshot order and its bound on finished results.
      (run.state === 'running' ? running : finished).unshift(run);
      this.runs = [...running, ...finished.slice(0, 8)];
    }
    if (before !== this.revision) return this.runs;
  }
}

import type { TaskRow } from './types.ts';

interface TaskScope {
  epoch: number;
  workspaceRevision: string;
}
export interface TaskGeneration {
  epoch: number;
  generation: number;
}
type TaskRequest = TaskScope & TaskGeneration;

export class TaskFeed {
  private scope: TaskScope | null = null;
  private request: TaskRequest | null = null;
  private generation = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private reconcile: ReturnType<typeof setInterval> | undefined;
  private loading = false;
  private refreshQueued = false;
  private readonly load: (request: TaskRequest) => Promise<TaskRow[]>;
  private readonly release: (request: TaskGeneration) => Promise<unknown>;
  private readonly publish: (state: { loading: boolean; rows?: TaskRow[]; error?: string }) => void;

  constructor(
    load: TaskFeed['load'],
    release: TaskFeed['release'],
    publish: TaskFeed['publish'],
  ) {
    this.load = load;
    this.release = release;
    this.publish = publish;
  }

  setScope(scope: TaskScope | null) {
    if (this.scope?.epoch === scope?.epoch && this.scope?.workspaceRevision === scope?.workspaceRevision)
      return;
    const previous = this.request;
    this.scope = scope;
    this.request = null;
    this.loading = false;
    this.refreshQueued = false;
    clearTimeout(this.timer);
    clearInterval(this.reconcile);
    if (previous) {
      const { epoch, generation } = previous;
      void this.release({ epoch, generation }).catch(console.error);
    }
    if (scope) {
      this.refresh();
      // Reconcile date rollover and missed filesystem notifications.
      this.reconcile = setInterval(() => this.changed(), 15000);
    } else {
      this.publish({ loading: false });
    }
  }

  changed(generation?: TaskGeneration | null) {
    if (!this.scope || (generation && (generation.epoch !== this.scope.epoch ||
        generation.generation !== this.request?.generation))) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => this.refresh(), 80);
  }

  refresh() {
    if (!this.scope) return;
    if (this.loading) {
      this.refreshQueued = true;
      return;
    }
    const request = { ...this.scope, generation: ++this.generation };
    this.request = request;
    this.loading = true;
    this.publish({ loading: true });
    void this.load(request)
      .then((rows) => {
        if (this.request === request) this.publish({ loading: false, rows });
      })
      .catch((e) => {
        if (this.request === request) this.publish({ loading: false, error: String(e) });
      })
      .finally(() => {
        if (this.request !== request) return;
        this.loading = false;
        if (this.refreshQueued) {
          this.refreshQueued = false;
          this.refresh();
        }
      });
  }
}

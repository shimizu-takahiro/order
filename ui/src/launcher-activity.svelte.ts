import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { CommandActivityFeed } from './command-activity';
import type { CommandActivity, CommandActivitySnapshot, CommandRun } from './types';

type ActivityControls = { stopping?: boolean; copied?: string; dismissed?: boolean };

export class LauncherActivity {
  private runs = $state.raw<CommandRun[]>([]);
  private controls = $state.raw(new Map<string, ActivityControls>());
  private feed = new CommandActivityFeed();
  private reading?: Promise<void>;
  private listener?: UnlistenFn;
  private closed = false;
  visibleRuns = $derived(this.runs.filter((run) => !this.control(run.runId).dismissed));

  constructor(private changed: (runs: readonly CommandRun[]) => void, private report: (problem: string) => void) {}

  mount = async () => {
    const listener = await listen<CommandActivity>('order-command-activity', ({ payload }) => {
      if (this.closed) return;
      this.update(this.feed.accept(payload));
      if (this.feed.behind) void this.refresh();
    });
    if (this.closed) listener();
    else {
      this.listener = listener;
      await this.refresh();
    }
  };

  close() {
    this.closed = true;
    this.listener?.();
  }

  refresh() {
    if (this.closed) return;
    if (!this.reading) {
      this.reading = invoke<CommandActivitySnapshot>('command_activity_snapshot').then((snapshot) => {
        if (this.closed) return;
        this.update(this.feed.hydrate(snapshot));
        this.reading = undefined;
        if (this.feed.behind) void this.refresh();
      }).catch((error) => {
        this.reading = undefined;
        if (!this.closed) this.report(String(error));
      });
    }
    return this.reading;
  }

  current(runId: string) { return this.runs.find((run) => run.runId === runId); }

  control(runId: string): ActivityControls { return this.controls.get(runId) ?? {}; }

  dismiss(runId: string) { this.setControl(runId, { dismissed: true }); }

  async stop(runId: string) {
    if (this.current(runId)?.state !== 'running' || !this.current(runId)?.destination || this.control(runId).stopping) return;
    this.setControl(runId, { stopping: true });
    try {
      await invoke('cancel_command', { runId });
    } catch (error) {
      this.setControl(runId, { stopping: false });
      if (this.current(runId)?.state === 'running') this.report(String(error));
    }
  }

  async copy(runId: string) {
    if (!this.current(runId) || this.control(runId).copied === 'Copying…') return;
    this.setControl(runId, { copied: 'Copying…' });
    try {
      await invoke('copy_command_output', { runId });
      this.setControl(runId, { copied: 'Output copied.' });
    } catch (error) {
      this.setControl(runId, { copied: 'Could not copy output. ' + String(error) });
    }
  }

  private update(runs: CommandRun[] | undefined) {
    if (!runs) return;
    this.runs = runs;
    const ids = new Set(runs.map(({ runId }) => runId));
    this.controls = new Map([...this.controls].filter(([runId]) => ids.has(runId)));
    this.changed(runs);
  }

  private setControl(runId: string, next: ActivityControls) {
    if (this.current(runId)) this.controls = new Map(this.controls).set(runId, { ...this.control(runId), ...next });
  }
}

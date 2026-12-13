import { invoke } from '@tauri-apps/api/core';
import * as intake from './intake';
import type { Attachment, PagePreview } from './types';
import type { Catalog } from './launcher-types.ts';
import { PagePreviewFeed } from './note-draft';
import { empty, selectedAction, type Model } from './draft-model';
import type { DraftCaret, TestDraft, Retry, Attempt, Recovery } from './launcher-model';

type DraftPort = {
  replace: (model: Model) => void;
  visibleEpoch: () => number | undefined;
  commandRetainsAttachment: (id: string) => boolean;
};

export class LauncherDraft {
  m = $state.raw(empty());
  catalog = $state.raw<Catalog>();
  retry: Retry | null = null;
  attempts = new Set<Attempt>();
  recoveries = $state.raw<Recovery[]>([]);
  private recoverySequence = 0;
  reopenedCaret?: { model: Model; caret: DraftCaret };
  private expiry?: ReturnType<typeof setTimeout>;
  preview = $state.raw<{ epoch: number; revision: string } | null>(null);
  queuedTest = $state.raw<TestDraft>();
  testOrigin?: { payload: TestDraft; model: Model; caret: DraftCaret };

  constructor(private port: DraftPort) {}

  pageFeed = new PagePreviewFeed((epoch, url) => invoke<PagePreview>('preview_page', { epoch, url }),
    (review) => this.port.replace({ ...this.m, pageReview: review }));
  recentRecoveries = $derived([...this.recoveries].reverse());
  settingsTest = $derived.by(() => this.queuedTest?.epoch === this.port.visibleEpoch() ? this.queuedTest : undefined);
  testTitle = $derived(this.catalog?.actions.find((item) => item.id === this.settingsTest?.action)?.title);
  testKind = $derived(this.catalog?.actions.find((item) => item.id === this.settingsTest?.action)?.kind === 'command' ? 'Command' : 'Prompt');
  testExpired = $derived(!!this.settingsTest && this.catalog?.workspaceRevision !== this.settingsTest.workspaceRevision);
  staleTestDraft = $derived(!!this.m.testRevision && this.m.testRevision !== this.catalog?.workspaceRevision);

  releaseUnused = (items: Attachment[]) => {
    const retained = (chip: Attachment) =>
      this.m.attachments.some((c) => c.id === chip.id) ||
      this.recoveries.some((draft) => draft.model.attachments.some((c) => c.id === chip.id)) ||
      this.port.commandRetainsAttachment(chip.id) ||
      [...this.attempts].some((draft) => draft.model.attachments.some((c) => c.id === chip.id));
    void intake.release(items.filter((chip) => !retained(chip))).catch(console.error);
  };

  cancelExpiry = () => { clearTimeout(this.expiry); };

  scheduleExpiry = (at: number) => {
    this.cancelExpiry();
    const remaining = Math.max(0, (this.catalog?.draftKeepSeconds ?? 120) * 1000 - (Date.now() - at));
    // A single bounded timer prepares the empty draft before the next summon.
    this.expiry = setTimeout(() => {
      if (this.port.visibleEpoch() !== undefined || this.m.hiddenAt !== at) return;
      if (Date.now() - at < (this.catalog?.draftKeepSeconds ?? 120) * 1000) this.scheduleExpiry(at);
      else this.port.replace(empty());
    }, Math.min(remaining, 2147483647));
  };

  recovery(model: Model, caret: DraftCaret, title: string, retry: Retry | null, error?: string): Recovery {
    return { id: ++this.recoverySequence, model, caret, title, retry, error };
  }

  keepRecovery = (attempt: Attempt, problem: string) => {
    const title = this.catalog?.actions.find((a) => a.id === attempt.request.id)?.title ?? 'Action';
    const label = attempt.request.workspace ? `${title} · ${attempt.request.workspace}` : title;
    this.recoveries = [...this.recoveries, this.recovery(attempt.model, attempt.caret, label, attempt.retry, problem)];
  };

  saveCurrentDraft = (caret: DraftCaret): Recovery => {
    const title = this.m.commandDefinition?.title ?? (this.catalog && selectedAction(this.m, this.catalog)?.title);
    const label = this.m.testRevision ? (title ? `${title} test` : 'Settings test')
      : this.m.commandDefinition ? `${this.m.commandDefinition.title} draft` : 'Previous draft';
    return this.recovery(this.m, caret, label, this.retry);
  };

  resetPreview() {
    this.preview = null;
    this.pageFeed.cancel();
  }
}

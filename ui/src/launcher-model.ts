import type ExecutionFields from './ExecutionFields.svelte';
import type { Caret } from './conversations';
import type { Model } from './draft-model';
import type { CommandTestDraft, SettingsTestDraft, Submission } from './launcher-types.ts';

export type DraftCaret = { main: Caret; comment?: Caret; execution?: ReturnType<ExecutionFields['caret']> };
export type TestDraft = SettingsTestDraft | CommandTestDraft;
export type Retry = { key: string; id: string };
export type Attempt = {
  request: Submission;
  epoch: number;
  model: Model;
  caret: DraftCaret;
  retry: Retry | null;
  accepted: boolean;
};
export type Recovery = { id: number; model: Model; caret: DraftCaret; retry: Retry | null; error?: string; title: string };

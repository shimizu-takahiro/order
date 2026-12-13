import { invoke } from '@tauri-apps/api/core';
import { tick } from 'svelte';
import { commandInput, CommandReviewGate, requiresCommandReview, type CommandReviewAttempt } from './command-draft';
import { canSubmit, selectedAction, type Model } from './draft-model';
import { confirmCommand, previewCommand, runCommand, type Catalog, type CommandRequest } from './launcher-types.ts';
import type { CommandConfirmation, CommandRun } from './types';
import type { DraftCaret } from './launcher-model';

type CommandContext = { model: Model; catalog?: Catalog; epoch: number; available: boolean };
export type CommandLaunch = { request: CommandRequest; model: Model; caret: DraftCaret; prompt: boolean };
type ExecutionPort = {
  context: () => CommandContext;
  blocked: () => boolean;
  editField: (name: string, value: string) => void;
  report: (error: string) => void;
  captureCaret: () => DraftCaret;
  focusEditor: () => void;
  focusPrimary: () => void;
  focusReview: () => void;
  currentRun: (runId: string) => CommandRun | undefined;
  syncActivity: () => Promise<void> | undefined;
  settleDraft: (launch: CommandLaunch, problem?: string) => void;
  releaseDraft: (model: Model) => void;
};

export class LauncherExecution {
  private gate = new CommandReviewGate();
  private review = $state.raw<{ attempt: CommandReviewAttempt; approval?: CommandConfirmation }>();
  private starting?: CommandLaunch;
  private prompts = new Map<string, CommandLaunch>();
  launching = $state(false);
  get execution() { return this.review?.attempt; }
  get approval() { return this.review?.approval; }

  constructor(private port: ExecutionPort) {}

  private discardApproval(attempt: CommandReviewAttempt, approval: CommandConfirmation) {
    void invoke('discard_command_preview', {
      epoch: attempt.request.epoch, confirmationId: approval.confirmationId,
    }).catch(() => {});
  }

  clearExecutionReview = () => {
    if (!this.execution) return;
    const approval = this.gate.invalidate(this.execution);
    if (approval) this.discardApproval(this.execution, approval);
    this.review = undefined;
  };

  private current(request: CommandRequest) {
    const { model, catalog, epoch, available } = this.port.context();
    return available && request.epoch === epoch && request.action === model.action &&
      request.workspaceRevision === catalog?.workspaceRevision;
  }

  editExecutionField = (name: string, value: string) => {
    if (!this.launching && !this.approval) this.port.editField(name, value);
  };

  activate = async (continueLatest = false) => {
    const { catalog, model, epoch, available } = this.port.context();
    const action = catalog && selectedAction(model, catalog);
    const definition = action?.command;
    if (!catalog || !definition || !model.action || !available || this.port.blocked() || this.launching || this.execution ||
        !canSubmit(model, action) || (model.testRevision && model.testRevision !== catalog.workspaceRevision) ||
        (continueLatest && (definition.kind !== 'prompt' || !action.secondary || model.testRevision))) return;
    const request: CommandRequest = {
      epoch, workspaceRevision: catalog.workspaceRevision, action: model.action,
      ...commandInput(definition, model.input, model.commandFields ?? {}, model.attachments),
      ...(continueLatest ? { continueLatest: true } : {}),
    };
    if (!requiresCommandReview(definition, model.attachments.length, !!model.testRevision)) {
      await this.launch(catalog, request);
      return;
    }

    const attempt = this.gate.start(request);
    if (!attempt) return;
    const focusBefore = document.activeElement;
    this.review = { attempt };
    this.port.report('');
    try {
      const approval = await previewCommand(catalog, request);
      if (this.execution !== attempt || !this.current(request) || !this.gate.accept(attempt, approval)) {
        this.discardApproval(attempt, approval);
        return;
      }
      const manageFocus = document.activeElement === focusBefore || document.activeElement === document.body;
      this.review = { attempt, approval };
      await tick();
      if (manageFocus && this.execution === attempt && this.current(request)) this.port.focusReview();
    } catch (error) {
      if (this.execution === attempt) {
        this.port.report(String(error));
        this.clearExecutionReview();
      }
    }
  };

  leaveExecutionReview = (edit: boolean) => {
    this.clearExecutionReview();
    if (edit) this.port.focusEditor();
    else void tick().then(() => {
      if (!this.execution && this.port.context().available) this.port.focusPrimary();
    });
  };

  confirmExecution = async () => {
    if (!this.execution || !this.current(this.execution.request) || this.port.blocked() || this.launching) return;
    const { catalog } = this.port.context();
    if (!catalog) return;
    const { request } = this.execution;
    const approval = this.gate.take(this.execution);
    if (!approval) return;
    this.review = undefined;
    await this.launch(catalog, request, approval.confirmationId);
  };

  private async launch(catalog: Catalog, request: CommandRequest, confirmationId?: string) {
    const { model } = this.port.context();
    const launch = { request, model, caret: this.port.captureCaret(), prompt: model.commandDefinition?.kind === 'prompt' };
    this.starting = launch;
    this.launching = true;
    this.port.report('');
    try {
      const { runId } = await (confirmationId ? confirmCommand(catalog, request, confirmationId) : runCommand(catalog, request));
      if (launch.prompt) {
        this.prompts.set(runId, launch);
        const run = this.port.currentRun(runId);
        if (run) this.acceptActivity([run]);
        else void this.port.syncActivity();
      } else this.port.settleDraft(launch);
    } catch (error) {
      this.port.settleDraft(launch, String(error));
    } finally {
      this.starting = undefined;
      this.launching = false;
      this.gate.settled();
      this.port.releaseDraft(launch.model);
      await tick();
      if (this.port.context().epoch === request.epoch && document.activeElement === document.body) this.port.focusEditor();
    }
  }

  acceptActivity = (runs: readonly CommandRun[]) => {
    for (const run of runs) {
      const launch = this.prompts.get(run.runId);
      if (!launch || run.state === 'running') continue;
      this.prompts.delete(run.runId);
      this.port.settleDraft(launch, run.error ?? undefined);
      this.port.releaseDraft(launch.model);
    }
  };

  retainsAttachment = (id: string) => [this.starting, ...this.prompts.values()]
    .some((launch) => launch?.model.attachments.some((item) => item.id === id));
}

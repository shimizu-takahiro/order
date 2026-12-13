import { invoke } from '@tauri-apps/api/core';
import { tick } from 'svelte';
import * as intake from './intake';
import { noteAction, pageTarget } from './note-draft';
import { failedSubmission, noteRetryKey } from './requests';
import { searchTarget } from './search-results';
import { canAttach, empty, sameDraft, searchAttachmentDraft, type Change, type Effect, type Model, type SearchEffect } from './state';
import type { Attachment, SearchOutcome } from './types';
import { submit, previewOpen, type Submission } from './launcher-types.ts';
import type { LauncherDraft } from './launcher-draft.svelte.ts';
import type { LauncherElements } from './launcher-elements.svelte.ts';
import type { LauncherInput } from './launcher-input.svelte.ts';
import type { LauncherNavigation } from './launcher-navigation.svelte.ts';
import type { LauncherView } from './launcher-view.svelte.ts';
import type { Attempt } from './launcher-model';

type EffectPort = {
  draft: Pick<LauncherDraft, 'm' | 'catalog' | 'retry' | 'preview' | 'attempts' |
    'recoveries' | 'pageFeed' | 'releaseUnused' | 'keepRecovery'>;
  input: Readonly<Pick<LauncherInput, 'intaking' | 'picking' | 'composing' | 'confirming' |
    'chooseAttachments' | 'receive' | 'insertAtCaret'>>;
  navigation: Readonly<Pick<LauncherNavigation, 'draftCaret' | 'focus' | 'mode' | 'openPicker' | 'changeConversation'>>;
  scope: Readonly<{ epoch: number; visible: boolean; earlyInput: boolean; taskLoading: boolean; listError: string }>;
  view: Readonly<Pick<LauncherView, 'action' | 'taskMode'>>;
  replaceDraft: (model: Model) => void;
  invalidatePreview: () => void;
  recover: (id?: number) => void;
  discard: (id?: number) => void;
  reopenFailedSubmission: (attempt: Attempt, problem: string) => void;
  report: (problem: string) => void;
  retryTasks: () => void;
  searchMatches: (request: SearchEffect['request']) => boolean;
  launching: () => boolean;
  activateCommand: (continueLatest?: boolean) => Promise<void>;
  showActivity: () => Promise<void>;
  dismiss: () => Promise<void>;
  toggleDebug: () => void;
};

type Activation = { kind: 'idle' } | { kind: 'submission'; attempt: Attempt } |
  { kind: 'search'; phase: 'working' | 'hidden'; attempt: { model: Model } };
type RequestEffect = Extract<Effect, { id: string }>;

export class LauncherEffects {
  activation = $state.raw<Activation>({ kind: 'idle' });
  get busy() {
    return this.activation.kind === 'submission' ||
      (this.activation.kind === 'search' && this.activation.phase === 'working');
  }
  get submission() { return this.activation.kind === 'submission' ? this.activation.attempt : undefined; }
  get searchAttempt() { return this.activation.kind === 'search' ? this.activation.attempt : undefined; }
  copyRequest = $state.raw<{ epoch: number } | null>(null);
  copied = $state('');
  pending?: Effect;

  constructor(private elements: LauncherElements, private port: EffectPort) {}

  hide = (submissionId: string | undefined) => {
    const current = this.activation;
    if (current.kind === 'submission') {
      if (current.attempt.request.submissionId === submissionId) {
        current.attempt.accepted = true;
        this.clearSubmittedDraft();
      } else this.activation = { kind: 'idle' };
    } else if (current.kind === 'search') {
      this.activation = { ...current, phase: 'hidden' };
    }
  };

  clearSubmittedDraft() {
    this.activation = { kind: 'idle' };
    this.port.replaceDraft(empty());
  }

  onNewSummon() {
    this.resetCopy();
    if (this.searchAttempt) this.activation = { kind: 'idle' };
    if (this.submission) {
      // A new summon supersedes the old IPC even if the hide event is still in transit.
      this.submission.accepted = true;
      this.clearSubmittedDraft();
    }
  }

  resetCopy() {
    this.copied = '';
    this.copyRequest = null;
  }

  resetDraftEffects() {
    this.pending = undefined;
    this.resetCopy();
  }

  runRequest = async (effect: RequestEffect) => {
    const { draft: drafts, input: editor, scope: session, view, navigation } = this.port;
    if (!drafts.catalog) return;
    if (editor.intaking || editor.picking) {
      this.port.report('Wait for the attachment to finish.');
      return;
    }
    if (view.taskMode && (session.taskLoading || session.listError)) {
      if (session.listError) this.port.retryTasks();
      return;
    }
    const attachments = drafts.m.attachments.map((c) => c.id);
    const key = noteRetryKey(effect, attachments);
    if (key && drafts.retry?.key !== key) drafts.retry = { key, id: crypto.randomUUID() };
    const request: Submission = {
      id: effect.id,
      text: effect.text,
      filter: effect.filter,
      task: effect.task,
      verb: effect.verb,
      submissionId: key && drafts.retry ? drafts.retry.id : crypto.randomUUID(),
      attachments,
      workspace: drafts.catalog.workspace,
      workspaceRevision: drafts.m.testRevision ?? drafts.catalog.workspaceRevision,
      confirmedTarget: effect.confirmedTarget,
      completionComment: effect.completionComment,
    };
    if (effect.kind === 'preview-open') {
      if (drafts.preview) return;
      const review = { epoch: session.epoch, revision: drafts.catalog.workspaceRevision };
      drafts.preview = review;
      try {
        const target = await previewOpen(drafts.catalog, session.epoch, request);
        if (drafts.preview === review && session.epoch === review.epoch && session.visible &&
            drafts.catalog?.workspaceRevision === review.revision)
          this.port.replaceDraft({ ...drafts.m, openTarget: target });
      } catch (e) {
        if (drafts.preview === review && session.visible) this.port.report(String(e));
      } finally {
        if (drafts.preview === review) drafts.preview = null;
      }
      return;
    }

    const attempt: Attempt = { request, epoch: session.epoch, model: drafts.m, caret: navigation.draftCaret(), accepted: false, retry: drafts.retry };
    this.activation = { kind: 'submission', attempt };
    drafts.attempts.add(attempt);
    try {
      const outcome = await submit(drafts.catalog, session.epoch, request);
      if (outcome === 'completed' && this.submission === attempt && session.epoch === attempt.epoch)
        this.clearSubmittedDraft();
    } catch (e) {
      const problem = String(e);
      const disposition = failedSubmission(attempt, {
        epoch: session.epoch, model: drafts.m, active: this.submission === attempt, visible: session.visible || session.earlyInput,
      }, !!key);
      if (disposition === 'inline') {
        this.port.invalidatePreview();
        this.port.report(problem);
      } else if (disposition === 'reopen') {
        this.port.reopenFailedSubmission(attempt, problem);
        try {
          await invoke('reopen_draft', { epoch: attempt.epoch });
        } catch {
          // The draft is already available on the next ordinary summon.
        }
      } else if (disposition === 'recover') {
        drafts.keepRecovery(attempt, problem);
      }
    } finally {
      if (this.submission === attempt) {
        this.activation = { kind: 'idle' };
      }
      drafts.attempts.delete(attempt);
      drafts.releaseUnused(attempt.model.attachments);
    }
  };

  copyResult = async (text: string, subject = 'Result') => {
    const { scope: session, input: editor } = this.port;
    if (!session.visible || this.copyRequest || editor.composing || editor.confirming) return;
    const attempt = { epoch: session.epoch };
    this.copyRequest = attempt;
    this.copied = '';
    try {
      await navigator.clipboard.writeText(text);
      if (this.copyRequest === attempt && session.visible && session.epoch === attempt.epoch) this.copied = subject + ' copied';
    } catch (e) {
      if (this.copyRequest === attempt && session.visible && session.epoch === attempt.epoch)
        this.port.report('Could not copy the ' + subject.toLowerCase() + '. ' + String(e));
    } finally {
      if (this.copyRequest === attempt) this.copyRequest = null;
    }
  };

  runSearchAction = async ({ request, location }: SearchEffect) => {
    const { scope: session, input: editor, draft: drafts, navigation } = this.port;
    const { elements } = this;
    if (!session.visible || editor.composing || editor.confirming || editor.intaking || editor.picking ||
        request.epoch !== session.epoch || request.workspaceRevision !== drafts.catalog?.workspaceRevision ||
        !this.port.searchMatches(request) || !searchTarget(drafts.m.search, request)?.hit.verbs.includes(request.verb)) return;
    const attempt = { model: drafts.m };
    this.activation = { kind: 'search', phase: 'working', attempt };
    this.copied = '';
    const sameAttempt = () => this.searchAttempt === attempt && session.epoch === request.epoch &&
      drafts.catalog?.workspaceRevision === request.workspaceRevision && sameDraft(attempt.model, drafts.m);
    try {
      const outcome = await invoke<SearchOutcome>('activate_search_result', { request });
      if (outcome.kind === 'opened') {
        // Native acceptance can hide the launcher before the worker replies.
        if (sameAttempt()) this.port.replaceDraft({ ...empty(), hiddenAt: drafts.m.hiddenAt });
        return;
      }
      const current = sameAttempt() && session.visible && this.port.searchMatches(request);
      if (outcome.kind === 'copied' && current) await this.copyResult(outcome.location, 'Location');
      if (outcome.kind === 'attached') {
        const draft = current && drafts.catalog && searchAttachmentDraft(drafts.catalog, outcome.attachment, location);
        if (draft) {
          this.port.replaceDraft(draft);
          navigation.focus();
          elements.field?.setSelectionRange(draft.input.length, draft.input.length);
        } else {
          drafts.releaseUnused([outcome.attachment]);
          if (current) this.port.report('Chat is unavailable. The search draft is still available.');
        }
      }
    } catch (e) {
      if (sameAttempt()) this.port.report(String(e));
    } finally {
      if (this.searchAttempt === attempt) {
        this.activation = { kind: 'idle' };
      }
    }
  };

  perform = async (result: Change) => {
    const { navigation, draft: drafts, scope: session, view, input: editor } = this.port;
    const { elements } = this;
    if (this.port.launching() && result.effect?.kind !== 'hide') return;
    if (this.busy && result.effect?.kind !== 'hide' &&
        !(this.searchAttempt && !result.effect && result.model.escapeArmed)) return;
    const effect = result.effect;
    const caret = effect?.kind === 'workspace' || effect?.kind === 'model' ||
      effect?.kind === 'history' || effect?.kind === 'conversations' || effect?.kind === 'exec'
      ? navigation.draftCaret() : undefined;
    this.port.replaceDraft(result.model);
    if (!effect) return;
    if (
      !session.visible &&
      (effect.kind === 'hide' || effect.kind === 'submit' || effect.kind === 'preview-open' ||
        effect.kind === 'preview-page' || effect.kind === 'run-command' || effect.kind === 'review-command')
    ) {
      this.pending ??= effect;
      return;
    }
    this.port.report('');
    try {
      switch (effect.kind) {
        case 'run-command':
        case 'review-command':
          await this.port.activateCommand(effect.continueLatest);
          break;
        case 'command-activity':
          await this.port.showActivity();
          break;
        case 'search-action':
          await this.runSearchAction(effect);
          break;
        case 'copy-result':
          await this.copyResult(effect.text);
          break;
        case 'preview-page':
          if (!navigation.mode && noteAction(view.action) && pageTarget(drafts.m.input) === effect.url)
            await drafts.pageFeed.start(session.epoch, effect.url);
          break;
        case 'cancel-page-review':
          drafts.pageFeed.cancel();
          break;
        case 'focus-completion': {
          await tick();
          if (session.visible && !navigation.mode && !drafts.m.panel) elements.completionField?.focus({ preventScroll: true });
          break;
        }
        case 'preview-open':
        case 'submit':
          await this.runRequest(effect);
          break;
        case 'restore-draft':
          this.port.recover(drafts.recoveries.at(-1)?.id);
          break;
        case 'discard-draft':
          this.port.discard(drafts.recoveries.at(-1)?.id);
          break;
        case 'workspace':
        case 'model':
        case 'history':
        case 'exec':
          navigation.openPicker(effect.kind, '', caret);
          break;
        case 'conversations':
          navigation.changeConversation({ kind: 'picker' }, caret);
          break;
        case 'hide':
          await this.port.dismiss();
          break;
        case 'settings':
          await invoke('open_settings');
          break;
        case 'reload':
          await invoke('reload_settings');
          break;
        case 'position':
          await invoke('reset_position');
          break;
        case 'ranking':
          await invoke('reset_ranking');
          break;
        case 'debug':
          this.port.toggleDebug();
          break;
        case 'quit':
          await invoke('quit_app');
          break;
        case 'pick':
          editor.chooseAttachments();
          break;
        case 'paste':
          if (!editor.intaking && !editor.picking)
            await editor.receive(() => intake.pasteClipboard(canAttach(drafts.m, view.action)), false, true);
          break;
        case 'newline':
          editor.insertAtCaret('\n');
          break;
        case 'move':
          await invoke('move_surface');
          break;
        case 'snip':
          if (editor.intaking || editor.picking) break;
          await editor.receive(async () => {
            const chip = await invoke<Attachment | null>('start_capture', { epoch: session.epoch });
            return { chips: chip ? [chip] : [] };
          }, true);
          break;
      }
    } catch (e) {
      this.port.report(String(e));
    }
  };

}

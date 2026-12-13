import { tick } from 'svelte';
import { empty, hidden, recoverEditing, restored, sameDraft, selectedAction, type Model } from './draft-model';
import { withCatalog, withSearch, withTasks } from './launcher-results';
import { noteAction } from './note-draft';
import { searchMode } from './search-results';
import type { Attempt, TestDraft } from './launcher-model';
import type { Catalog } from './launcher-types';
import type { Hidden } from './types';
import { LauncherActivity } from './launcher-activity.svelte.ts';
import { LauncherDraft } from './launcher-draft.svelte.ts';
import { LauncherEffects } from './launcher-effects.svelte.ts';
import { LauncherElements } from './launcher-elements.svelte.ts';
import { LauncherExecution, type CommandLaunch } from './launcher-execution.svelte.ts';
import { LauncherInput } from './launcher-input.svelte.ts';
import { LauncherNavigation } from './launcher-navigation.svelte.ts';
import { LauncherSession } from './launcher-session.svelte.ts';
import { LauncherView } from './launcher-view.svelte.ts';

const hasDraft = (model: Model) => !!(model.action || model.input || model.attachments.length);

export class LauncherController {
  readonly elements = new LauncherElements();
  readonly draft: LauncherDraft;
  readonly session: LauncherSession;
  readonly navigation: LauncherNavigation;
  readonly execution: LauncherExecution;
  readonly activity: LauncherActivity;
  readonly input: LauncherInput;
  readonly effects: LauncherEffects;
  readonly view: LauncherView;

  constructor() {
    const coordinator = this;
    this.draft = new LauncherDraft({
      replace: this.replaceDraft,
      visibleEpoch: () => this.session.visible ? this.session.epoch : undefined,
      commandRetainsAttachment: (id) => this.execution.retainsAttachment(id),
    });
    this.session = new LauncherSession(this.elements, {
      beforeSummon: this.beforeSummon,
      afterSummon: this.afterSummon,
      hidden: this.hideDraft,
      dismissalRefused: () => this.navigation.dismissalRefused(),
      clearEscape: () => { if (this.draft.m.escapeArmed) this.replaceDraft({ ...this.draft.m, escapeArmed: false }); },
      mayDismissOnBlur: this.mayDismissOnBlur,
      resetPosition: () => this.input.runCommand('position'),
      paintedFocus: () => document.activeElement === this.elements.field ||
        ((!!this.navigation.conversation || this.view.editingExecution || this.navigation.mode === 'exec') &&
          this.elements.surface.contains(document.activeElement)),
      taskRows: (rows) => {
        if (this.view.taskMode) this.replaceDraft(withTasks(this.draft.m, rows, this.draft.catalog, !!this.draft.recoveries.length));
      },
      searchView: (search) => {
        const { m, catalog, recoveries } = this.draft;
        if (catalog && (search ? this.session.visible && search.request.epoch === this.session.epoch : m.search !== null))
          this.replaceDraft(withSearch(m, search, catalog, !!recoveries.length));
      },
      feedScope: () => {
        const { m, catalog } = this.draft;
        const context = this.session.visible && catalog && !this.navigation.mode && !this.navigation.conversation
          ? { epoch: this.session.epoch, workspaceRevision: catalog.workspaceRevision } : null;
        const mode = this.view.queryMode;
        return {
          tasks: context && this.view.taskMode && !m.attachments.length ? context : null,
          search: context && mode && m.input.trim() && !this.view.editingQuery && !this.view.invalid
            ? { ...context, mode, text: m.input } : null,
        };
      },
      queueTest: (test) => { this.draft.queuedTest = test; void this.focusSettingsTest(test); },
      conversationOpened: (entry) => this.navigation.openConversation(entry),
      focusConversation: () => {
        const { conversation, conversationBar } = this.navigation;
        if (conversation) void conversationBar?.focus(conversation);
      },
      refreshConversation: (epoch) => void this.navigation.conversationBar?.refresh(epoch),
      applyCatalog: this.applyCatalog,
      focusEditor: () => this.navigation.focus(),
      startActivity: () => this.activity.mount(),
      dispose: () => {
        this.draft.resetPreview();
        this.execution.clearExecutionReview();
        this.activity.close();
        this.draft.cancelExpiry();
      },
    });
    this.navigation = new LauncherNavigation(this.elements, {
      draft: this.draft,
      scope: this.session,
      editingBlocked: this.editingBlocked,
      reviewOpen: () => !!this.execution.execution,
      preparePicker: this.invalidatePreview,
      pickerOpened: this.clearSearch,
      prepareConversation: () => {
        this.replaceDraft({ ...this.draft.m, panel: null, escapeArmed: false });
        this.invalidatePreview();
      },
      selectAppDraft: (target) => {
        this.report('');
        this.replaceDraft({ ...empty(), action: target.id, attachments: this.draft.m.attachments, commandDefinition: target.command });
      },
      registerApp: () => this.input.runCommand('settings'),
    });
    this.execution = new LauncherExecution({
      context: () => ({ model: this.draft.m, catalog: this.draft.catalog, epoch: this.session.epoch, available: this.commandSurface }),
      blocked: () => this.editingBlocked() || this.input.intaking || this.input.picking || this.input.ime !== 'idle',
      editField: (name, value) => {
        if (this.editingBlocked() || this.draft.m.commandFields?.[name] === value) return;
        this.report('');
        this.replaceDraft({ ...this.draft.m, commandFields: { ...this.draft.m.commandFields, [name]: value } });
      },
      report: this.report,
      captureCaret: this.navigation.draftCaret,
      focusEditor: () => { if (this.commandSurface) this.navigation.focus(); },
      focusPrimary: () => this.elements.primaryButton?.focus({ preventScroll: true }),
      focusReview: () => this.elements.executionReview?.focusConfirmation(),
      currentRun: (id) => this.activity.current(id),
      syncActivity: () => this.activity.refresh(),
      settleDraft: this.settleCommandDraft,
      releaseDraft: (model) => this.draft.releaseUnused(model.attachments),
    });
    this.activity = new LauncherActivity(this.execution.acceptActivity, (problem) => {
      if (this.session.visible) this.report(problem);
    });
    this.input = new LauncherInput(this.elements, {
      draft: this.draft,
      navigation: this.navigation,
      scope: this.session,
      get view() { return coordinator.view; },
      blocked: this.editingBlocked,
      reviewOpen: () => !!this.execution.execution,
      approvalOpen: () => !!this.execution.approval,
      leaveReview: () => this.execution.leaveExecutionReview(true),
      activeResults: () => this.draft.m.panel ? this.elements.commandResults : this.elements.resultList,
      report: this.report,
      replaceDraft: this.replaceDraft,
      perform: (result) => this.effects.perform(result),
      prepareInput: () => {
        if (!this.session.beginInput()) return;
        this.draft.cancelExpiry();
        this.restoreDraft();
      },
      compositionStarted: () => {
        this.replaceDraft({ ...this.draft.m, escapeArmed: false });
        if (this.draft.m.panel) return;
        this.clearSearch();
        if (this.draft.m.pageReview) this.invalidatePreview();
      },
      endDrag: () => { this.session.dragOver = false; },
      retryTasks: () => this.session.taskFeed.changed(),
    });
    this.effects = new LauncherEffects(this.elements, {
      draft: this.draft,
      input: this.input,
      navigation: this.navigation,
      scope: this.session,
      get view() { return coordinator.view; },
      replaceDraft: this.replaceDraft,
      invalidatePreview: this.invalidatePreview,
      recover: this.recover,
      discard: this.discard,
      reopenFailedSubmission: this.reopenFailedSubmission,
      report: this.report,
      retryTasks: () => this.session.taskFeed.changed(),
      searchMatches: (request) => this.session.searchFeed.matches(request),
      launching: () => this.execution.launching,
      activateCommand: this.execution.activate,
      showActivity: async () => {
        if (!this.activity.visibleRuns.length) this.report('No command activity yet.');
        else {
          await tick();
          const panel = this.elements.executionActivity;
          (panel?.querySelector('button') ?? panel)?.focus();
        }
      },
      toggleDebug: () => { this.session.debug = !this.session.debug; },
      dismiss: () => this.session.dismiss(),
    });
    this.view = new LauncherView(this.draft, this.input, this.session, this.effects);
  }

  private report = (problem: string) => { this.session.error = problem; };

  private editingBlocked = () => this.effects.busy || this.execution.launching;

  private get commandSurface() {
    return this.session.visible && !this.draft.m.panel && !this.navigation.mode && !this.navigation.conversation;
  }

  private clearSearch = () => this.session.searchFeed.setScope(null);

  replaceDraft = (next: Model) => {
    const { draft, execution, effects, elements, input, navigation, session } = this;
    const previous = draft.m;
    const changed = !sameDraft(next, previous);
    const openedPanel = !previous.panel && !!next.panel;
    const leavingComment = previous.completion && !next.completion && document.activeElement === elements.completionField;
    if (openedPanel) navigation.panelCaret = navigation.draftCaret();
    if (changed) {
      draft.retry = null;
      draft.resetPreview();
      effects.resetDraftEffects();
      next = { ...next, openTarget: null, search: null, pageReview: null };
      if (!hasDraft(next)) input.draftVersion++;
    }
    if (changed || openedPanel) execution.clearExecutionReview();
    draft.m = next;
    if (changed) this.clearSearch();
    if (previous.attachments !== next.attachments) draft.releaseUnused(previous.attachments);
    const text = next.panel?.query ?? next.input;
    if (elements.field && elements.field.value !== text) elements.field.value = text;
    if (openedPanel || (session.visible && (leavingComment || previous.action !== next.action))) navigation.focus();
    if (previous.panel && !next.panel) {
      if (navigation.panelCaret && previous.action === next.action && previous.input === next.input)
        navigation.restoreCaret(navigation.panelCaret);
      navigation.panelCaret = undefined;
    }
  };

  private invalidatePreview = () => {
    this.draft.resetPreview();
    this.execution.clearExecutionReview();
    const { m } = this.draft;
    if (m.openTarget !== null || m.pageReview) this.replaceDraft({ ...m, openTarget: null, pageReview: null });
  };

  private applyCatalog = (catalog: Catalog) => {
    const { draft, effects } = this;
    const previous = draft.catalog;
    const revised = previous?.workspaceRevision !== catalog.workspaceRevision;
    const previousMode = previous && searchMode(selectedAction(draft.m, previous));
    if (revised || (draft.m.pageReview && !noteAction(selectedAction(draft.m, catalog)))) {
      effects.pending = undefined;
      this.invalidatePreview();
    }
    draft.catalog = catalog;
    if (previous) this.replaceDraft(withCatalog(draft.m, previous, catalog, !!draft.recoveries.length));
    if (revised || previousMode !== searchMode(selectedAction(draft.m, catalog))) this.clearSearch();
    if (draft.m.hiddenAt !== null) draft.scheduleExpiry(draft.m.hiddenAt);
  };

  private restoreDraft() {
    const { m, catalog } = this.draft;
    this.replaceDraft(restored(m, Date.now(), catalog?.draftKeepSeconds ?? 120));
  }

  private beforeSummon = (epoch: number) => {
    const { draft, effects, navigation } = this;
    draft.cancelExpiry();
    navigation.resetConversation();
    this.invalidatePreview();
    if (draft.m.search) this.replaceDraft({ ...draft.m, search: null, selection: undefined });
    this.clearSearch();
    navigation.retirePicker(epoch);
    if (draft.m.tasks) this.replaceDraft({ ...draft.m, tasks: null, selection: undefined });
    effects.onNewSummon();
  };

  private afterSummon = (epoch: number, restore: boolean) => {
    const { draft, effects, navigation, session, view } = this;
    if (draft.queuedTest && draft.queuedTest.epoch < epoch) draft.queuedTest = undefined;
    if (restore) this.restoreDraft();
    navigation.restoreSummoned(epoch);
    // Refresh a retained task draft on a new summon.
    if (view.taskMode && !navigation.mode && !navigation.conversation) session.taskFeed.changed();
    if (draft.reopenedCaret && sameDraft(draft.reopenedCaret.model, draft.m)) navigation.restoreCaret(draft.reopenedCaret.caret);
    draft.reopenedCaret = undefined;
    void this.focusSettingsTest();
    if (effects.pending) {
      const effect = effects.pending;
      effects.pending = undefined;
      void effects.perform({ model: draft.m, handled: true, effect });
    }
  };

  private hideDraft = (payload: Hidden) => {
    const { draft, effects, input, navigation, session } = this;
    navigation.resetConversation();
    navigation.retirePicker();
    if (draft.queuedTest?.epoch === session.epoch) this.dismissSettingsTest(false);
    draft.testOrigin = undefined;
    input.ime = 'idle';
    input.cancelAttachmentPicker();
    this.report('');
    effects.resetDraftEffects();
    this.invalidatePreview();
    effects.hide(payload.submissionId);
    const { m, catalog } = draft;
    const prior = catalog && searchMode(selectedAction(m, catalog)) ? { ...m, selection: undefined } : m;
    this.replaceDraft(hidden(prior, payload.at));
    this.clearSearch();
    draft.scheduleExpiry(payload.at);
  };

  private mayDismissOnBlur = () => {
    const { draft, navigation, input } = this;
    const policy = draft.catalog?.hideOnBlur;
    return !navigation.mode && !navigation.conversation && !this.editingBlocked() && !input.intaking && !input.picking &&
      (policy === 'always' || (policy === 'when-empty' && !draft.m.panel && !hasDraft(draft.m)));
  };

  removeChip = (id: string) => {
    if (this.editingBlocked()) return;
    const { m } = this.draft;
    this.replaceDraft({ ...m, selection: undefined, tasks: null, attachments: m.attachments.filter((item) => item.id !== id) });
  };

  recover = (id?: number) => {
    const { draft, input, navigation } = this;
    if (this.editingBlocked() || input.intaking || input.picking) return;
    const saved = draft.recoveries.find((item) => item.id === id);
    if (!saved) return;
    const rest = draft.recoveries.filter((item) => item.id !== id);
    if (hasDraft(draft.m)) rest.push(draft.saveCurrentDraft(navigation.draftCaret()));
    draft.recoveries = rest;
    input.draftVersion++;
    this.invalidatePreview();
    this.replaceDraft(recoverEditing(saved.model));
    draft.retry = saved.retry;
    this.report(saved.error ?? '');
    navigation.restoreCaret(saved.caret);
  };

  discard = (id?: number) => {
    const { draft, navigation } = this;
    const saved = draft.recoveries.find((item) => item.id === id);
    if (!saved) return;
    draft.recoveries = draft.recoveries.filter((item) => item.id !== id);
    draft.releaseUnused(saved.model.attachments);
    navigation.focus();
  };

  private reopenFailedSubmission = (attempt: Attempt, problem: string) => {
    this.draft.cancelExpiry();
    this.replaceDraft(recoverEditing(attempt.model));
    this.draft.retry = attempt.retry;
    this.draft.reopenedCaret = { model: this.draft.m, caret: attempt.caret };
    this.report(problem);
  };

  private settleCommandDraft = ({ request, model, caret, prompt }: CommandLaunch, problem?: string) => {
    const { draft, session } = this;
    const current = request.epoch === session.epoch && sameDraft(draft.m, model);
    if (!problem) {
      if (current) this.replaceDraft({ ...empty(), hiddenAt: draft.m.hiddenAt });
    } else if (current) this.report(problem);
    else if (prompt) {
      const saved = draft.recovery(model, caret, model.commandDefinition?.title ?? 'Prompt', null, problem);
      draft.recoveries = [...draft.recoveries, saved];
    }
  };

  dismissSettingsTest = (focus = true) => {
    this.draft.queuedTest = undefined;
    this.draft.testOrigin = undefined;
    if (focus) this.navigation.focus();
  };

  reviewSettingsTest = (test: TestDraft) => {
    const { draft, elements, input, navigation, session } = this;
    if (test !== draft.queuedTest || test.epoch !== session.epoch || !draft.catalog || this.editingBlocked() ||
        input.intaking || input.picking || input.ime !== 'idle' || navigation.mode || navigation.conversation) return;
    const target = draft.catalog.actions.find((item) => item.id === test.action && !!item.command);
    if (!target || test.workspaceRevision !== draft.catalog.workspaceRevision) {
      this.report('The action or workspace changed. Stage another test from Settings.');
      return;
    }
    if (hasDraft(draft.m)) {
      const origin = draft.testOrigin;
      const caret = document.activeElement === elements.testReviewButton && origin?.payload === test && sameDraft(origin.model, draft.m)
        ? origin.caret : navigation.draftCaret();
      draft.recoveries = [...draft.recoveries, draft.saveCurrentDraft(caret)];
    }
    this.dismissSettingsTest(false);
    input.draftVersion++;
    const sample = typeof test.input === 'string' ? test.input : test.input.text ?? '';
    this.replaceDraft({ ...empty(), action: target.id, input: sample, testRevision: test.workspaceRevision,
      commandDefinition: target.command, commandFields: typeof test.input === 'object' ? test.input.fields : undefined });
    this.report('');
    navigation.focus();
    elements.field?.setSelectionRange(sample.length, sample.length);
  };

  private async focusSettingsTest(test = this.draft.queuedTest) {
    const { draft, elements, navigation, session } = this;
    if (!test || !session.visible || test.epoch !== session.epoch || navigation.conversation || navigation.mode) return;
    const origin = { payload: test, model: draft.m, caret: navigation.draftCaret() };
    await tick();
    if (!elements.testReviewButton || elements.testReviewButton.disabled || test !== draft.queuedTest || !session.visible ||
        test.epoch !== session.epoch || !sameDraft(origin.model, draft.m)) return;
    draft.testOrigin = origin;
    elements.testReviewButton.focus({ preventScroll: true });
  }
}

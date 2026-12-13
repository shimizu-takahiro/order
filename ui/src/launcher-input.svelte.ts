import { invoke } from '@tauri-apps/api/core';
import { tick } from 'svelte';
import { ignoreControlActivation } from './activation';
import { commandAttachmentProblem, usesCommandFields } from './command-draft';
import * as intake from './intake';
import { noteAction } from './note-draft';
import { listKey, selected } from './results';
import {
  activateResult, canAttach, command, empty, input, keydown, keyup, openActions, pickerFor, primary,
  resultRows as modelRows, selectedAction, selectedResult, type Change, type CommandId, type Model,
} from './state';
import type { LauncherDraft } from './launcher-draft.svelte.ts';
import type { LauncherElements } from './launcher-elements.svelte.ts';
import type { LauncherNavigation } from './launcher-navigation.svelte.ts';
import type { LauncherView } from './launcher-view.svelte.ts';
import type ResultList from './ResultList.svelte';

type InputPort = {
  draft: Readonly<Pick<LauncherDraft, 'm' | 'catalog' | 'recoveries'>>;
  navigation: Readonly<Pick<LauncherNavigation, 'mode' | 'conversation' | 'conversationBar' |
    'focus' | 'draftCaret' | 'restoreCaret' | 'openPicker'>>;
  scope: Readonly<{ epoch: number; visible: boolean; listError: string }>;
  view: Readonly<Pick<LauncherView, 'action' | 'rootSelection' | 'hasResults' | 'taskMode' | 'searchList' | 'chosen'>>;
  blocked: () => boolean;
  reviewOpen: () => boolean;
  approvalOpen: () => boolean;
  leaveReview: () => void;
  activeResults: () => ResultList | undefined;
  report: (problem: string) => void;
  replaceDraft: (model: Model) => void;
  perform: (result: Change) => Promise<void>;
  prepareInput: () => void;
  compositionStarted: () => void;
  endDrag: () => void;
  retryTasks: () => void;
};

type AttachmentIntake = { kind: 'idle' } | { kind: 'picking' } | { kind: 'receiving'; count: number };

export class LauncherInput {
  attachment = $state.raw<AttachmentIntake>({ kind: 'idle' });
  ime = $state<'idle' | 'composing' | 'committing'>('idle');
  draftVersion = 0;
  pastes = 0;

  get picking() { return this.attachment.kind === 'picking'; }
  get intaking() { return this.attachment.kind === 'receiving'; }
  get composing() { return this.ime === 'composing'; }
  get confirming() { return this.ime === 'committing'; }

  constructor(private elements: LauncherElements, private port: InputPort) {}

  receive = async (work: () => Promise<intake.Transfer>, restore = false, allowText = false) => {
    const { draft: drafts, view, scope: session, navigation } = this.port;
    if (this.picking || this.port.blocked() || (!canAttach(drafts.m, view.action) && !allowText)) return;
    const version = this.draftVersion, scope = session.epoch,
      caret = navigation.draftCaret();
    const definition = drafts.m.commandDefinition, revision = drafts.catalog?.workspaceRevision;
    const currentDraft = () => version === this.draftVersion && scope === session.epoch && (!definition ||
      definition === drafts.m.commandDefinition && revision === drafts.catalog?.workspaceRevision);
    const count = this.attachment.kind === 'receiving' ? this.attachment.count : 0;
    this.attachment = { kind: 'receiving', count: count + 1 };
    this.port.report('');
    try {
      const result = await work();
      if (!currentDraft() || this.port.blocked()) {
        await intake.release(result.chips);
        return;
      }
      if (result.chips.length) {
        const current = drafts.catalog ? selectedAction(drafts.m, drafts.catalog) : undefined;
        const problem = current?.command && commandAttachmentProblem(current.command, result.chips);
        if (!canAttach(drafts.m, current) || problem ||
          (current?.attachmentPolicy === 'oneFile' &&
            (result.chips.length !== 1 || result.chips[0].directory))) {
          await intake.release(result.chips);
          if (currentDraft()) this.port.report(problem ?? 'Use one local document or choose another action.');
          return;
        }
        this.port.replaceDraft({ ...drafts.m, selection: undefined, panel: null, attachments: [...drafts.m.attachments, ...result.chips] });
      }
      if (result.text && !navigation.mode && !navigation.conversation && !drafts.m.panel) this.insertAtCaret(result.text);
      if (session.visible && document.hasFocus()) navigation.focus(caret.execution);
    } catch (e) {
      if (currentDraft()) this.port.report(String(e));
    } finally {
      if (this.attachment.kind === 'receiving') {
        this.attachment = this.attachment.count === 1 ? { kind: 'idle' }
          : { kind: 'receiving', count: this.attachment.count - 1 };
      }
      if (restore && currentDraft() && session.visible && document.hasFocus()) {
        navigation.restoreCaret(caret);
      }
    }
  };

  insertAtCaret = (text: string) => {
    const { draft: drafts } = this.port;
    const { elements } = this;
    if (!drafts.catalog) return;
    if (!drafts.m.panel && usesCommandFields(drafts.m.commandDefinition)) {
      elements.executionFields?.insertText(text);
      return;
    }
    elements.field.setRangeText(text, elements.field.selectionStart, elements.field.selectionEnd, 'end');
    this.port.replaceDraft(input(drafts.m, elements.field.value, drafts.catalog, false));
  };

  paste = (e: ClipboardEvent) => {
    const { navigation, draft: drafts, view } = this.port;
    const { elements } = this;
    if (navigation.conversation) {
      navigation.conversationBar?.paste(e);
      return;
    }
    this.pastes++;
    if (!e.clipboardData || drafts.m.panel || this.port.blocked() || navigation.mode || e.target === elements.completionField) return;
    const data = e.clipboardData,
      files = Array.from(data.files);
    if (!files.length && !data.types.includes('Files') && data.types.includes('text/plain')) return;
    e.preventDefault();
    const text = data.getData('text/plain');
    const target = view.action?.input === 'open' ? intake.droppedWebTarget(text) : undefined;
    void this.receive(async () => {
      if (target) return { chips: [], text: target };
      const r = await intake.clipboard(files);
      return r.chips.length ? r : { chips: [], text };
    }, false, !!target);
  };

  drop = (e: DragEvent) => {
    const { scope: session, navigation, draft: drafts, view } = this.port;
    e.preventDefault();
    this.port.endDrag();
    if (navigation.conversation) {
      navigation.conversationBar?.drop(e);
      return;
    }
    if (!e.dataTransfer || this.port.blocked() || drafts.m.panel || navigation.mode) return;
    const data = e.dataTransfer;
    const dropEpoch = session.epoch;
    void this.receive(async () => {
      const result = intake.drop(data, view.action?.input === 'open' ? 'open' : noteAction(view.action) ? 'note' : undefined);
      void invoke('focus_after_drop', { epoch: dropEpoch }).catch((e) => {
        if (session.visible && session.epoch === dropEpoch) this.port.report(String(e));
      });
      return result;
    }, false, view.action?.input === 'open');
  };

  chooseAttachments = () => {
    if (this.attachment.kind !== 'idle') return;
    this.attachment = { kind: 'picking' };
    try {
      this.elements.picker.click();
    } catch (error) {
      this.cancelAttachmentPicker();
      throw error;
    }
  };

  cancelAttachmentPicker = () => {
    if (this.picking) this.attachment = { kind: 'idle' };
  };

  picked = () => {
    const elements = this.elements;
    const chosen = Array.from(elements.picker.files ?? []);
    elements.picker.value = '';
    this.cancelAttachmentPicker();
    if (chosen.length) void this.receive(async () => ({ chips: await intake.files(chosen) }), true);
  };

  beginInput = () => this.port.prepareInput();

  onInput = (e: Event) => {
    const { draft: drafts, navigation } = this.port;
    const { elements } = this;
    if (!drafts.catalog || this.port.blocked() || this.port.approvalOpen()) return;
    const typed = elements.field.value;
    this.beginInput();
    const ev = e as InputEvent;
    this.port.replaceDraft(
      input(
        drafts.m,
        typed,
        drafts.catalog,
        !this.composing && !this.confirming && !ev.isComposing && ev.inputType === 'insertText',
      ),
    );
    const kind = pickerFor(selectedAction(drafts.m, drafts.catalog));
    if (kind) {
      const query = drafts.m.input;
      this.port.replaceDraft({ ...empty(), attachments: drafts.m.attachments });
      navigation.openPicker(kind, query);
    }
    this.port.report('');
  };

  key = (e: KeyboardEvent, up = false) => {
    const { navigation, draft: drafts, scope: session, view } = this.port;
    const { elements } = this;
    if (e.defaultPrevented || (!up && ignoreControlActivation(e, this.composing || this.confirming))) return;
    if (navigation.conversation) {
      if (!up) navigation.conversationBar?.key(e);
      return;
    }
    if (navigation.mode) return;
    if (!up && !e.isComposing && e.keyCode !== 229 && !this.composing && !this.confirming) {
      if (e.key === 'Tab' && e.shiftKey && e.target === elements.field && drafts.m.attachments.length && !drafts.m.panel) {
        e.preventDefault();
        elements.chips?.focusChips();
        return;
      }
      if (e.key === 'Escape' && elements.chips?.closePreview()) {
        e.preventDefault();
        navigation.focus();
        return;
      }
      if (e.key === 'Escape' && this.port.reviewOpen()) {
        e.preventDefault();
        if (!e.repeat) this.port.leaveReview();
        return;
      }
      const inComposer = e.target === elements.field || e.target instanceof Element && !!e.target.closest('.execution-fields :is(input, textarea)');
      if (e.ctrlKey && !e.altKey && !e.metaKey && !e.repeat && inComposer && e.key.toLowerCase() === 'v' && !drafts.m.panel && !this.port.blocked()) {
        const before = this.pastes,
          version = this.draftVersion;
        setTimeout(() => {
          if (this.pastes === before && version === this.draftVersion && session.visible && !this.port.blocked())
            void this.receive(() => intake.clipboard());
        }, 100);
      }
    }
    if (up && (e.key !== 'Escape' || !drafts.m.escapeArmed)) return;
    if (!up && ['Alt', 'Control', 'Meta', 'Shift'].includes(e.key)) return;
    if (!drafts.catalog || (!up && e.key === 'Enter' && e.target !== elements.field)) return;
    const inField = e.target === elements.field;
    if (!inField && !(e.ctrlKey && e.shiftKey) && e.key === 'Backspace' &&
        (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement || e.target instanceof HTMLSelectElement)) return;
    // Keep Tab to choose a typed action, and let an empty composer tab into its controls.
    if (!up && e.key === 'Tab' && (!inField || !drafts.m.input.trim() || !view.rootSelection)) return;
    this.beginInput();
    const k = {
      key: e.key,
      ctrlKey: e.ctrlKey,
      shiftKey: e.shiftKey,
      metaKey: e.metaKey,
      altKey: e.altKey,
      repeat: e.repeat,
      isComposing: e.isComposing || this.composing || this.confirming,
      keyCode: e.keyCode,
    };
    const intent = listKey(k, !drafts.m.action && !drafts.m.panel);
    if (!inField && (intent === 'next' || intent === 'previous')) return;
    const result = up ? keyup(drafts.m, k) : keydown(drafts.m, k, drafts.catalog, !!drafts.recoveries.length,
      !k.ctrlKey || k.key.toLowerCase() !== 'k' || this.searchRowRendered());
    if (!result.handled) return;
    e.preventDefault();
    if (!up && view.hasResults && (intent === 'activate' || intent === 'choose')) {
      const row = selectedResult(drafts.m, drafts.catalog, !!drafts.recoveries.length);
      if (!row || !this.port.activeResults()?.canActivate(row.id, row.generation)) {
        if (view.taskMode && session.listError && !drafts.m.panel) this.port.retryTasks();
        return;
      }
    }
    void this.port.perform(result);
    if (!up && (intent === 'next' || intent === 'previous'))
      void tick().then(() => this.port.activeResults()?.scrollSelection());
  };

  beginComposition = () => {
    this.ime = 'composing';
    this.port.compositionStarted();
  };

  endComposition = () => {
    this.ime = 'committing';
    setTimeout(() => { if (this.ime === 'committing') this.ime = 'idle'; }, 0);
  };

  runCommand = (id: CommandId) => {
    const { draft: drafts, navigation } = this.port;
    if (drafts.catalog) {
      void this.port.perform(command(drafts.m, drafts.catalog, id));
      if (id !== 'primary' || !drafts.m.commandDefinition) navigation.focus();
    }
  };

  editCompletion = (text: string) => {
    const { draft: drafts } = this.port;
    if (!this.port.blocked() && drafts.m.completion && drafts.m.completion.text !== text) {
      this.port.report('');
      this.port.replaceDraft({ ...drafts.m, completion: { ...drafts.m.completion, text } });
    }
  };

  submitCompletion = (open: boolean) => {
    const { draft: drafts } = this.port;
    if (!drafts.catalog) return;
    const row = selectedResult(drafts.m, drafts.catalog);
    if (row && this.port.activeResults()?.canActivate(row.id, row.generation))
      void this.port.perform(primary(drafts.m, drafts.catalog, drafts.m.selection, open));
  };

  choose = (id: string) => {
    const { draft: drafts, navigation } = this.port;
    if (!drafts.catalog || this.composing || this.confirming) return;
    const row = selected(modelRows(drafts.m, drafts.catalog, !!drafts.recoveries.length), id);
    if (!row || !this.port.activeResults()?.canActivate(row.id, row.generation)) return;
    void this.port.perform(activateResult(drafts.m, drafts.catalog, id, !!drafts.recoveries.length));
    if (row.id !== 'command-activity') navigation.focus();
  };

  rowActions = (id: string) => {
    const { draft: drafts, view } = this.port;
    if (!drafts.catalog || drafts.m.panel || this.composing || this.confirming || this.port.blocked()) return;
    const row = selected(modelRows(drafts.m, drafts.catalog), id);
    if (!row || !this.port.activeResults()?.canActivate(row.id, row.generation)) return;
    void this.port.perform(openActions(drafts.m, view.searchList, row.id));
  };

  searchRowRendered = () => {
    const { draft: drafts } = this.port;
    if (!drafts.catalog || !drafts.m.search || drafts.m.panel) return false;
    const row = selectedResult(drafts.m, drafts.catalog, !!drafts.recoveries.length);
    return !!row && !!this.port.activeResults()?.canActivate(row.id, row.generation);
  };

  togglePanel = () => {
    const { draft: drafts, navigation } = this.port;
    if (drafts.catalog) {
      void this.port.perform(keydown(drafts.m, { key: 'k', ctrlKey: true, isComposing: this.composing || this.confirming },
        drafts.catalog, !!drafts.recoveries.length, this.searchRowRendered()));
      navigation.focus();
    }
  };

  clickPrimary = () => {
    const view = this.port.view;
    if (view.hasResults) {
      if (view.chosen) this.choose(view.chosen.id);
    } else if (!this.composing && !this.confirming) this.runCommand('primary');
  };

}

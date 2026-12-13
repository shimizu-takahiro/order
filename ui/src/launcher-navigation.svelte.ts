import { tick } from 'svelte';
import type { ChatBarOpened } from './types';
import type ConversationBar from './ConversationBar.svelte';
import type { Caret, ConversationMode, ConversationSnapshot } from './conversations';
import type { PickerMode, PickerScope } from './pickers';
import type { Model } from './draft-model';
import type { Action, Catalog } from './launcher-types.ts';
import { usesCommandFields } from './command-draft';
import type { LauncherElements } from './launcher-elements.svelte.ts';
import type { DraftCaret } from './launcher-model';

const shortcutHintKey = 'order:conversation-shortcut-in-bar';

type NavigationPort = {
  draft: Readonly<{ m: Model; catalog?: Catalog }>;
  scope: Readonly<{ epoch: number; visible: boolean; pickerReady: boolean }>;
  editingBlocked: () => boolean;
  reviewOpen: () => boolean;
  preparePicker: () => void;
  pickerOpened: () => void;
  prepareConversation: () => void;
  selectAppDraft: (action: Action) => void;
  registerApp: () => void;
};

export class LauncherNavigation {
  mode = $state.raw<PickerMode | null>(null);
  initialFilter = $state('');
  private pickerAwaitingEpoch?: number;
  pickerCaret!: DraftCaret;
  panelCaret?: DraftCaret;
  conversation = $state.raw<ConversationMode | null>(null);
  conversationBar = $state.raw<ConversationBar>();
  conversationCaret?: DraftCaret;
  conversationSnapshot = $state.raw<ConversationSnapshot | null>(null);
  openedConversationEpoch?: number;
  queuedConversation?: ChatBarOpened;
  showShortcutHint = $state(!localStorage.getItem(shortcutHintKey));

  constructor(private elements: LauncherElements, private port: NavigationPort) {}
  requestCount = $derived(this.conversationSnapshot?.threads.reduce((count, thread) => count + thread.pending.length, 0) ?? 0);

  dismissShortcutHint = () => {
    this.showShortcutHint = false;
    localStorage.setItem(shortcutHintKey, '1');
  };

  changeConversation = (next: ConversationMode | null, saved?: DraftCaret) => {
    const { scope: session } = this.port;
    const before = this.conversation;
    if (!before && !next) return;
    const previousId = before && before.kind !== 'picker' ? before.id : null;
    const nextId = next && next.kind !== 'picker' ? next.id : null;
    this.conversationBar?.remember();
    if (previousId && !nextId) this.conversationBar?.leave(previousId);
    if (!before) this.conversationCaret = saved ?? (this.mode ? this.pickerCaret : this.draftCaret());
    if (next) {
      this.port.prepareConversation();
      this.mode = null;
      this.pickerAwaitingEpoch = undefined;
      this.conversation = next;
      void this.conversationBar?.focus(next);
    } else {
      const caret = this.conversationCaret;
      this.conversation = null;
      this.conversationCaret = undefined;
      const scope = session.epoch;
      void tick().then(() => {
        if (!session.visible || session.epoch !== scope || this.conversation || this.mode) return;
        if (caret) this.restoreCaret(caret);
        else this.focus();
      });
    }
  };

  openConversation = (entry: ChatBarOpened) => {
    const session = this.port.scope;
    if (entry.epoch > session.epoch) {
      this.queuedConversation = entry;
      return;
    }
    if (!session.visible || entry.epoch !== session.epoch) return;
    this.openedConversationEpoch = entry.epoch;
    const returning = this.conversation?.kind === 'reply' ? this.conversation.id : this.conversation?.returnToReply;
    this.changeConversation(entry.request
      ? { kind: 'request', id: entry.id, request: entry.request, returnToReply: returning }
      : { kind: 'reply', id: entry.id });
    void this.conversationBar?.refresh(session.epoch);
  };

  reportConversations = (snapshot: ConversationSnapshot | null, first: boolean, scope: number) => {
    const session = this.port.scope;
    if (!session.visible || scope !== session.epoch) return;
    this.conversationSnapshot = snapshot;
    if (first && snapshot?.opened && this.openedConversationEpoch !== scope)
      this.openConversation({ epoch: scope, ...snapshot.opened });
  };

  listPending = () => {
    if (this.conversation) this.conversationBar?.listConversations();
    else if (!this.port.editingBlocked()) this.changeConversation({ kind: 'picker' });
  };

  resetConversation() {
    this.conversationBar?.remember();
    this.conversation = null;
    this.conversationSnapshot = null;
  }

  restoreSummoned(epoch: number) {
    this.pickerAwaitingEpoch = undefined;
    if (this.queuedConversation && this.queuedConversation.epoch <= epoch) {
      const entry = this.queuedConversation;
      this.queuedConversation = undefined;
      if (entry.epoch === epoch) this.openConversation(entry);
    }
    if (this.conversation) void this.conversationBar?.focus(this.conversation);
    else if (this.conversationCaret) {
      this.restoreCaret(this.conversationCaret);
      this.conversationCaret = undefined;
    } else this.focus();
  }

  readCaret = (input: HTMLTextAreaElement | undefined): Caret => {
    return [input?.selectionStart ?? 0, input?.selectionEnd ?? 0, input?.selectionDirection ?? 'none'];
  }

  draftCaret = (): DraftCaret => {
    const { field, completionField, executionFields } = this.elements;
    return this.panelCaret ?? {
      main: this.readCaret(field),
      comment: completionField && document.activeElement === completionField ? this.readCaret(completionField) : undefined,
      execution: executionFields?.caret(),
    };
  }

  restoreCaret = (caret: DraftCaret) => {
    const { elements } = this;
    const { scope: session, draft: drafts } = this.port;
    elements.field?.setSelectionRange(...caret.main);
    if (!session.visible || this.mode || this.conversation) return;
    const comment = caret.comment;
    if (!comment) {
      this.focus(caret.execution);
      return;
    }
    const draft = drafts.m.completion;
    const scope = session.epoch;
    void tick().then(() => {
      if (!session.visible || session.epoch !== scope || this.mode || this.conversation || drafts.m.panel || drafts.m.completion !== draft) return;
      if (elements.completionField) {
        elements.completionField.focus({ preventScroll: true });
        elements.completionField.setSelectionRange(...comment);
      } else this.focus();
    });
  };

  openPicker = (kind: PickerMode, query = '', saved = this.draftCaret()) => {
    if (this.port.editingBlocked() || this.conversation) return;
    this.port.preparePicker();
    const { epoch, pickerReady } = this.port.scope;
    this.pickerAwaitingEpoch = pickerReady ? undefined : epoch;
    this.pickerCaret = saved;
    this.initialFilter = query;
    this.mode = kind;
    this.port.pickerOpened();
  };

  retirePicker(nextEpoch = this.port.scope.epoch + 1) {
    const { epoch } = this.port.scope;
    if (this.pickerAwaitingEpoch === epoch && nextEpoch === epoch + 1) return;
    this.mode = null;
    this.pickerAwaitingEpoch = undefined;
  }

  dismissalRefused = () => { this.pickerAwaitingEpoch = undefined; };

  closePicker = async () => {
    const session = this.port.scope;
    this.mode = null;
    this.pickerAwaitingEpoch = undefined;
    await tick();
    if (!session.visible || this.mode || this.conversation) return;
    this.restoreCaret(this.pickerCaret);
  };

  registerApp = async () => {
    await this.closePicker();
    this.port.registerApp();
  };

  selectApp = (id: string, scope: PickerScope) => {
    const { scope: session, draft: drafts } = this.port;
    const { catalog } = drafts;
    if (!session.pickerReady || this.mode !== 'exec' || scope.epoch !== session.epoch || !catalog ||
        catalog.workspaceRevision !== scope.workspaceRevision) return;
    const target = catalog.actions.find((item) => item.id === id && item.command?.kind === 'app');
    if (!target) return;
    this.mode = null;
    this.port.selectAppDraft(target);
    this.focus();
  };

  focus = (position?: DraftCaret['execution']) => {
    const { elements } = this;
    const { draft: drafts, scope: session } = this.port;
    if (this.conversation || this.mode) return;
    if (!drafts.m.panel && usesCommandFields(drafts.m.commandDefinition)) {
      const scope = session.epoch;
      void tick().then(() => {
        if (!session.visible || session.epoch !== scope || this.conversation || this.mode || drafts.m.panel || this.port.reviewOpen()) return;
        if (!elements.executionFields?.focusAt(position)) elements.primaryButton?.focus({ preventScroll: true });
      });
    } else if (elements.field?.hidden) {
      const scope = session.epoch;
      void tick().then(() => {
        if (session.visible && session.epoch === scope && !this.conversation && !this.mode && !elements.field?.hidden)
          elements.field?.focus({ preventScroll: true });
      });
    } else elements.field?.focus({ preventScroll: true });
  };

}

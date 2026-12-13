import { invoke } from '@tauri-apps/api/core';
import type Chips from './Chips.svelte';
import { emptyReply, readCaret, receiveReply, updateReply, type ConversationMode, type ConversationThread, type ReplyDraft } from './conversations';
import * as intake from './intake';
import type { Attachment } from './types';

type ReplyContext = {
  epoch: number;
  authority: string | undefined;
  mode: ConversationMode | null;
  thread: ConversationThread | undefined;
  canSend: boolean;
  draftKeepSeconds: number;
};

export class ConversationReplies {
  drafts = $state.raw<ReadonlyMap<string, ReplyDraft>>(new Map());
  messages = $state.raw<ReadonlyMap<string, { text: string; error: boolean }>>(new Map());
  field = $state<HTMLTextAreaElement>();
  chips = $state.raw<Chips>();
  picker = $state<HTMLInputElement>();
  replyTools = $state<HTMLDetailsElement>();
  choosingFiles = $state.raw<{ id: string; epoch: number }>();
  ime = $state<'idle' | 'composing' | 'committing'>('idle');
  pastes = 0;
  private readonly evicted = new Map<string, ReturnType<typeof setTimeout>>();

  constructor(
    private readonly context: () => ReplyContext,
    private readonly focus: (target?: ConversationMode | null) => Promise<void>,
    private readonly perform: (id: string, action: () => Promise<void>) => Promise<void>,
    private readonly popup = false,
  ) {}

  private get epoch() { return this.context().epoch; }
  private get mode() { return this.context().mode; }
  private get thread() { return this.context().thread; }
  private get canSend() { return this.context().canSend; }
  private get draftKeepSeconds() { return this.context().draftKeepSeconds; }
  get draft() { return this.thread && (this.drafts.get(this.thread.id) ?? emptyReply()); }

  dispose = () => {
    for (const timer of this.evicted.values()) clearTimeout(timer);
  };

  startComposition = () => { this.ime = 'composing'; };
  endComposition = () => {
    this.ime = 'committing';
    setTimeout(() => { if (this.ime === 'committing') this.ime = 'idle'; }, 0);
  };

  expire = (id: string, delay: number) => {
    this.evicted.set(id, setTimeout(() => {
      const retained = this.drafts.get(id);
      if (retained?.sending || retained?.pending) {
        this.expire(id, 1000);
        return;
      }
      this.evicted.delete(id);
      const next = new Map(this.drafts);
      next.delete(id);
      this.drafts = next;
      const feedback = new Map(this.messages);
      feedback.delete(id);
      this.messages = feedback;
      if (retained?.chips.length) void intake.release(retained.chips).catch(console.error);
    }, Math.min(delay, 2147483647)));
  };

  reconcileDrafts = (threads: ConversationThread[]) => {
    const open = new Set(threads.map((thread) => thread.id));
    for (const id of this.drafts.keys()) {
      if (open.has(id)) {
        clearTimeout(this.evicted.get(id));
        this.evicted.delete(id);
      } else if (!this.evicted.has(id)) this.expire(id, this.draftKeepSeconds * 1000);
    }
  };

  reportMessage = (id: string, text: string, error = false) => {
    this.messages = new Map(this.messages).set(id, { text, error });
  };

  update = (id: string, patch: Partial<ReplyDraft>) => {
    this.drafts = updateReply(this.drafts, id, patch);
  };

  fieldFor = (id: string) => {
    return this.field?.dataset.draftThread === id ? this.field : undefined;
  };

  remember = () => {
    const input = this.field;
    const id = input?.dataset.draftThread;
    if (input && id) this.update(id, { text: input.value, caret: readCaret(input) });
  };

  removeChip = (id: string) => {
    if (!this.thread || !this.draft || this.draft.sending) return;
    const owner = this.thread.id;
    const removed = this.draft.chips.filter((c) => c.id === id);
    this.update(owner, { chips: this.draft.chips.filter((c) => c.id !== id) });
    void intake.release(removed).catch((e) => this.reportMessage(owner, String(e), true));
  };

  clearDraft = () => {
    if (!this.thread || !this.draft || this.draft.sending || this.draft.pending || this.choosingFiles) return;
    const owner = this.thread.id;
    const old = this.draft.chips;
    const clean = emptyReply();
    this.update(owner, clean);
    const input = this.fieldFor(owner);
    if (input) input.value = clean.text;
    this.reportMessage(owner, '');
    void this.focus();
    void intake.release(old).catch((e) => this.reportMessage(owner, String(e), true));
  };

  receive = async (id: string, work: () => Promise<intake.Transfer>, restoreFocus = false) => {
    const initial = this.drafts.get(id) ?? emptyReply();
    if (initial.sending) return;
    const scope = this.epoch;
    const owner = this.mode;
    if (owner?.kind === 'reply' && owner.id === id) this.remember();
    this.update(id, { pending: initial.pending + 1 });
    this.reportMessage(id, '');
    try {
      const transfer = await work();
      const input = this.fieldFor(id);
      if (input && document.activeElement === input) this.remember();
      const patch = receiveReply(this.drafts.get(id) ?? emptyReply(), transfer);
      this.update(id, patch);
      if (input && patch.text !== undefined && patch.caret) {
        input.value = patch.text;
        input.setSelectionRange(...patch.caret);
      }
    } catch (e) {
      this.reportMessage(id, String(e), true);
    } finally {
      this.update(id, { pending: (this.drafts.get(id)?.pending ?? 1) - 1 });
      if (restoreFocus && this.epoch === scope && this.mode === owner) void this.focus(owner);
    }
  };

  paste = (e: ClipboardEvent) => {
    if (this.popup) return;
    if (this.mode?.kind !== 'reply' || e.target !== this.field || !e.clipboardData) return;
    this.pastes++;
    const data = e.clipboardData;
    const files = Array.from(data.files);
    if (!files.length && !data.types.includes('Files') && data.types.includes('text/plain')) return;
    e.preventDefault();
    const text = data.getData('text/plain');
    void this.receive(this.mode.id, async () => {
      const transfer = await intake.clipboard(files);
      return transfer.chips.length ? transfer : { chips: [], text };
    });
  };

  drop = (e: DragEvent) => {
    if (this.mode?.kind !== 'reply' || !e.dataTransfer) return;
    const id = this.mode.id;
    const data = e.dataTransfer;
    const scope = this.epoch;
    void this.receive(id, async () => {
      const transfer = intake.drop(data);
      void invoke('focus_after_drop', { epoch: scope }).catch((err) => this.reportMessage(id, String(err), true));
      return transfer;
    }, true);
  };

  chooseFiles = () => {
    if (this.mode?.kind !== 'reply' || !this.picker || this.draft?.sending || this.choosingFiles) return;
    this.remember();
    this.choosingFiles = { id: this.mode.id, epoch: this.epoch };
    try {
      this.picker.click();
    } catch (e) {
      this.reportMessage(this.mode.id, String(e), true);
      this.choosingFiles = undefined;
    }
  };

  picked = () => {
    const owner = this.choosingFiles;
    const files = Array.from(this.picker?.files ?? []);
    if (this.picker) this.picker.value = '';
    this.choosingFiles = undefined;
    if (owner && files.length)
      void this.receive(owner.id, async () => ({ chips: await intake.files(files) }), owner.epoch === this.epoch);
    else if (owner?.epoch === this.epoch && this.mode?.kind === 'reply' && this.mode.id === owner.id) void this.focus();
  };

  capture = () => {
    if (this.mode?.kind !== 'reply' || !this.draft || this.draft.pending || this.draft.sending || this.choosingFiles) return;
    const scope = this.epoch;
    void this.receive(this.mode.id, async () => {
      const chip = await invoke<Attachment | null>('start_capture', { epoch: scope });
      return { chips: chip ? [chip] : [] };
    }, true);
  };

  pasteReply = () => {
    if (this.mode?.kind !== 'reply' || !this.draft || this.draft.pending || this.draft.sending || this.choosingFiles) return;
    if (this.replyTools) this.replyTools.open = false;
    void this.receive(this.mode.id, () => intake.pasteClipboard(!this.popup), true);
  };

  insertBreak = () => {
    if (this.mode?.kind !== 'reply' || !this.field || this.draft?.sending) return;
    if (this.replyTools) this.replyTools.open = false;
    this.field.setRangeText('\n', this.field.selectionStart, this.field.selectionEnd, 'end');
    this.remember();
    void this.focus();
  };

  send = () => {
    const current = this.thread;
    const authority = this.context().authority;
    if (!authority || !current?.turn || !this.canSend || this.drafts.get(current.id)?.sending) return;
    this.remember();
    const reply = this.drafts.get(current.id) ?? emptyReply();
    if (!reply.text.trim() && !reply.chips.length) return;
    const id = current.id;
    const scope = this.epoch;
    const before = this.mode;
    this.update(id, { sending: true });
    void this.perform(id, async () => {
      try {
        await invoke('chat_reply', {
          authority, id, turn: current.turn, text: reply.text, attachments: reply.chips.map((c) => c.id),
        });
        this.update(id, emptyReply());
        const input = this.fieldFor(id);
        if (input) input.value = '';
        if (this.epoch === scope && this.mode === before) void this.focus(before);
        await intake.release(reply.chips);
      } finally {
        this.update(id, { sending: false });
      }
    });
  };
}

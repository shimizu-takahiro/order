<script lang="ts">
  import { onDestroy, tick, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import ConversationPicker from './ConversationPicker.svelte';
  import ConversationReply from './ConversationReply.svelte';
  import ConversationRequest from './ConversationRequest.svelte';
  import ConversationReplyActions from './ConversationReplyActions.svelte';
  import type ElicitationReview from './ElicitationReview.svelte';
  import Icon from './Icon.svelte';
  import Kbd from './Kbd.svelte';
  import { activeTurn } from './chat';
  import { emptyReply, liveRequest, type ConversationMode, type ConversationRow,
    type ConversationSnapshot, type ConversationThread } from './conversations';
  import type { ElicitationAnswer, FormValues } from './elicitation';
  import { ConversationReplies } from './conversation-replies.svelte.ts';
  import { answerRequest, permissionShortcut } from './conversation-input';
  import * as intake from './intake';
  let { epoch, visible, mode, draftKeepSeconds, changeMode, report }: {
    epoch: number;
    visible: boolean;
    mode: ConversationMode | null;
    draftKeepSeconds: number;
    changeMode: (mode: ConversationMode | null) => void;
    report: (snapshot: ConversationSnapshot | null, ready: boolean, epoch: number) => void;
  } = $props();
  let snapshot = $state.raw<ConversationSnapshot | null>(null);
  let loadedEpoch: number | null = null;
  let loading: { epoch: number; again: boolean } | undefined;
  let loadingError = $state('');
  let formEdits = $state.raw<ReadonlyMap<string, FormValues>>(new Map());
  let selecting = $state(false);
  let performing = $state.raw<ReadonlySet<string>>(new Set());
  let conversationPicker = $state.raw<ConversationPicker>();
  let form = $state.raw<ElicitationReview>();
  let requestHeading = $state<HTMLElement>();
  type FocusIntent = { target: ConversationMode; epoch: number; anchor: Element | null };
  let deferredFocus = $state.raw<FocusIntent>();

  const replies: ConversationReplies = new ConversationReplies(() => ({
    epoch, mode, thread, canSend, draftKeepSeconds, authority: thread && tokenFor(thread.id),
  }), focus, perform);

  let threadId = $derived(mode && mode.kind !== 'picker' ? mode.id : undefined);
  let thread = $derived(snapshot?.threads.find(({ id }) => id === threadId));
  let draft = $derived(thread && (replies.drafts.get(thread.id) ?? emptyReply()));
  let pending = $derived(liveRequest(thread, mode));
  let busy = $derived(!!thread && performing.has(thread.id));
  let running = $derived(activeTurn(thread?.status));
  let canSend = $derived(!!thread?.turn && !!tokenFor(thread.id) && thread.status !== 'interrupted' && !!draft && !running && !draft.pending &&
    !draft.sending && !replies.choosingFiles && !busy && (!!draft.text.trim() || !!draft.chips.length));
  let feedback = $derived(thread && replies.messages.get(thread.id));

  function tokenFor(id: string) {
    return snapshot?.authority?.thread === id ? snapshot.authority.token : undefined;
  }
  export function leave(id: string) {
    const authority = tokenFor(id);
    if (authority) void invoke('chat_leave', { authority, id }).catch(console.error);
  }

  $effect(() => {
    const scope = visible ? epoch : null;
    untrack(() => setScope(scope));
  });
  $effect(() => {
    const intent = deferredFocus;
    if (intent && (replies.field || conversationPicker || form || requestHeading || pending))
      void focusWhenReady(intent);
  });

  onDestroy(replies.dispose);
  export function remember() { replies.remember(); }
  export function paste(event: ClipboardEvent) { replies.paste(event); }
  export function drop(event: DragEvent) { replies.drop(event); }
  function setScope(scope: number | null) {
    if (loadedEpoch === scope) return;
    loadedEpoch = scope;
    snapshot = null;
    loadingError = '';
    loading = undefined;
    replies.choosingFiles = undefined;
    replies.ime = 'idle';
    selecting = false;
    deferredFocus = undefined;
    if (scope !== null) void refresh(scope);
  }

  export async function refresh(scope: number) {
    if (loadedEpoch !== scope) return;
    if (loading?.epoch === scope) {
      loading.again = true;
      return;
    }
    const request = { epoch: scope, again: false };
    loading = request;
    try {
      do {
        request.again = false;
        const next = await invoke<ConversationSnapshot>('chat_bar_get', { epoch: scope });
        if (loadedEpoch !== scope || loading !== request) return;
        if (request.again) continue;
        const previous = snapshot;
        snapshot = next;
        replies.reconcileDrafts(next.threads);
        const live = new Set(next.threads.flatMap((thread) => thread.pending.map((request) => request.id)));
        formEdits = new Map([...formEdits].filter(([id]) => live.has(id)));
        loadingError = '';
        report(next, !previous, scope);
      } while (request.again);
    } catch (e) {
      if (loadedEpoch === scope && loading === request) loadingError = String(e);
    } finally {
      if (loading === request) {
        loading = undefined;
        if (request.again) void refresh(scope);
      }
    }
  }
  function focusControls(target: ConversationMode) {
    if (target.kind === 'picker') {
      if (!conversationPicker) return false;
      conversationPicker.focus();
    } else if (target.kind === 'request') {
      if (!pending) return false;
      if (pending.request.kind === 'form' && form) form.focus();
      else if (pending.request.kind === 'permission' && requestHeading) requestHeading.focus({ preventScroll: true });
      else return false;
    } else {
      const input = replies.fieldFor(target.id);
      if (!input) return false;
      input.focus({ preventScroll: true });
      input.setSelectionRange(...(replies.drafts.get(target.id)?.caret ?? emptyReply().caret));
    }
    return true;
  }
  function focusCurrent({ target, epoch: scope }: FocusIntent) {
    return visible && epoch === scope && mode === target;
  }
  function acquireFocus(intent: FocusIntent) {
    if (!focusControls(intent.target)) return false;
    deferredFocus = undefined;
    // Recover after native activation only when the first frame lacks a focused control.
    requestAnimationFrame(() => {
      if (focusCurrent(intent) && document.activeElement === document.body) focusControls(intent.target);
    });
    return true;
  }

  async function focusWhenReady(intent: FocusIntent) {
    await tick();
    if (deferredFocus !== intent || !focusCurrent(intent)) return;
    const active = document.activeElement;
    if (active && active !== intent.anchor && active !== document.body && active.getClientRects().length) {
      deferredFocus = undefined;
      return;
    }
    acquireFocus(intent);
  }

  export async function focus(target = mode) {
    await tick();
    if (!target || !visible || mode !== target) return;
    const intent = { target, epoch, anchor: document.activeElement };
    if (acquireFocus(intent)) return;
    if (target.kind === 'request') requestHeading?.focus({ preventScroll: true });
    deferredFocus = { ...intent, anchor: document.activeElement };
  }

  function go(next: ConversationMode | null) {
    replies.ime = 'idle';
    changeMode(next);
  }

  function back() {
    const previous = mode && mode.kind !== 'reply' ? mode.returnToReply : undefined;
    if (!previous) go(null);
    else if (mode?.kind === 'request' && mode.id === previous) go({ kind: 'reply', id: previous });
    else void open({ thread: previous });
  }
  export function listConversations() {
    const previous = mode?.kind === 'reply' ? mode.id : mode?.returnToReply;
    go({ kind: 'picker', returnToReply: previous });
  }

  async function open(row: Pick<ConversationRow, 'thread' | 'request'>) {
    if (selecting || !mode) return;
    const before = mode;
    const scope = epoch;
    selecting = true;
    loadingError = '';
    try {
      const authority = await invoke<string>('chat_select', { epoch: scope, id: row.thread });
      if (epoch === scope && visible && mode === before) {
        if (snapshot) snapshot = { ...snapshot, authority: { thread: row.thread, token: authority } };
        const previous = before.kind === 'reply' ? before.id : before.returnToReply;
        go(row.request
          ? { kind: 'request', id: row.thread, request: row.request, returnToReply: previous }
          : { kind: 'reply', id: row.thread });
      } else if (epoch === scope && (!mode || mode.kind === 'picker' || mode.id !== row.thread)) {
        // Escape can dismiss the picker before the native selection completes.
        void invoke('chat_leave', { authority, id: row.thread }).catch(() => {});
      }
    } catch (e) {
      if (epoch === scope && mode === before) loadingError = String(e);
    } finally {
      if (epoch === scope) selecting = false;
    }
  }

  function cycle(backward: boolean) {
    const threads = snapshot?.threads;
    if (!threads?.length) return;
    const current = mode?.kind === 'picker' ? snapshot?.selected : mode?.id;
    const index = threads.findIndex((t) => t.id === current);
    const offset = index < 0 ? backward ? threads.length - 1 : 0
      : (index + threads.length + (backward ? -1 : 1)) % threads.length;
    void open({ thread: threads[offset].id });
  }

  function readTranscript() {
    if (!thread?.turn) return;
    const { id } = thread;
    const authority = tokenFor(id);
    if (!authority) return;
    const scope = epoch;
    const owner = mode;
    remember();
    void invoke('chat_focus_popup', { authority, id }).catch((e) => {
      if (scope === epoch && mode === owner) replies.reportMessage(id, String(e), true);
    });
  }
  function moveBar() {
    void invoke('move_surface').catch((e) => { loadingError = String(e); });
  }

  async function perform(id: string, action: () => Promise<void>) {
    if (performing.has(id)) return;
    const scope = epoch;
    performing = new Set(performing).add(id);
    replies.reportMessage(id, '');
    try {
      await action();
    } catch (e) {
      replies.reportMessage(id, String(e), true);
    } finally {
      const next = new Set(performing);
      next.delete(id);
      performing = next;
      void refresh(scope);
    }
  }

  function turnCommand(command: 'chat_stop' | 'chat_retry', current: ConversationThread) {
    if (!current.turn) return;
    const { id, turn } = current;
    const authority = tokenFor(id);
    if (authority) void perform(id, () => invoke(command, { authority, id, turn }));
  }

  function answerCommand(command: 'save_answer' | 'chat_copy') {
    if (!thread?.savable) return;
    const { id, savable } = thread;
    const authority = tokenFor(id);
    if (!authority) return;
    void perform(id, async () => {
      const result = await invoke<string>(command, { authority, id, turn: savable });
      if (command === 'chat_copy') await navigator.clipboard.writeText(result);
      replies.reportMessage(id, command === 'chat_copy' ? 'Answer copied' : result);
    });
  }

  function respond(requestId: string, answer: ElicitationAnswer | string | null) {
    const before = mode;
    const current = liveRequest(thread, before);
    if (!current || current.request.id !== requestId) return;
    const id = current.thread, scope = epoch, authority = tokenFor(id);
    if (!authority) return;
    void perform(id, async () => {
      await answerRequest(authority, current, answer);
      if (visible && epoch === scope && mode === before) back();
    });
  }
  function selectPending(id: string) {
    if (mode?.kind === 'reply') go({ kind: 'request', id: mode.id, request: id, returnToReply: mode.id });
  }

  export function key(e: KeyboardEvent) {
    if (!mode || replies.ime !== 'idle' || e.isComposing || e.keyCode === 229 || e.metaKey || e.defaultPrevented) return;
    if (mode.kind === 'request' && (form?.shortcut(e) || permissionShortcut(e, pending?.request, (option) => {
      if (pending) respond(pending.request.id, option);
    }))) return;
    const k = e.key.toLowerCase();
    const altGr = e.getModifierState('AltGraph') || (e.ctrlKey && e.altKey);
    const ctrl = e.ctrlKey && !altGr;
    const alt = e.altKey && !altGr;
    const inReply = mode.kind === 'reply';
    if (k === 'escape' && !alt && !ctrl) {
      if (!e.repeat) {
        if (inReply && replies.chips?.closePreview()) void focus();
        else back();
      }
    } else if (ctrl && k === 'k') {
      if (!e.repeat) {
        if (mode.kind === 'picker') back();
        else listConversations();
      }
    } else if (ctrl && k === 'tab') {
      if (!e.repeat) cycle(e.shiftKey);
    } else if (ctrl && k === '.' && thread && running) {
      if (!e.repeat) turnCommand('chat_stop', thread);
    } else if (!inReply || !thread) return;
    else if (ctrl && k === 'v' && e.target === replies.field) {
      if (e.repeat) return;
      const before = replies.pastes;
      const owner = mode;
      const scope = epoch;
      const id = thread.id;
      setTimeout(() => {
        if (before === replies.pastes && visible && mode === owner && epoch === scope)
          void replies.receive(id, () => intake.clipboard());
      }, 100);
      return;
    } else if (ctrl && k === 'c' && !e.shiftKey && e.target === replies.field) {
      if (replies.field && replies.field.selectionStart !== replies.field.selectionEnd) return;
      if (!e.repeat) answerCommand('chat_copy');
    } else if (ctrl && k === 's') {
      if (!e.repeat) {
        if (e.shiftKey) replies.capture();
        else answerCommand('save_answer');
      }
    } else if (ctrl && k === 'o') {
      if (!e.repeat) replies.chooseFiles();
    } else if (ctrl && e.shiftKey && k === 'backspace') {
      if (!e.repeat) replies.clearDraft();
    } else if (!ctrl && !alt && k === 'tab' && e.shiftKey && e.target === replies.field && draft?.chips.length)
      replies.chips?.focusChips();
    else if (!alt && k === 'enter' && e.target === replies.field && !e.shiftKey) {
      if (!e.repeat) replies.send();
    } else return;
    e.preventDefault();
  }
</script>

{#if mode}
  {#if mode.kind === 'picker'}
    <ConversationPicker bind:this={conversationPicker} {snapshot} busy={selecting} {open} close={back} />
  {:else if thread}
    <section
      class="conversation-bar"
      aria-label={mode.kind === 'reply' ? 'Conversation reply' : 'Conversation request'}
      data-thread={thread.id}
      data-epoch={epoch}
      data-authority={tokenFor(thread.id)}
      data-turn={thread.turn}
      data-request={mode.kind === 'request' ? mode.request : undefined}
    >
      <header class="conversation-head">
        <span class="chat-avatar"><Icon name="ask" size={14} /></span>
        <div class="conversation-identity">
          <strong title={thread.title}>{thread.title || 'Conversation'}</strong>
          <span>{thread.workspace} · {thread.provider}{#if thread.model} · {thread.model}{/if}</span>
        </div>
        <button class="chrome-button head-move" title="Move bar with arrow keys, then press Enter" aria-label="Move bar" onclick={moveBar}><Icon name="move" size={14} /></button>
        <button class="chrome-button" onclick={back}>Back <Kbd chord="Esc" /></button>
      </header>
      {#if mode.kind === 'reply' && draft}
        {#key thread.id}
          <ConversationReply id={thread.id} {draft} {replies} {canSend} focus={() => void focus()} />
        {/key}
        <ConversationReplyActions {thread} {running} {busy} {selecting} {selectPending}
          canCycle={(snapshot?.threads.length ?? 0) > 1}
          stop={() => thread && turnCommand('chat_stop', thread)} retry={() => thread && turnCommand('chat_retry', thread)}
          {answerCommand} {readTranscript} {listConversations} {cycle} />
      {:else if mode.kind === 'request'}
        {#key mode.request}
          {@const requestId = mode.request}
          <ConversationRequest {pending} values={formEdits.get(requestId)} {busy}
            bind:form bind:heading={requestHeading}
            change={(values) => { formEdits = new Map(formEdits).set(requestId, values); }}
            respond={(answer) => respond(requestId, answer)} />
        {/key}
        <div class="conversation-actions">
          <button disabled={!thread.turn} onclick={readTranscript}>Read transcript</button>
          {#if running}<button disabled={busy} onclick={() => thread && turnCommand('chat_stop', thread)}>Stop turn <Kbd chord="Ctrl ." /></button>{/if}
        </div>
      {/if}
      {#if feedback?.text}
        <div class:error={feedback.error} class="conversation-feedback" role={feedback.error ? 'alert' : 'status'}>{feedback.text}</div>
      {/if}
    </section>
  {:else}
    <div class="composer">
      <span role="status">{snapshot ? 'Conversation unavailable' : 'Loading conversation…'}</span>
      <button class="chrome-button" onclick={back}>Back <Kbd chord="Esc" /></button>
    </div>
  {/if}
  {#if loadingError}<div class="error" role="alert">{loadingError}</div>{/if}
  {#if snapshot?.writerError}<div class="error" role="alert">{snapshot.writerError}</div>{/if}
{/if}
<input type="file" data-conversation-files multiple hidden bind:this={replies.picker} onchange={replies.picked} oncancel={replies.picked} />

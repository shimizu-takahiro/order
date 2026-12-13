<script lang="ts">
  import { onDestroy, tick, untrack } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import ConversationReply from './ConversationReply.svelte';
  import ConversationRequest from './ConversationRequest.svelte';
  import Icon from './Icon.svelte';
  import Kbd from './Kbd.svelte';
  import type ElicitationReview from './ElicitationReview.svelte';
  import { activeTurn } from './chat';
  import { answerRequest, permissionShortcut } from './conversation-input';
  import { ConversationReplies } from './conversation-replies.svelte.ts';
  import { emptyReply, liveRequest, requestTitle, type ConversationMode, type ConversationThread } from './conversations';
  import type { ElicitationAnswer, FormValues } from './elicitation';

  let { thread, visibility, active = $bindable(false), restored }: {
    thread: ConversationThread | undefined;
    visibility: string | null;
    active?: boolean;
    restored: () => void;
  } = $props();

  type Owner = { id: string; visibility: string; authority: string };
  let owner = $state.raw<Owner>();
  let epoch = 0;
  let mode = $state.raw<ConversationMode | null>(null);
  let starting = $state(false);
  let busy = $state(false);
  let running = $derived(activeTurn(thread?.status));
  let pending = $derived(liveRequest(thread, mode));
  let form = $state.raw<ElicitationReview>();
  let heading = $state<HTMLElement>();
  let button = $state<HTMLButtonElement>();
  let values = $state.raw<FormValues>();
  let problem = $state('');
  const replies: ConversationReplies = new ConversationReplies(() => ({
    epoch, authority: owner?.authority, mode, thread, canSend, draftKeepSeconds: 0,
  }), focus, perform, true);
  let draft = $derived(mode?.kind === 'reply' ? replies.drafts.get(mode.id) ?? emptyReply() : undefined);
  let canSend = $derived(!!owner && !!thread?.turn && thread.status !== 'interrupted' && !running && !busy &&
    !!draft?.text.trim() && !draft.pending && !draft.sending);

  $effect(() => {
    const input = owner;
    if (input && (visibility !== input.visibility || thread?.id !== input.id)) untrack(() => close(false));
  });

  export function requestInView() {
    if (owner && owner.id === thread?.id && owner.visibility === visibility) return pending?.request.id;
  }

  onDestroy(() => { close(false); replies.dispose(); });

  async function focus(target = mode) {
    await tick();
    if (!owner || !target || mode !== target) return;
    if (target.kind === 'reply') {
      const input = replies.fieldFor(target.id);
      input?.focus({ preventScroll: true });
      input?.setSelectionRange(...(replies.drafts.get(target.id)?.caret ?? emptyReply().caret));
    } else if (form) form.focus();
    else heading?.focus({ preventScroll: true });
  }

  async function start(request?: string) {
    const id = thread?.id;
    const scope = visibility;
    if (!id || !scope || starting) return;
    const latest = ++epoch;
    problem = '';
    starting = true;
    try {
      const authority = await invoke<string>('chat_begin_popup_input', { id, visibility: scope });
      if (visibility !== scope || thread?.id !== id || latest !== epoch) {
        void release({ id, authority, visibility: scope });
        return;
      }
      owner = { id, authority, visibility: scope };
      active = true;
      show(request);
    } catch (error) {
      if (latest === epoch && visibility === scope) problem = String(error);
    } finally {
      starting = false;
    }
  }

  function show(request?: string) {
    if (!owner) return;
    replies.remember();
    replies.ime = 'idle';
    values = undefined;
    mode = request ? { kind: 'request', id: owner.id, request } : { kind: 'reply', id: owner.id };
    void focus();
  }

  function release({ id, authority }: Owner) {
    return invoke('chat_end_popup_input', { id, authority }).catch(console.error);
  }

  export function close(restore = true) {
    const ended = owner;
    epoch++;
    replies.remember();
    owner = undefined;
    mode = null;
    busy = false;
    active = false;
    problem = '';
    if (ended) void release(ended);
    if (restore) void tick().then(() => button ? button.focus({ preventScroll: true }) : restored());
  }

  async function perform(id: string, action: () => Promise<void>) {
    if (busy || owner?.id !== id) return;
    const scope = owner;
    busy = true;
    problem = '';
    try { await action(); }
    catch (error) { if (owner === scope) problem = String(error); }
    finally { if (owner === scope) busy = false; }
  }

  function respond(answer: ElicitationAnswer | string | null) {
    if (!owner || !pending) return;
    const scope = owner, target = mode, request = pending;
    void perform(scope.id, async () => {
      await answerRequest(scope.authority, request, answer);
      if (owner === scope && mode === target) show();
    });
  }

  function turnCommand(command: 'chat_stop' | 'chat_retry') {
    const turn = thread?.turn;
    if (!owner || !turn) return;
    const { id, authority } = owner;
    void perform(id, () => invoke(command, { authority, id, turn }));
  }

  export function key(event: KeyboardEvent) {
    if (!owner || event.defaultPrevented) return false;
    if (event.isComposing || event.keyCode === 229 || replies.ime !== 'idle' || form?.shortcut(event)) {
      if (event.key === 'Escape') event.preventDefault();
      return true;
    }
    if (permissionShortcut(event, pending?.request, respond)) return true;
    if (event.altKey || event.metaKey) return false;
    const key = event.key.toLowerCase();
    if (!event.ctrlKey && key === 'escape') {
      if (!event.repeat) close();
    } else if (event.ctrlKey && key === '.' && running) {
      if (!event.repeat) turnCommand('chat_stop');
    } else if (event.target === replies.field && !event.ctrlKey && !event.shiftKey && key === 'enter') {
      if (!event.repeat) replies.send();
    } else if (event.ctrlKey && ['a', 'c', 'v'].includes(key) &&
      (event.target instanceof HTMLInputElement || event.target instanceof HTMLTextAreaElement)) return true;
    else return false;
    event.preventDefault();
    return true;
  }
</script>

{#if thread && visibility}
  {#if !owner}
    <div class="conversation-actions popup-open-input">
      <button disabled={starting} bind:this={button} onclick={() => start()}>Reply here</button>
      {#if thread.pending.length}
        <button class="surface-action" disabled={starting} onclick={() => start(thread?.pending[0]?.id)}>Respond here</button>
      {/if}
    </div>
  {:else if mode && owner.id === thread.id && owner.visibility === visibility}
    <section class="popup-input conversation-bar" aria-label="Conversation controls"
      data-thread={thread.id} data-turn={thread.turn} data-authority={owner.authority}
      data-request={mode.kind === 'request' ? mode.request : undefined}>
      <div class="conversation-actions">
        {#if mode.kind !== 'reply'}<button onclick={() => show()}><Icon name="reply" size={13} /> Reply</button>{/if}
        {#if running}<button disabled={busy} onclick={() => turnCommand('chat_stop')}>Stop turn <Kbd chord="Ctrl ." /></button>{/if}
        {#if thread.status === 'failed' || thread.status === 'interrupted'}
          <button disabled={busy} onclick={() => turnCommand('chat_retry')}>Retry turn</button>
        {/if}
        <button onclick={() => close()}>Done <Kbd chord="Esc" /></button>
      </div>
      {#if thread.pending.some((request) => request.id !== pending?.request.id)}
        <div class="conversation-requests" aria-label="Pending requests">
          {#each thread.pending as request (request.id)}
            {#if request.id !== pending?.request.id}
              <button onclick={() => show(request.id)}>{requestTitle(request)}</button>
            {/if}
          {/each}
        </div>
      {/if}
      {#if mode.kind === 'reply' && draft}
        <ConversationReply id={thread.id} {draft} {replies} {canSend}
          focus={() => void focus()} captureAvailable={false} attachmentsAvailable={false} />
      {:else if mode.kind === 'request'}
        {#key mode.request}
          <ConversationRequest {pending} {values} {busy} bind:heading bind:form
            change={(next) => { values = next; }} {respond} />
        {/key}
      {/if}
    </section>
  {/if}
  {#if problem}<div class="chat-error" role="alert">{problem}</div>{/if}
{/if}

<style>
  .popup-input {
    max-height: 66vh;
    border-top: var(--border-width) solid var(--border);
    background: var(--read-layer);
  }
  .popup-open-input {
    padding-block: var(--space-4);
    padding-inline-start: 0;
  }
</style>

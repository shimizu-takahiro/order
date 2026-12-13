<script lang="ts">
  import Kbd from './Kbd.svelte';
  import { turnStatus } from './chat';
  import { requestTitle, type ConversationThread } from './conversations';

  let { thread, running, busy, selecting, canCycle, selectPending, stop, retry, answerCommand,
    readTranscript, listConversations, cycle }: {
    thread: ConversationThread;
    running: boolean;
    busy: boolean;
    selecting: boolean;
    canCycle: boolean;
    selectPending: (id: string) => void;
    stop: () => void;
    retry: () => void;
    answerCommand: (command: 'save_answer' | 'chat_copy') => void;
    readTranscript: () => void;
    listConversations: () => void;
    cycle: (backward: boolean) => void;
  } = $props();
</script>

{#if thread.pending.length}
  <div class="conversation-requests" role="group" aria-label="Pending requests">
    {#each thread.pending as request (request.id)}
      <button data-pending-request={request.id} onclick={() => selectPending(request.id)}>
        {request.kind === 'permission' ? 'Permission' : 'Question'} · {requestTitle(request)}
      </button>
    {/each}
  </div>
{/if}
<div class="conversation-actions">
  <span role="status">{turnStatus(thread.status)}{#if thread.pending.length} · {thread.pending.length} pending{/if}</span>
  {#if running}<button disabled={busy} onclick={stop}>Stop <Kbd chord="Ctrl ." /></button>
  {:else if thread.status === 'failed' || thread.status === 'interrupted'}
    <button disabled={busy} onclick={retry}>Retry</button>
  {/if}
  {#if thread.savable}
    <button disabled={busy} onclick={() => answerCommand('save_answer')}>Save to note <Kbd chord="Ctrl S" /></button>
    <button disabled={busy} onclick={() => answerCommand('chat_copy')}>Copy answer <Kbd chord="Ctrl C" /></button>
  {/if}
  <button disabled={!thread.turn} onclick={readTranscript}>Read transcript</button>
  <button onclick={listConversations}>Conversations <Kbd chord="Ctrl K" /></button>
  {#if canCycle}
    <button disabled={selecting} onclick={() => cycle(true)}>Previous</button>
    <button disabled={selecting} onclick={() => cycle(false)}>Next <Kbd chord="Ctrl Tab" /></button>
  {/if}
</div>

<script lang="ts">
  import Chips from './Chips.svelte';
  import Icon from './Icon.svelte';
  import Kbd from './Kbd.svelte';
  import type { ReplyDraft } from './conversations';
  import type { ConversationReplies } from './conversation-replies.svelte.ts';

  let { id, draft, replies, canSend, focus, captureAvailable = true, attachmentsAvailable = true }: {
    id: string;
    draft: ReplyDraft;
    replies: ConversationReplies;
    canSend: boolean;
    focus: () => void;
    captureAvailable?: boolean;
    attachmentsAvailable?: boolean;
  } = $props();
  let intakePending = $derived(draft.sending || !!draft.pending || !!replies.choosingFiles);
</script>

<Chips bind:this={replies.chips} items={draft.chips} remove={replies.removeChip} composer={focus} />
<div class="composer conversation-reply">
  <textarea bind:this={replies.field} data-draft-thread={id} aria-label="Reply" placeholder="Reply…"
    rows={Math.min(4, draft.text.split('\n').length)} value={draft.text} readonly={draft.sending}
    oninput={replies.remember} onselect={replies.remember}
    oncompositionstart={replies.startComposition} oncompositionend={replies.endComposition}
  ></textarea>
  {#if captureAvailable}
    <button class="attach-button" title="Capture screen area (Ctrl+Shift+S)" aria-label="Capture screen area" disabled={intakePending}
      onmousedown={(event) => event.preventDefault()} onclick={replies.capture}>
      <Icon name="capture" size={16} />
    </button>
  {/if}
  {#if attachmentsAvailable}
    <button class="attach-button" title="Attach files (Ctrl+O)" aria-label="Attach files" disabled={intakePending}
      onmousedown={(event) => event.preventDefault()} onclick={replies.chooseFiles}>
      <Icon name="attach" size={16} />
    </button>
  {/if}
  <button class="primary surface-action" disabled={!canSend} onmousedown={(event) => event.preventDefault()} onclick={replies.send}>
    Send <Kbd chord="Enter" />
  </button>
</div>
<details class="reply-tools" bind:this={replies.replyTools}>
  <summary>Reply actions</summary>
  <div class="reply-tools-actions">
    <button disabled={intakePending} onclick={replies.pasteReply}>Paste from clipboard</button>
    {#if captureAvailable}
      <button disabled={intakePending} onclick={() => {
        if (replies.replyTools) replies.replyTools.open = false;
        replies.capture();
      }}>Capture screen area <Kbd chord="Ctrl Shift S" /></button>
    {/if}
    <button disabled={draft.sending} onclick={replies.insertBreak}>Insert line break <Kbd chord="Shift Enter" /></button>
    <button disabled={intakePending || (!draft.text && !draft.chips.length)} onclick={() => {
      if (replies.replyTools) replies.replyTools.open = false;
      replies.clearDraft();
    }}>Clear reply draft</button>
  </div>
</details>

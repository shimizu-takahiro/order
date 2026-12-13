<script lang="ts">
  import type { CompletionDraft } from './note-draft';

  let { draft, field = $bindable(), busy, available, edit, submit, cancel, focusFilter, compositionStart, compositionEnd, composing }: {
    draft: CompletionDraft;
    field?: HTMLTextAreaElement;
    busy: boolean;
    available: boolean;
    edit: (text: string) => void;
    submit: (open: boolean) => void;
    cancel: () => void;
    focusFilter: () => void;
    compositionStart: () => void;
    compositionEnd: () => void;
    composing: boolean;
  } = $props();

  function key(event: KeyboardEvent) {
    if (event.altKey || event.metaKey || event.isComposing || event.keyCode === 229 || composing) return;
    const name = event.key.toLowerCase();
    if (name === 'arrowup' || name === 'arrowdown' || (name === 'backspace' && !(event.ctrlKey && event.shiftKey)) ||
        (event.ctrlKey && (name === 'n' || name === 'p'))) {
      event.stopPropagation();
    } else if (name === 'enter' && !event.shiftKey) {
      event.stopPropagation();
      event.preventDefault();
      if (!event.repeat && !busy && available) submit(event.ctrlKey);
    } else if (name === 'escape') {
      event.stopPropagation();
      if (!event.repeat) focusFilter();
    }
  }
</script>

<section class="completion-comment draft-detail" aria-label="Complete task with comment">
  <div class="completion-task" title={draft.task.text}>{draft.task.text}</div>
  <textarea
    bind:this={field}
    value={draft.text}
    rows="2"
    aria-label="Completion comment"
    placeholder="Completion comment…"
    readonly={busy}
    oninput={(event) => edit(event.currentTarget.value)}
    onkeydown={key}
    oncompositionstart={compositionStart}
    oncompositionend={compositionEnd}
  ></textarea>
  <div class="draft-detail-actions">
    {#if !available}<span role="status">The task must be selected to complete it.</span>{/if}
    <button disabled={busy || !available} onclick={() => submit(false)}>Complete task</button>
    <button disabled={busy || !available} onclick={() => submit(true)}>Complete and open note</button>
    <button disabled={busy} onmousedown={(event) => event.preventDefault()} onclick={cancel}>Cancel comment</button>
  </div>
</section>

<script lang="ts">
  import CompletionComment from './CompletionComment.svelte';
  import ExecutionReview from './ExecutionReview.svelte';
  import NoteReview from './NoteReview.svelte';
  import { canSubmit } from './state';
  import { useLauncher } from './launcher-context';

  const { draft, effects, elements, execution, input, navigation, replaceDraft, session, view } = useLauncher();
  let model = $derived(draft.m);
  let definition = $derived(view.executionDefinition);
</script>

{#if view.editingExecution && definition}
  {#if execution.approval}
    <ExecutionReview bind:this={elements.executionReview} preview={execution.approval.preview} title={definition.title} attachments={model.attachments}
      disabled={input.intaking || input.picking || input.ime !== 'idle'}
      confirm={execution.confirmExecution} edit={() => execution.leaveExecutionReview(true)}
      cancel={() => execution.leaveExecutionReview(false)} />
  {:else}
    {#if execution.execution}<div class="open-status" role="status">Preparing review…</div>{/if}
    {#if execution.launching}<div class="open-status" role="status">{definition.kind === 'prompt' ? 'Sending prompt…' : 'Starting command…'}</div>{/if}
    {#if view.unmatchedExecutionText}
      <div class="recoveries" role="alert">
        <div>
          <span>No text parameter accepts this input. <code>{model.input}</code></span>
          <div class="recovery-actions"><button onclick={() => replaceDraft({ ...model, input: '' })}>Clear extra text</button></div>
        </div>
      </div>
    {/if}
  {/if}
{/if}
{#if model.pageReview}
  <NoteReview review={model.pageReview} include={() => input.runCommand('include-page')}
    keepLink={() => input.runCommand('keep-link')} />
{/if}
{#if view.taskMode && model.completion}
  <CompletionComment draft={model.completion} bind:field={elements.completionField} busy={effects.busy}
    available={!session.taskLoading && !session.listError && canSubmit(model, view.action)} edit={input.editCompletion}
    submit={input.submitCompletion} cancel={() => input.runCommand('cancel-comment')} focusFilter={navigation.focus}
    compositionStart={input.beginComposition} compositionEnd={input.endComposition} composing={input.ime !== 'idle'} />
{/if}
{#if view.action?.input === 'open'}
  {#if model.openTarget !== null}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (Allow keyboard scrolling of long targets.) -->
    <div class="open-target" role="status" tabindex="0">
      <span>Confirm opening</span>
      <div>{model.openTarget}</div>
    </div>
  {:else if draft.preview}
    <div class="open-status" role="status">Resolving target…</div>
  {/if}
{/if}

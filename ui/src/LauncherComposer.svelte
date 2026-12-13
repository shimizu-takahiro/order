<script lang="ts">
  import Chips from './Chips.svelte';
  import ExecutionFields from './ExecutionFields.svelte';
  import Icon from './Icon.svelte';
  import { commandFields } from './command-draft';
  import { actionClass } from './state';
  import { optionId } from './results';
  import { useLauncher } from './launcher-context';

  const { draft, effects, execution, elements, input, navigation, removeChip, view } = useLauncher();
  let panel = $derived(draft.m.panel);
  const listId = 'results';
  let lineCount = $derived(draft.m.action && !panel ? Math.min(3, view.value.split('\n').length) : 1);
  let intakeDisabled = $derived(effects.busy || execution.launching || input.picking || input.intaking || !view.acceptsAttachments);
</script>

<div class="composer" class:execution-composer={view.inlineArguments}>
  {#if panel}
    <span class="lead"><Icon name="menu" size={18} /></span>
  {:else if draft.m.action}
    {@const title = view.executionDefinition?.title ?? view.action?.title ?? 'Unavailable action'}
    <button class={'pill ' + (view.action && !view.changedExecutionDefinition ? actionClass(view.action) : 'action-pill--warning')}
      title={'Choose another action · ' + title} onclick={() => input.runCommand('back')}>
      <Icon name={view.action && !view.changedExecutionDefinition ? view.action.icon : 'warning'} size={15} />
      <span>{title}</span>
    </button>
  {:else}
    <span class="lead"><Icon name="search" size={19} /></span>
  {/if}
  <textarea
    bind:this={elements.field}
    value={view.value}
    hidden={view.inlineArguments}
    readonly={effects.busy || execution.launching || !!execution.approval}
    rows={lineCount}
    spellcheck="false"
    aria-label={view.label}
    aria-controls={view.hasResults ? listId : undefined}
    aria-activedescendant={optionId(listId, view.chosen?.id)}
    aria-autocomplete={view.hasResults ? 'list' : undefined}
    placeholder={panel ? 'Filter commands…' : (view.action?.placeholder ?? 'Search actions or ask anything…')}
    onbeforeinput={input.beginInput}
    oninput={input.onInput}
    oncompositionstart={input.beginComposition}
    oncompositionend={input.endComposition}
  ></textarea>
  {#if view.inlineArguments && view.executionDefinition}
    {@const definition = view.executionDefinition}
    {#key definition}
      <ExecutionFields bind:this={elements.executionFields} {definition}
        values={commandFields(definition, draft.m.input, draft.m.commandFields ?? {})} change={execution.editExecutionField}
        activate={execution.activate} beforeInput={input.beginInput} compositionStart={input.beginComposition} compositionEnd={input.endComposition}
        supportsContinue={definition.kind === 'prompt' && !!view.action?.secondary && !draft.m.testRevision}
        ime={input.ime !== 'idle'} readonly={execution.launching || !!execution.approval} />
    {/key}
  {/if}
  {#if !panel}
    <div class="composer-tools">
      <button class="attach-button" title="Capture screen area (Ctrl+Shift+S)" aria-label="Capture screen area"
        disabled={intakeDisabled}
        onmousedown={(event) => event.preventDefault()} onclick={() => input.runCommand('snip')}>
        <Icon name="capture" size={16} />
      </button>
      <button class="attach-button" title="Attach files (Ctrl+O)" aria-label="Attach files"
        disabled={intakeDisabled}
        onmousedown={(event) => event.preventDefault()} onclick={() => input.runCommand('pick')}>
        <Icon name="attach" size={16} />
      </button>
      <span class="composer-sep" aria-hidden="true"></span>
      <button class="attach-button hide-button" aria-label="Hide launcher" title="Hide launcher (Esc)"
        onmousedown={(event) => event.preventDefault()} onclick={() => input.runCommand('hide')}>
        <Icon name="close" size={15} />
      </button>
    </div>
  {/if}
</div>
<input type="file" multiple={view.action?.attachmentPolicy !== 'oneFile'} hidden
  bind:this={elements.picker} onchange={input.picked}
  oncancel={() => { input.cancelAttachmentPicker(); navigation.focus(); }} />
<div class:concealed={!!panel}>
  <Chips bind:this={elements.chips} items={draft.m.attachments} remove={removeChip} composer={navigation.focus} />
</div>

<style>
  .execution-composer { align-items: start; gap: var(--space-8); }
  .execution-composer .pill { max-inline-size: var(--chip-max-width); flex-shrink: 1; }
  .composer-tools {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    flex: none;
  }
  .composer-sep {
    width: 1px;
    height: 16px;
    margin-inline: 3px;
    background: var(--glass-hairline);
  }
  .hide-button {
    opacity: 0.52;
  }
  .hide-button:hover,
  .hide-button:focus-visible {
    opacity: 1;
  }
</style>

<script lang="ts">
  import type { CommandDefinition } from './types';
  import { composing } from './results';
  import type { CommandFields } from './command-draft';

  let { definition, values, change, activate, beforeInput, compositionStart, compositionEnd, ime = false, readonly = false, supportsContinue = false }: {
    definition: CommandDefinition;
    values: CommandFields;
    change: (name: string, value: string) => void;
    activate: (continueLatest: boolean) => void;
    beforeInput: () => void;
    compositionStart: () => void;
    compositionEnd: () => void;
    ime?: boolean;
    readonly?: boolean;
    supportsContinue?: boolean;
  } = $props();
  let controls: HTMLDivElement;
  let lastField: string | undefined;

  function control(name?: string) {
    const all = Array.from(controls?.querySelectorAll<HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement>('[name]') ?? []);
    return all.find((item) => item.name === name) ?? all[0];
  }

  export function caret() {
    const field = control(lastField);
    if (!field) return;
    return { name: field.name, start: 'selectionStart' in field ? field.selectionStart : null,
      end: 'selectionEnd' in field ? field.selectionEnd : null };
  }

  export function focusAt(position?: ReturnType<typeof caret>) {
    const field = control(position?.name ?? lastField);
    if (!field) return false;
    field.focus();
    if (position?.start != null && position.end != null && 'setSelectionRange' in field)
      field.setSelectionRange(position.start, position.end);
    return true;
  }

  export function insertText(text: string) {
    const field = control(lastField);
    if (readonly || !field || !('setRangeText' in field)) return;
    field.setRangeText(text, field.selectionStart ?? 0, field.selectionEnd ?? 0, 'end');
    change(field.name, field.value);
  }

  function submit(key: KeyboardEvent) {
    if (key.key !== 'Enter' || key.shiftKey || key.altKey || key.metaKey || (key.ctrlKey && !supportsContinue) || composing(key) || ime) return;
    if (key.currentTarget instanceof HTMLSelectElement && !key.ctrlKey) return;
    key.preventDefault();
    if (!key.repeat && !readonly) activate(key.ctrlKey);
  }
</script>

<div class="execution-fields" bind:this={controls} role="group" aria-label={definition.kind === 'prompt' ? 'Prompt parameters' : 'Command parameters'}>
  {#each definition.fields as field (field.name)}
    <label>
      <span title={field.label}>{field.label}</span>
      {#if field.kind === 'choice'}
        <select name={field.name} value={values[field.name]} title={values[field.name]} disabled={readonly} required onkeydown={submit}
          onfocus={() => (lastField = field.name)} onchange={(event) => change(field.name, event.currentTarget.value)}>
          <option value="">Choose a value</option>
          {#each field.choices as choice}<option value={choice}>{choice}</option>{/each}
        </select>
      {:else if field.kind === 'integer'}
        <input name={field.name} type="text" inputmode="numeric" title={values[field.name]}
          value={values[field.name]} {readonly} required
          spellcheck="false" onfocus={() => (lastField = field.name)} onkeydown={submit}
          onbeforeinput={beforeInput}
          oncompositionstart={compositionStart} oncompositionend={compositionEnd}
          oninput={(event) => change(field.name, event.currentTarget.value)} />
      {:else}
        <textarea name={field.name} rows="1" value={values[field.name]} {readonly} required
          spellcheck="false" onfocus={() => (lastField = field.name)} onkeydown={submit}
          onbeforeinput={beforeInput}
          oncompositionstart={compositionStart} oncompositionend={compositionEnd}
          oninput={(event) => change(field.name, event.currentTarget.value)}></textarea>
      {/if}
    </label>
  {/each}
</div>

<style>
  .execution-fields {
    display: flex;
    flex: 1;
    flex-wrap: wrap;
    gap: var(--space-6);
    min-inline-size: 0;
    max-block-size: var(--inline-detail-height);
    overflow: auto;
    scrollbar-width: thin;
  }
  label {
    display: flex;
    align-items: baseline;
    flex: 1 1 var(--inline-detail-height);
    min-inline-size: 0;
    min-block-size: var(--control-compact);
    gap: var(--space-6);
    padding-inline: var(--space-8);
    border: var(--border-width) solid var(--control-border);
    border-radius: var(--radius-md);
    background: var(--edit-layer);
  }
  label:focus-within {
    border-color: var(--focus);
    box-shadow: inset 0 0 0 var(--border-width) var(--focus);
  }
  label span {
    max-inline-size: 50%;
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
    font-size: var(--type-label);
    font-weight: var(--weight-semibold);
    color: var(--text-secondary);
  }
  input, textarea, select {
    flex: 1;
    inline-size: 0;
    min-inline-size: 0;
    padding: var(--space-4) 0;
    border: 0;
    background: transparent;
    color: inherit;
    font-size: var(--type-body);
    line-height: var(--line-body);
  }
  .execution-fields :is(input, textarea):focus, select:focus { outline: none; box-shadow: none; }
  textarea {
    field-sizing: content;
    min-block-size: calc(var(--type-body) * var(--line-body) + var(--space-8));
    max-block-size: var(--composer-height);
    scrollbar-width: thin;
  }
  select, option {
    color-scheme: inherit;
  }
  option {
    color: var(--text);
    background: var(--surface-solid);
  }
</style>

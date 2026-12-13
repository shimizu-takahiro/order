<script lang="ts">
  import { tick } from 'svelte';
  import Kbd from './Kbd.svelte';
  import {
    answerLabel,
    reviewAnswers,
    type ElicitationAnswer,
    type ElicitationField,
    type ElicitationForm,
    type FormValues,
  } from './elicitation';

  let { form, values, change, busy, respond }: {
    form: ElicitationForm;
    values: FormValues;
    change: (values: FormValues) => void;
    busy: boolean;
    respond: (answer: ElicitationAnswer) => void;
  } = $props();

  let errors = $state.raw(new Map<string, string>());
  let reviewed = $state.raw<Extract<ElicitationAnswer, { action: 'accept' }>>();
  let region = $state<HTMLElement>();
  let heading = $state<HTMLHeadingElement>();
  let ime = $state<'idle' | 'composing' | 'committing'>('idle');

  export function focus() {
    (region?.querySelector<HTMLElement>('input,select') ?? heading)?.focus({ preventScroll: true });
  }

  function editValue(name: string, value: string | boolean | string[] | undefined) {
    if (busy) return;
    const next = new Map(values);
    if (value === undefined) next.delete(name);
    else next.set(name, value);
    values = next;
    change(next);
    if (errors.has(name)) {
      const nextErrors = new Map(errors);
      nextErrors.delete(name);
      errors = nextErrors;
    }
  }

  function choice(field: Extract<ElicitationField, { type: 'singleSelect' }>) {
    const index = field.choices.findIndex((item) => item.value === values.get(field.name));
    return index < 0 ? '' : String(index);
  }

  function checked(name: string, value: string) {
    const selected = values.get(name);
    return Array.isArray(selected) && selected.includes(value);
  }

  function toggle(name: string, value: string, add: boolean) {
    const selected = values.get(name);
    const next = Array.isArray(selected) ? selected.filter((item) => item !== value) : [];
    if (add) next.push(value);
    editValue(name, next.length ? next : undefined);
  }

  async function review() {
    if (busy || reviewed || ime !== 'idle') return;
    const result = reviewAnswers(form.fields, values);
    errors = result.errors ?? new Map();
    if (result.content) reviewed = { action: 'accept', content: result.content };
    await tick();
    (region?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? heading)?.focus();
  }

  async function edit() {
    reviewed = undefined;
    await tick();
    focus();
  }

  export function shortcut(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229 || ime !== 'idle') {
      if (e.key === 'Enter' && !e.isComposing) e.preventDefault();
      return true;
    }
    if (e.ctrlKey && !e.altKey && !e.metaKey && e.key === 'Enter') {
      e.preventDefault();
      if (!e.repeat && !reviewed) void review();
      return true;
    }
    return false;
  }
</script>

<section aria-label="Agent question" class="elicitation" bind:this={region}>
  <h3 tabindex="-1" bind:this={heading}>{reviewed ? 'Review answers' : form.title || 'Agent question'}</h3>
  {#if form.message !== form.title}<p>{form.message}</p>{/if}
  {#if form.description}<p class="description">{form.description}</p>{/if}
  <p class="elicitation-caution">Keep passwords, API keys, and other credentials out of answers.</p>
  {#if reviewed}
    <dl>
      {#each form.fields as field (field.name)}
        <dt>{field.title || field.name}</dt>
        <dd>{answerLabel(field, Object.hasOwn(reviewed.content, field.name) ? reviewed.content[field.name] : undefined)}</dd>
      {/each}
    </dl>
    <div class="conversation-actions">
      <button disabled={busy} onclick={edit}>Edit answers</button>
      <button class="primary surface-action" disabled={busy} onclick={() => reviewed && respond(reviewed)}>Send answers</button>
    </div>
  {:else}
    <form
      novalidate
      onsubmit={(event) => { event.preventDefault(); void review(); }}
      oncompositionstart={() => (ime = 'composing')}
      oncompositionend={() => {
        ime = 'committing';
        setTimeout(() => { if (ime === 'committing') ime = 'idle'; }, 0);
      }}
    >
      {#each form.fields as field, index (field.name)}
        {@const label = (field.title || field.name) + (field.required ? ' (required)' : '')}
        {@const fieldId = 'elicitation-field-' + index}
        {@const describedBy = fieldId + '-detail'}
        {@const invalid = errors.has(field.name)}
        {#if field.type === 'multiSelect'}
          <fieldset aria-describedby={describedBy} disabled={busy}>
            <legend>{label}</legend>
            {#each field.choices as option (option.value)}
              <label class="elicitation-choice">
                <input
                  type="checkbox"
                  aria-invalid={invalid}
                  checked={checked(field.name, option.value)}
                  onchange={(e) => toggle(field.name, option.value, e.currentTarget.checked)}
                />
                <span>{option.title}{#if option.description}<small>{option.description}</small>{/if}</span>
              </label>
            {/each}
          </fieldset>
        {:else}
          <label for={fieldId}>{label}</label>
          {#if field.type === 'singleSelect'}
            <select
              id={fieldId}
              value={choice(field)}
              aria-invalid={invalid}
              aria-describedby={describedBy}
              disabled={busy}
              onchange={(e) => {
                const index = e.currentTarget.value;
                editValue(field.name, index === '' ? undefined : field.choices[Number(index)]?.value);
              }}
            >
              <option value="">Choose an option</option>
              {#each field.choices as option, optionIndex (option.value)}
                <option value={String(optionIndex)}>{option.title + (option.description ? ' · ' + option.description : '')}</option>
              {/each}
            </select>
          {:else if field.type === 'boolean'}
            <select
              id={fieldId}
              value={String(values.get(field.name) ?? '')}
              aria-invalid={invalid}
              aria-describedby={describedBy}
              disabled={busy}
              onchange={(e) => {
                const value = e.currentTarget.value;
                editValue(field.name, value === '' ? undefined : value === 'true');
              }}
            >
              <option value="">Choose Yes or No</option>
              <option value="true">Yes</option>
              <option value="false">No</option>
            </select>
          {:else}
            <input
              id={fieldId}
              value={String(values.get(field.name) ?? '')}
              inputmode={field.type === 'integer' ? 'numeric' : field.type === 'number' ? 'decimal' : 'text'}
              aria-invalid={invalid}
              aria-describedby={describedBy}
              disabled={busy}
              oninput={(e) => editValue(field.name, e.currentTarget.value || undefined)}
            />
          {/if}
        {/if}
        <div id={describedBy} class="elicitation-detail">
          {#if field.description}<span>{field.description}</span>{/if}
          {#if invalid}<span class="error" role="alert">{errors.get(field.name)}</span>{/if}
        </div>
      {/each}
      <div class="conversation-actions">
        <button class="primary surface-action" type="submit" disabled={busy} aria-keyshortcuts="Control+Enter">
          Review answers <Kbd chord="Ctrl Enter" />
        </button>
      </div>
    </form>
  {/if}
  <div class="conversation-actions">
    <button disabled={busy} onclick={() => respond({ action: 'decline' })}>Decline</button>
    <button disabled={busy} onclick={() => respond({ action: 'cancel' })}>Cancel request</button>
  </div>
</section>

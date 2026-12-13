<script lang="ts">
  import type { Snippet } from 'svelte';

  type Props = {
    id: string;
    label: string;
    hint?: string;
    value?: string | number | null;
    options?: readonly (readonly [string, string])[];
    size?: number;
    type?: 'text' | 'number' | 'textarea';
    rows?: number;
    placeholder?: string;
    min?: number;
    max?: number;
    step?: number | string;
    mono?: boolean;
    required?: boolean;
    change: (value: string) => void;
    action?: Snippet;
  };

  let {
    id, label, hint, value, options, size, type = 'text', rows = 3,
    placeholder, min, max, step, mono = false, required = false, change, action,
  }: Props = $props();
  let problem = $state('');
  let description = $derived([hint ? id + '-hint' : '', problem ? id + '-error' : ''].filter(Boolean).join(' ') || undefined);
</script>

<div class="settings-field">
  <label for={id}>{label}</label>
  <div class:field-action={action}>
    {#if options}
      <select {id} {size} {required} aria-describedby={hint ? id + '-hint' : undefined}
        {value} onchange={(event) => change(event.currentTarget.value)}>
        {#each options as [key, title] (key)}
          <option value={key}>{title}</option>
        {/each}
      </select>
    {:else if type === 'textarea'}
      <textarea {id} {rows} {placeholder} {required} class:mono autocomplete="off"
        aria-describedby={description}
        value={value ?? ''} oninput={(event) => change(event.currentTarget.value)}></textarea>
    {:else}
      <input {id} {type} {placeholder} {min} {max} {step} {required} class:mono autocomplete="off"
        aria-describedby={description} aria-invalid={problem ? 'true' : undefined}
        value={typeof value === 'number' && !Number.isFinite(value) ? '' : (value ?? '')}
        onblur={(event) => { if (type === 'number') problem = event.currentTarget.validationMessage; }}
        oninput={(event) => { problem = ''; change(event.currentTarget.value); }} />
    {/if}
    {@render action?.()}
  </div>
  {#if hint}<div class="field-hint" id={id + '-hint'}>{hint}</div>{/if}
  {#if problem}<div class="error-message field-hint" id={id + '-error'} role="alert">{problem}</div>{/if}
</div>

<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import SettingsControl from './SettingsControl.svelte';
  import SettingsLines from './SettingsLines.svelte';
  import type { CommandField, CommandSettings } from './types.ts';

  let { command, added }: { command: CommandSettings; added: () => void } = $props();
  const kinds = [['text', 'Text'], ['integer', 'Whole number'], ['choice', 'Choice']] as const;

  async function add() {
    const names = new Set(command.fields.map((field) => field.name));
    let name = 'text';
    for (let number = 2; names.has(name); number++) name = `value${number}`;
    const index = command.fields.length;
    command.fields.push({ name, label: index === 0 ? 'Text' : `Value ${index + 1}`, kind: 'text', choices: [] });
    added();
    await tick();
    document.getElementById(`settings-command-field-name-${index}`)?.focus();
  }

  async function remove(index: number) {
    command.fields.splice(index, 1);
    await tick();
    const next = Math.min(index, command.fields.length - 1);
    document.getElementById(next < 0 ? 'settings-command-add-field' : `settings-command-field-name-${next}`)?.focus();
  }
</script>

<section class="command-group" aria-labelledby="settings-command-inputs-title">
  <div class="card-title">
    <h4 id="settings-command-inputs-title">Input fields</h4>
    <button type="button" id="settings-command-add-field" disabled={command.fields.length >= 16} onclick={add}>
      <Icon name="add" size={16} /> Add field
    </button>
  </div>
  {#if !command.fields.length}
    <p class="field-hint">{command.target.kind === 'prompt'
      ? 'Order opens this prompt with a free-text input. Add fields to ask for specific values.'
      : 'Add fields to ask for values when running this command.'}</p>
  {/if}
  {#each command.fields as field, index (index)}
    <div class="command-field-row">
      <div class="field-grid">
        <SettingsControl id={`settings-command-field-label-${index}`} label="Launcher label" value={field.label} required
          change={(label) => field.label = label} />
        <SettingsControl id={`settings-command-field-name-${index}`} label="Name to insert" value={field.name} required mono
          hint={field.name ? `Insert {${field.name}} where this answer belongs.` : 'Use a short name such as project.'}
          change={(name) => field.name = name} />
        <SettingsControl id={`settings-command-field-kind-${index}`} label="Field type" value={field.kind} options={kinds}
          change={(kind) => {
            field.kind = kind as CommandField['kind'];
            if (field.kind !== 'choice') field.choices = [];
          }} />
        {#if field.kind === 'choice'}
          <SettingsLines id={`settings-command-field-choices-${index}`} label="Choices" lines={field.choices}
            change={(choices) => field.choices = choices} hint="One per line." />
        {/if}
      </div>
      <button type="button" class="danger-text" aria-label={`Remove field ${field.label || index + 1}`}
        onclick={() => remove(index)}>Remove field</button>
    </div>
  {/each}
</section>

<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import SettingsControl from './SettingsControl.svelte';
  import { moveItem } from './settings-model.ts';
  import type { CommandField, CommandTarget } from './types.ts';

  let { target, fields }: { target: Extract<CommandTarget, { args: string[] }>; fields: CommandField[] } = $props();

  async function add(value = '') {
    const index = target.args.length;
    target.args.push(value);
    await tick();
    document.getElementById(`settings-command-arg-${index}`)?.focus();
  }

  async function remove(index: number) {
    target.args.splice(index, 1);
    await tick();
    const next = Math.min(index, target.args.length - 1);
    document.getElementById(next < 0 ? 'settings-command-add-arg' : `settings-command-arg-${next}`)?.focus();
  }

  async function move(index: number, direction: -1 | 1) {
    target.args = moveItem(target.args, index, direction);
    await tick();
    document.getElementById(`settings-command-arg-${index + direction}`)?.focus();
  }
</script>

<section class="command-group command-arguments" aria-labelledby="settings-command-arguments-title">
  <h4 id="settings-command-arguments-title">Arguments</h4>
  <p class="field-hint">Each row becomes one argument. Order passes each attached file as its own argument.</p>
  {#each target.args as value, index (index)}
    <SettingsControl id={`settings-command-arg-${index}`} label={`Argument ${index + 1}`} {value} mono
      change={(value) => target.args[index] = value}>
      {#snippet action()}
        <div class="pin-buttons">
          <button type="button" class="icon-button" aria-label={`Move argument ${index + 1} up`} title="Move up"
            disabled={index === 0} onclick={() => move(index, -1)}><Icon name="chevron-up" size={16} /></button>
          <button type="button" class="icon-button" aria-label={`Move argument ${index + 1} down`} title="Move down"
            disabled={index === target.args.length - 1} onclick={() => move(index, 1)}><Icon name="chevron-down" size={16} /></button>
          <button type="button" class="icon-button danger-text" aria-label={`Remove argument ${index + 1}`} title="Remove"
            onclick={() => remove(index)}><Icon name="close" size={16} /></button>
        </div>
      {/snippet}
    </SettingsControl>
  {/each}
  <div class="card-actions">
    <button type="button" id="settings-command-add-arg" disabled={target.args.length >= 64} onclick={() => add()}>
      <Icon name="add" size={16} /> Add argument
    </button>
    <select id="settings-command-arg-value" aria-label="Insert argument value" class="insert-command-arg"
      disabled={target.args.length >= 64} value="" onchange={(event) => {
        const value = event.currentTarget.value;
        event.currentTarget.value = '';
        if (value) void add(value);
      }}>
      <option value="">Insert value…</option>
      <option value={'{workspace}'}>Workspace path</option>
      <option value={'{files}'} disabled={target.args.includes('{files}')}>Attached files</option>
      <option value={'{clipboard}'}>Clipboard text</option>
      <option value={'{selection}'}>Selected text</option>
      {#each fields as field}
        <option value={`{${field.name}}`} disabled={!field.name}>{field.label || field.name} ({field.name})</option>
      {/each}
    </select>
  </div>
</section>

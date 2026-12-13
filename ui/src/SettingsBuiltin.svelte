<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import SettingsLines from './SettingsLines.svelte';
  import { blankAction, removeCommandReferences, sameValue } from './settings-model.ts';
  import type { ActionSettings, BuiltinId, Settings, WireAction } from './types.ts';

  let { draft, action }: { draft: Settings; action: WireAction & { id: { builtin: BuiltinId } } } = $props();
  let id = $derived(action.id.builtin);
  let options = $derived(draft.actions[id]);
  let aliases = $derived(options?.aliases);
  let enabled = $derived(options?.enabled ?? true);
  let canDisable = $derived(!enabled || action.primary.verb !== 'ask');

  function edit(): ActionSettings {
    return (draft.actions[id] ??= blankAction());
  }

  function cleanDefault() {
    const current = draft.actions[id];
    if (sameValue(current, blankAction())) delete draft.actions[id];
  }

  function toggle(checked: boolean) {
    edit().enabled = checked;
    if (!checked) removeCommandReferences(draft.launcher, action.id);
    cleanDefault();
  }
</script>

<div class="command-detail-header">
  <span class="command-icon"><Icon name={action.icon} size={22} /></span>
  <div class="command-identity"><h3>{options?.title || action.title}</h3><p>Built-in command</p></div>
</div>
<section class="command-pane command-editor" aria-label="Built-in command settings">
  {#if canDisable}
    <label class="check-label">
      <input type="checkbox" id="settings-builtin-enabled" checked={enabled}
        onchange={(event) => toggle(event.currentTarget.checked)} /> Available in launcher
    </label>
  {/if}
  {#if options?.description || action.description}<p class="field-hint">{options?.description || action.description}</p>{/if}
  <div class="command-group">
    {#if aliases}
      <SettingsLines id="settings-builtin-aliases" label="Aliases" hint="Enter one launcher shortcut per line."
        lines={aliases} change={(values) => edit().aliases = values} />
      <button type="button" id="settings-reset-builtin-aliases" onclick={() => {
        edit().aliases = null;
        cleanDefault();
      }}>Restore default aliases</button>
    {:else}
      <div class="builtin-aliases">
        <span class="field-label">Aliases</span>
        <span>{action.aliases.join(', ') || 'None'}</span>
      </div>
      <button type="button" id="settings-customize-builtin-aliases" onclick={async () => {
        edit().aliases = [...action.aliases];
        await tick();
        document.getElementById('settings-builtin-aliases')?.focus();
      }}>Customize aliases</button>
    {/if}
  </div>
</section>

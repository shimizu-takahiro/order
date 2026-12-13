<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import SettingsControl from './SettingsControl.svelte';
  import { providerOptions } from './provider-options.ts';
  import type { PickerKind } from './settings-client.ts';
  import type { Settings, SettingsSnapshot, Workspace } from './types.ts';

  let { draft, builtinAgents, pick }: {
    draft: Settings;
    builtinAgents: SettingsSnapshot['builtinAgents'];
    pick: (kind: PickerKind, usePath: (path: string) => void) => void;
  } = $props();

  let selectedIndex = $state(0);
  let activeIndex = $derived(Math.min(selectedIndex, draft.workspaces.length - 1));
  let selected = $derived(draft.workspaces[activeIndex]);
  let providers = $derived(providerOptions(draft.agents, builtinAgents));

  async function addWorkspace() {
    const names = new Set(draft.workspaces.map((workspace) => workspace.name.trim().toLowerCase()));
    let name = 'Workspace';
    for (let number = 2; names.has(name.toLowerCase()); number++) name = `Workspace ${number}`;
    draft.workspaces.push({ name, path: '~', agent: null, model: null, permission: null });
    selectedIndex = draft.workspaces.length - 1;
    await tick();
    const input = document.getElementById('settings-workspace-name') as HTMLInputElement | null;
    input?.focus();
    input?.select();
  }

  async function removeWorkspace() {
    draft.workspaces.splice(activeIndex, 1);
    selectedIndex = Math.max(0, activeIndex - 1);
    await tick();
    document.getElementById(selected ? `settings-workspace-${activeIndex}` : 'settings-add-workspace')?.focus();
  }
</script>

<div class="section-title">
  <div>
    <h2 id="settings-panel-title" tabindex="-1">Workspaces</h2>
    <p>Choose the folders you work in and set agent defaults for each one.</p>
  </div>
  <button type="button" id="settings-add-workspace" onclick={addWorkspace}>
    <Icon name="add" size={17} /> Add workspace
  </button>
</div>

{#if selected}
  {@const workspace = selected}
  <div class="detail-layout">
    <ul class="detail-list" aria-label="Configured workspaces">
      {#each draft.workspaces as entry, index}
        <li>
          <button type="button" class="detail-item" id={`settings-workspace-${index}`}
            aria-current={activeIndex === index ? 'true' : undefined} onclick={() => selectedIndex = index}>
            <Icon name="workspace" size={16} />
            <span><strong>{entry.name || 'Unnamed workspace'}</strong><small>{entry.path}</small></span>
          </button>
        </li>
      {/each}
    </ul>
    <section class="settings-card workspace-detail" aria-labelledby="workspace-detail-title">
      <div class="card-title"><h3 id="workspace-detail-title">Workspace details</h3></div>
      <SettingsControl id="settings-workspace-name" label="Name" required value={workspace.name}
        change={(name) => workspace.name = name} />
      <SettingsControl id="settings-workspace-path" label="Folder" required value={workspace.path}
        hint="Use an absolute path or ~ for your user folder." change={(path) => workspace.path = path}>
        {#snippet action()}
          <button type="button" onclick={() => pick('workspace', (path) => workspace.path = path)}>Browse…</button>
        {/snippet}
      </SettingsControl>
      <SettingsControl id="settings-workspace-agent" label="Provider" options={[
        ['', 'Use default provider'], ...providers,
      ]} value={workspace.agent ?? ''} change={(value) => workspace.agent = value || null} />
      <SettingsControl id="settings-workspace-model" label="Model" value={workspace.model}
        placeholder="Use provider default" change={(model) => workspace.model = model || null}
        hint="To clear a remembered model override, open Choose AI model in the launcher and select Use workspace default." />
      <SettingsControl id="settings-workspace-permission" label="Permission policy" options={[
        ['', 'Use provider policy'], ['ask', 'Ask'], ['denyRequests', 'Deny requests'], ['allowAll', 'Allow all'],
      ]} value={workspace.permission ?? ''} change={(value) => workspace.permission = (value || null) as Workspace['permission']}
        hint="Allow all uses the provider’s native mode when available." />
      {#if workspace.permission === 'allowAll'}
        <p class="permission-warning">The provider may run tools without asking you first.</p>
      {/if}
      <div class="card-actions">
        <button type="button" class="danger-text" onclick={removeWorkspace}>Remove workspace</button>
      </div>
    </section>
  </div>
{:else}
  <section class="settings-card empty-prompts">
    <Icon name="workspace" size={24} />
    <h3>No configured workspaces</h3>
    <p>Add a workspace here to set its provider, model and permission policy.</p>
  </section>
{/if}

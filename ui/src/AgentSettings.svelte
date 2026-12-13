<script lang="ts">
  import { tick } from 'svelte';
  import { providerOptions } from './provider-options.ts';
  import SettingsControl from './SettingsControl.svelte';
  import SettingsLines from './SettingsLines.svelte';
  import { blankAction } from './settings-model.ts';
  import type { AgentConfig, Settings, SettingsSnapshot } from './types.ts';

  let { draft, builtinAgents }: { draft: Settings; builtinAgents: SettingsSnapshot['builtinAgents'] } = $props();

  let selected = $state('');
  let adding = $state(false);
  let newId = $state('');
  let problem = $state('');
  let providers = $derived(providerOptions(draft.agents, builtinAgents));
  let provider = $derived(providers.some(([id]) => id === selected)
    ? selected : draft.actions.ask?.agent ?? providers[0]?.[0] ?? '');
  let agent = $derived(Object.hasOwn(draft.agents, provider) ? draft.agents[provider] : undefined);
  let builtIn = $derived(Object.hasOwn(builtinAgents, provider));

  function setDefaultProvider(value: string) {
    const ask = (draft.actions.ask ??= blankAction());
    ask.agent = value || null;
  }

  async function showAdd() {
    newId = '';
    problem = '';
    adding = true;
    await tick();
    document.getElementById('settings-new-agent-id')?.focus();
  }

  async function cancelAdd() {
    adding = false;
    problem = '';
    await tick();
    document.getElementById('settings-add-agent')?.focus();
  }

  async function addAgent(event: SubmitEvent) {
    event.preventDefault();
    const title = newId.trim();
    if (!title) {
      problem = 'Give the new agent a name.';
      return;
    }
    let stem = title.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') || 'custom-agent';
    if (!/^[a-z]/.test(stem)) stem = 'agent-' + stem;
    stem = stem.slice(0, 48);
    let id = stem;
    for (let serial = 2; Object.hasOwn(draft.agents, id); serial++) id = `${stem}-${serial}`;
    draft.agents[id] = {
      command: '', title, model: '', permission: 'ask', args: null,
      permissionModeKey: null, askModes: null, allowAllModes: null, loginHint: null,
    };
    selected = id;
    adding = false;
    problem = '';
    await tick();
    document.getElementById('settings-agent-command')?.focus();
  }
</script>

<div class="section-title">
  <div>
    <h2 id="settings-panel-title" tabindex="-1">Agents</h2>
    <p>Set provider defaults for new conversations.</p>
  </div>
  <button type="button" id="settings-add-agent" disabled={adding} onclick={showAdd}>Add custom agent</button>
</div>
{#if adding}
  <form class="settings-card" onsubmit={addAgent} aria-labelledby="new-agent-title">
    <div class="card-title"><h3 id="new-agent-title">New custom agent</h3></div>
    <SettingsControl id="settings-new-agent-id" label="Agent name" value={newId} required
      placeholder="Local coding agent"
      change={(value) => { newId = value; problem = ''; }} />
    {#if problem}<p class="error-message" role="alert">{problem}</p>{/if}
    <div class="card-actions">
      <button type="submit">Add agent</button>
      <button type="button" onclick={cancelAdd}>Cancel</button>
    </div>
  </form>
{/if}
<section class="settings-card" aria-labelledby="default-provider-title">
  <div class="card-title"><h3 id="default-provider-title">Default provider</h3></div>
  <SettingsControl id="settings-default-agent" label="Provider without a workspace override"
    options={[['', 'Use built-in default'], ...providers]} value={draft.actions.ask?.agent ?? ''}
    change={setDefaultProvider} />
</section>
<section class="settings-card" aria-labelledby="agent-config-title">
  <div class="card-title"><h3 id="agent-config-title">Provider settings</h3></div>
  <SettingsControl id="settings-agent-provider" label="Provider to configure"
    options={providers} value={provider} change={(value) => selected = value} />
  {#if agent}
    {@const profile = agent}
    {#key provider}
      {#if !builtIn}
        <SettingsControl id="settings-agent-title" label="Display name" value={profile.title}
          placeholder={provider} change={(title) => profile.title = title || null} />
      {/if}
      <SettingsControl id="settings-agent-command" label="Agent command" value={profile.command} mono required
        hint={builtIn
          ? 'Use auto to find the agent, or enter its absolute executable or Node entry point.'
          : 'Enter the absolute path to the agent executable or Node entry point.'}
        change={(command) => profile.command = command} />
      <SettingsControl id="settings-agent-model" label="Default model" value={profile.model}
        placeholder="Use provider default" change={(model) => profile.model = model} />
      <SettingsControl id="settings-agent-permission" label="Default permission policy" options={[
        ['ask', 'Ask'], ['denyRequests', 'Deny requests'], ['allowAll', 'Allow all'],
      ]} value={profile.permission} change={(value) => profile.permission = value as AgentConfig['permission']}
        hint="Allow all uses the provider’s native mode when available." />
      {#if profile.permission === 'allowAll'}
        <p class="permission-warning">The provider may run tools without asking you first.</p>
      {/if}
      {#if !builtIn}
        <details>
          <summary>Advanced agent setup</summary>
          <div class="details-content">
        {#each profile.args ?? [] as argument, index}
          <SettingsControl id={`settings-agent-argument-${index}`} label={`Argument ${index + 1}`}
            value={argument} mono change={(value) => { if (profile.args) profile.args[index] = value; }}>
            {#snippet action()}
              <button type="button" aria-label={`Remove argument ${index + 1}`}
                onclick={() => profile.args?.splice(index, 1)}>Remove</button>
            {/snippet}
          </SettingsControl>
        {/each}
        <div class="card-actions">
          <button type="button" onclick={async () => {
            profile.args = [...(profile.args ?? []), ''];
            await tick();
            document.getElementById(`settings-agent-argument-${profile.args.length - 1}`)?.focus();
          }}>Add argument</button>
        </div>
        <SettingsControl id="settings-agent-mode-key" label="Permission setting" mono
          placeholder="mode" value={profile.permissionModeKey}
          hint="Use the permission setting named in the agent’s documentation."
          change={(value) => profile.permissionModeKey = value || null} />
        <SettingsLines id="settings-agent-ask-modes" label="Modes that ask before acting"
          hint="Enter mode names from the agent’s documentation, one per line in preference order."
          lines={profile.askModes ?? []} change={(values) => profile.askModes = values.length ? values : null} />
        <SettingsLines id="settings-agent-allow-modes" label="Modes that act without asking"
          hint="Enter one mode name per line. Leave blank if the agent has no matching mode."
          lines={profile.allowAllModes ?? []} change={(values) => profile.allowAllModes = values.length ? values : null} />
        <SettingsControl id="settings-agent-login-hint" label="Sign-in command" value={profile.loginHint} mono
          hint="Shown when the agent requests sign-in." change={(value) => profile.loginHint = value || null} />
          </div>
        </details>
      {/if}
    {/key}
  {/if}
</section>

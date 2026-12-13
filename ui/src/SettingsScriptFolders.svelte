<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import SettingsControl from './SettingsControl.svelte';
  import type { PickerKind } from './settings-client.ts';
  import type { ScriptFolder, Settings, SettingsSnapshot } from './types.ts';

  let { draft, discovered, warnings, busy, pick }: {
    draft: Settings;
    discovered: NonNullable<SettingsSnapshot['discoveredCommands']>;
    warnings: NonNullable<SettingsSnapshot['discoveryWarnings']>;
    busy: boolean;
    pick: (kind: PickerKind, usePath: (path: string) => void) => void;
  } = $props();

  let next = $state<ScriptFolder>();
  let problem = $state('');
  let folders = $derived(draft.scriptFolders ?? []);

  async function add() {
    next = { path: '', interpreter: '' };
    problem = '';
    await tick();
    document.getElementById('settings-script-folder-path')?.focus();
  }

  async function finish(event?: SubmitEvent) {
    event?.preventDefault();
    if (event && next) {
      const path = next.path.trim();
      const interpreter = next.interpreter.trim();
      if (!path || !interpreter) {
        problem = 'Choose a folder and the program that runs its scripts.';
        return;
      }
      if (folders.some((folder) => folder.path.toLowerCase() === path.toLowerCase())) {
        problem = 'You already added this folder.';
        return;
      }
      draft.scriptFolders = [...folders, { path, interpreter }];
    }
    next = undefined;
    problem = '';
    await tick();
    document.getElementById('settings-add-script-folder')?.focus();
  }

  async function remove(index: number) {
    const remaining = folders.filter((_, position) => position !== index);
    if (remaining.length) draft.scriptFolders = remaining;
    else delete draft.scriptFolders;
    await tick();
    (document.getElementById(`settings-remove-script-folder-${Math.min(index, remaining.length - 1)}`) ??
      document.getElementById('settings-add-script-folder'))?.focus();
  }
</script>

<section class="settings-card" aria-labelledby="trusted-scripts-title">
  <div class="card-title">
    <h3 id="trusted-scripts-title">Trusted script folders</h3>
    <button type="button" id="settings-add-script-folder" disabled={busy || !!next || folders.length >= 8} onclick={add}>
      <Icon name="add" size={16} /> Add folder
    </button>
  </div>
  <p>Order reads command headers in these folders to add scripts to the launcher. Choose folders you control.</p>
  {#if next}
    {@const entry = next}
    <form class="script-folder-form" onsubmit={finish}>
      <SettingsControl id="settings-script-folder-path" label="Folder" value={entry.path} required
        change={(path) => entry.path = path}>
        {#snippet action()}
          <button type="button" id="settings-pick-script-folder" disabled={busy}
            onclick={() => pick('commandDirectory', (path) => entry.path = path)}>Browse…</button>
        {/snippet}
      </SettingsControl>
      <SettingsControl id="settings-script-folder-interpreter" label="Run scripts with" value={entry.interpreter} required
        hint="Choose a program such as Python, Node.js, or PowerShell."
        change={(path) => entry.interpreter = path}>
        {#snippet action()}
          <button type="button" id="settings-pick-script-folder-interpreter" disabled={busy}
            onclick={() => pick('commandInterpreter', (path) => entry.interpreter = path)}>Browse…</button>
        {/snippet}
      </SettingsControl>
      {#if problem}<p class="error-message" role="alert">{problem}</p>{/if}
      <div class="card-actions">
        <button type="submit" id="settings-confirm-script-folder" disabled={busy}>Trust this folder</button>
        <button type="button" onclick={() => finish()}>Cancel</button>
      </div>
    </form>
  {/if}
  {#each folders as folder, index (folder.path)}
    <div class="script-folder-row">
      <div><strong>{folder.path}</strong><p class="field-hint">{folder.interpreter}</p></div>
      <button type="button" class="danger-text" id={`settings-remove-script-folder-${index}`}
        aria-label={'Stop trusting ' + folder.path} onclick={() => remove(index)}>Remove</button>
    </div>
  {/each}
</section>

<section class="settings-card" aria-labelledby="discovered-scripts-title">
  <h3 id="discovered-scripts-title">Scripts in the launcher</h3>
  {#if discovered.length}
    <p class="field-hint">To edit a script command, change the header in its source file.</p>
    {#each discovered as command (command.id)}
      <details class="discovered-script">
        <summary><Icon name="script" size={17} /> {command.title}</summary>
        <div class="details-content">
          {#if command.description}<p>{command.description}</p>{/if}
          <dl class="command-review">
            <dt>Script file</dt><dd><code>{command.script}</code></dd>
            <dt>Runs with</dt><dd><code>{command.interpreter}</code></dd>
            {#if command.aliases.length}<dt>Shortcut words</dt><dd>{command.aliases.join(', ')}</dd>{/if}
          </dl>
        </div>
      </details>
    {/each}
  {:else}
    <p class="field-hint">{folders.length ? 'No script commands found in the applied folders.' : 'Add a folder to find script commands.'}</p>
  {/if}
  {#if warnings.length}
    <details class="warning">
      <summary>Some scripts could not be added</summary>
      <ul>{#each warnings as warning}<li>{warning}</li>{/each}</ul>
    </details>
  {/if}
</section>

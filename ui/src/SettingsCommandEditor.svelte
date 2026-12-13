<script lang="ts">
  import Icon from './Icon.svelte';
  import SettingsControl from './SettingsControl.svelte';
  import SettingsLines from './SettingsLines.svelte';
  import SettingsCommandFields from './SettingsCommandFields.svelte';
  import SettingsCommandArguments from './SettingsCommandArguments.svelte';
  import { commandKinds, commandOutputs, commandTarget, removeCommandReferences, removeDefaultReference, usesFreeText } from './settings-model.ts';
  import type { PickerKind } from './settings-client.ts';
  import type { ActionId, CommandKind, CommandOutput, CommandSettings, Launcher } from './types.ts';

  let { id, command, launcher, providers, busy, pick, duplicate, deleteCommand }: {
    id: string;
    command: CommandSettings;
    launcher: Launcher;
    providers: [string, string][];
    busy: boolean;
    pick: (kind: PickerKind, usePath: (path: string) => void) => void;
    duplicate: () => void;
    deleteCommand: () => void;
  } = $props();

  const directories = [['default', 'Target folder'], ['workspace', 'Active workspace'], ['fixed', 'Choose a folder']] as const;
  let target = $derived(command.target);
  let action = $derived<ActionId>({ custom: id });
  let insertValue = $state('');
  let commandText = $derived(target.kind === 'prompt' ? target.template : target.kind === 'url' ? target.url : target.args.join('\n'));
  let reviewReasons = $derived([
    ...(commandText.includes('{files}') ? ['attached files'] : []),
    ...(commandText.includes('{clipboard}') ? ['clipboard text'] : []),
    ...(commandText.includes('{selection}') ? ['selected text'] : []),
    ...(target.kind === 'script' && !['notice', 'panel'].includes(target.output) ? ['the output destination'] : []),
  ]);

  function insertTemplateValue() {
    if (!insertValue || (target.kind !== 'url' && target.kind !== 'prompt')) return;
    const field = document.getElementById(target.kind === 'prompt' ? 'settings-command-template' : 'settings-command-url');
    if (!(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement)) return;
    field.setRangeText(insertValue, field.selectionStart ?? field.value.length, field.selectionEnd ?? field.value.length, 'end');
    if (target.kind === 'prompt') target.template = field.value;
    else target.url = field.value;
    field.focus();
    insertValue = '';
  }

  function changeKind(kind: CommandKind) {
    if (target.kind === kind) return;
    command.target = commandTarget(kind, target);
    if (kind === 'prompt' || kind === 'url') command.cwd = null;
    if (kind !== 'prompt') {
      command.enabled = false;
      removeCommandReferences(launcher, action);
    }
    if (!usesFreeText(command)) removeDefaultReference(launcher, action);
  }
</script>

<div class="command-editor">
  <div class="field-grid command-basics">
    <SettingsControl id="settings-command-title" label="Name" required value={command.title} change={(title) => command.title = title} />
    <SettingsControl id="settings-command-kind" label="Type" options={commandKinds} value={target.kind}
      change={(value) => changeKind(value as CommandKind)} />
  </div>

  {#if target.kind === 'prompt'}
    {@const prompt = target}
    <SettingsControl id="settings-command-template" label="Prompt" type="textarea" rows={4} required
      hint={usesFreeText(command) ? 'Use {text} for the launcher input. Without it, Order appends the input after the template.'
        : 'Insert an input value where you want it to appear in the prompt.'}
      value={prompt.template} change={(template) => prompt.template = template} />
    <SettingsControl id="settings-command-agent" label="Agent"
      options={[['', 'Use workspace agent'], ...providers]} value={prompt.agent ?? ''}
      change={(agent) => prompt.agent = agent || null} />
  {:else if target.kind === 'app'}
    {@const app = target}
    <SettingsControl id="settings-command-executable" label="App to open" value={app.executable} required mono
      change={(path) => app.executable = path}>
      {#snippet action()}
        <button type="button" id="settings-pick-command-executable" disabled={busy} onclick={() => pick('commandExecutable', (path) => app.executable = path)}>Browse…</button>
      {/snippet}
    </SettingsControl>
  {:else if target.kind === 'script'}
    {@const script = target}
    <SettingsControl id="settings-command-interpreter" label="Run script with" value={script.interpreter} required mono
      hint="Choose the full path to Python, Node.js, Bun, Deno, or PowerShell."
      change={(path) => script.interpreter = path}>
      {#snippet action()}
        <button type="button" id="settings-pick-command-interpreter" disabled={busy} onclick={() => pick('commandInterpreter', (path) => script.interpreter = path)}>Browse…</button>
      {/snippet}
    </SettingsControl>
    <SettingsControl id="settings-command-script" label="Script file" value={script.script} required mono
      hint="Choose a file supported by the program above, such as .py, .js, or .ps1."
      change={(path) => script.script = path}>
      {#snippet action()}
        <button type="button" id="settings-pick-command-script" disabled={busy} onclick={() => pick('commandScript', (path) => script.script = path)}>Browse…</button>
      {/snippet}
    </SettingsControl>
    <SettingsControl id="settings-command-output" label="Send output to" options={commandOutputs} value={script.output}
      change={(output) => script.output = output as CommandOutput} />
  {:else}
    {@const url = target}
    <SettingsControl id="settings-command-url" label="Web address" value={url.url} required mono
      placeholder="https://example.com/"
      hint="Use an HTTP or HTTPS address. Insert values into its path or query."
      change={(value) => url.url = value} />
  {/if}
  {#if target.kind === 'prompt' || target.kind === 'url'}
    <div class="card-actions">
      <select aria-label="Value to insert" bind:value={insertValue}>
        <option value="">Choose a value…</option>
        {#if target.kind === 'prompt' && usesFreeText(command)}<option value={'{text}'}>Launcher text</option>{/if}
        <option value={'{clipboard}'}>Clipboard text</option>
        <option value={'{selection}'}>Selected text</option>
        {#each command.fields as field}
          <option value={`{${field.name}}`}>{field.label || field.name}</option>
        {/each}
      </select>
      <button type="button" disabled={!insertValue} onclick={insertTemplateValue}>Insert value</button>
    </div>
  {/if}

  {#if 'args' in target}
    <SettingsControl id="settings-command-cwd-mode" label="Working directory" options={directories}
      value={command.cwd === null ? 'default' : command.cwd === '{workspace}' ? 'workspace' : 'fixed'}
      change={(mode) => command.cwd = mode === 'default' ? null : mode === 'workspace' ? '{workspace}' : ''} />
    {#if command.cwd !== null && command.cwd !== '{workspace}'}
      <SettingsControl id="settings-command-cwd" label="Folder path" value={command.cwd} required mono change={(path) => command.cwd = path}>
        {#snippet action()}
          <button type="button" id="settings-pick-command-cwd" disabled={busy} onclick={() => pick('commandDirectory', (path) => command.cwd = path)}>Browse…</button>
        {/snippet}
      </SettingsControl>
    {/if}
  {/if}

  <SettingsCommandFields {command} added={() => removeDefaultReference(launcher, action)} />
  {#if 'args' in target}<SettingsCommandArguments {target} fields={command.fields} />{/if}
  <div class="command-group">
    <label class="check-label">
      <input type="checkbox" id="settings-command-confirm" checked={command.confirm ?? false}
        aria-describedby="settings-command-confirm-hint"
        onchange={(event) => {
          if (event.currentTarget.checked) command.confirm = true;
          else delete command.confirm;
        }} />
      Always ask before running
    </label>
    <p class="field-hint" id="settings-command-confirm-hint">
      {#if reviewReasons.length}
        Order will ask you to review {reviewReasons.join(', ')} when you use this command.
      {:else}
        Review the exact command in the launcher. Files, clipboard and selection text, and sensitive output destinations always require review.
      {/if}
    </p>
  </div>

  <details class="command-discovery">
    <summary id="settings-command-discovery">Launcher details</summary>
    <div class="details-content">
      <SettingsControl id="settings-command-description" label="Description" value={command.description}
        change={(description) => command.description = description || null} />
      {#if target.kind === 'prompt' && usesFreeText(command)}
        <SettingsControl id="settings-command-placeholder" label="Input hint" value={command.placeholder}
          placeholder="Enter text or attach a file…" change={(placeholder) => command.placeholder = placeholder || null} />
      {/if}
      <div class="field-grid">
        <SettingsLines id="settings-command-aliases" label="Shortcut words" lines={command.aliases} change={(aliases) => command.aliases = aliases}
          hint="One per line. Type a shortcut word followed by Space to choose the command." />
        <SettingsLines id="settings-command-keywords" label="Search keywords" lines={command.keywords}
          change={(keywords) => command.keywords = keywords} hint="One per line." />
      </div>
    </div>
  </details>

  <div class="card-actions command-editor-actions">
    <button type="button" id="settings-command-duplicate" onclick={duplicate}>Duplicate</button>
    <button type="button" id="settings-command-delete" class="danger-text" onclick={deleteCommand}>Delete…</button>
  </div>
</div>

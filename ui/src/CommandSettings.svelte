<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import SettingsCommandEditor from './SettingsCommandEditor.svelte';
  import SettingsCommandPreview from './SettingsCommandPreview.svelte';
  import SettingsScriptFolders from './SettingsScriptFolders.svelte';
  import SettingsBuiltin from './SettingsBuiltin.svelte';
  import { providerOptions } from './provider-options.ts';
  import { actionOptionKey, commandKindDetails, commandKinds, createCommand, isBuiltin, matchesCommand, newCommandId, removeCommandReferences, sameValue, usesFreeText } from './settings-model.ts';
  import type { PickerKind } from './settings-client.ts';
  import type { ActionId, CommandInput, CommandKind, CommandSettings, Settings, SettingsSnapshot, WireAction } from './types.ts';

  let { draft, catalog, builtinAgents, discovered, discoveryWarnings, selected = $bindable(), view = $bindable(), samples, dirty, diskReady, busy, pick, test, requestDelete }: {
    draft: Settings;
    catalog: WireAction[];
    builtinAgents: SettingsSnapshot['builtinAgents'];
    discovered: NonNullable<SettingsSnapshot['discoveredCommands']>;
    discoveryWarnings: NonNullable<SettingsSnapshot['discoveryWarnings']>;
    selected: ActionId | null;
    view: 'edit' | 'preview';
    samples: Record<string, CommandInput['fields']>;
    dirty: boolean;
    diskReady: boolean;
    busy: boolean;
    pick: (kind: PickerKind, usePath: (path: string) => void) => void;
    test: (id: string, fields: CommandInput['fields'], freeText: boolean) => void;
    requestDelete: (id: string) => void;
  } = $props();

  let query = $state('');
  let showScripts = $state(false);
  let creation = $state<HTMLDetailsElement>();
  const tabs = [['edit', 'Edit'], ['preview', 'Preview & test']] as const;
  let providers = $derived(providerOptions(draft.agents, builtinAgents));
  let entries = $derived(Object.entries(draft.commands));
  let builtinActions = $derived(catalog.filter(isBuiltin));
  let customRows = $derived(entries.flatMap(([id, command]) => {
    const kind = commandKindDetails[command.target.kind];
    const title = command.title.trim() || 'Untitled command';
    return matchesCommand(query, title, id, kind.label, command.description, ...command.aliases, ...command.keywords)
      ? [{ id: { custom: id }, title, icon: kind.icon, kind: kind.label, enabled: command.enabled }]
      : [];
  }));
  let builtinRows = $derived(builtinActions.flatMap((action) => {
    const overrides = draft.actions[action.id.builtin];
    const title = overrides?.title || action.title;
    return matchesCommand(query, title, action.id.builtin, 'Built-in', overrides?.description ?? action.description,
      ...(overrides?.aliases ?? action.aliases), ...(overrides?.keywords ?? action.keywords))
      ? [{ id: action.id, title, icon: action.icon, kind: '', enabled: overrides?.enabled ?? true }]
      : [];
  }));
  let rows = $derived([...customRows, ...builtinRows]);
  let primaryRow = $derived(rows.find((row) => sameValue(row.id, selected)) ?? rows[0]);
  let customId = $derived(selected && 'custom' in selected ? selected.custom : null);
  let active = $derived(customId && Object.hasOwn(draft.commands, customId) ? draft.commands[customId] : null);
  let selectedBuiltin = $derived(builtinActions.find(({ id }) => sameValue(id, selected)));

  function select(id: ActionId) {
    if (sameValue(id, selected)) return;
    selected = id;
    view = 'edit';
  }

  async function openRow(id: ActionId) {
    select(id);
    if (!window.matchMedia('(max-width: 650px)').matches) return;
    await tick();
    const editor = document.getElementById('settings-command-detail');
    editor?.scrollIntoView({ block: 'start' });
    editor?.focus({ preventScroll: true });
  }

  async function addCommand(kind: CommandKind, source?: CommandSettings) {
    const base = source && customId ? `${customId}-copy` : kind;
    const id = newCommandId(draft, catalog, base);
    draft.commands[id] = createCommand(kind, source);
    query = '';
    select({ custom: id });
    if (creation) creation.open = false;
    await tick();
    if (window.matchMedia('(max-width: 650px)').matches)
      document.getElementById('settings-command-detail')?.scrollIntoView({ block: 'start' });
    const title = document.getElementById('settings-command-title') as HTMLInputElement | null;
    title?.focus();
    title?.select();
  }

  function focusRow(index: number) {
    const row = rows[Math.min(rows.length - 1, Math.max(0, index))];
    if (!row) return;
    select(row.id);
    document.getElementById(`settings-item-${actionOptionKey(row.id)}`)?.focus();
  }

  function moveRow(event: KeyboardEvent, id: ActionId) {
    const index = rows.findIndex((row) => sameValue(row.id, id));
    const next = { ArrowDown: index + 1, ArrowUp: index - 1, Home: 0, End: rows.length - 1 }[event.key];
    if (next === undefined) return;
    event.preventDefault();
    focusRow(next);
  }

  function moveTab(event: KeyboardEvent) {
    if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
    event.preventDefault();
    view = event.key === 'Home' ? 'edit' : event.key === 'End' ? 'preview' : view === 'edit' ? 'preview' : 'edit';
    document.getElementById(`settings-command-tab-${view}`)?.focus();
  }

  function closeCreation(event: KeyboardEvent) {
    if (event.key !== 'Escape' || !creation?.open) return;
    event.preventDefault();
    event.stopPropagation();
    creation.open = false;
    document.getElementById('settings-new-command')?.focus();
  }

  function dismissCreation(target: EventTarget | null) {
    if (creation?.open && (!(target instanceof Node) || !creation.contains(target))) creation.open = false;
  }

  async function toggleScripts() {
    showScripts = !showScripts;
    await tick();
    document.getElementById('settings-script-folders')?.focus();
  }
</script>

<svelte:window onpointerdowncapture={(event) => dismissCreation(event.target)} />

<div class="section-title commands-title">
  <div>
    <h2 id="settings-panel-title" tabindex="-1">{showScripts ? 'Script folders' : 'Commands'}</h2>
    {#if !showScripts}<p>Set up the actions you use in the launcher.</p>{/if}
  </div>
  <div class="card-actions">
  <button type="button" id="settings-script-folders" onclick={toggleScripts}>
    <Icon name={showScripts ? 'back' : 'workspace'} size={16} /> {showScripts ? 'Back to commands' : 'Script folders'}
  </button>
  {#if !showScripts}
  <details class="command-create" bind:this={creation} onfocusout={(event) => dismissCreation(event.relatedTarget)}>
    <summary id="settings-new-command" onkeydown={closeCreation}>
      <Icon name="add" size={17} /> New command <Icon name="chevron-down" size={14} />
    </summary>
    <ul class="command-create-menu" aria-label="New command type">
      {#each commandKinds as [kind, label] (kind)}
        <li><button type="button" id={`settings-new-${kind}`} onclick={() => addCommand(kind)} onkeydown={closeCreation}>
          <Icon name={commandKindDetails[kind].icon} size={17} /> {label}
        </button></li>
      {/each}
    </ul>
  </details>
  {/if}
  </div>
</div>

{#snippet commandRow(row: (typeof rows)[number])}
  {@const key = actionOptionKey(row.id)}
  <li>
    <button type="button" class="command-row" class:compact={!row.kind} id={`settings-item-${key}`}
      data-command-id={'custom' in row.id ? row.id.custom : undefined}
      aria-current={sameValue(row.id, selected) ? 'true' : undefined}
      tabindex={row === primaryRow ? 0 : -1}
      onclick={() => openRow(row.id)} onkeydown={(event) => moveRow(event, row.id)}>
      <Icon name={row.icon} size={17} />
      <span class="command-row-name">
        <strong>{row.title}</strong>
        {#if row.kind || !row.enabled}
          <small>{row.kind}{row.enabled ? '' : row.kind ? ' · Disabled' : 'Disabled'}</small>
        {/if}
      </span>
    </button>
  </li>
{/snippet}

{#if showScripts}
  <SettingsScriptFolders {draft} {discovered} warnings={discoveryWarnings} {busy} {pick} />
{:else}
<div class="command-layout">
  <aside class="command-inventory" aria-label="Command inventory">
    <div class="command-search">
      <Icon name="search" size={16} />
      <input type="search" id="settings-command-search" aria-label="Search commands" placeholder="Search commands"
        autocomplete="off" bind:value={query} onkeydown={(event) => {
          if (event.key !== 'ArrowDown' || !rows.length) return;
          event.preventDefault();
          focusRow(0);
        }} />
    </div>
    <div class="command-lists">
      <h3 id="settings-custom-list">Your commands</h3>
      {#if customRows.length}
        <ul aria-labelledby="settings-custom-list">
          {#each customRows as row (actionOptionKey(row.id))}
            {@render commandRow(row)}
          {/each}
        </ul>
      {:else}
        <p class="command-list-empty" role="status">{entries.length ? 'No matching commands' : 'No custom commands yet'}</p>
      {/if}
      {#if builtinRows.length}
        <h3 id="settings-builtin-list">Built-in commands</h3>
        <ul aria-labelledby="settings-builtin-list">
          {#each builtinRows as row (actionOptionKey(row.id))}
            {@render commandRow(row)}
          {/each}
        </ul>
      {/if}
    </div>
  </aside>
  <div class="command-detail" id="settings-command-detail" role="region" aria-label="Command details" tabindex="-1">
    {#if active && customId}
      {@const command = active}
      {@const id = customId}
      {@const kind = commandKindDetails[command.target.kind]}
      {@const action = { custom: id }}
      {@const pinned = draft.launcher.pinned.some((pin) => sameValue(pin, action))}
      {@const isDefault = sameValue(draft.launcher.defaultAction, action)}
      {@const availabilityHint = !command.enabled ? 'Enable and apply to use this command.'
        : pinned && isDefault ? 'Turning this off removes its pin and restores Ask as the default.'
        : pinned ? 'Turning this off removes its pin.'
        : isDefault ? 'Turning this off restores Ask as the default.' : ''}
      <div class="command-detail-header custom-command-header">
        <div class="command-heading">
          <span class="command-icon"><Icon name={kind.icon} size={22} /></span>
          <div class="command-identity">
            <h3>{command.title.trim() || 'Untitled command'}</h3>
            <p>{kind.label}</p>
          </div>
        </div>
        <div class="command-availability">
          <label class="check-label">
            <input type="checkbox" id="settings-command-enabled" checked={command.enabled}
              aria-describedby={availabilityHint ? 'settings-command-enabled-hint' : undefined}
              onchange={(event) => {
                command.enabled = event.currentTarget.checked;
                if (!command.enabled) removeCommandReferences(draft.launcher, action);
              }} /> Available in launcher
          </label>
          {#if availabilityHint}<p class="field-hint" id="settings-command-enabled-hint">{availabilityHint}</p>{/if}
        </div>
      </div>
      <div class="command-tabs" role="tablist" aria-label="Command details">
        {#each tabs as [tab, label] (tab)}
          <button type="button" role="tab" id={`settings-command-tab-${tab}`} aria-controls={`settings-command-view-${tab}`}
            aria-selected={view === tab} tabindex={view === tab ? 0 : -1} onclick={() => view = tab} onkeydown={moveTab}>{label}</button>
        {/each}
      </div>
      <div role="tabpanel" class="command-pane" id="settings-command-view-edit" aria-labelledby="settings-command-tab-edit" hidden={view !== 'edit'}>
        {#key id}
          <SettingsCommandEditor {command} {id} launcher={draft.launcher} {providers} {busy} {pick}
            duplicate={() => addCommand(command.target.kind, $state.snapshot(command))} deleteCommand={() => requestDelete(id)} />
        {/key}
      </div>
      <div role="tabpanel" class="command-pane" id="settings-command-view-preview" aria-labelledby="settings-command-tab-preview" hidden={view !== 'preview'}>
        {#key id}
          <SettingsCommandPreview {command} {providers} active={view === 'preview'}
            values={Object.hasOwn(samples, id) ? samples[id] : {}} {dirty} {diskReady} {busy}
            changeSample={(name, value) => samples[id] = { ...samples[id], [name]: value }}
            test={(fields) => test(id, fields, usesFreeText(command))} />
        {/key}
      </div>
    {:else if selectedBuiltin}
      {#key selectedBuiltin.id.builtin}
        <SettingsBuiltin action={selectedBuiltin} {draft} />
      {/key}
    {:else}
      <section class="command-empty" aria-labelledby="settings-command-empty-title">
        <h3 id="settings-command-empty-title">Create a command</h3>
        <p>Give a task you repeat its own name in the launcher.</p>
        <div class="command-start">
          {#each commandKinds as [kind, label] (kind)}
            <button type="button" id={`settings-empty-new-${kind}`} onclick={() => addCommand(kind)}>
              <span class="command-icon"><Icon name={commandKindDetails[kind].icon} size={20} /></span>
              <span><strong>{label}</strong><small>{commandKindDetails[kind].description}</small></span>
            </button>
          {/each}
        </div>
      </section>
    {/if}
  </div>
</div>
{/if}

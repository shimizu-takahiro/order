<script lang="ts">
  import { onMount, tick } from 'svelte';
  import SettingsFrame from './SettingsFrame.svelte';
  import SettingsDialog, { type Confirmation } from './SettingsDialog.svelte';
  import CommandSettings from './CommandSettings.svelte';
  import LauncherSettings from './LauncherSettings.svelte';
  import WorkspaceSettings from './WorkspaceSettings.svelte';
  import AgentSettings from './AgentSettings.svelte';
  import VaultSettings from './VaultSettings.svelte';
  import AdvancedSettings from './AdvancedSettings.svelte';
  import { settingsClient, type PickerKind } from './settings-client.ts';
  import { actionOptionKey, mergeWithDisk, numericProblem, removeCommandReferences, sameValue, type Section } from './settings-model.ts';
  import { livePreferences, settingsProblem } from './settings-preferences.ts';
  import type { ActionId, CommandInput, Settings, SettingsSnapshot } from './types.ts';
  let base = $state.raw<SettingsSnapshot | null>(null);
  let pending = $state.raw<SettingsSnapshot | null>(null);
  let draft = $state<Settings | null>(null);
  let disk = $derived(pending ?? base);
  let dirty = $derived(draft !== null && base !== null && !sameValue(draft, base.settings));
  let diskReady = $derived(base !== null && pending === null && base.writable);
  let testReady = $derived(diskReady && !base?.problem);
  let preferences = $derived(base && draft ? livePreferences(base.settings, draft) : null);
  let staged = $derived(!!preferences && !sameValue(preferences, draft));
  let failed = $state.raw<Settings | null>(null);
  let editingText = $state(false);
  let section = $state<Section>('commands');
  let selected = $state<ActionId | null>(null);
  let commandView = $state<'edit' | 'preview'>('edit');
  let samples = $state<Record<string, CommandInput['fields']>>({});
  let working = $state<'load' | 'save' | 'test' | 'pick' | 'close' | null>('load');
  let message = $state('');
  let error = $state('');
  let confirmation = $state.raw<Confirmation | null>(null);
  let dialog = $state<HTMLDialogElement>();
  let status = $derived(working === 'save' ? 'Applying…' : working === 'test' ? 'Opening test draft…'
    : staged ? 'Changes ready to apply' : failed ? 'Changes held for review'
    : dirty ? 'Editing preferences…' : (message || (base ? 'Up to date' : '')));
  let readNumber = 0;
  let readAfterWork = false;
  let closeAfterWork = false;
  let mounted = true;
  function repairSelection(current: Settings) {
    if (selected && 'builtin' in selected && base?.actions.some((action) => sameValue(action.id, selected))) return;
    if (selected && 'custom' in selected && Object.hasOwn(current.commands, selected.custom)) return;
    const next = Object.keys(current.commands)[0];
    selected = next ? { custom: next } : null;
    commandView = 'edit';
  }
  function adopt(snapshot: SettingsSnapshot, settings = snapshot.settings) {
    base = snapshot;
    pending = null;
    draft = structuredClone(settings);
    repairSelection(settings);
  }
  function receive(snapshot: SettingsSnapshot) {
    if (!base || !dirty) adopt(snapshot);
    else if (draft) {
      const merged = mergeWithDisk(base.settings, $state.snapshot(draft), snapshot.settings);
      if (snapshot.writable && !snapshot.problem && !merged.conflicts.length) {
        adopt(snapshot, merged.settings);
        message = 'Settings updated from disk.';
      } else pending = snapshot;
    }
  }
  $effect(() => {
    const candidate = preferences;
    if (editingText || confirmation || working || !diskReady || !base || !candidate ||
        sameValue(candidate, base.settings) || sameValue(candidate, failed) ||
        numericProblem(candidate)) return;
    const timer = setTimeout(() => void save(false, true), 320);
    return () => clearTimeout(timer);
  });
  async function finish() {
    working = null;
    if (readAfterWork) {
      readAfterWork = false;
      await checkDisk();
    }
    if (closeAfterWork) {
      closeAfterWork = false;
      await requestClose();
    }
  }
  async function firstLoad() {
    working = 'load';
    error = '';
    try {
      adopt(await settingsClient.load());
    } catch (reason) {
      error = String(reason);
    } finally {
      await finish();
    }
  }
  async function checkDisk() {
    if (working) {
      readAfterWork = true;
      return;
    }
    const read = ++readNumber;
    try {
      const snapshot = await settingsClient.load();
      if (read !== readNumber || !mounted) return;
      if (working) readAfterWork = true;
      else if (snapshot.revision === base?.revision && snapshot.problem === base?.problem) {
        pending = null;
        base = snapshot;
      }
      else {
        receive(snapshot);
        message = dirty || snapshot.problem ? '' : 'Settings reloaded from disk.';
      }
    } catch (reason) {
      if (read === readNumber && mounted) error = String(reason);
    }
  }
  onMount(() => {
    const hooks = [
      settingsClient.onChange(() => void checkDisk()),
      settingsClient.onClose(() => void requestClose()),
    ];
    void Promise.allSettled(hooks).then(() => {
      if (mounted) void firstLoad();
    });
    return () => {
      mounted = false;
      for (const hook of hooks) void hook.then((unlisten) => unlisten(), () => undefined);
    };
  });
  async function navigate(next: Section, focus = true) {
    if (next !== section) {
      section = next;
      document.getElementById('settings-main')?.scrollTo(0, 0);
    }
    if (focus) {
      await tick();
      document.getElementById('settings-panel-title')?.focus();
    }
  }
  async function showError(text: string, target?: string) {
    error = text;
    await tick();
    document.getElementById(target ?? 'settings-error')?.focus();
  }
  async function preflight(current: Settings) {
    const problem = settingsProblem(current);
    if (!problem) return true;
    await navigate(problem.section, false);
    if (problem.command) {
      selected = { custom: problem.command };
      commandView = 'edit';
    }
    if (problem.id.startsWith('settings-search-')) {
      await tick();
      const details = document.getElementById('settings-search-tuning');
      if (details instanceof HTMLDetailsElement) details.open = true;
    }
    await showError(problem.message, problem.id);
    return false;
  }
  async function save(close = false, live = false) {
    if (working || !diskReady || !base || !draft || !dirty) return;
    const revision = base.revision;
    const current = $state.snapshot(draft);
    const saving = live ? livePreferences(base.settings, current) : current;
    if (sameValue(saving, base.settings) || (live && sameValue(saving, failed))) return;
    const applyFocused = document.activeElement?.id === 'settings-save';
    working = 'save';
    error = '';
    message = '';
    try {
      if (!live && !await preflight(saving)) return;
      const snapshot = await settingsClient.save(revision, saving);
      // Preserve edits made after Save was clicked, including when it was
      // triggered from a text field with Ctrl+S.
      const current = $state.snapshot(draft);
      const result = sameValue(current, saving) ? snapshot.settings : mergeWithDisk(saving, current, snapshot.settings).settings;
      adopt(snapshot, result);
      failed = null;
      message = 'Settings saved.';
      if (applyFocused && !close) void tick().then(() => {
        if (document.activeElement === document.body) document.getElementById('settings-close')?.focus();
      });
      if (close) closeAfterWork = true;
    } catch (reason) {
      const text = String(reason);
      if (text.includes('changed on disk')) {
        readAfterWork = true;
        error = text;
      } else if (live) {
        failed = saving;
        error = text;
      } else await showError(text);
    } finally {
      await finish();
    }
  }
  async function openFile() {
    try {
      await settingsClient.openFile();
    } catch (reason) {
      await showError(String(reason));
    }
  }
  async function pick(kind: PickerKind, usePath: (path: string) => void) {
    if (working) return;
    working = 'pick';
    try {
      const path = await settingsClient.pick(kind);
      if (path !== null) usePath(path);
    } catch (reason) {
      await showError(String(reason));
    } finally {
      await finish();
    }
  }
  async function stageTest(run: (revision: string) => Promise<void>) {
    if (working || !testReady || dirty || !base) return;
    working = 'test';
    error = '';
    try {
      await run(base.revision);
      message = 'Test draft opened in the launcher.';
    } catch (reason) {
      await showError(String(reason));
      readAfterWork = true;
    } finally {
      await finish();
    }
  }
  function test(id: string, fields: CommandInput['fields'], freeText: boolean) {
    return stageTest((revision) => freeText
      ? settingsClient.testPrompt(revision, id, fields.text ?? '')
      : settingsClient.testCommand(revision, id, { fields, attachmentIds: [] }));
  }
  async function confirm(action: Confirmation) {
    if (confirmation) return;
    confirmation = action;
    await tick();
    dialog?.showModal();
  }
  function dismiss() {
    dialog?.close();
    confirmation = null;
  }
  async function removeCommand() {
    const current = confirmation;
    if (!draft || current?.kind !== 'delete') return;
    dismiss();
    const { id, title } = current;
    delete draft.commands[id];
    delete samples[id];
    removeCommandReferences(draft.launcher, { custom: id });
    repairSelection(draft);
    error = '';
    message = `${title} removed from the draft.`;
    await tick();
    const next = selected && document.getElementById(`settings-item-${actionOptionKey(selected)}`);
    (next || document.getElementById('settings-new-command'))?.focus();
  }
  function discard() {
    if (disk) adopt(disk);
    error = '';
    failed = null;
    message = 'Changes discarded.';
    void tick().then(() => document.getElementById('settings-close')?.focus());
  }
  async function reload() {
    if (working || confirmation) return;
    working = 'load';
    ++readNumber;
    error = '';
    try {
      const snapshot = await settingsClient.load();
      if (!base || !draft || !dirty) {
        adopt(snapshot);
        message = 'Settings reloaded from disk.';
      } else if (snapshot.revision === base.revision && snapshot.problem === base.problem) {
        pending = null;
        message = 'The settings file is up to date.';
      } else {
        receive(snapshot);
        if (pending && snapshot.writable) {
          const { conflicts } = mergeWithDisk(base.settings, $state.snapshot(draft), snapshot.settings);
          await confirm({ kind: 'reload', snapshot, conflicts });
        }
      }
    } catch (reason) {
      await showError(String(reason));
    } finally {
      await finish();
    }
  }
  async function resolveDisk(keepEdits: boolean) {
    if (confirmation?.kind !== 'reload' || !base || !draft) return;
    const { snapshot } = confirmation;
    dismiss();
    if (snapshot.revision !== pending?.revision || snapshot.problem !== pending?.problem) {
      await reload();
      return;
    }
    const latest = keepEdits
      ? mergeWithDisk(base.settings, $state.snapshot(draft), snapshot.settings).settings
      : snapshot.settings;
    adopt(snapshot, latest);
    failed = null;
    message = keepEdits ? 'Settings combined.' : 'Settings reloaded from disk.';
    error = '';
  }
  async function closeWindow() {
    working = 'close';
    try {
      await settingsClient.close();
    } catch (reason) {
      await showError(String(reason));
    } finally {
      working = null;
    }
  }
  async function requestClose() {
    if (confirmation || working === 'close') return;
    if (working) {
      closeAfterWork = true;
      return;
    }
    if (dirty && !staged && diskReady && draft && !numericProblem(draft) &&
        (!failed || !sameValue(failed, preferences))) {
      await save(true, true);
      if (dirty && !working) await confirm({ kind: 'close' });
    } else if (dirty) await confirm({ kind: 'close' });
    else await closeWindow();
  }
  function keydown(event: KeyboardEvent) {
    if (event.defaultPrevented || event.isComposing || event.altKey || event.shiftKey || !event.ctrlKey ||
        event.key.toLowerCase() !== 's' || confirmation) return;
    event.preventDefault();
    void save();
  }
</script>

<svelte:window onkeydown={keydown}
  onfocusin={({ target }) => editingText = target instanceof Element && target.matches('input[type="text"], input[type="number"], textarea')}
  onfocusout={() => editingText = false} />

<SettingsFrame {section} {disk} {pending} {error} {status} {dirty} busy={Boolean(working)}
  applyVisible={staged || !!failed} savingAvailable={dirty && diskReady && !working} {navigate} {openFile} {reload}
  discard={() => { if (dirty && !working) void confirm({ kind: 'revert' }); }}
  close={requestClose} save={() => save()}>
  {#if base && draft}
    {#if section === 'commands'}
      <CommandSettings {draft} catalog={base.actions} builtinAgents={base.builtinAgents}
        discovered={base.discoveredCommands ?? []} discoveryWarnings={base.discoveryWarnings ?? []}
        bind:selected bind:view={commandView} {samples} {dirty} diskReady={testReady}
        busy={Boolean(working)} {pick} {test}
        requestDelete={(id) => confirm({ kind: 'delete', id, title: draft?.commands[id]?.title || id })} />
    {:else if section === 'launcher'}
      <LauncherSettings {draft} catalog={base.actions} />
    {:else if section === 'workspaces'}
      <WorkspaceSettings {draft} builtinAgents={base.builtinAgents} {pick} />
    {:else if section === 'agents'}
      <AgentSettings {draft} builtinAgents={base.builtinAgents} />
    {:else if section === 'vault'}
      <VaultSettings {draft} {pick} />
    {:else}
      <AdvancedSettings {draft} {pick} path={base.path} {openFile} />
    {/if}
  {:else}
    <div class="section-title">
      <div>
        <h2 id="settings-panel-title" tabindex="-1">Settings</h2>
        <p>{working === 'load' ? 'Reading config.toml…' : 'Settings could not be loaded. Choose Reload to try again.'}</p>
      </div>
    </div>
  {/if}
</SettingsFrame>

<SettingsDialog bind:dialog {confirmation} {diskReady} {dismiss} {removeCommand} {resolveDisk}
  discard={(closing) => {
    dismiss();
    discard();
    if (closing) void closeWindow();
  }}
  save={() => { dismiss(); void save(true); }} />

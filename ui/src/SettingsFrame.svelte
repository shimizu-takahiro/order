<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';
  import { sectionNames, type Section } from './settings-model.ts';
  import type { SettingsSnapshot } from './types.ts';

  let { section, disk, pending, error, status, dirty, busy, applyVisible, savingAvailable, navigate, openFile, reload, discard, close, save, children }: {
    section: Section;
    disk: SettingsSnapshot | null;
    pending: SettingsSnapshot | null;
    error: string;
    status: string;
    dirty: boolean;
    busy: boolean;
    applyVisible: boolean;
    savingAvailable: boolean;
    navigate: (section: Section) => void;
    openFile: () => void;
    reload: () => void;
    discard: () => void;
    close: () => void;
    save: () => void;
    children: Snippet;
  } = $props();

  const sections = Object.keys(sectionNames) as Section[];
  const icons = { commands: 'order', launcher: 'sliders', workspaces: 'workspace', agents: 'ask', vault: 'note', advanced: 'code' };
</script>

<a class="skip-link" href="#settings-main">Skip to settings</a>
<div class="settings-window">
  <aside class="settings-rail">
    <div class="settings-brand">
      <span class="brand-icon"><Icon name="order" size={16} /></span>
      <div class="brand-copy">
        <h1>Order</h1>
        <span>Settings</span>
      </div>
    </div>

    <nav class="settings-nav" aria-label="Settings sections">
      {#each sections as name (name)}
        <button type="button" data-section={name} aria-current={section === name ? 'page' : undefined}
          onclick={() => navigate(name)}>
          <Icon name={icons[name]} size={16} /> {sectionNames[name]}
        </button>
      {/each}
    </nav>

    <div class="rail-footer">
      <details class="settings-file-menu" onfocusout={(event) => {
        if (!(event.relatedTarget instanceof Node) || !event.currentTarget.contains(event.relatedTarget))
          event.currentTarget.open = false;
      }}>
        <summary id="settings-file-options" aria-label="Settings file options">
          <Icon name="more" size={16} /> <span>Config file</span>
        </summary>
        <div class="settings-file-actions">
          <button type="button" id="settings-open-config" onclick={openFile}>
            <Icon name="open" size={14} /> Open settings file
          </button>
          <button type="button" id="settings-reload" disabled={busy} onclick={reload}>
            <Icon name="refresh" size={14} /> Reload settings file
          </button>
        </div>
      </details>
    </div>
  </aside>

  <main id="settings-main" tabindex="-1" class="settings-main" data-panel={section} aria-label={sectionNames[section]}>
    <div class="settings-content">
      {#if disk?.problem}
        <div class="banner warning" role="alert" id="settings-disk-problem">
          <Icon name="warning" size={18} />
          <div>
            <strong>{disk.writable ? 'Order could not apply the settings on disk' : 'Fix config.toml to save settings'}</strong>
            <p>{disk.problem}</p>
            {#if pending && disk.writable}
              <button type="button" onclick={reload}>Review changes</button>
            {:else if disk.writable}
              <p>Choose a new shortcut to restore access.</p>
            {:else}
              <button type="button" onclick={openFile}>Open settings file</button>
            {/if}
          </div>
        </div>
      {:else if pending}
        <div class="banner warning" role="alert" id="settings-disk-conflict">
          <Icon name="warning" size={18} />
          <div>
            <strong>Another editor changed these settings</strong>
            <p>Your edits are still open.</p>
            <button type="button" id="settings-review-disk" onclick={reload}>Review changes</button>
          </div>
        </div>
      {/if}
      {#if error}
        <div class="banner error" role="alert" tabindex="-1" id="settings-error">
          <Icon name="warning" size={18} /><p>{error}</p>
        </div>
      {/if}
      {@render children()}
    </div>
  </main>

  <footer class="settings-footer">
    <div id="settings-status" class="settings-status" role="status" aria-atomic="true" data-dirty={dirty}>
      {#if dirty}<span class="status-dot" aria-hidden="true"></span>{/if}
      <span>{status}</span>
    </div>
    <div class="footer-actions">
      {#if dirty && (applyVisible || pending)}
        <button type="button" id="settings-revert" disabled={busy} onclick={discard}>Discard edits</button>
      {/if}
      <button type="button" id="settings-close" onclick={close}>Close</button>
      {#if applyVisible}
        <button type="button" class="primary-button" id="settings-save" aria-keyshortcuts="Control+s"
          aria-disabled={!savingAvailable} onclick={save}>Apply changes</button>
      {/if}
    </div>
  </footer>
</div>

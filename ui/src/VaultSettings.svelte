<script lang="ts">
  import SettingsControl from './SettingsControl.svelte';
  import { blankAction } from './settings-model.ts';
  import { noteTemplatePresets, previewVaultOutput, resolvedTaskStyle, vaultAdapters } from './vault-preview.ts';
  import type { PickerKind } from './settings-client.ts';
  import type { ActionSettings, ImageEmbed, LinkStyle, NoteOpenWith, Settings, TaskStyle, VaultKind } from './types.ts';

  let { draft, pick }: {
    draft: Settings;
    pick: (kind: PickerKind, usePath: (path: string) => void) => void;
  } = $props();

  const headings = [
    ['todo', 'New tasks', 'heading', 'Tasks'],
    ['done', 'Completed tasks', 'heading', 'Tasks'],
    ['note', 'Captured notes', 'heading', 'Captured'],
    ['ask', 'Saved answers', 'saveHeading', 'Captured'],
  ] as const;

  let adapter = $derived(vaultAdapters[draft.vault.kind]);
  let effectiveTaskStyle = $derived(resolvedTaskStyle(draft.vault.kind, draft.vault.taskStyle));
  let preview = $derived(previewVaultOutput(draft.vault, draft.actions));

  function action(id: string): ActionSettings {
    return (draft.actions[id] ??= blankAction());
  }
</script>

<div class="section-title">
  <div>
    <h2 id="settings-panel-title" tabindex="-1">Notes &amp; Vault</h2>
    <p>Connect Obsidian, Logseq, Zettlr, Foam, or any plain Markdown folder, and customize note output.</p>
  </div>
</div>

<section class="settings-card" aria-labelledby="vault-config-title">
  <div class="card-title"><h3 id="vault-config-title">Vault and PKM adapter</h3></div>
  <div class="field-grid">
    <SettingsControl id="settings-vault-kind" label="Vault type" options={[
      ['auto', 'Auto-detect (Obsidian, Logseq, Foam, Markdown)'],
      ['obsidian', 'Obsidian'],
      ['logseq', 'Logseq'],
      ['zettlr', 'Zettlr'],
      ['foam', 'Foam (VS Code)'],
      ['markdown', 'Plain Markdown folder (no vault app)'],
    ]} value={draft.vault.kind} change={(value) => draft.vault.kind = value as VaultKind}
      hint={adapter.summary} />
    <SettingsControl id="settings-open-with" label="Open saved note with" options={[
      ['auto', `Auto — ${adapter.openLabel}`],
      ['defaultApp', 'Default Markdown app'],
      ['obsidian', 'Obsidian (obsidian:// URI)'],
      ['logseq', 'Logseq (logseq:// URI)'],
      ['code', 'VS Code (Code.exe)'],
      ['reveal', 'Reveal in File Explorer'],
    ]} value={draft.vault.openWith} change={(value) => draft.vault.openWith = value as NoteOpenWith}
      hint="Used when pressing Ctrl+Enter to save and open today’s note." />
  </div>
  <SettingsControl id="settings-vault" label="Vault or notes folder" value={draft.vault.path}
    placeholder="auto" change={(path) => draft.vault.path = path}
    hint="Use auto (Obsidian registry or ~/Documents/Order Notes), an absolute path, ~, or leave blank if you don’t use notes.">
    {#snippet action()}
      <button type="button" onclick={() => pick('vault', (path) => draft.vault.path = path)}>Browse…</button>
      {#if draft.vault.path !== 'auto'}
        <button type="button" onclick={() => draft.vault.path = 'auto'}>Auto</button>
      {/if}
    {/snippet}
  </SettingsControl>
  <div class="field-grid">
    <SettingsControl id="settings-daily-folder" label="Daily notes folder" value={draft.vault.dailyFolder}
      placeholder={adapter.dailyFolder ? `Auto (${adapter.dailyFolder})` : 'Auto (vault root or app config)'}
      change={(folder) => draft.vault.dailyFolder = folder || null}
      hint="Vault-relative folder (e.g. journals, 20_Daily) or / for the root." />
    <SettingsControl id="settings-daily-format" label="Daily note name format" value={draft.vault.dailyFormat}
      placeholder={`Auto (${adapter.dailyFormat})`}
      change={(format) => draft.vault.dailyFormat = format || null}
      hint="Supports Moment and ISO/Java tokens (YYYY-MM-DD, yyyy_MM_dd, YYYY/YYYY-MM-DD)." />
    <SettingsControl id="settings-daily-template" label="Daily note template" value={draft.vault.dailyTemplate}
      placeholder="Auto (vault template if configured)"
      change={(template) => draft.vault.dailyTemplate = template || null}
      hint={'Vault-relative Markdown file; expands {{date}}, {{time}}, {{title}}, and Foam $FOAM_TITLE.'} />
    <div class="settings-field">
      <span class="field-label">Resolved daily note</span>
      <div class="vault-path-pill">
        <code id="settings-daily-preview">{preview.dailyPath}</code>
      </div>
      <div class="field-hint">Preview path for 2026-12-13 using your current vault settings.</div>
    </div>
  </div>
</section>

<section class="settings-card" aria-labelledby="note-attachments-title">
  <div class="card-title"><h3 id="note-attachments-title">Links, images, and note output</h3></div>
  <div class="field-grid">
    <SettingsControl id="settings-link-style" label="Link format" options={[
      ['', `Auto (${adapter.linkStyle === 'wikilink' ? 'Wikilink' : 'Plain Markdown'})`],
      ['wikilink', 'Wikilink — [[file]] / ![[image]]'],
      ['markdown', 'Plain Markdown — [file](path) / ![image](path)'],
    ]} value={draft.vault.linkStyle ?? ''}
      change={(value) => draft.vault.linkStyle = (value || null) as LinkStyle | null}
      hint="Plain Markdown writes portable relative paths that work in any Markdown reader." />
    <SettingsControl id="settings-image-embed" label="Image embedding" options={[
      ['file', 'Save to attachment folder and link'],
      ['base64', 'Embed inline as Base64 data URI'],
    ]} value={draft.vault.imageEmbed}
      change={(value) => draft.vault.imageEmbed = value as ImageEmbed}
      hint={draft.vault.imageEmbed === 'base64'
        ? 'Images (up to 10 MiB) embed directly as data:image/...;base64,... with no external image file.'
        : 'Copies images into your attachment folder using the selected link format.'} />
    <SettingsControl id="settings-attachment-folder" label="Attachment folder" value={draft.vault.attachmentFolder}
      placeholder={adapter.attachmentFolder ? `Auto (${adapter.attachmentFolder})` : 'Auto (vault config or root)'}
      change={(folder) => draft.vault.attachmentFolder = folder || null}
      hint="Vault-relative path (e.g. assets), ./ for same folder as note, or / for root." />
    <SettingsControl id="settings-image-name" label="Pasted image name" value={draft.attachments.imageName}
      placeholder={'Pasted image {timestamp}'}
      change={(name) => draft.attachments.imageName = name || null}
      hint={'Use {timestamp} to include the capture time.'} />
  </div>
  <SettingsControl id="settings-note-template" label="Captured note format" value={draft.vault.noteTemplate}
    type="textarea" rows={2} mono placeholder={'{timestamp}\n\n{text}'}
    change={(template) => draft.vault.noteTemplate = template || null}
    hint={'Placeholders: {timestamp}, {date}, {time}, and {text}.'} />
  <div class="preset-chips" role="group" aria-label="Note format presets">
    {#each noteTemplatePresets as [label, value] (label)}
      <button type="button" class="preset-chip"
        aria-pressed={(draft.vault.noteTemplate ?? '{timestamp}\n\n{text}') === value}
        onclick={() => draft.vault.noteTemplate = value === '{timestamp}\n\n{text}' ? null : value}>
        {label}
      </button>
    {/each}
  </div>
</section>

<section class="settings-card" aria-labelledby="task-behavior-title">
  <div class="card-title"><h3 id="task-behavior-title">Tasks and section headings</h3></div>
  <div class="field-grid">
    <SettingsControl id="settings-task-style" label="Task syntax" options={[
      ['auto', `Auto (${adapter.taskStyle === 'logseq' ? '- TODO / - DONE' : '- [ ] / - [x]'})`],
      ['checkbox', 'Markdown checkbox (- [ ] / - [x])'],
      ['logseq', 'Logseq keywords (- TODO / - DONE)'],
    ]} value={draft.vault.taskStyle}
      change={(value) => draft.vault.taskStyle = value as TaskStyle} />
    <SettingsControl id="settings-lookback" label="Task lookback (days)" type="number" min={0} max={65_535}
      placeholder="7" value={draft.actions.done?.lookbackDays}
      change={(value) => action('done').lookbackDays = value ? Number(value) : null}
      hint="How far back DONE scans for open tasks." />
    <SettingsControl id="settings-task-stamp" label="Completion stamp" value={draft.actions.done?.stamp}
      placeholder={'e.g.  ({time})'} change={(stamp) => action('done').stamp = stamp || null}
      hint={'Optional suffix appended on completion ({date}, {time}).'} />
    <SettingsControl id="settings-task-line" label="Custom new task line" value={draft.actions.todo?.line} mono
      placeholder={effectiveTaskStyle === 'logseq' ? '- TODO {text}' : '- [ ] {text}'}
      change={(line) => action('todo').line = line || null}
      hint={'Start with - [ ] or - TODO followed by a space and include {text} once.'} />
  </div>
  <div class="field-grid">
    {#each headings as [id, label, key, placeholder] (id)}
      <SettingsControl id={`settings-heading-${id}`} {label} value={draft.actions[id]?.[key]} {placeholder}
        change={(heading) => action(id)[key] = heading || null} />
    {/each}
  </div>
</section>

<section class="settings-card" aria-labelledby="vault-preview-title">
  <div class="card-title">
    <h3 id="vault-preview-title">Live Markdown preview</h3>
    <code class="preview-file-badge">{preview.dailyPath}</code>
  </div>
  <pre class="vault-output-preview" id="settings-vault-preview">{preview.markdown}</pre>
</section>

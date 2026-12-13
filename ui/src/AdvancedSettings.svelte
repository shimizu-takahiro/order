<script lang="ts">
  import SettingsControl from './SettingsControl.svelte';
  import { blankAction, searchFields } from './settings-model.ts';
  import type { PickerKind } from './settings-client.ts';
  import type { Settings } from './types.ts';

  let { draft, pick, path, openFile }: {
    draft: Settings;
    pick: (kind: PickerKind, usePath: (path: string) => void) => void;
    path: string;
    openFile: () => void;
  } = $props();

  function imageEdge(value: string) {
    const ask = (draft.actions.ask ??= blankAction());
    ask.imageMaxEdge = value ? Number(value) : null;
  }
</script>

<div class="section-title">
  <div>
    <h2 id="settings-panel-title" tabindex="-1">Advanced</h2>
    <p>Configure search limits and the editor used by workspace commands.</p>
  </div>
</div>
<section class="settings-card" aria-labelledby="external-editor-title">
  <div class="card-title"><h3 id="external-editor-title">Visual Studio Code</h3></div>
  <SettingsControl id="settings-external-editor" label="Executable" value={draft.editor.code} mono required
    hint="Use auto to find VS Code, or choose the absolute path to Code.exe." change={(code) => draft.editor.code = code}>
    {#snippet action()}
      <button type="button" onclick={() => pick('editor', (path) => draft.editor.code = path)}>Browse…</button>
    {/snippet}
  </SettingsControl>
</section>
<section class="settings-card" aria-labelledby="search-limits-title">
  <div class="card-title"><h3 id="search-limits-title">Workspace search</h3></div>
  <details id="settings-search-tuning">
    <summary>Search limits</summary>
    <div class="field-grid details-content">
      {#each searchFields as [key, label, max, scale, hint] (key)}
        <SettingsControl id={`settings-search-${key}`} {label} {hint} type="number" min={1 / scale} max={max / scale}
          step={scale === 1 ? 1 : 'any'} required value={draft.search[key] / scale}
          change={(value) => draft.search[key] = value ? (scale === 1 ? Number(value) : Math.round(Number(value) * scale)) : NaN} />
      {/each}
    </div>
  </details>
</section>
<section class="settings-card" aria-labelledby="image-limit-title">
  <div class="card-title"><h3 id="image-limit-title">Images sent to agents</h3></div>
  <SettingsControl id="settings-image-edge" label="Maximum image edge (pixels)" type="number" min={1} max={8_192}
    value={draft.actions.ask?.imageMaxEdge} placeholder="2000" change={imageEdge} />
</section>
<section class="settings-card" aria-labelledby="config-source-title">
  <div class="card-title"><h3 id="config-source-title">Settings file</h3></div>
  <code class="config-path">{path}</code>
  <div class="card-actions">
    <button type="button" onclick={openFile}>Open settings file</button>
  </div>
</section>

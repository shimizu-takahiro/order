<script lang="ts">
  import Icon from './Icon.svelte';
  import SettingsControl from './SettingsControl.svelte';
  import { modifiers, shortcutParts, shortcutText } from './settings-model.ts';
  import { recordedShortcut, shortcutKeyLabel, shortcutKeys } from './settings-shortcuts.ts';

  let { id, label, value, change, optional = false }: {
    id: string;
    label: string;
    value: string;
    change: (shortcut: string) => void;
    optional?: boolean;
  } = $props();

  let recording = $state(false);
  let building = $state<string | null>(null);
  let problem = $state('');
  let parts = $derived(shortcutParts(building ?? value));
  let key = $derived(shortcutKeys.find((option) => option.toLowerCase() === parts.key.toLowerCase()) ?? parts.key);
  let display = $derived(key ? [...modifiers.filter((modifier) => parts.selected.has(modifier)), key] : []);

  function toggle(modifier: (typeof modifiers)[number], checked: boolean) {
    const selected = new Set(parts.selected);
    if (checked) selected.add(modifier);
    else selected.delete(modifier);
    building = shortcutText(key || 'Space', selected);
  }

  function record(event: KeyboardEvent) {
    if (!recording || event.isComposing || event.repeat || event.getModifierState('AltGraph')) return;
    const plain = !event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey;
    if (event.key === 'Tab' && !event.ctrlKey && !event.altKey && !event.metaKey) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.key === 'Escape' && plain) {
      recording = false;
      return;
    }
    if (['Control', 'Shift', 'Alt', 'Meta'].includes(event.key)) return;
    const chord = recordedShortcut(event);
    if (!chord) {
      problem = 'Choose a supported key, or use the shortcut builder.';
      return;
    }
    change(chord);
    building = null;
    recording = false;
  }
</script>

<section class="shortcut-field" aria-labelledby={id + '-label'}>
  <h4 id={id + '-label'}>{label}</h4>
  <div class="shortcut-controls">
    <output class="shortcut-chord" {id} aria-label={label + ' shortcut'} data-shortcut={building ?? value}>
      {#if display.length}
        {#each display as part, index}
          {#if index}<span class="sr-only"> plus </span>{/if}
          <kbd>{shortcutKeyLabel(part)}</kbd>
        {/each}
      {:else}<span>Off</span>{/if}
    </output>
    <button type="button" id={id + '-record'} aria-label={(recording ? 'Cancel recording for ' : 'Record shortcut for ') + label}
      aria-describedby={recording ? id + '-record-hint' : undefined}
      class="shortcut-record" onclick={() => { recording = !recording; problem = ''; }}
      onkeydown={record} onblur={() => recording = false}>
      <Icon name="keyboard" size={16} /> {recording ? 'Cancel' : 'Record'}
    </button>
  </div>
  {#if recording}
    <p class="field-hint" id={id + '-record-hint'} role="status">{problem || 'Press your shortcut. Esc cancels.'}</p>
  {/if}
  <details class="shortcut-builder" ontoggle={(event) => { if (!event.currentTarget.open) building = null; }}>
    <summary id={id + '-choose'}>Choose keys<span class="sr-only"> for {label}</span></summary>
    <fieldset>
      <legend>Modifiers</legend>
      <div class="modifiers">
        {#each modifiers as modifier (modifier)}
          <label class="check-label">
            <input type="checkbox" id={id + '-modifier-' + modifier.toLowerCase()} checked={parts.selected.has(modifier)}
              onchange={(event) => toggle(modifier, event.currentTarget.checked)} />
            {shortcutKeyLabel(modifier)}
          </label>
        {/each}
      </div>
    </fieldset>
    <SettingsControl id={id + '-key'} label="Key" size={5} options={[
      ...(!value ? [['', 'Choose a key'] as const] : []),
      ...(key && !shortcutKeys.includes(key) ? [[key, key] as const] : []),
      ...shortcutKeys.map((option) => [option, shortcutKeyLabel(option)] as const),
    ]} value={key} change={(key) => building = shortcutText(key, parts.selected)} />
    <div class="card-actions">
      <button type="button" id={id + '-use'} disabled={!building || building === value}
        onclick={() => { if (building) change(building); building = null; }}>Use shortcut</button>
      {#if optional}
        <button type="button" onclick={() => {
          building = null;
          change('');
          document.getElementById(id + '-key')?.focus();
        }} disabled={!value}>Turn off shortcut</button>
      {/if}
    </div>
  </details>
</section>

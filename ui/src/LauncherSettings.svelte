<script lang="ts">
  import { tick } from 'svelte';
  import Icon from './Icon.svelte';
  import SettingsControl from './SettingsControl.svelte';
  import ShortcutField from './ShortcutField.svelte';
  import { actionOptionKey, isBuiltin, moveItem, sameValue, usesFreeText } from './settings-model.ts';
  import type { ActionId, Appearance, Launcher, Settings, WireAction } from './types.ts';

  let { draft, catalog }: { draft: Settings; catalog: WireAction[] } = $props();
  let choices = $derived<{ id: ActionId; title: string; fallback: boolean }[]>([
    ...catalog.filter(isBuiltin).flatMap((action) => {
      const options = draft.actions[action.id.builtin];
      return options?.enabled === false ? [] : [{
        id: action.id, title: options?.title || action.title, fallback: Boolean(action.fallbackLabel),
      }];
    }),
    ...Object.entries(draft.commands).flatMap(([id, command]) => command?.enabled
      ? [{ id: { custom: id }, title: command.title || id, fallback: usesFreeText(command) }]
      : []),
  ]);
  let fallback = $derived(choices.filter((action) => action.fallback));
  let availablePins = $derived(choices.filter((action) => !draft.launcher.pinned.some((id) => sameValue(action.id, id))));
  let pin = $state('');
  let activePin = $derived(availablePins.find((choice) => actionOptionKey(choice.id) === pin)?.id);
  let defaultKey = $derived(actionOptionKey(draft.launcher.defaultAction));

  function pinTitle(id: ActionId) {
    return choices.find((option) => sameValue(option.id, id))?.title ?? ('builtin' in id ? id.builtin : id.custom);
  }

  async function reorder(index: number, id: ActionId, direction: -1 | 1) {
    const pins = draft.launcher.pinned;
    draft.launcher.pinned = moveItem(pins, index, direction);
    await tick();
    const key = actionOptionKey(id);
    const moved = document.getElementById(`settings-pin-${direction < 0 ? 'up' : 'down'}-${key}`) as HTMLButtonElement | null;
    (moved && !moved.disabled ? moved : document.getElementById(`settings-pin-${key}`))?.focus();
  }

  async function removePin(id: ActionId, index: number) {
    draft.launcher.pinned = draft.launcher.pinned.filter((pin) => !sameValue(pin, id));
    await tick();
    const next = draft.launcher.pinned[Math.min(index, draft.launcher.pinned.length - 1)];
    document.getElementById(next ? `settings-pin-remove-${actionOptionKey(next)}` : 'settings-add-pin')?.focus();
  }

  function addPin() {
    if (!activePin) return;
    draft.launcher.pinned.push(activePin);
    pin = '';
    document.getElementById('settings-add-pin')?.focus();
  }
</script>

<div class="section-title">
  <div>
    <h2 id="settings-panel-title" tabindex="-1">Launcher</h2>
    <p>Choose how Order opens and which commands appear first.</p>
  </div>
</div>

<section class="settings-card" aria-labelledby="shortcuts-title">
  <div class="card-title"><h3 id="shortcuts-title">Global shortcuts</h3></div>
  <div class="field-grid">
    <ShortcutField id="settings-launcher-hotkey" label="Open Order" value={draft.hotkeys.launcher}
      change={(value) => draft.hotkeys.launcher = value} />
    <ShortcutField id="settings-conversation-hotkey" label="Open conversation" value={draft.hotkeys.popup}
      change={(value) => draft.hotkeys.popup = value} optional />
  </div>
</section>

<section class="settings-card" aria-labelledby="home-command-title">
  <div class="card-title"><h3 id="home-command-title">Commands on open</h3></div>
  <SettingsControl id="settings-default-action" label="Default command" options={[
    ...(!fallback.some(({ id }) => sameValue(id, draft.launcher.defaultAction))
      ? [[defaultKey, pinTitle(draft.launcher.defaultAction)] as const] : []),
    ...fallback.map(({ id, title }) => [actionOptionKey(id), title] as const),
  ]} value={defaultKey} change={(key) => {
    const match = fallback.find(({ id }) => actionOptionKey(id) === key);
    if (match) draft.launcher.defaultAction = match.id;
  }}
    hint="Order uses this when the text doesn’t match a command." />
  <div class="pins">
    <h4>Pinned commands</h4>
    {#if draft.launcher.pinned.length}
      <ol class="pin-list">
        {#each draft.launcher.pinned as id, i (actionOptionKey(id))}
          {@const title = pinTitle(id)}
          {@const key = actionOptionKey(id)}
          <li>
            <span id={`settings-pin-${key}`} tabindex="-1" aria-label={`${title}, position ${i + 1}`}>{title}</span>
            <div class="pin-buttons">
              <button type="button" class="icon-button" id={`settings-pin-up-${key}`} disabled={i === 0} aria-label={`Move ${title} up`}
                title="Move up" data-pin-up={key} onclick={() => reorder(i, id, -1)}><Icon name="chevron-up" size={16} /></button>
              <button type="button" class="icon-button" id={`settings-pin-down-${key}`} disabled={i === draft.launcher.pinned.length - 1}
                aria-label={`Move ${title} down`} title="Move down" data-pin-down={key} onclick={() => reorder(i, id, 1)}><Icon name="chevron-down" size={16} /></button>
              <button type="button" class="icon-button" id={`settings-pin-remove-${key}`} aria-label={`Unpin ${title}`}
                title="Unpin" data-pin-remove={key} onclick={() => removePin(id, i)}><Icon name="close" size={16} /></button>
            </div>
          </li>
        {/each}
      </ol>
    {:else}
      <p class="field-hint">No pinned commands.</p>
    {/if}
    <SettingsControl id="settings-add-pin" label="Command to pin" options={[
      ['', availablePins.length ? 'Choose a command' : 'All commands pinned'],
      ...availablePins.map((action) => [actionOptionKey(action.id), action.title] as const),
    ]} value={activePin ? pin : ''} change={(value) => pin = value}>
      {#snippet action()}
        <button type="button" onclick={addPin} disabled={!activePin}>Pin command</button>
      {/snippet}
    </SettingsControl>
  </div>
</section>

<section class="settings-card" aria-labelledby="launcher-window-title">
  <div class="card-title"><h3 id="launcher-window-title">Window and drafts</h3></div>
  <div class="field-grid">
    <SettingsControl id="settings-monitor" label="Show on monitor" options={[
      ['activeWindow', 'Active window'], ['cursor', 'Mouse pointer'], ['primary', 'Primary monitor'],
    ]} value={draft.launcher.monitor} change={(value) => draft.launcher.monitor = value as Launcher['monitor']} />
    <SettingsControl id="settings-launcher-placement" label="Launcher position" options={[
      ['center', 'Centered'], ['custom', 'Custom vertical position'],
    ]} value={draft.launcher.top === 'center' ? 'center' : 'custom'}
      change={(value) => draft.launcher.top = value === 'center' ? 'center' : 0.5} />
    {#if draft.launcher.top !== 'center'}
      <SettingsControl id="settings-position" label="Vertical position (%)" type="number" min={0} max={100} step="any" required
        value={draft.launcher.top * 100} change={(value) => draft.launcher.top = value ? Number(value) / 100 : NaN}
        hint="0% is the top of the screen and 100% is the bottom." />
    {/if}
    <SettingsControl id="settings-blur" label="Hide when focus leaves" options={[
      ['whenEmpty', 'When the draft is empty'], ['always', 'Always'], ['never', 'Never'],
    ]} value={draft.launcher.hideOnBlur} change={(value) => draft.launcher.hideOnBlur = value as Launcher['hideOnBlur']} />
    <SettingsControl id="settings-draft-time" label="Keep drafts for (seconds)" type="number" min={0} max={0xffff_ffff} required
      value={draft.launcher.draftKeepSeconds} change={(value) => draft.launcher.draftKeepSeconds = value ? Number(value) : NaN} />
  </div>
  <label class="check-label">
    <input type="checkbox" bind:checked={draft.launcher.imeOffOnSummon} />
    Turn off the input method editor (IME) when Order opens
  </label>
</section>

<section class="settings-card" aria-labelledby="appearance-title">
  <div class="card-title"><h3 id="appearance-title">Appearance</h3></div>
  <div class="appearance-layout">
  <div class="appearance-controls">
  <SettingsControl id="settings-backdrop" label="Backdrop" options={[
    ['acrylic', 'Windows Acrylic'], ['acrylicAccent', 'Compatibility Acrylic'],
    ['clear', 'Clear glass (see through)'], ['none', 'Solid'],
  ]} value={draft.appearance.backdrop} change={(value) => draft.appearance.backdrop = value as Appearance['backdrop']}
    hint="Clear glass disables blur so background text stays sharp. Acrylic follows the Windows transparency setting." />
  <div class="settings-field tint-field">
    <div class="card-title">
      <label for="settings-tint-strength">Tint strength</label>
      <span aria-hidden="true">{draft.appearance.tintStrength === 0 ? '0% · Transparent' : draft.appearance.tintStrength === 100 ? '100% · Solid' : `${draft.appearance.tintStrength}%`}</span>
    </div>
    <input type="range" min="0" max="100" step="1" id="settings-tint-strength" value={draft.appearance.tintStrength}
      disabled={draft.appearance.backdrop === 'none'} aria-describedby="settings-tint-hint"
      aria-valuetext={`${draft.appearance.tintStrength}%`}
      oninput={(event) => draft.appearance.tintStrength = event.currentTarget.valueAsNumber} />
    <p class="field-hint" id="settings-tint-hint">0% is completely transparent; 100% is completely solid.</p>
  </div>
  <label class="check-label">
    <input id="settings-refraction" type="checkbox" bind:checked={draft.appearance.refraction}
      disabled={draft.appearance.backdrop === 'none'} />
    Glass edge highlights
  </label>
  </div>
  <div class="appearance-demo" aria-hidden="true"
    class:solid={draft.appearance.backdrop === 'none'}
    class:clear={draft.appearance.backdrop === 'clear'}
    style:--tint-level={draft.appearance.tintStrength / 100}>
    <div class="appearance-backdrop-text">
      <span>README.md — Workspace notes</span>
      <span>const config = loadVault(root);</span>
      <span>Background window text stays visible</span>
      <span>at low tint and in Clear glass mode.</span>
    </div>
    <div class="appearance-sample" class:refract={draft.appearance.refraction}>
      <div class="appearance-sample-field">
        <Icon name="search" size={15} />
        <span>Search actions…</span>
      </div>
      <div class="appearance-sample-list">
        <div class="appearance-sample-row active">
          <span class="sample-badge ask"><Icon name="ask" size={13} /></span>
          <span class="sample-title">Ask</span>
          <span class="sample-meta">a</span>
        </div>
        <div class="appearance-sample-row">
          <span class="sample-badge find"><Icon name="find" size={13} /></span>
          <span class="sample-title">Find</span>
          <span class="sample-meta">find</span>
        </div>
      </div>
      <div class="appearance-sample-foot">
        <span><Icon name="workspace" size={12} /> home</span>
        <span class="sample-key">↵</span>
      </div>
    </div>
  </div>
  </div>
</section>

<section class="settings-card" aria-labelledby="answer-popup-title">
  <div class="card-title"><h3 id="answer-popup-title">Answer popup</h3></div>
  <div class="field-grid">
    <SettingsControl id="settings-popup-corner" label="Position" options={[
      ['bottomRight', 'Bottom right'], ['bottomLeft', 'Bottom left'],
      ['topRight', 'Top right'], ['topLeft', 'Top left'],
    ]} value={draft.popup.corner} change={(value) => draft.popup.corner = value as Settings['popup']['corner']} />
    <SettingsControl id="settings-popup-time" label="Hide answer after (seconds)" type="number" min={0} max={86_400} required
      value={draft.popup.autoHideSeconds} change={(value) => draft.popup.autoHideSeconds = value ? Number(value) : NaN}
      hint="Use 0 to keep the answer visible." />
  </div>
</section>

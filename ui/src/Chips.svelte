<script lang="ts">
  import Icon from './Icon.svelte';
  import { tick } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import type { Attachment } from './types';
  let { items, remove, composer }: {
    items: Attachment[];
    remove: (id: string) => void;
    composer: () => void;
  } = $props();
  let strip = $state<HTMLDivElement>();
  let shortcutNavigation = false;
  let previewRequest = 0;
  let selected = $state.raw<Attachment | null>(null);
  let content = $state('');
  let problem = $state('');
  $effect(() => { if (selected && !items.some((chip) => chip.id === selected?.id)) selected = null; });
  export function focusChips(index = 0, shortcut = true) {
    shortcutNavigation = shortcut;
    strip?.querySelectorAll<HTMLButtonElement>('button.chip')[index]?.focus();
  }
  export function closePreview() {
    if (!selected) return false;
    selected = null;
    return true;
  }
  async function preview(chip: Attachment) {
    if (selected?.id === chip.id) {
      selected = null;
      return;
    }
    selected = chip;
    const request = ++previewRequest;
    content = chip.thumbnail ?? '';
    problem = '';
    try {
      const result = await invoke<string>('attachment_preview', { id: chip.id });
      if (selected?.id === chip.id && request === previewRequest) content = result;
    } catch (e) {
      if (selected?.id === chip.id && request === previewRequest) problem = String(e);
    }
  }
  async function removeAt(index: number) {
    const chip = items[index];
    if (!chip) return;
    if (selected?.id === chip.id) closePreview();
    remove(chip.id);
    await tick();
    if (items.length) focusChips(Math.min(index, items.length - 1), shortcutNavigation);
    else composer();
  }
  async function key(e: KeyboardEvent, i: number) {
    // Ctrl, Alt and Win combinations (Ctrl+Tab, Ctrl+Shift+Backspace) belong to the window.
    if (
      e.isComposing ||
      e.keyCode === 229 ||
      e.ctrlKey ||
      e.altKey ||
      e.metaKey ||
      !['ArrowLeft', 'ArrowRight', 'Backspace', 'Delete', 'Escape', 'Tab'].includes(e.key)
    )
      return;
    if (e.key === 'Tab' && (!shortcutNavigation || e.shiftKey || selected)) {
      shortcutNavigation = false;
      return;
    }
    e.stopPropagation();
    e.preventDefault();
    if (e.key === 'Escape') {
      if (!e.repeat && !closePreview()) composer();
      return;
    }
    if (e.key === 'Tab') {
      shortcutNavigation = false;
      composer();
      return;
    }
    if (e.key === 'Delete' || e.key === 'Backspace') {
      if (!e.repeat) await removeAt(i);
      return;
    }
    selected = null;
    focusChips((i + items.length + (e.key === 'ArrowRight' ? 1 : -1)) % items.length, shortcutNavigation);
  }
  function size(n: number) {
    return n < 1024
      ? n + ' B'
      : n < 1048576
        ? Math.ceil(n / 1024) + ' KB'
        : (n / 1048576).toFixed(1) + ' MB';
  }
</script>

{#if items.length}
  <div class="chips" bind:this={strip} role="group" aria-label="Attachments">
    {#each items as chip, i (chip.id)}
      <span class="chip-wrap">
        <button
          class="chip"
          title={chip.name}
          aria-expanded={selected?.id === chip.id}
          onkeydown={(e) => key(e, i)}
          onclick={(event) => {
            if (event.detail) shortcutNavigation = false;
            void preview(chip);
          }}
        >
          {#if chip.thumbnail}<img src={chip.thumbnail} alt="" />{:else}<span class="file-kind"
              >{chip.directory
                ? 'DIR'
                : chip.name.split('.').length > 1
                  ? chip.name.split('.').at(-1)?.slice(0, 4).toUpperCase()
                  : 'FILE'}</span
            >{/if}
          <span>{chip.name}</span>
        </button>
        <button class="chip-remove" aria-label={'Remove ' + chip.name} title={'Remove ' + chip.name}
          onclick={() => { shortcutNavigation = false; void removeAt(i); }}><Icon name="close" size={13} /></button>
      </span>
    {/each}
  </div>
{/if}
{#if selected}
  <!-- svelte-ignore a11y_no_noninteractive_tabindex (Allow keyboard scrolling.) -->
  <section class="attachment-preview" aria-label={'Preview of ' + selected.name} tabindex="0">
    <header>
      <strong>{selected.name}</strong>
      <small>{selected.directory ? 'Folder' : size(selected.size)}</small>
      <button class="close" aria-label="Close attachment preview" title="Close preview (Esc)"
        onclick={() => { closePreview(); composer(); }}><Icon name="close" size={13} /></button>
    </header>
    {#if problem}<span>{problem}</span>{:else if selected.thumbnail && content}<img
        src={content}
        alt={selected.name}
      />{:else}<pre>{content}</pre>{/if}
  </section>
{/if}

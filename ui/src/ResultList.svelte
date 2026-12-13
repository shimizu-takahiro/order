<script lang="ts">
  import Icon from './Icon.svelte';
  import Kbd from './Kbd.svelte';
  import { matchRanges } from './match.ts';
  import { optionId, type ResultRow } from './results.ts';

  let { id, label, heading, rows, selection, activate, actions = undefined, busy = false, loading = false, search = false, status = '', error = '', query = '' }: {
    id: string;
    label: string;
    heading: string;
    rows: readonly ResultRow[];
    selection: string | undefined;
    activate: (id: string) => void;
    actions?: (id: string) => void;
    busy?: boolean;
    loading?: boolean;
    search?: boolean;
    status?: string;
    error?: string;
    query?: string;
  } = $props();
  let list: HTMLElement;

  // An async snapshot can update model state before Svelte commits its options.
  export function canActivate(rowId: string, generation?: number) {
    const row = list?.ownerDocument.getElementById(optionId(id, rowId)!);
    return row instanceof HTMLButtonElement && list.contains(row) &&
      row.dataset.generation === generation?.toString() &&
      !row.disabled && !busy && !error;
  }

  export function scrollSelection() {
    list?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }
</script>

{#snippet highlighted(text: string)}
  {#each matchRanges(query, text) as part}{#if part.hit}<mark class="match-hit">{part.text}</mark>{:else}{part.text}{/if}{/each}
{/snippet}

<div class="results" class:search-results={search} bind:this={list}>
  <div class="section-name">{heading}</div>
  <div {id} role="listbox" aria-label={label} aria-busy={busy || loading}>
    {#each rows as row (row.id)}
      <div class="result-entry" class:has-actions={!!actions} role="presentation">
      <button
        id={optionId(id, row.id)}
        data-generation={row.generation}
        class="row"
        class:command={row.layout === 'command'}
        class:task={row.layout === 'task'}
        role="option"
        tabindex="-1"
        aria-selected={selection === row.id}
        disabled={row.disabled || busy || !!error}
        onmousedown={(event) => event.preventDefault()}
        oncontextmenu={(event) => {
          if (!actions || !canActivate(row.id, row.generation)) return;
          event.preventDefault();
          actions(row.id);
        }}
        onclick={() => { if (canActivate(row.id, row.generation)) activate(row.id); }}
      >
        {#if row.icon}
          <span class={'action-icon ' + (row.icon.className ?? '')}><Icon name={row.icon.name} size={16} /></span>
        {/if}
        {#if row.layout === 'search'}
          <span class="search-result" title={row.detail}>
            <span class="row-title">{@render highlighted(row.title)}</span>
            {#if row.detail}<span class="description">{row.detail}</span>{/if}
          </span>
        {:else}
          <span class:task-text={row.layout === 'task'} class:row-title={row.layout !== 'task'}>{@render highlighted(row.title)}</span>
          {#if row.detail}
            {#if row.layout === 'task'}<small>{row.detail}</small>
            {:else}<span class="description">{row.detail}</span>{/if}
          {/if}
        {/if}
        {#if row.alias}<span class="alias-hint" title={'Type ' + row.alias + ' followed by a space'}>{row.alias}</span>
        {:else if row.shortcut}<span class="row-shortcut"><Kbd chord={row.shortcut} /></span>{/if}
        {#if row.marked}<span class="visually-hidden">Current selection</span><span class="row-mark"><Icon name="tick" size={14} /></span>{/if}
      </button>
      {#if actions}
        <!-- The list controller's Ctrl+K opens the same actions for the active option. -->
        <button class="row-actions" tabindex="-1" title="Actions for this result (Ctrl+K)"
          aria-label={'Actions for ' + row.title} disabled={row.disabled || busy || !!error}
          onmousedown={(event) => event.preventDefault()} onclick={() => { if (canActivate(row.id, row.generation)) actions?.(row.id); }}>
          <Icon name="more" size={15} />
        </button>
      {/if}
      </div>
    {/each}
  </div>
  {#if status}<div class="no-results" role="status">{status}</div>{/if}
  {#if error}<div class="error" role="alert">{error}</div>{/if}
</div>

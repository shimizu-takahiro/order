<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import Icon from './Icon.svelte';
  import Kbd from './Kbd.svelte';
  import ResultList from './ResultList.svelte';
  import { applyPicker, filterPickerRows, loadPicker, type PickerMode, type PickerRow, type PickerScope } from './pickers';
  import { composing, keepSelection, listKey, moveSelection, optionId, selected, type Selection } from './results';
  import type { Catalog } from './types';

  let { kind, catalog, query = '', epoch, ready, close, selectApp = () => {}, openSettings = () => {} }: {
    kind: PickerMode;
    catalog: Catalog;
    query?: string;
    epoch: number;
    ready: boolean;
    close: () => void;
    selectApp?: (id: string, scope: PickerScope) => void;
    openSettings?: () => void;
  } = $props();

  const listId = 'picker-results';
  let items = $state.raw<PickerRow[]>([]);
  let selection = $state<Selection>();
  let field: HTMLInputElement;
  let list: ResultList;
  let busy = $state(false);
  let loading = $state(true);
  let loadError = $state('');
  let actionError = $state('');
  let active = $state(false);
  let ime = $state<'idle' | 'composing' | 'committing'>('idle');
  let generation = 0;
  let loaded: PickerScope | null = null;

  let filtered = $derived(filterPickerRows(items, query));
  let current = $derived(selected(filtered, selection));
  let label = $derived(kind === 'workspace' ? 'Workspaces' : kind === 'model' ? 'AI models'
    : kind === 'exec' ? 'Registered apps' : 'History');
  $effect(() => {
    if (!active || !ready) return;
    const scope = { kind, catalog, epoch };
    untrack(() => void load(scope.kind, scope.catalog, scope.epoch));
  });

  onMount(() => {
    active = true;
    field.focus();
    return () => {
      active = false;
    };
  });

  async function load(requestedKind: PickerMode, requestedCatalog: Catalog, requestedEpoch: number) {
    const request = ++generation;
    const { workspace, workspaceId, workspaceRevision } = requestedCatalog;
    if (requestedKind === 'model' && loaded?.workspaceRevision !== workspaceRevision) {
      items = [];
      selection = undefined;
    }
    loading = true;
    loadError = '';
    const currentRequest = () => active && ready && generation === request && epoch === requestedEpoch &&
      catalog === requestedCatalog;
    try {
      const next = await loadPicker(requestedKind, requestedCatalog);
      if (currentRequest()) {
        selection = keepSelection(filterPickerRows(items, query), filterPickerRows(next, query), selection);
        items = next;
        loaded = { workspace, workspaceId, workspaceRevision, epoch: requestedEpoch };
      }
    } catch (e) {
      if (currentRequest()) loadError = String(e);
    } finally {
      if (currentRequest()) loading = false;
    }
  }

  async function choose(id: string) {
    if (!ready || busy || loading || loadError || ime !== 'idle' || !list?.canActivate(id)) return;
    const scope = loaded;
    if (scope?.epoch !== epoch || scope.workspaceRevision !== catalog.workspaceRevision) return;
    const row = selected(filterPickerRows(items, query), id);
    if (!row) return;
    if (row.kind === 'exec') {
      selectApp(row.action, scope);
      return;
    }
    busy = true;
    actionError = '';
    try {
      const applied = await applyPicker(row, scope);
      if (active && epoch === scope.epoch) {
        if (applied && row.kind !== 'history') close();
        else field.focus();
      }
    } catch (e) {
      if (active && epoch === scope.epoch) actionError = String(e);
    } finally {
      if (active && epoch === scope.epoch) busy = false;
    }
  }

  /** Focus can temporarily leave the filter when a native dialog opens. */
  function stray(e: KeyboardEvent) {
    if (e.target === field || !active) return;
    if (e.key === 'Escape' || !(e.target instanceof HTMLElement) || e.target === document.body) key(e);
  }
  function key(e: KeyboardEvent) {
    if (composing(e) || ime !== 'idle' || e.altKey || e.metaKey) return;
    const intent = listKey(e);
    if (!intent) return;
    e.preventDefault();
    if (intent === 'dismiss') {
      e.stopPropagation();
      if (!busy) close();
    } else if (intent === 'activate') {
      if (current) void choose(current.id);
    } else if (intent === 'next' || intent === 'previous') {
      if (!ready || busy || loading || loadError) return;
      selection = moveSelection(filtered, selection, intent === 'next' ? 1 : -1);
      void tick().then(() => list?.scrollSelection());
    }
  }

  function onInput() {
    if (query === field.value) return;
    query = field.value;
    selection = undefined;
    actionError = '';
  }
  function endComposition() {
    ime = 'committing';
    setTimeout(() => { if (ime === 'committing') ime = 'idle'; }, 0);
  }
</script>

<svelte:window onkeydown={stray} />
<div class="composer picker-field">
  <span class="lead"><Icon name={kind === 'history' ? 'history' : kind === 'workspace' ? 'workspace' : kind === 'exec' ? 'exec' : 'ask'} size={21} /></span>
  <input
    bind:this={field}
    value={query}
    role="combobox"
    aria-autocomplete="list"
    aria-expanded="true"
    aria-label={label}
    aria-controls={listId}
    aria-activedescendant={optionId(listId, current?.id)}
    placeholder={'Filter ' + label.toLowerCase() + '…'}
    readonly={busy}
    oninput={onInput}
    onkeydown={key}
    oncompositionstart={() => (ime = 'composing')}
    oncompositionend={endComposition}
  />
</div>
<ResultList
  bind:this={list}
  id={listId}
  {label}
  heading={label + (kind === 'model' ? ' · ' + catalog.workspace : '')}
  rows={filtered}
  selection={current?.id}
  activate={choose}
  busy={!ready || loading || busy}
  status={loading ? 'Loading…' : !filtered.length && !loadError
    ? kind === 'history' && !items.length ? 'No saved conversations'
      : kind === 'exec' && !items.length ? '' : 'No matches'
    : ''}
  error={loadError}
  {query}
/>
{#if ready && kind === 'exec' && !loading && !items.length && !loadError}
  <div class="empty-registry">
    <span role="status">No registered apps. Add an app under Commands in Settings.</span>
  </div>
{/if}
{#if actionError}<div class="error" role="alert">{actionError}</div>{/if}
<footer class="picker-footer">
  <button onclick={close} disabled={busy}><Icon name="back" size={14} /> Back <Kbd chord="Esc" /></button>
  {#if ready && kind === 'exec' && !loading && !items.length && !loadError}
    <button class="surface-action" onclick={openSettings}>Open Settings <Icon name="open" size={14} /></button>
  {:else}
    <button class="surface-action" disabled={!ready || loading || busy || !!loadError || !current || !!current.disabled}
      onmousedown={(event) => event.preventDefault()} onclick={() => current && void choose(current.id)}>
      {kind === 'history' ? 'Open conversation' : kind === 'exec' ? 'Select app' : 'Switch'} <Kbd chord="Enter" />
    </button>
  {/if}
</footer>

<style>
  .empty-registry {
    padding: var(--space-4) var(--space-16) var(--space-12);
    color: var(--text-secondary);
  }
</style>

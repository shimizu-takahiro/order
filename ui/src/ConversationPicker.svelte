<script lang="ts">
  import { tick, untrack } from 'svelte';
  import Icon from './Icon.svelte';
  import ResultList from './ResultList.svelte';
  import { fuzzy } from './match';
  import {
    conversationRows,
    keepConversationSelection,
    type ConversationRow,
    type ConversationSnapshot,
  } from './conversations';
  import { composing, listKey, moveSelection, optionId, selected, type Selection } from './results';

  let { snapshot, busy, open, close }: {
    snapshot: ConversationSnapshot | null;
    busy: boolean;
    open: (row: ConversationRow) => void;
    close: () => void;
  } = $props();

  const listId = 'conversation-picker';
  let field = $state<HTMLInputElement>();
  let list = $state<ResultList>();
  let query = $state('');
  let rows = $state.raw<ConversationRow[]>();
  let selection = $state<Selection>();
  let ime = $state<'idle' | 'composing' | 'committing'>('idle');

  $effect(() => {
    const next = snapshot;
    if (next) untrack(() => refresh(next));
  });
  let current = $derived(selected(rows ?? [], selection));

  export function focus() {
    field?.focus({ preventScroll: true });
  }

  function refresh(next: ConversationSnapshot) {
    const filter = query.trim().toLowerCase();
    const options = conversationRows(next).filter((row) =>
      fuzzy(filter, [row.title, row.detail].join(' ')) !== null);
    selection = keepConversationSelection(rows, options, selection);
    rows = options;
  }

  function choose(id: string) {
    if (ime !== 'idle' || busy || !snapshot || !list?.canActivate(id)) return;
    const row = selected(rows ?? [], id);
    if (row) open(row);
  }

  function key(e: KeyboardEvent) {
    if (composing(e) || ime !== 'idle') return;
    const intent = listKey(e);
    if (!intent) return;
    e.preventDefault();
    e.stopPropagation();
    if (intent === 'dismiss') close();
    else if (intent === 'activate' && current) choose(current.id);
    else if ((intent === 'next' || intent === 'previous') && rows && !busy) {
      selection = moveSelection(rows, selection, intent === 'next' ? 1 : -1);
      void tick().then(() => list?.scrollSelection());
    }
  }
</script>

<div class="composer picker-field">
  <span class="lead"><Icon name="ask" size={21} /></span>
  <input
    bind:this={field}
    value={query}
    role="combobox"
    aria-autocomplete="list"
    aria-expanded="true"
    aria-label="Conversations"
    aria-controls={listId}
    aria-activedescendant={optionId(listId, current?.id)}
    placeholder="Filter conversations and pending requests…"
    readonly={busy}
    oninput={(e) => {
      query = e.currentTarget.value;
      rows = undefined;
      selection = undefined;
      if (snapshot) refresh(snapshot);
    }}
    onkeydown={key}
    oncompositionstart={() => (ime = 'composing')}
    oncompositionend={() => {
      ime = 'committing';
      setTimeout(() => { if (ime === 'committing') ime = 'idle'; }, 0);
    }}
  />
</div>
<ResultList
  bind:this={list}
  id={listId}
  label="Conversation threads and pending requests"
  heading="Conversations"
  rows={rows ?? []}
  selection={current?.id}
  activate={choose}
  {busy}
  loading={!snapshot}
  status={!snapshot ? 'Loading…' : rows?.length ? '' : query ? 'No matches' : 'No open conversations'}
/>
<footer class="picker-footer">
  <button onclick={close}><Icon name="back" size={14} /> Back <kbd>Esc</kbd></button>
  <button class="surface-action" disabled={busy || !snapshot || !current}
    onmousedown={(event) => event.preventDefault()} onclick={() => current && choose(current.id)}>
    {current?.request ? 'View request' : 'Open conversation'} <Icon name="enter" size={14} />
  </button>
</footer>

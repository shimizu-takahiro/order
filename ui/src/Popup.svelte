<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { invoke } from '@tauri-apps/api/core';
  import { getCurrentWindow } from '@tauri-apps/api/window';
  import Notice from './Notice.svelte';
  import Icon from './Icon.svelte';
  import PopupTurn from './PopupTurn.svelte';
  import PopupInput from './PopupInput.svelte';
  import type { ConversationThread } from './conversations';
  import { ignoreControlActivation } from './activation';
  import type { ChatSnapshot } from './types';
  import {
    activeTurn,
    applyEvents,
    elapsed,
    finished,
    mergeTurns,
    turnStatus,
    type Thread,
    type ThreadEvent,
  } from './chat';

  type Snapshot = Omit<ChatSnapshot, 'thread'> & { thread: Thread | null };
  /** Ask only for what changed: finished turns already shown come back as IDs. */
  async function fetchSnapshot(): Promise<Snapshot> {
    // After a missed change the popup's own turns may be stale: send them all.
    const have = stale ? [] : finished(view.thread?.turns);
    stale = false;
    const wire = await invoke<ChatSnapshot>('chat_snapshot', { have, haveSeq: view.seq });
    if (!wire.thread) return { ...wire, thread: null };
    const turns = mergeTurns(view.thread?.turns ?? [], wire.thread.turns);
    if (turns) return { ...wire, thread: { ...wire.thread, turns } };
    return invoke<Snapshot>('chat_snapshot', { have: [] });
  }
  let view = $state.raw<Snapshot>({ visible: false, thread: null, index: 0, count: 0, seq: 0, visibility: null, writerError: null });
  let surface = $state<HTMLDivElement>();
  let headerEl = $state<HTMLElement>();
  let feed = $state<HTMLDivElement>();
  let transcriptInner = $state<HTMLDivElement>();
  let footerEl = $state<HTMLDivElement>();
  let problem = $state('');
  let copyStatus = $state('');
  let focusThread: string | undefined;
  let reading = false;
  let again = false;
  let pinned = true;
  let lastPaint = '';
  let escapeArmed = false;
  let thread = $derived(view.thread);
  let last = $derived(thread?.turns.at(-1));
  let running = $derived(activeTurn(last?.status));
  let needsAttention = $derived(!!(last?.approvals.length || last?.forms?.length));
  let statusKind = $derived(
    needsAttention ? 'attention'
      : last?.status === 'failed' || last?.status === 'interrupted' ? 'error'
      : running ? 'working'
      : last?.status === 'complete' ? 'done' : 'idle',
  );
  let input = $state.raw<PopupInput>();
  let inputActive = $state(false);
  let activeRequest = $derived(input?.requestInView());
  $effect(() => { if (inputActive) void settle(); });
  let conversation = $derived<ConversationThread | undefined>(thread && last ? {
    id: thread.id, title: thread.provider, workspace: thread.workspace, provider: thread.provider,
    model: thread.model, turn: last.id, status: last.status, savable: null,
    pending: [...last.approvals.map((request) => ({ ...request, kind: 'permission' as const })),
      ...(last.forms ?? []).map((request) => ({ ...request, kind: 'form' as const }))],
  } : undefined);

  function syncHeight() {
    if (!view.visible || !thread || !surface || !headerEl || !transcriptInner || !footerEl) return;
    const noticeHeight = surface.querySelector<HTMLElement>('.notice')?.offsetHeight ?? 0;
    const extras = [...surface.querySelectorAll<HTMLElement>(':scope > .save-status, :scope > .chat-error')]
      .reduce((sum, el) => sum + el.offsetHeight, 0);
    // Transcript vertical padding (24px) + shell border (2px) + subtle breathing room
    const contentHeight = headerEl.offsetHeight + transcriptInner.offsetHeight + 26 + footerEl.offsetHeight + noticeHeight + extras;
    const target = Math.ceil(Math.max(160, contentHeight));
    void invoke('resize_popup', { height: target }).catch(() => {});
  }

  $effect(() => {
    if (!view.visible || !thread || !transcriptInner || !footerEl) return;
    const observer = new ResizeObserver(() => syncHeight());
    observer.observe(transcriptInner);
    observer.observe(footerEl);
    syncHeight();
    return () => observer.disconnect();
  });

  async function refresh() {
    again = true;
    if (reading) return;
    reading = true;
    try {
      while (again) {
        again = false;
        const next = await fetchSnapshot();
        const id = next.thread?.id;
        if (id !== view.thread?.id) {
          pinned = true;
          problem = '';
          copyStatus = '';
        }
        view = next;
        await settle();
        const key = id + ':' + next.thread?.turns.at(-1)?.id;
        if (id && lastPaint !== key) {
          lastPaint = key;
          await invoke('chat_rendered', { id });
        }
      }
    } catch (e) {
      problem = String(e);
    } finally {
      reading = false;
    }
    drain();
  }
  /** Streamed changes, applied in `seq` order between snapshots. */
  let queued: ThreadEvent[] = [],
    stale = false;
  function drain() {
    if (reading || !queued.length) return;
    const events = queued;
    queued = [];
    const r = applyEvents(view.thread, view.seq, events);
    if (r.thread !== view.thread) view = { ...view, thread: r.thread, seq: r.seq };
    if (r.resync) {
      stale = true;
      void refresh();
    }
    else void settle();
  }
  async function settle() {
    await tick();
    syncHeight();
    focusTranscript();
    if (feed && pinned && !window.getSelection()?.toString()) feed.scrollTop = feed.scrollHeight;
  }
  function focusTranscript() {
    if (!focusThread || !view.visible || view.thread?.id !== focusThread || !feed) return;
    focusThread = undefined;
    feed.focus({ preventScroll: true });
  }
  function received(ev: ThreadEvent) {
    if (queued.length >= 512) {
      queued = [];
      stale = true;
      void refresh();
    }
    queued.push(ev);
    // Coalesce a burst of events into one update.
    if (queued.length === 1) queueMicrotask(drain);
  }
  /** Ticks while a turn runs, for the live elapsed time. */
  let now = $state(Date.now());
  $effect(() => {
    if (!running) return;
    now = Date.now();
    const clock = setInterval(() => (now = Date.now()), 100);
    return () => clearInterval(clock);
  });

  onMount(() => {
    const clean: UnlistenFn[] = [];
    let closed = false;
    async function init() {
      const listeners = await Promise.all([
        listen('chat-changed', () => void refresh()),
        listen<string>('order-popup-focus', ({ payload }) => {
          focusThread = payload;
          void settle();
        }),
        listen<ThreadEvent>('thread-event', (e) => received(e.payload)),
        listen('chat-resync', () => {
          stale = true;
          void refresh();
        }),
      ]);
      if (closed) {
        listeners.forEach((f) => f());
        return;
      }
      clean.push(...listeners);
      await refresh();
    }
    void init().catch((e) => (problem = String(e)));
    return () => {
      closed = true;
      clean.forEach((f) => f());
    };
  });
  async function command(cmd: string, args: Record<string, unknown> = {}) {
    try {
      problem = '';
      await invoke(cmd, args);
    } catch (e) {
      problem = String(e);
    }
  }
  let copyTimer: ReturnType<typeof setTimeout> | undefined;
  async function copy(text: string | null | undefined, done: string, missing: string) {
    if (!text) {
      problem = missing;
      return;
    }
    try {
      await navigator.clipboard.writeText(text);
      problem = '';
      copyStatus = done;
      clearTimeout(copyTimer);
      copyTimer = setTimeout(() => (copyStatus = ''), 1800);
    } catch (e) {
      problem = String(e);
    }
  }
  /** Ctrl+C without a selection copies the latest answer as Markdown. */
  function copyAnswer() {
    void invoke<string | null>('chat_last_answer')
      .then((md) => copy(md, 'Answer copied', 'No answer to copy yet'))
      .catch((e) => (problem = String(e)));
  }
  function transcriptSelection() {
    const selection = window.getSelection();
    if (selection && feed?.contains(selection.anchorNode) && feed.contains(selection.focusNode))
      return selection.toString();
    return '';
  }
  function copyVisibleText() {
    const selected = transcriptSelection();
    if (selected) void copy(selected, 'Selection copied', 'No text selected');
    else copyAnswer();
  }
  function copyCode() {
    const blocks = feed?.querySelectorAll('.answer pre');
    void copy(blocks?.[blocks.length - 1]?.textContent, 'Code copied', 'No code block to copy');
  }
  function dragHeader(e: MouseEvent) {
    if (e.button !== 0) return;
    if (e.target instanceof Element && e.target.closest('button')) return;
    void getCurrentWindow().startDragging().catch((err) => (problem = String(err)));
  }
  function key(e: KeyboardEvent) {
    if (input?.key(e)) return;
    if (e.defaultPrevented || ignoreControlActivation(e) || !thread || e.isComposing || e.keyCode === 229 || e.metaKey || e.altKey) return;
    const k = e.key.toLowerCase();
    if (k === 'escape' && !e.ctrlKey) {
      if (!e.repeat) escapeArmed = true;
    } else if (e.ctrlKey && k === 'a' && e.target === feed) {
      if (!e.repeat && feed) window.getSelection()?.selectAllChildren(feed);
    } else if (e.ctrlKey && k === 'c') {
      if (e.shiftKey) {
        if (!e.repeat) copyCode();
      } else {
        if (window.getSelection()?.toString()) return;
        if (!e.repeat) copyAnswer();
      }
    } else return;
    e.preventDefault();
  }
  function click(e: MouseEvent) {
    if (!(e.target instanceof Element)) return;
    const button = e.target.closest<HTMLButtonElement>('.code-block .copy');
    if (button) {
      const code = button.closest('.code-block')?.querySelector('pre')?.textContent;
      if (code)
        void navigator.clipboard
          .writeText(code)
          .then(() => {
            button.textContent = 'Copied';
            setTimeout(() => (button.textContent = 'Copy code'), 1200);
          })
          .catch((e) => (problem = String(e)));
      return;
    }
    const link = e.target.closest<HTMLAnchorElement>('.answer a');
    if (link) {
      e.preventDefault();
      void command('chat_open_link', { url: link.href });
    }
  }
</script>

<svelte:window
  onkeydown={key}
  onkeyup={(e) => {
    if (e.key === 'Escape' && escapeArmed) {
      escapeArmed = false;
      if (!e.isComposing) void command('chat_hide');
    }
  }}
  onblur={() => { escapeArmed = false; focusThread = undefined; }}
  onfocus={focusTranscript}
  onclick={click}
/>
<div bind:this={surface} class:chat-surface={view.visible && thread}>
  <Notice />
  {#if view.visible && thread && last}
    <!-- svelte-ignore a11y_no_static_element_interactions (Dragging the popup header matches desktop window chrome.) -->
    <header class="chat-head" bind:this={headerEl} onmousedown={dragHeader}>
      <div class="chat-identity">
        <span class="chat-avatar" data-status={statusKind}><Icon name="ask" size={14} /></span>
        <strong>{thread.provider}</strong>
        <span class="chat-meta-pill">{thread.workspace}</span>
        {#if thread.model}<span class="model-name" title={thread.model}>{thread.model}</span>{/if}
      </div>
      {#if view.count > 1}<span class="chat-position">{view.index + 1} / {view.count}</span>{/if}
      <div class="chat-head-controls">
        <button
          class="head-move"
          title="Drag header to move. Press Enter, then use arrow keys."
          aria-label="Move popup"
          onmousedown={(e) => {
            if (e.button === 0) void getCurrentWindow().startDragging().catch((e) => (problem = String(e)));
          }}
          onclick={(e) => { if (!e.detail) void command('move_surface'); }}><Icon name="move" size={14} /></button
        >
        <button aria-label="Hide conversation" title="Hide (Esc)" onclick={() => command('chat_hide')}
          ><Icon name="close" size={15} /></button
        >
      </div>
    </header>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (Keyboard users must be able to scroll the transcript.) -->
    <div
      class="transcript"
      role="region"
      aria-label="Conversation transcript"
      tabindex="0"
      bind:this={feed}
      onscroll={({ currentTarget }) => {
        pinned = currentTarget.scrollHeight - currentTarget.clientHeight - currentTarget.scrollTop < 45;
      }}
    >
      <div class="transcript-inner" bind:this={transcriptInner}>
        {#each thread.turns as turn (turn.id)}
          <PopupTurn {turn} provider={thread.provider} activeRequest={turn.id === last.id ? activeRequest : undefined} />
        {/each}
      </div>
    </div>
    {#if copyStatus}<div class="save-status" role="status">{copyStatus}</div>{/if}
    <div class="popup-footer" bind:this={footerEl}>
      <div class="chat-state">
        <span class="chat-status-line">
          <span class="status-indicator" data-status={statusKind} aria-hidden="true"></span>
          <span class:shimmer-text={running && !needsAttention}>
            {last.approvals.length
              ? 'Needs approval'
              : last.forms?.length ? 'Awaiting answers' : turnStatus(last.status)}
          </span>
          <span class="chat-elapsed">· {elapsed((last.ended ?? now) - last.started)}</span>
        </span>
        <div class="chat-state-actions">
          <button onmousedown={(e) => e.preventDefault()} onclick={copyVisibleText} title="Copy answer (Ctrl+C)">
            <Icon name="copy" size={13} /> Copy
          </button>
          <button onmousedown={(e) => e.preventDefault()} onclick={() => { input?.close(false); void command('chat_return_to_bar', { id: thread?.id, visibility: view.visibility }); }} title="Continue in launcher bar">
            <Icon name="terminal" size={13} /> Return to bar
          </button>
        </div>
      </div>
      <PopupInput bind:this={input} thread={conversation} visibility={view.visibility}
        bind:active={inputActive} restored={() => feed?.focus({ preventScroll: true })} />
    </div>
    {#if view.writerError}<div class="chat-error" role="alert">{view.writerError}</div>{/if}
    {#if problem}<div class="chat-error" role="alert">{problem}</div>{/if}
  {/if}
</div>

<style>
  .popup-footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    border-top: var(--border-width) solid var(--glass-hairline);
    background-color: var(--chrome-layer);
  }
  .chat-state { flex: 1; }
  .popup-footer :global(.popup-input), .popup-footer :global(.chat-error) { flex: 1 0 100%; }
</style>

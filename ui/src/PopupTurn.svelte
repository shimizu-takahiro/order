<script lang="ts">
  import Icon from './Icon.svelte';
  import { activeTurn, restoredNote, type Turn } from './chat';

  let { turn, provider, activeRequest }: { turn: Turn; provider: string; activeRequest?: string } = $props();
  let long = $state(false);
  let opened = $state(false);
  let waitingForText = $derived(activeTurn(turn.status) && !turn.answer.blocks.length && !turn.answer.tail);

  function clamped(node: HTMLElement) {
    const check = () => {
      if (node.scrollHeight > node.clientHeight + 1) long = true;
    };
    const watch = new ResizeObserver(check);
    watch.observe(node);
    check();
    return { destroy: () => watch.disconnect() };
  }
</script>

<article data-turn={turn.id} data-status={turn.status}>
  <!-- .question keeps whitespace (pre-wrap): no text between these tags. -->
  <div class="question"
    >{#if turn.text}<div class="question-text" class:open={opened} use:clamped
        >{turn.text}</div
      >{#if long}<button
          class="more"
          aria-expanded={!!opened}
          onclick={() => (opened = !opened)}
          >{opened ? 'Less' : 'More'}<Icon name={opened ? 'chevron-up' : 'chevron-down'} size={13} /></button
        >{/if}{/if}{#if turn.attachments.length}<div class="question-files"
        >{#each turn.attachments as item}<span class="chat-file"
            >{#if item.thumbnail}<img alt="" src={item.thumbnail} />{:else}<Icon name="attach" size={12} />{/if}<span>{item.name}</span></span
          >{/each}</div
      >{/if}</div
  >
  {#if turn.restored}<div class="restored-note">
      {restoredNote(provider, turn.restored)}
    </div>{/if}
  {#if turn.thought}<details class="activity">
      <summary><span class="activity-chevron"><Icon name="chevron-right" size={13} /></span><span class="activity-title">Thinking</span></summary>
      <!-- svelte-ignore a11y_no_noninteractive_tabindex (Allow keyboard scrolling.) -->
      <pre tabindex="0">{turn.thought}</pre>
    </details>{/if}
  {#each turn.tools as t}<details class="activity">
      <summary>
        <span class="activity-chevron"><Icon name="chevron-right" size={13} /></span>
        <span class="activity-title">{t.title || 'Tool call'}</span>
        <span class="activity-badge" data-tool-status={t.status || 'requested'}>{t.status || 'requested'}</span>
      </summary>
      {#if t.detail}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex (Allow keyboard scrolling.) -->
        <pre tabindex="0">{t.detail}</pre>
      {/if}
    </details>{/each}
  {#if waitingForText}
    <div class="thinking-placeholder" aria-hidden="true">
      <span class="status-indicator" data-status="working"></span>
      <span class="shimmer-text">Thinking…</span>
    </div>
  {:else}
    <div class="answer">
      {#each turn.answer.blocks as block}<div>{@html block}</div>{/each}{#if turn.answer.tail}<div
        >
          {@html turn.answer.tail}
        </div>{/if}
    </div>
  {/if}
  {#each turn.decisions as d}<div class="tool-decision">{d.title} · {d.label}</div>{/each}
  {#each turn.approvals.filter((req) => req.id !== activeRequest) as req (req.id)}
    <section class="approval" data-pending-request={req.id}>
      <div class="approval-head"><Icon name="warning" size={15} /><strong>{req.tool.title || 'Permission requested'}</strong></div>
      {#each req.tool.paths as path}<div class="tool-path">{path}</div>{/each}{#if req.tool.detail}
        <!-- svelte-ignore a11y_no_noninteractive_tabindex (Allow keyboard scrolling.) -->
        <pre tabindex="0">{req.tool.detail}</pre>
      {/if}
    </section>{/each}
  {#each (turn.forms ?? []).filter((req) => req.id !== activeRequest) as req (req.id)}
    <section class="approval" data-pending-request={req.id}>
      <div class="approval-head"><Icon name="prompt" size={15} /><strong>{req.form.title || 'Question'}</strong></div>
      {#if req.form.message !== req.form.title}<div>{req.form.message}</div>{/if}
    </section>
  {/each}
  {#if turn.error}<div class="chat-error" role="alert">{turn.error}</div>{/if}
  {#if turn.status === 'cancelled'}<div class="turn-stopped">Stopped</div>{/if}
</article>

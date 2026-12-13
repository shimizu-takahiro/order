<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { listen } from '@tauri-apps/api/event';
  import { invoke } from '@tauri-apps/api/core';
  import type { Notice } from './types';
  import Icon from './Icon.svelte';
  let notice = $state<Notice | null>(null);
  async function render(next: Notice | null) {
    if (!next || (notice && next.id <= notice.id)) return;
    notice = next;
    await tick();
    await invoke('notice_rendered', { id: next.id });
  }
  onMount(() => {
    const ready = listen<Notice>('order-notice', (e) => void render(e.payload));
    const expired = listen<number>('notice-expired', (e) => {
      if (notice?.id === e.payload) notice = null;
    });
    void ready.then(async () => render(await invoke<Notice | null>('current_notice')));
    return () => {
      void ready.then((f) => f());
      void expired.then((f) => f());
    };
  });
</script>

{#if notice}
  <aside class="notice" class:warning={notice.warning} aria-label="Order notice">
    <span class="notice-icon"><Icon name={notice.warning ? 'warning' : 'tick'} size={19} /></span>
    <span class="notice-text" role="status" title={notice.text}>{notice.text}</span>
    <button
      class="close"
      aria-label="Dismiss notice"
      onclick={() => invoke('dismiss_notice', { id: notice?.id })}
      ><Icon name="close" size={15} /></button
    >
  </aside>
{/if}

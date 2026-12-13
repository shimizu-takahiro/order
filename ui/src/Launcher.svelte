<script lang="ts">
  import { onMount } from 'svelte';
  import { invoke } from '@tauri-apps/api/core';
  import Chooser from './Chooser.svelte';
  import CommandPanel from './CommandPanel.svelte';
  import ConversationBar from './ConversationBar.svelte';
  import Icon from './Icon.svelte';
  import LauncherComposer from './LauncherComposer.svelte';
  import LauncherDraftDetails from './LauncherDraftDetails.svelte';
  import LauncherFeedback from './LauncherFeedback.svelte';
  import LauncherFooter from './LauncherFooter.svelte';
  import LauncherResults from './LauncherResults.svelte';
  import { LauncherController } from './launcher-controller.svelte.ts';
  import { provideLauncher } from './launcher-context';

  const launcher = new LauncherController();
  provideLauncher(launcher);
  const { draft, effects, elements, execution, input, navigation, session, view } = launcher;
  let dropFormat = $state<'files' | 'web'>();
  const dropLabel = $derived.by(() => {
    if (!session.dragOver || !dropFormat || navigation.mode) return;
    if (navigation.conversation) {
      return navigation.conversation.kind === 'reply' ? 'Drop to add to reply' : undefined;
    }
    if (draft.m.panel || effects.busy || execution.launching || input.picking) return;
    if (dropFormat === 'web' && view.action?.input === 'open') return 'Drop to open a link';
    if (view.acceptsAttachments) return dropFormat === 'files' ? 'Drop files to attach' : 'Drop to add to draft';
  });

  function dragOver(event: DragEvent) {
    const data = event.dataTransfer;
    const wasOver = session.dragOver && !!dropFormat;
    event.preventDefault();
    session.dragOver = true;
    dropFormat = data?.types.includes('text/uri-list') ? 'web' : data?.types.includes('Files') ? 'files'
      : data?.types.some((type) => type === 'text/html' || type === 'text/plain') ? 'web' : undefined;
    if (data) data.dropEffect = 'copy';
    if (!wasOver && dropFormat) reportDrag('entered');
  }

  function reportDrag(phase: 'entered' | 'left' | 'dropped') {
    if (session.visible) void invoke('presenter_drag', { epoch: session.epoch, phase }).catch(() => {});
  }

  onMount(session.mount);
  $effect(session.updateFeeds);
</script>

<svelte:window
  onkeydown={(event) => input.key(event)}
  onkeyup={(event) => input.key(event, true)}
  onfocus={session.onFocus}
  onblur={() => session.onBlur()}
  onpointerdown={session.dragStart}
  onpointermove={session.dragMove}
  onpointerup={() => (session.clicked = null)}
  ondblclick={session.doubleClick}
  ondragenter={dragOver}
  ondragleave={(event) => {
    if (!event.relatedTarget) {
      if (session.dragOver && dropFormat) reportDrag('left');
      session.dragOver = false;
      dropFormat = undefined;
      if (!document.hasFocus()) session.onBlur();
    }
  }}
  ondragover={dragOver}
  ondrop={(event) => {
    if (session.dragOver && dropFormat) reportDrag('dropped');
    input.drop(event);
  }}
  onpaste={input.paste}
/>

{#snippet pendingRequests()}
  {#if navigation.requestCount}
    <button class="pending-indicator" onmousedown={(event) => event.preventDefault()} onclick={navigation.listPending}>
      {navigation.requestCount} pending {navigation.requestCount === 1 ? 'request' : 'requests'}
    </button>
  {/if}
{/snippet}

<main bind:this={elements.surface} class="shell" class:dim={session.dim} class:drop-ready={!!dropLabel} aria-label="Order launcher">
  {#if navigation.mode && draft.catalog}
    <Chooser kind={navigation.mode} catalog={draft.catalog} query={navigation.initialFilter} epoch={session.epoch} ready={session.pickerReady}
      close={navigation.closePicker} selectApp={navigation.selectApp} openSettings={navigation.registerApp} />
  {/if}
  <ConversationBar bind:this={navigation.conversationBar} epoch={session.epoch} visible={session.visible}
    mode={navigation.conversation} draftKeepSeconds={draft.catalog?.draftKeepSeconds ?? 120}
    changeMode={navigation.changeConversation} report={navigation.reportConversations} />
  {#if navigation.mode || navigation.conversation?.kind === 'reply' || navigation.conversation?.kind === 'request'}
    {@render pendingRequests()}
  {/if}
  <div class="launcher-content" class:concealed={!!navigation.mode || !!navigation.conversation}>
    <LauncherComposer />
    {#if draft.m.panel}
      <CommandPanel />
    {:else}
      <LauncherDraftDetails />
      <LauncherResults />
    {/if}
    <LauncherFeedback />
    {@render pendingRequests()}
    <LauncherFooter />
  </div>
  <div class="drop-prompt" aria-hidden="true">
    <span><Icon name={dropFormat === 'files' ? 'attach' : 'url'} size={18} />{dropLabel}</span>
  </div>
</main>

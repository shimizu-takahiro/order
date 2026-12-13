<script lang="ts">
  import ElicitationReview from './ElicitationReview.svelte';
  import Kbd from './Kbd.svelte';
  import { requestTitle, type liveRequest } from './conversations';
  import { initialAnswers, type ElicitationAnswer, type FormValues } from './elicitation';

  let { pending, values, change, respond, busy, form = $bindable(), heading = $bindable() }: {
    pending: ReturnType<typeof liveRequest>;
    values: FormValues | undefined;
    change: (values: FormValues) => void;
    respond: (answer: ElicitationAnswer | string | null) => void;
    busy: boolean;
    form?: ElicitationReview;
    heading?: HTMLElement;
  } = $props();
</script>

{#if pending?.request.kind === 'form'}
  <ElicitationReview bind:this={form} form={pending.request.form}
    values={values ?? initialAnswers(pending.request.form.fields)} {change} {busy} {respond} />
{:else if pending?.request.kind === 'permission'}
  <section class="approval conversation-approval" aria-label="Permission request">
    <h3 tabindex="-1" bind:this={heading}>{requestTitle(pending.request)}</h3>
    {#each pending.request.tool.paths as path}<div class="tool-path">{path}</div>{/each}
    {#if pending.request.tool.detail}<pre>{pending.request.tool.detail}</pre>{/if}
    <div class="conversation-actions">
      {#each pending.request.options as option (option.id)}
        <button class:surface-action={option.kind === 'allow_once'} disabled={busy} onclick={() => respond(option.id)}>{option.name}
          {#if option.kind === 'allow_once'}<Kbd chord="Alt A" />
          {:else if option.kind === 'allow_always'}<Kbd chord="Alt Shift A" />
          {:else if option.kind === 'reject_once'}<Kbd chord="Alt D" />{/if}
        </button>
      {/each}
      <button disabled={busy} onclick={() => respond(null)}>Decline</button>
    </div>
  </section>
{:else}
  <p class="conversation-expired" tabindex="-1" bind:this={heading}>This request is no longer pending.</p>
{/if}

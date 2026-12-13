<script lang="ts">
  import type { PageReview } from './note-draft';

  let { review, include, keepLink }: {
    review: PageReview;
    include: () => void;
    keepLink: () => void;
  } = $props();
</script>

<section class="note-review draft-detail" aria-label="Page text review" aria-busy={review.kind === 'loading'}>
  {#if review.kind === 'loading'}
    <div role="status">Fetching page text…</div>
  {:else if review.kind === 'failed'}
    <div role="alert">Could not include page text. {review.error}</div>
  {:else}
    <div class="page-source" title={review.page.source}>{review.page.source}</div>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (Allow keyboard users to scroll the excerpt.) -->
    <pre tabindex="0" aria-label="Page text">{review.page.text}</pre>
  {/if}
  <div class="draft-detail-actions">
    {#if review.kind === 'ready'}
      <button onmousedown={(event) => event.preventDefault()} onclick={include}>Include excerpt</button>
    {/if}
    <button onmousedown={(event) => event.preventDefault()} onclick={keepLink}>Keep link only</button>
  </div>
</section>

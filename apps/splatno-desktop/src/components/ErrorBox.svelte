<script lang="ts">
  // A command error in words, with every field issue listed.
  import { errorMessage, issueMessage } from "../lib/i18n/index.svelte";
  import type { CommandError } from "../lib/types";

  let { error, title }: { error: CommandError | null; title?: string } = $props();
</script>

{#if error}
  <div class="error" role="alert">
    <p class="error-text">{title ?? errorMessage(error)}</p>
    {#if error.issues.length > 0}
      <ul>
        {#each error.issues as issue, i (i)}
          <li>{issueMessage(issue)}</li>
        {/each}
      </ul>
    {/if}
  </div>
{/if}

<style>
  .error {
    border: 1px solid var(--negative);
    border-radius: var(--radius-lg);
    padding: var(--space-3) var(--space-4);
    background: var(--negative-subtle);
  }
  ul {
    margin: var(--space-1) 0 0;
    padding-left: var(--space-4);
  }
</style>

<script lang="ts">
  // Invoice status as text, coloured only for paid, overdue and pending.
  import { i18n } from "../lib/i18n/index.svelte";
  import type { InvoiceStatus } from "../lib/types";

  let { status, overdue = false }: { status: InvoiceStatus; overdue?: boolean } = $props();

  const tone = $derived(
    overdue ? "negative" : status === "paid" ? "positive" : status === "draft" ? "muted" : "plain",
  );
  const text = $derived(overdue ? i18n.m.status.overdue : i18n.m.status[status]);
</script>

<span class="status {tone}">{text}</span>

<style>
  .status {
    white-space: nowrap;
  }
  .positive {
    color: var(--positive);
  }
  .negative {
    color: var(--negative);
    font-weight: var(--weight-bold);
  }
  .muted {
    color: var(--text-muted);
  }
</style>

<script lang="ts">
  // Invoice status as a pill: a dot and the text, so colour is never the
  // only signal. Tinted for paid (green), overdue (red) and issued (accent).
  import { i18n } from "../lib/i18n/index.svelte";
  import type { InvoiceStatus } from "../lib/types";

  let { status, overdue = false }: { status: InvoiceStatus; overdue?: boolean } = $props();

  const tone = $derived(
    overdue ? "negative" : status === "paid" ? "positive" : status === "draft" ? "muted" : "plain",
  );
  const text = $derived(overdue ? i18n.m.status.overdue : i18n.m.status[status]);
</script>

<span class="status {tone}"><span class="dot" aria-hidden="true"></span>{text}</span>

<style>
  .status {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    height: 24px;
    padding: 0 var(--space-2);
    border-radius: 12px;
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    white-space: nowrap;
    background: var(--surface-subtle);
    color: var(--text);
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 3px;
    background: currentColor;
  }
  .positive {
    background: var(--positive-subtle);
    color: var(--positive);
  }
  .negative {
    background: var(--negative-subtle);
    color: var(--negative);
  }
  .muted {
    color: var(--text-muted);
  }
  .plain {
    background: var(--accent-subtle);
    color: var(--accent);
  }
</style>

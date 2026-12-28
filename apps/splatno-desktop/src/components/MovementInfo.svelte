<script lang="ts">
  // One bank movement. Names and messages are written by strangers: they
  // are shown as plain text, isolated so their direction cannot reorder the
  // text around them.
  import { date, money } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import type { MovementView } from "../lib/types";

  let { movement }: { movement: MovementView } = $props();

  const m = $derived(i18n.m.payments);
  const details = $derived(
    [
      { label: m.vs, value: movement.variable_symbol },
      { label: m.account, value: movement.counter_account },
      { label: m.message, value: movement.message },
      { label: m.note, value: movement.user_note },
      { label: m.reference, value: movement.payer_reference },
      { label: m.kindText, value: movement.kind_text },
    ].filter((detail) => detail.value),
  );
</script>

<div class="movement">
  <div class="head">
    <strong class="name"><bdi>{movement.counter_name ?? m.unknownPayer}</bdi></strong>
    <strong class="amount">{money(movement.amount, movement.currency)}</strong>
  </div>
  <p class="details">
    <span>{m.bookedOn} {date(movement.booked_on)}</span>
    {#each details as detail (detail.label)}
      <span>{detail.label}: <bdi>{detail.value}</bdi></span>
    {/each}
  </p>
</div>

<style>
  .movement {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    min-width: 0;
  }
  .head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: var(--space-4);
  }
  .name {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .amount {
    white-space: nowrap;
  }
  .details {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-4);
    font-size: var(--size-caption);
    color: var(--text-muted);
  }
  .details span {
    min-width: 0;
    overflow-wrap: anywhere;
  }
</style>

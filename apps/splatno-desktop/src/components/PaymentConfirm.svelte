<script lang="ts">
  // The second step for matches that are not certain. It shows both amounts
  // and says that a confirmation is permanent.
  import { date, money } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import type { InvoiceCandidate, MovementView } from "../lib/types";

  let {
    movement,
    candidate,
    busy,
    onconfirm,
    oncancel,
  }: {
    movement: MovementView;
    candidate: InvoiceCandidate;
    busy: boolean;
    onconfirm: () => void;
    oncancel: () => void;
  } = $props();

  let panel: HTMLDivElement | undefined = $state();

  const m = $derived(i18n.m.payments);
  const title = $derived(m.confirmTitle(candidate.number));
  const alreadyPaid = $derived(candidate.status === "paid");
  /** What does not fit. An open invoice becomes paid as a whole, whatever
   *  amount came; a paid one only gets a payment that may not be its own. */
  const mismatch = $derived.by(() => {
    if (alreadyPaid) {
      const fits =
        movement.currency === candidate.currency && movement.amount === candidate.total;
      return fits ? null : m.mismatch.linked;
    }
    if (movement.currency !== candidate.currency) return m.mismatch.currency;
    if (movement.amount < candidate.total) return m.mismatch.less;
    if (movement.amount > candidate.total) return m.mismatch.more;
    return null;
  });

  // Bring the question to keyboard and screen reader users, but not the
  // focus to the button: confirming stays a separate, deliberate step.
  const opener = document.activeElement;
  $effect(() => {
    panel?.focus();
  });

  function cancel(): void {
    oncancel();
    if (opener instanceof HTMLElement) opener.focus();
  }

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === "Escape" && !busy) {
      event.stopPropagation();
      cancel();
    }
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div
  class="confirm"
  role="group"
  aria-label={title}
  tabindex="-1"
  bind:this={panel}
  {onkeydown}
>
  <p><strong>{title}</strong></p>
  <p>
    {m.amounts(
      money(movement.amount, movement.currency),
      money(candidate.total, candidate.currency),
    )}
  </p>
  {#if mismatch}<p class="warning"><strong>{mismatch}</strong></p>{/if}
  <p class="warning">
    {alreadyPaid ? m.willBeLinked : m.willBePaid(date(movement.booked_on))}
  </p>
  <div class="row">
    <button class="primary" disabled={busy} onclick={onconfirm}>
      {mismatch && !alreadyPaid ? m.confirmAnyway : m.confirmYes}
    </button>
    <button disabled={busy} onclick={cancel}>{i18n.m.common.cancel}</button>
  </div>
</div>

<style>
  .confirm {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-4);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius);
  }
  .row {
    display: flex;
    gap: var(--space-3);
  }
  .warning {
    color: var(--warning);
  }
</style>

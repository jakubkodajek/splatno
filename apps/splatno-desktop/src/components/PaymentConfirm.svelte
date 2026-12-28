<script lang="ts">
  // The second step for matches that are not certain. It shows both amounts
  // and says that a confirmation is permanent.
  import { paidOn, restAfter, showsRest } from "../lib/bank";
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
  /** Core refuses it: amounts in two currencies cannot be added up. */
  const otherCurrency = $derived(movement.currency !== candidate.currency);
  const rest = $derived(alreadyPaid ? 0 : restAfter(movement, candidate));
  /** What does not fit. */
  const mismatch = $derived.by(() => {
    if (otherCurrency) return m.mismatch.currency;
    if (movement.amount === candidate.expected) return null;
    if (alreadyPaid) return m.mismatch.linked;
    return rest > 0 ? m.mismatch.less : m.mismatch.more;
  });
  const paidText = $derived(money(movement.amount, movement.currency));
  const totalText = $derived(money(candidate.total, candidate.currency));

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
    {showsRest(candidate)
      ? m.amountsRest(paidText, totalText, money(candidate.outstanding, candidate.currency))
      : m.amounts(paidText, totalText)}
  </p>
  {#if mismatch}<p class="warning"><strong>{mismatch}</strong></p>{/if}
  {#if !otherCurrency}
    <p class="warning">
      {alreadyPaid
        ? m.willBeLinked
        : rest > 0
          ? m.willBePartlyPaid(money(rest, candidate.currency))
          : m.willBePaid(date(paidOn(movement, candidate)))}
    </p>
  {/if}
  <div class="row">
    {#if !otherCurrency}
      <button class="primary" disabled={busy} onclick={onconfirm}>
        {rest > 0
          ? m.confirmPart
          : mismatch && !alreadyPaid
            ? m.confirmAnyway
            : m.confirmYes}
      </button>
    {/if}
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

<script lang="ts">
  // Payments with the invoices they may belong to: the dashboard, the
  // Platby screen and the invoice detail. Core decides how well a pair
  // fits; an unambiguous one is confirmed with one click, any other opens
  // PaymentConfirm first. A confirmation cannot be taken back.
  import { tick, type Snippet } from "svelte";
  import AssignInvoice from "./AssignInvoice.svelte";
  import ErrorBox from "./ErrorBox.svelte";
  import MovementInfo from "./MovementInfo.svelte";
  import PaymentConfirm from "./PaymentConfirm.svelte";
  import { api } from "../lib/api";
  import { confirmedNotice, paidOn, showsRest } from "../lib/bank";
  import { date, money } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import { router } from "../lib/router.svelte";
  import type {
    CommandError,
    InvoiceCandidate,
    MatchKind,
    MovementView,
    PaymentSuggestion,
    Uuid,
  } from "../lib/types";

  let {
    title,
    suggestions,
    onchanged,
    emptyText,
    currentInvoice,
    assignable = false,
    footer,
  }: {
    title: string;
    suggestions: PaymentSuggestion[];
    /** Reloads the data after a change and after a refused one. */
    onchanged: () => Promise<void>;
    /** Without it, an empty list draws nothing. */
    emptyText?: string;
    /** The invoice whose detail this is: no link to it. */
    currentInvoice?: Uuid;
    /** Offer to pick another invoice by hand (Platby only). */
    assignable?: boolean;
    footer?: Snippet;
  } = $props();

  let busy = $state(false);
  /** The pair whose confirmation is open, as `pairKey`. */
  let confirming = $state<string | null>(null);
  /** The payment being assigned by hand to another invoice. */
  let assigning = $state<number | null>(null);
  let error = $state<CommandError | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  let errorFor = $state<number | null>(null);
  let notice = $state<string | null>(null);
  let status: HTMLParagraphElement | undefined = $state();

  const uid = $props.id();
  const m = $derived(i18n.m.payments);
  const visible = $derived(
    suggestions.length > 0 ||
      emptyText !== undefined ||
      footer !== undefined ||
      notice !== null ||
      error !== null,
  );
  /** The failed movement may be gone after the reload. */
  const errorInList = $derived(suggestions.some((s) => s.movement.id === errorFor));

  const pairKey = (movement: MovementView, candidate: InvoiceCandidate) =>
    `${movement.id}:${candidate.invoice_id}`;
  const oneClick = (kind: MatchKind) => kind === "exact" || kind === "already_paid";

  async function run(movementId: number, action: () => Promise<string>): Promise<void> {
    if (busy) return;
    busy = true;
    notice = null;
    error = null;
    try {
      notice = await action();
    } catch (e) {
      error = e as CommandError;
      errorFor = movementId;
    }
    // Also after a refusal: the open panel shows a match that may have changed.
    confirming = null;
    assigning = null;
    await onchanged();
    busy = false;
    // The pressed button is gone or was disabled: put the focus on the result.
    await tick();
    if (error) errorBox?.focus();
    else status?.focus();
  }

  const confirm = (movement: MovementView, candidate: InvoiceCandidate) =>
    run(movement.id, async () => {
      await api.confirmBankPayment(movement.id, candidate);
      return confirmedNotice(movement, candidate);
    });

  const reject = (movement: MovementView, candidate: InvoiceCandidate) =>
    run(movement.id, async () => {
      await api.rejectBankMatch(movement.id, candidate.invoice_id);
      return m.rejected(candidate.number);
    });

  const dismiss = (movement: MovementView) =>
    run(movement.id, async () => {
      await api.setBankMovementsDismissed([movement.id], true);
      return m.dismissedNotice(1);
    });

  function onConfirmClick(
    event: MouseEvent,
    movement: MovementView,
    candidate: InvoiceCandidate,
  ): void {
    // The second half of a double click could hit the row that moved up.
    if (event.detail > 1) return;
    const key = pairKey(movement, candidate);
    assigning = null;
    if (oneClick(candidate.kind)) confirm(movement, candidate);
    else confirming = confirming === key ? null : key;
  }

  function what(movement: MovementView, candidate: InvoiceCandidate): string {
    return `${m.invoice(candidate.number)}, ${money(movement.amount, movement.currency)}`;
  }
</script>

{#if visible}
  <section class="card">
    <h2>{title}</h2>
    <p class="status" role="status" tabindex="-1" bind:this={status}>{notice ?? ""}</p>
    {#if !errorInList}<ErrorBox {error} bind:this={errorBox} />{/if}
    {#if suggestions.length === 0 && emptyText}
      <p class="muted">{emptyText}</p>
    {/if}
    {#if suggestions.length > 0}
      <ul>
        {#each suggestions as { movement, candidates } (movement.id)}
          <li>
            <MovementInfo {movement} />
            {#each candidates as candidate (candidate.invoice_id)}
              {@const key = pairKey(movement, candidate)}
              <div class="candidate">
                <div class="facts">
                  <p>
                    {#if candidate.invoice_id === currentInvoice}
                      <strong>{m.invoice(candidate.number)}</strong>
                    {:else}
                      <button
                        class="link"
                        onclick={() => router.go({ name: "invoice", id: candidate.invoice_id })}
                      >
                        {m.invoice(candidate.number)}
                      </button>
                    {/if}
                    <span>{candidate.customer_name}</span>
                    <span class="nowrap">{money(candidate.total, candidate.currency)}</span>
                    {#if showsRest(candidate)}
                      <span class="muted nowrap">
                        {i18n.m.owed.restOf(money(candidate.outstanding, candidate.currency))}
                      </span>
                    {/if}
                    {#if candidate.due_date}
                      <span class="muted nowrap">{m.due(date(candidate.due_date))}</span>
                    {/if}
                  </p>
                  <p class="hint">
                    <strong class={oneClick(candidate.kind) ? "positive" : "warning"}>
                      {m.kind[candidate.kind]}
                    </strong>
                    {m.kindHint[candidate.kind]}
                    {#each candidate.reasons as reason (reason)}{" "}{m.reason[reason]}{/each}
                  </p>
                  {#if oneClick(candidate.kind)}
                    <p class="small" id="{uid}-{key}">
                      {candidate.kind === "exact"
                        ? m.finalPaid(date(paidOn(movement, candidate)))
                        : m.finalLinked}
                    </p>
                  {/if}
                </div>
                <div class="actions">
                  <button
                    class:primary={candidate.kind === "exact"}
                    disabled={busy}
                    aria-expanded={oneClick(candidate.kind) ? undefined : confirming === key}
                    aria-describedby={oneClick(candidate.kind) ? `${uid}-${key}` : undefined}
                    aria-label={m.actionFor(
                      candidate.kind === "exact"
                        ? m.confirm
                        : candidate.kind === "already_paid"
                          ? m.link
                          : m.review,
                      what(movement, candidate),
                    )}
                    onclick={(event) => onConfirmClick(event, movement, candidate)}
                  >
                    {candidate.kind === "exact"
                      ? m.confirm
                      : candidate.kind === "already_paid"
                        ? m.link
                        : m.review}
                  </button>
                  <button
                    disabled={busy}
                    aria-label={m.actionFor(m.reject, what(movement, candidate))}
                    onclick={() => reject(movement, candidate)}
                  >
                    {m.reject}
                  </button>
                </div>
              </div>
              {#if confirming === key}
                <PaymentConfirm
                  {movement}
                  {candidate}
                  {busy}
                  onconfirm={() => confirm(movement, candidate)}
                  oncancel={() => (confirming = null)}
                />
              {/if}
            {/each}
            {#if errorFor === movement.id}<ErrorBox {error} bind:this={errorBox} />{/if}
            <div class="actions">
              {#if assignable}
                <button
                  class="link small"
                  disabled={busy}
                  aria-expanded={assigning === movement.id}
                  aria-label={m.actionFor(m.assignOther, movement.counter_name ?? m.unknownPayer)}
                  onclick={() => {
                    confirming = null;
                    assigning = assigning === movement.id ? null : movement.id;
                  }}
                >
                  {m.assignOther}
                </button>
              {/if}
              <button
                class="link small"
                disabled={busy}
                title={m.dismissHint}
                aria-label={m.actionFor(m.dismiss, movement.counter_name ?? m.unknownPayer)}
                onclick={() => dismiss(movement)}
              >
                {m.dismiss}
              </button>
            </div>
            {#if assigning === movement.id}
              <AssignInvoice
                {movement}
                {busy}
                onconfirm={(invoice) => confirm(movement, invoice)}
                oncancel={() => (assigning = null)}
              />
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {@render footer?.()}
  </section>
{/if}

<style>
  .status {
    color: var(--positive);
  }
  .status:empty {
    /* Kept in the page, so that a later text is announced. */
    margin-top: calc(-1 * var(--space-4));
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4) 0;
    border-top: 1px solid var(--border);
  }
  li:last-child {
    padding-bottom: 0;
  }
  .candidate {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius);
    background: var(--surface-subtle);
  }
  .facts {
    flex: 1 1 320px;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .facts p:first-child {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-3);
    overflow-wrap: anywhere;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-4);
  }
  .small {
    font-size: var(--size-caption);
  }
  .nowrap {
    white-space: nowrap;
  }
  .positive {
    color: var(--positive);
  }
  .warning {
    color: var(--warning);
  }
</style>

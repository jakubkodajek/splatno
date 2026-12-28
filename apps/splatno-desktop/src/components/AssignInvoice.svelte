<script lang="ts">
  // Choosing the invoice for a payment by hand. Always asks a second time.
  import ErrorBox from "./ErrorBox.svelte";
  import PaymentConfirm from "./PaymentConfirm.svelte";
  import { api } from "../lib/api";
  import { showsRest } from "../lib/bank";
  import { date, money } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import type { CommandError, InvoiceCandidate, MovementView } from "../lib/types";

  let {
    movement,
    busy,
    onconfirm,
    oncancel,
  }: {
    movement: MovementView;
    busy: boolean;
    onconfirm: (candidate: InvoiceCandidate) => void;
    oncancel: () => void;
  } = $props();

  let invoices = $state<InvoiceCandidate[] | null>(null);
  let error = $state<CommandError | null>(null);
  let query = $state("");
  let picked = $state<InvoiceCandidate | null>(null);
  let search: HTMLInputElement | undefined = $state();

  const m = $derived(i18n.m.payments);
  const matches = $derived(
    (invoices ?? []).filter((invoice) =>
      `${invoice.number} ${invoice.customer_name}`
        .toLocaleLowerCase()
        .includes(query.trim().toLocaleLowerCase()),
    ),
  );

  $effect(() => {
    api
      .assignableInvoices(movement.id)
      .then((list) => (invoices = list))
      .catch((e: CommandError) => (error = e));
  });

  const opener = document.activeElement;
  $effect(() => {
    search?.focus();
  });

  function cancel(): void {
    oncancel();
    if (opener instanceof HTMLElement) opener.focus();
  }

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === "Escape" && !busy) cancel();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="assign" role="group" aria-label={m.assignTitle} {onkeydown}>
  <h3>{m.assignTitle}</h3>
  <ErrorBox {error} />
  {#if invoices === null}
    {#if !error}<p class="muted">{i18n.m.common.loading}</p>{/if}
  {:else if invoices.length === 0}
    <p class="muted">{m.noInvoices}</p>
  {:else}
    <label class="field">
      {m.assignSearch}
      <input type="search" bind:this={search} bind:value={query} />
    </label>
    <div class="list">
      <table>
        <tbody>
          {#each matches as invoice (invoice.invoice_id)}
            <tr>
              <td class="mono">{invoice.number}</td>
              <td>{invoice.customer_name}</td>
              <td class="muted">
                {i18n.m.status[invoice.status]}{#if invoice.due_date}, {m.due(
                    date(invoice.due_date),
                  )}{/if}
              </td>
              <td class="num">
                {money(invoice.total, invoice.currency)}
                {#if showsRest(invoice)}
                  <div class="muted small">
                    {i18n.m.owed.restOf(money(invoice.outstanding, invoice.currency))}
                  </div>
                {/if}
              </td>
              <td class="num">
                <button
                  disabled={busy}
                  aria-expanded={picked?.invoice_id === invoice.invoice_id}
                  aria-label={m.actionFor(m.pick, m.invoice(invoice.number))}
                  onclick={() => (picked = invoice)}
                >
                  {m.pick}
                </button>
              </td>
            </tr>
          {:else}
            <tr><td class="muted">{i18n.m.invoices.empty}</td></tr>
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
  {#if picked}
    {@const candidate = picked}
    {#key candidate.invoice_id}
      <PaymentConfirm
        {movement}
        {candidate}
        {busy}
        onconfirm={() => onconfirm(candidate)}
        oncancel={() => (picked = null)}
      />
    {/key}
  {:else}
    <div><button disabled={busy} onclick={cancel}>{i18n.m.common.cancel}</button></div>
  {/if}
</div>

<style>
  .assign {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .list {
    max-height: 320px;
    overflow: auto;
    border: 1px solid var(--border);
    border-radius: var(--radius);
  }
  table {
    border: 0;
    border-radius: 0;
  }
  input {
    max-width: 320px;
  }
</style>

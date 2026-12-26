<script lang="ts">
  // Platby: incoming bank payments. Suggestions to confirm, payments no
  // rule could place (assigned by hand or hidden) and those the bank
  // reversed after they were confirmed.
  import AssignInvoice from "../components/AssignInvoice.svelte";
  import ErrorBox from "../components/ErrorBox.svelte";
  import MovementInfo from "../components/MovementInfo.svelte";
  import PaymentSuggestions from "../components/PaymentSuggestions.svelte";
  import { tick } from "svelte";
  import { api } from "../lib/api";
  import { date } from "../lib/format";
  import { errorMessage, i18n } from "../lib/i18n/index.svelte";
  import { refresh } from "../lib/refresh.svelte";
  import { router } from "../lib/router.svelte";
  import type {
    BankOverview,
    CommandError,
    ConnectionView,
    InvoiceCandidate,
    MovementView,
  } from "../lib/types";

  /** Core's cap on unmatched and hidden payments (service/bank.rs). */
  const LIST_LIMIT = 200;

  let data = $state<BankOverview | null>(null);
  let connections = $state<ConnectionView[]>([]);
  let loadError = $state<CommandError | null>(null);
  let error = $state<CommandError | null>(null);
  let errorFor = $state<number | null>(null);
  let notice = $state<string | null>(null);
  let assigning = $state<number | null>(null);
  let busy = $state(false);
  let status: HTMLParagraphElement | undefined = $state();

  const m = $derived(i18n.m.payments);
  const connected = $derived(connections.filter((c) => c.provider === "fio"));
  const errorInList = $derived(data?.unmatched.some((u) => u.movement.id === errorFor) ?? false);

  async function load(): Promise<void> {
    try {
      [data, connections] = await Promise.all([api.bankOverview(), api.bankConnections()]);
      loadError = null;
    } catch (e) {
      loadError = e as CommandError;
    }
  }

  $effect(() => {
    void refresh.tick;
    load();
  });

  async function run(movementId: number | null, action: () => Promise<string>): Promise<void> {
    if (busy) return;
    busy = true;
    notice = null;
    error = null;
    try {
      notice = await action();
      assigning = null;
    } catch (e) {
      error = e as CommandError;
      errorFor = movementId;
    }
    await load();
    busy = false;
    if (notice) {
      await tick();
      status?.focus();
    }
  }

  const assign = (movement: MovementView, invoice: InvoiceCandidate) =>
    run(movement.id, async () => {
      await api.confirmBankPayment(movement.id, invoice.invoice_id, invoice.kind);
      return m.confirmed(invoice.number);
    });

  const hide = (ids: number[]) =>
    run(ids.length === 1 ? (ids[0] ?? null) : null, async () => {
      await api.setBankMovementsDismissed(ids, true);
      return m.dismissedNotice(ids.length);
    });

  const restore = (id: number) =>
    run(null, async () => {
      await api.setBankMovementsDismissed([id], false);
      return m.restored;
    });

  const payer = (movement: MovementView) => movement.counter_name ?? m.unknownPayer;
</script>

<div class="screen">
  <div class="screen-header">
    <h1>{m.title}</h1>
    {#if data?.connected}
      <button onclick={() => router.go({ name: "settings", section: "bank" })}>
        {m.openSettings}
      </button>
    {/if}
  </div>
  <ErrorBox error={loadError} />

  {#if !data}
    {#if !loadError}<p class="muted">{i18n.m.common.loading}</p>{/if}
  {:else}
    {#if !data.connected}
      <section>
        <p>{m.notConnected}</p>
        <div>
          <button
            class="primary"
            onclick={() => router.go({ name: "settings", section: "bank" })}
          >
            {m.connect}
          </button>
        </div>
      </section>
    {/if}
    {#each connected as account (account.bank_account_id)}
      <p class="hint">
        {account.synced_to
          ? m.accountState(account.label, date(account.synced_to))
          : m.accountNever(account.label)}
        {#if account.last_error}
          <span class="error-text">
            {errorMessage({ code: account.last_error, issues: [] })}
          </span>
        {/if}
      </p>
    {/each}

    {#if data.reversed_payments.length > 0}
      <section>
        <h2>{m.reversed}</h2>
        <p class="warning">{m.reversedNote}</p>
        <ul>
          {#each data.reversed_payments as item (item.movement.id)}
            <li>
              <MovementInfo movement={item.movement} />
              <div>
                <button
                  class="link"
                  onclick={() => router.go({ name: "invoice", id: item.invoice_id })}
                >
                  {m.invoice(item.number)}
                </button>
              </div>
            </li>
          {/each}
        </ul>
      </section>
    {/if}

    {#if data.connected || data.suggestions.length > 0}
      <PaymentSuggestions
        title={m.suggestions}
        suggestions={data.suggestions}
        emptyText={m.noSuggestions}
        onchanged={load}
      />
    {/if}

    <p class="positive" role="status" tabindex="-1" bind:this={status}>{notice ?? ""}</p>
    {#if !errorInList}<ErrorBox {error} />{/if}

    {#if data.connected || data.unmatched.length > 0}
      <section>
        <div class="section-head">
          <h2>{m.unmatched}</h2>
          {#if data.unmatched.length > 1}
            <button
              disabled={busy}
              onclick={() => hide((data?.unmatched ?? []).map((u) => u.movement.id))}
            >
              {m.dismissAll}
            </button>
          {/if}
        </div>
        {#if data.unmatched.length === 0}
          <p class="muted">{m.noUnmatched}</p>
        {:else}
          <p class="hint">
            {m.dismissHint}
            {#if data.unmatched.length >= LIST_LIMIT}{m.limited(LIST_LIMIT)}{/if}
          </p>
          <ul>
            {#each data.unmatched as item (item.movement.id)}
              {@const movement = item.movement}
              <li>
                <MovementInfo {movement} />
                {#if item.reversed}
                  <p class="warning small">{m.isReversed}</p>
                {:else if item.vs_invoice}
                  <p class="hint">
                    {m.vsInvoice(item.vs_invoice.number, i18n.m.status[item.vs_invoice.status])}
                  </p>
                {/if}
                <div class="row">
                  {#if !item.reversed}
                    <button
                      disabled={busy}
                      aria-expanded={assigning === movement.id}
                      aria-label={m.actionFor(m.assign, payer(movement))}
                      onclick={() => (assigning = assigning === movement.id ? null : movement.id)}
                    >
                      {m.assign}
                    </button>
                  {/if}
                  <button
                    disabled={busy}
                    aria-label={m.actionFor(m.dismiss, payer(movement))}
                    onclick={() => hide([movement.id])}
                  >
                    {m.dismiss}
                  </button>
                </div>
                {#if assigning === movement.id}
                  <AssignInvoice
                    {movement}
                    {busy}
                    onconfirm={(invoice) => assign(movement, invoice)}
                    oncancel={() => (assigning = null)}
                  />
                {/if}
                {#if errorFor === movement.id}<ErrorBox {error} />{/if}
              </li>
            {/each}
          </ul>
        {/if}
      </section>
    {/if}

    {#if data.dismissed.length > 0}
      <section>
        <details>
          <summary>{m.dismissed(data.dismissed.length)}</summary>
          {#if data.dismissed.length >= LIST_LIMIT}
            <p class="hint">{m.limited(LIST_LIMIT)}</p>
          {/if}
          <ul>
            {#each data.dismissed as movement (movement.id)}
              <li>
                <MovementInfo {movement} />
                <div>
                  <button
                    disabled={busy}
                    aria-label={m.actionFor(m.restore, payer(movement))}
                    onclick={() => restore(movement.id)}
                  >
                    {m.restore}
                  </button>
                </div>
              </li>
            {/each}
          </ul>
        </details>
      </section>
    {/if}
  {/if}
</div>

<style>
  .section-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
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
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
  }
  .positive {
    color: var(--positive);
  }
  .positive:empty {
    /* Kept in the page, so that a later text is announced. */
    margin-top: calc(-1 * var(--space-6));
  }
  .warning {
    color: var(--warning);
  }
  summary {
    font-weight: var(--weight-bold);
    cursor: pointer;
  }
  details ul {
    margin-top: var(--space-3);
  }
</style>

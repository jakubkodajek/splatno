<script lang="ts">
  import BankNotices from "../components/BankNotices.svelte";
  import ErrorBox from "../components/ErrorBox.svelte";
  import Meter from "../components/Meter.svelte";
  import PaymentSuggestions from "../components/PaymentSuggestions.svelte";
  import { api } from "../lib/api";
  import { date, money } from "../lib/format";
  import { errorMessage, i18n } from "../lib/i18n/index.svelte";
  import { refresh } from "../lib/refresh.svelte";
  import { router } from "../lib/router.svelte";
  import type {
    BackupStatus,
    BankOverview,
    CommandError,
    ConnectionView,
    Dashboard,
    PaymentAlerts,
  } from "../lib/types";

  let data = $state<Dashboard | null>(null);
  let alerts = $state<PaymentAlerts | null>(null);
  let error = $state<CommandError | null>(null);

  /** The app downloads payments in the background after it starts and has
   *  no way to tell the window, so the local data is read again. */
  const BANK_RELOAD_MS = 30_000;
  let bank = $state<BankOverview | null>(null);
  let connections = $state<ConnectionView[]>([]);
  let bankArea: HTMLDivElement | undefined = $state();
  let backup = $state<BackupStatus | null>(null);

  const exact = $derived(
    (bank?.suggestions ?? []).filter((s) => s.candidates.some((c) => c.kind === "exact")),
  );
  const toCheck = $derived((bank?.suggestions.length ?? 0) - exact.length);

  async function loadBank(): Promise<void> {
    try {
      [bank, connections] = await Promise.all([api.bankOverview(), api.bankConnections()]);
    } catch {
      // An extra on this screen: Platby shows the error.
      bank = null;
      connections = [];
    }
  }

  async function loadBackup(): Promise<void> {
    try {
      backup = await api.backupStatus();
    } catch {
      // An extra here too: Nastavení shows the error.
      backup = null;
    }
  }


  async function onBankChanged(): Promise<void> {
    await loadBank();
    refresh.bump();
  }

  $effect(() => {
    void refresh.tick;
    loadBank();
    loadBackup();
    // The backup at start ends within the first interval. Asking more often
    // would keep waking up an external disk.
    let backupChecked = false;
    const timer = setInterval(() => {
      // The timer must not move the rows just before a click that cannot be
      // taken back. It tries again next time.
      if (bankArea?.matches(":hover, :focus-within")) return;
      loadBank();
      if (!backupChecked) loadBackup();
      backupChecked = true;
    }, BANK_RELOAD_MS);
    return () => clearInterval(timer);
  });

  $effect(() => {
    void refresh.tick;
    api
      .dashboard()
      .then((d) => {
        data = d;
        error = null;
      })
      .catch((e: CommandError) => (error = e));
    api
      .paymentAlerts()
      .then((a) => (alerts = a))
      .catch(() => (alerts = null));
  });

  const m = $derived(i18n.m.dashboard);
</script>

{#snippet morePayments()}
  <div>
    <button class="link" onclick={() => router.go({ name: "payments" })}>
      {i18n.m.payments.more(toCheck)}
    </button>
  </div>
{/snippet}

<div class="screen">
  <div class="screen-header">
    <h1>{m.title}</h1>
  </div>
  <ErrorBox {error} />

  {#if data}
    {@const c = data.currency}
    <!-- The ledger: what is still owed is the one large figure; the year's
         totals sit under it on one rule. No cards, the figures carry it. -->
    <section class="ledger" aria-labelledby="unpaid-label">
      <div class="owed">
        <p class="label" id="unpaid-label">{m.unpaid}</p>
        <p class="display">{money(data.outstanding.unpaid, c)}</p>
        <p class="owed-note">
          {#if data.outstanding.unpaid_count === 0}
            {m.unpaidNone}
          {:else}
            {m.invoices(data.outstanding.unpaid_count)}.
            {#if data.outstanding.overdue_count > 0}
              <span class="negative">
                {m.overdueOf(
                  money(data.outstanding.overdue, c),
                  m.invoices(data.outstanding.overdue_count),
                )}
              </span>
            {:else}
              {m.noneOverdue}
            {/if}
          {/if}
        </p>
      </div>
      <dl class="year">
        <div>
          <dt class="label">{m.invoicedIn(data.vat.year)}</dt>
          <dd class="amount">{money(data.year.invoiced, c)}</dd>
          <dd class="label">{m.thisMonth(money(data.month.invoiced, c))}</dd>
        </div>
        <div>
          <dt class="label">{m.paidIn(data.vat.year)}</dt>
          <dd class="amount">{money(data.year.paid, c)}</dd>
          <dd class="label">{m.thisMonth(money(data.month.paid, c))}</dd>
        </div>
      </dl>
      {#if data.year.other_currency_count > 0}
        <p class="hint">{m.otherCurrency(data.year.other_currency_count)}</p>
      {/if}
      {#if data.pending_approvals > 0 || data.draft_count > 0}
        <p class="todo">
          {#if data.pending_approvals > 0}
            <button class="link" onclick={() => router.go({ name: "approvals" })}>
              {m.approvalsWaiting(data.pending_approvals)}
            </button>
          {/if}
          {#if data.draft_count > 0}
            <button class="link" onclick={() => router.go({ name: "invoices" })}>
              {m.draftsWaiting(data.draft_count)}
            </button>
          {/if}
        </p>
      {/if}
    </section>

    <div class="bank" bind:this={bankArea}>
      {#if backup && (backup.folder === null || backup.problem !== null)}
        <section class="card" aria-labelledby="backup-notice">
          <h2 id="backup-notice">{i18n.m.backups.title}</h2>
          <p class="warning">
            {backup.problem === null
              ? i18n.m.backups.off
              : errorMessage({ code: backup.problem, issues: [] })}
          </p>
          <div>
            <button onclick={() => router.go({ name: "settings", section: "backups" })}>
              {i18n.m.backups.open}
            </button>
          </div>
        </section>
      {/if}
      <BankNotices
        {connections}
        reversed={bank?.reversed_payments ?? []}
        onchanged={onBankChanged}
      />
      {#if bank?.connected}
        <PaymentSuggestions
          title={i18n.m.payments.dashboardTitle(exact.length)}
          suggestions={exact}
          onchanged={onBankChanged}
          footer={toCheck > 0 ? morePayments : undefined}
        />
      {/if}
    </div>

    {#if data.send_deadlines.length > 0}
      <section class="open">
        <h2>{m.sendTitle}</h2>
        <table>
          <tbody>
            {#each data.send_deadlines as row (row.contact_id)}
              <tr
                class="clickable"
                onclick={() => router.go({ name: "invoices" })}
              >
                <td>{m.sendLine(row.contact_name, row.month, row.year)}</td>
                <td class="muted">{m.sendState[row.state]}</td>
                <td class="nowrap" class:negative={row.late} class:warning={!row.late}>
                  {row.late ? m.sendLate(date(row.deadline)) : m.sendBy(date(row.deadline))}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
        <p class="hint">{m.sendNote}</p>
      </section>
    {/if}

    {#if alerts && alerts.due_soon.length > 0}
      <section class="open">
        <h2>{m.dueSoonTitle}</h2>
        <table>
          <tbody>
            {#each alerts.due_soon as row (row.id)}
              <tr class="clickable" onclick={() => router.go({ name: "invoice", id: row.id })}>
                <td class="mono">{row.number}</td>
                <td>{row.customer_name}</td>
                <td class="warning nowrap">
                  {row.due_date === alerts.today ? m.dueToday : m.dueTomorrow}
                </td>
                <td class="num">{money(row.outstanding, row.currency)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </section>
    {/if}

    <div class="pair">
      <section class="open">
        <h2>{m.overdueList}</h2>
        {#if data.overdue.length === 0}
          <p class="muted">{m.noOverdue}</p>
        {:else}
          <table>
            <tbody>
              {#each data.overdue as row (row.id)}
                <tr class="clickable" onclick={() => router.go({ name: "invoice", id: row.id })}>
                  <td class="mono">{row.number}</td>
                  <td class="customer">{row.customer_name}</td>
                  <td class="negative nowrap">{date(row.due_date)}</td>
                  <td class="num">{money(row.outstanding, row.currency)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </section>

      <section class="open">
        <h2>{m.clients}</h2>
        {#if data.clients.length === 0}
          <p class="muted">{m.noClients}</p>
        {:else}
          <table>
            <tbody>
              {#each data.clients as client (client.customer_name)}
                <tr>
                  <td>{client.customer_name}</td>
                  <td class="num muted">{i18n.m.common.count(client.invoice_count)}</td>
                  <td class="num">{money(client.invoiced, c)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </section>
    </div>

    <div class="pair">
      <section class="open">
        <h2>{m.vatTitle} {data.vat.year}</h2>
        <p class="amount">{money(data.vat.turnover, c)}</p>
        <Meter
          label={m.vatTitle}
          value={data.vat.turnover}
          currency={c}
          limits={[
            { label: m.vatAnnual, amount: data.vat.annual_limit },
            { label: m.vatImmediate, amount: data.vat.immediate_limit },
          ]}
        />
        <p class="hint">
          {data.vat.mode === "payer" ? m.vatPayerNote : m.vatNote}
        </p>
      </section>

      <section class="open">
        <h2>{m.flatTaxTitle} {data.flat_tax.year}</h2>
        <p class="amount">{money(data.flat_tax.income, c)}</p>
        <Meter
          label={m.flatTaxTitle}
          value={data.flat_tax.income}
          currency={c}
          limits={data.flat_tax.band_limits.map((amount, i) => ({ label: m.band(i + 1), amount }))}
        />
        <p class:warning={data.flat_tax.lowest_band !== 1}>
          {data.flat_tax.lowest_band === null
            ? m.bandExceeded
            : m.bandFits(data.flat_tax.lowest_band)}
        </p>
        <p class="hint">{m.flatTaxNote(data.flat_tax.expense_rate)}</p>
      </section>
    </div>
  {/if}
</div>

<style>
  /* The ledger opens on the one ink rule of the screen. */
  section.ledger {
    border-top: 2px solid var(--text);
    gap: var(--space-6);
    padding-top: var(--space-6);
  }
  .label {
    font-size: var(--size-caption);
    color: var(--text-muted);
  }
  .owed {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .display {
    font-size: var(--size-display);
    font-weight: var(--weight-bold);
    line-height: 1.1;
    letter-spacing: -0.03em;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .owed-note {
    color: var(--text-muted);
  }
  .year {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-4) var(--space-12);
    margin: 0;
  }
  .year dd {
    margin: 0;
  }
  .amount {
    font-size: var(--size-heading);
    font-weight: var(--weight-bold);
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }
  .todo {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-6);
  }
  /* Only a hook for the pointer and focus check; the cards keep their places
     in the screen's column. */
  .bank {
    display: contents;
  }
  .pair {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: var(--space-6) var(--space-10);
    align-items: start;
  }
  .negative {
    color: var(--negative);
  }
  .nowrap {
    white-space: nowrap;
  }
  /* The name takes the free width, so number, date and amount stay on one
     line in the half-width column. */
  .customer {
    width: 100%;
  }
  .warning {
    color: var(--warning);
  }
</style>

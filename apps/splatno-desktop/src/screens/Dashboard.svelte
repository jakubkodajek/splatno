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
    <div class="stats">
      <div class="stat">
        <p class="stat-label">{m.invoiced}</p>
        <p class="stat-value">{money(data.year.invoiced, c)}</p>
        <p class="stat-sub">{m.month}: {money(data.month.invoiced, c)}</p>
      </div>
      <div class="stat">
        <p class="stat-label">{m.paid}</p>
        <p class="stat-value">{money(data.year.paid, c)}</p>
        <p class="stat-sub">{m.month}: {money(data.month.paid, c)}</p>
      </div>
      <div class="stat">
        <p class="stat-label">{m.unpaid}</p>
        <p class="stat-value">{money(data.outstanding.unpaid, c)}</p>
        <p class="stat-sub">{i18n.m.common.count(data.outstanding.unpaid_count)}</p>
      </div>
      <div class="stat" class:alert={data.outstanding.overdue_count > 0}>
        <p class="stat-label">{m.overdue}</p>
        <p class="stat-value">{money(data.outstanding.overdue, c)}</p>
        <p class="stat-sub">{i18n.m.common.count(data.outstanding.overdue_count)}</p>
      </div>
    </div>
    <p class="hint">{m.statsNote(data.vat.year)}</p>
    {#if data.year.other_currency_count > 0}
      <p class="hint">{m.otherCurrency(data.year.other_currency_count)}</p>
    {/if}

    {#if data.pending_approvals > 0 || data.draft_count > 0}
      <div class="links">
        {#if data.pending_approvals > 0}
          <button onclick={() => router.go({ name: "approvals" })}>
            {m.approvals}: {data.pending_approvals}
          </button>
        {/if}
        {#if data.draft_count > 0}
          <button onclick={() => router.go({ name: "invoices" })}>
            {m.drafts}: {data.draft_count}
          </button>
        {/if}
      </div>
    {/if}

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
      <section class="card">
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
      <section class="card">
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
                <td class="num">{money(row.total, row.currency)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </section>
    {/if}

    <div class="columns">
      <section>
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
                  <td class="num">{money(row.total, row.currency)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
        {/if}
      </section>

      <section>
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

    <div class="columns">
      <section>
        <h2>{m.vatTitle} {data.vat.year}</h2>
        <p class="figure">{money(data.vat.turnover, c)}</p>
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

      <section>
        <h2>{m.flatTaxTitle} {data.flat_tax.year}</h2>
        <p class="figure">{money(data.flat_tax.income, c)}</p>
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
  .stats {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
    gap: var(--space-4);
  }
  .stat {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    padding: var(--space-4) var(--space-6);
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .stat-label {
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    color: var(--text-muted);
  }
  .stat-value {
    font-size: var(--size-figure);
    font-weight: var(--weight-bold);
    letter-spacing: -0.02em;
    white-space: nowrap;
  }
  .stat-sub {
    font-size: var(--size-caption);
    color: var(--text-muted);
  }
  .stat.alert {
    border-color: var(--negative);
  }
  .stat.alert .stat-value,
  .stat.alert .stat-sub {
    color: var(--negative);
  }
  /* Only a hook for the pointer and focus check; the cards keep their places
     in the screen's column. */
  .bank {
    display: contents;
  }
  .figure {
    font-size: var(--size-figure);
    font-weight: var(--weight-bold);
    letter-spacing: -0.02em;
  }
  .columns {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: var(--space-4);
    align-items: start;
  }
  .links {
    display: flex;
    gap: var(--space-3);
  }
  .negative {
    color: var(--negative);
  }
  .nowrap {
    white-space: nowrap;
  }
  /* The name takes the free width, so number, date and amount stay on one
     line in the half-width card. */
  .customer {
    width: 100%;
  }
  .warning {
    color: var(--warning);
  }
</style>

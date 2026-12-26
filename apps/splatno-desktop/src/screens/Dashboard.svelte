<script lang="ts">
  import ErrorBox from "../components/ErrorBox.svelte";
  import Meter from "../components/Meter.svelte";
  import { api } from "../lib/api";
  import { date, money } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import { refresh } from "../lib/refresh.svelte";
  import { router } from "../lib/router.svelte";
  import type { CommandError, Dashboard } from "../lib/types";

  let data = $state<Dashboard | null>(null);
  let error = $state<CommandError | null>(null);

  $effect(() => {
    void refresh.tick;
    api
      .dashboard()
      .then((d) => {
        data = d;
        error = null;
      })
      .catch((e: CommandError) => (error = e));
  });

  const m = $derived(i18n.m.dashboard);
</script>

<div class="screen">
  <div class="screen-header">
    <h1>{m.title}</h1>
  </div>
  <ErrorBox {error} />

  {#if data}
    {@const c = data.currency}
    <table class="figures">
      <thead>
        <tr>
          <th></th>
          <th class="num">{m.month}</th>
          <th class="num">{m.year(data.vat.year)}</th>
        </tr>
      </thead>
      <tbody>
        <tr>
          <td>{m.invoiced}</td>
          <td class="num">{money(data.month.invoiced, c)}</td>
          <td class="num">{money(data.year.invoiced, c)}</td>
        </tr>
        <tr>
          <td>{m.paid}</td>
          <td class="num">{money(data.month.paid, c)}</td>
          <td class="num">{money(data.year.paid, c)}</td>
        </tr>
        <tr>
          <td>{m.unpaid}</td>
          <td class="num" colspan="2">
            {money(data.outstanding.unpaid, c)}
            <span class="muted small">({i18n.m.common.count(data.outstanding.unpaid_count)})</span>
          </td>
        </tr>
        <tr>
          <td>{m.overdue}</td>
          <td class="num" colspan="2" class:negative={data.outstanding.overdue_count > 0}>
            {money(data.outstanding.overdue, c)}
            <span class="small">({i18n.m.common.count(data.outstanding.overdue_count)})</span>
          </td>
        </tr>
      </tbody>
    </table>
    {#if data.year.other_currency_count > 0}
      <p class="hint">{m.otherCurrency(data.year.other_currency_count)}</p>
    {/if}

    <div class="links">
      <button class="link" onclick={() => router.go({ name: "approvals" })}>
        {m.approvals}: {data.pending_approvals}
      </button>
      <button class="link" onclick={() => router.go({ name: "invoices" })}>
        {m.drafts}: {data.draft_count}
      </button>
    </div>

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
                  <td>{row.customer_name}</td>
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
  .figures {
    max-width: 640px;
  }
  .figure {
    font-size: var(--size-title);
    font-weight: var(--weight-bold);
  }
  .columns {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(360px, 1fr));
    gap: var(--space-8);
    align-items: start;
  }
  .links {
    display: flex;
    gap: var(--space-6);
  }
  .negative {
    color: var(--negative);
  }
  .nowrap {
    white-space: nowrap;
  }
  .warning {
    color: var(--warning);
  }
</style>

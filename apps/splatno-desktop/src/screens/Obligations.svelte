<script lang="ts">
  // Hlídač: the estimate of income tax, social and health insurance for a
  // year and the upcoming deadlines. Every figure and every flag comes from
  // core (service::obligations); this screen only picks words for them.
  import ErrorBox from "../components/ErrorBox.svelte";
  import Meter from "../components/Meter.svelte";
  import { api } from "../lib/api";
  import { date, decimalToInput, money, moneyUnsigned } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import { refresh } from "../lib/refresh.svelte";
  import { router } from "../lib/router.svelte";
  import type { CommandError, Deadline, Minor, ObligationsReport } from "../lib/types";

  const CZK = "CZK" as const;

  let report = $state<ObligationsReport | null>(null);
  let error = $state<CommandError | null>(null);
  let loading = $state(true);
  /** null = the current year, as core sees it. */
  let year = $state<number | null>(null);
  /** The current year, learned from the first report. */
  let currentYear = $state<number | null>(null);

  /** Numbers the requests, so a late answer for a year no longer wanted
   *  (the user switched again) is dropped instead of overwriting. */
  let latest = 0;

  $effect(() => {
    void refresh.tick;
    const wanted = year;
    const request = ++latest;
    loading = true;
    api
      .obligations(wanted)
      .then((r) => {
        if (request !== latest) return;
        report = r;
        error = null;
        currentYear ??= Number(r.today.slice(0, 4));
      })
      .catch((e: CommandError) => {
        if (request !== latest) return;
        // Figures of another year must not stand next to the error.
        report = null;
        error = e;
      })
      .finally(() => {
        if (request === latest) loading = false;
      });
  });

  const m = $derived(i18n.m.obligations);
  const years = $derived(currentYear === null ? [] : [currentYear, currentYear - 1]);

  const summary = $derived.by(() => {
    if (!report) return "";
    const s = report.settings;
    const parts = [
      m.activity[s.activity],
      s.health_minimum ? m.withHealthMinimum : m.withoutHealthMinimum,
    ];
    if (s.student) parts.push(m.student);
    if (s.reduced_start && s.activity === "main") parts.push(m.reducedStart);
    parts.push(s.tax_regime === "flat_tax" ? m.regimeBand(s.flat_tax_band) : m.regime.standard);
    parts.push(m.expenseRate(report.expense_rate));
    if (s.started_on) parts.push(m.startedOn(date(s.started_on)));
    return parts.join(" · ");
  });

  const isSoon = (d: Deadline) =>
    (report?.due_soon ?? []).some(
      (a) =>
        a.kind === d.kind &&
        a.date === d.date &&
        a.period.year === d.period.year &&
        a.period.month === d.period.month,
    );

  function balanceLabel(balance: Minor): string {
    if (balance > 0) return m.toPay;
    if (balance < 0) return m.overpaid;
    return m.settled;
  }

  const hasFlatTaxAmounts = $derived(
    report?.estimate.flat_tax_comparison?.options.some((o) => o.yearly !== null) ?? false,
  );
</script>

<div class="screen">
  <div class="screen-header">
    <h1>{m.title}</h1>
    {#if years.length > 0}
      <fieldset class="year-switch">
        <legend class="visually-hidden">{m.yearSwitch}</legend>
        <div class="segmented">
          {#each years as y (y)}
            {@const on = (year ?? currentYear) === y}
            <label class:on>
              <input type="radio" name="obligations-year" value={y} checked={on} onchange={() => (year = y)} />
              {y}
            </label>
          {/each}
        </div>
      </fieldset>
    {/if}
  </div>

  <ErrorBox {error} />

  {#if loading && !report}
    <p class="muted">{i18n.m.common.loading}</p>
  {/if}

  {#if report}
    {@const e = report.estimate}
    {@const s = report.settings}
    <div class="summary">
      <p>{summary}</p>
      <button class="link" onclick={() => router.go({ name: "settings", section: "obligations" })}>
        {m.changeSettings}
      </button>
    </div>

    {#if !report.settings_saved}
      <div class="notice warning-box prompt" role="status">
        <p>{m.settingsNotSaved}</p>
        <button class="link" onclick={() => router.go({ name: "settings", section: "obligations" })}>
          {m.openSettings}
        </button>
      </div>
    {/if}

    {#if report.params_estimated}
      <p class="notice warning-box" role="status">{m.paramsEstimated(report.year, report.params_year)}</p>
    {/if}

    {#if e.active_months === 0}
      <p class="notice">{m.notStarted(report.year, date(s.started_on))}</p>
    {:else}
      <section class="estimate" aria-busy={loading}>
        <h2>{m.estimateTitle(report.year)}</h2>
        <div class="figures">
          <div>
            <p class="label">{m.income}</p>
            <p class="value">{money(e.income, CZK)}</p>
          </div>
          <div>
            <p class="label">{m.expenses(e.expense_rate)}</p>
            <p class="value">{money(e.expenses, CZK)}</p>
            {#if e.expenses === e.expense_cap}<p class="sub">{m.expensesCapped}</p>{/if}
          </div>
          <div>
            <p class="label">{m.taxBase}</p>
            <p class="value">{money(e.tax_base, CZK)}</p>
          </div>
        </div>
        {#if !e.year_finished}
          <p class="hint">{m.soFar}</p>
        {/if}
        {#if e.income === 0}
          <p class="hint">{m.noIncome(report.year)}</p>
        {/if}
        {#if e.active_months < 12}
          <p class="hint">{m.activeMonths(e.active_months)}</p>
        {/if}

        {#if e.flat_tax}
          {@const f = e.flat_tax}
          <div class="card flat">
            <h3>{m.flatTaxTitle(f.band)}</h3>
            {#if f.yearly !== null && f.monthly !== null}
              <dl>
                <dt>{m.flatTaxMonthly}</dt>
                <dd>{money(f.monthly, CZK)}</dd>
                <dt>{m.yearly}</dt>
                <dd class="strong">{money(f.yearly, CZK)}</dd>
              </dl>
            {:else}
              <p class="warning">{m.flatTaxUnknown(report.year)}</p>
            {/if}
            <p class:warning={!f.within_limit}>
              {f.within_limit
                ? m.flatTaxWithin(money(f.income_limit, CZK))
                : m.flatTaxOverLimit(money(f.income_limit, CZK))}
            </p>
            <p class="hint">{m.flatTaxCovers}</p>
          </div>
        {:else}
          <div class="cards">
            <article class="card">
              <h3>{m.incomeTax}</h3>
              <p class="amount">{money(e.income_tax.tax, CZK)}</p>
              <p class="reason">
                {e.income_tax.tax === 0 && e.income_tax.tax_before_credits > 0
                  ? m.creditsCoverAll
                  : m.taxAfterCredits}
              </p>
              <dl>
                <dt>{m.taxBaseRounded}</dt>
                <dd>{money(e.income_tax.base_rounded, CZK)}</dd>
                <dt>{m.taxBeforeCredits}</dt>
                <dd>{money(e.income_tax.tax_before_credits, CZK)}</dd>
                {#if e.income_tax.student_credit > 0}
                  <dt>{m.basicCredit}</dt>
                  <dd>{money(e.income_tax.basic_credit, CZK)}</dd>
                  <dt>{m.studentCredit}</dt>
                  <dd>{money(e.income_tax.student_credit, CZK)}</dd>
                {:else}
                  <dt>{m.credits}</dt>
                  <dd>{money(e.income_tax.credits, CZK)}</dd>
                {/if}
              </dl>
              {#if s.student && !e.income_tax.student_credit_available}
                <p class="hint">{m.studentNotInYear(report.year)}</p>
              {/if}
            </article>

            <article class="card">
              <h3>{m.social}</h3>
              <p class="amount">{money(e.social.insurance, CZK)}</p>
              <p class="reason" class:positive={e.social.below_decisive_amount}>
                {#if e.social.below_decisive_amount}
                  {m.belowDecisive}
                {:else if e.social.maximum_applied}
                  {m.maximumApplied}
                {:else if e.social.minimum_applied}
                  {m.minimumApplied}
                {:else}
                  {m.fromTaxBase}
                {/if}
              </p>
              <dl>
                {#if !e.social.below_decisive_amount}
                  <dt>{m.assessmentBase}</dt>
                  <dd>{money(e.social.base, CZK)}</dd>
                {/if}
                {#if e.social.advances_known}
                  <dt>{m.advancesPaid}</dt>
                  <dd>{money(e.social.advances_paid, CZK)}</dd>
                  <dt>{balanceLabel(e.social.balance)}</dt>
                  <dd class="strong" class:negative={e.social.balance > 0}>
                    {moneyUnsigned(e.social.balance, CZK)}
                  </dd>
                {/if}
                <dt>{m.nextAdvance}</dt>
                <dd>{e.social.next_advance > 0 ? money(e.social.next_advance, CZK) : m.nextAdvanceNone}</dd>
              </dl>
              {#if !e.social.advances_known && !e.social.below_decisive_amount}
                <p class="hint">{m.advancesUnknown}</p>
              {/if}
              {#if e.social.next_advance > 0}<p class="hint">{m.nextAdvanceHint}</p>{/if}
            </article>

            <article class="card">
              <h3>{m.health}</h3>
              <p class="amount">{money(e.health.insurance, CZK)}</p>
              <p class="reason">
                {#if e.health.minimum_applied}
                  {m.minimumApplied}
                {:else if !s.health_minimum}
                  {m.noHealthMinimum}
                {:else}
                  {m.fromTaxBase}
                {/if}
              </p>
              <dl>
                <dt>{m.assessmentBase}</dt>
                <dd>{money(e.health.base, CZK)}</dd>
                {#if e.health.advances_known}
                  <dt>{m.advancesPaid}</dt>
                  <dd>{money(e.health.advances_paid, CZK)}</dd>
                  <dt>{balanceLabel(e.health.balance)}</dt>
                  <dd class="strong" class:negative={e.health.balance > 0}>
                    {moneyUnsigned(e.health.balance, CZK)}
                  </dd>
                {/if}
                <dt>{m.nextAdvance}</dt>
                <dd>{e.health.next_advance > 0 ? money(e.health.next_advance, CZK) : m.nextAdvanceNone}</dd>
              </dl>
              {#if !s.health_minimum}
                <p class="hint">{m.healthNoAdvancesHint}</p>
              {:else if !e.health.advances_known}
                <p class="hint">{m.advancesUnknown}</p>
              {/if}
            </article>
          </div>
        {/if}

        {#if !e.flat_tax && e.next_params_estimated}
          <p class="hint">{m.nextParamsEstimated(report.year + 1)}</p>
        {/if}

        {#if e.total !== null}
          <div class="total">
            <p>
              <span class="label">{m.total}</span>
              <span class="value">{money(e.total, CZK)}</span>
            </p>
            {#if e.income > 0 && e.set_aside_share !== null}
              <p class="set-aside">{m.setAside(decimalToInput(e.set_aside_share))}</p>
            {/if}
          </div>
        {/if}
      </section>

      {#if e.flat_tax_comparison && hasFlatTaxAmounts}
        {@const cmp = e.flat_tax_comparison}
        <section>
          <h2>{m.comparisonTitle}</h2>
          <table>
            <thead>
              <tr>
                <th>{m.bandHeader}</th>
                <th class="num">{m.incomeLimit}</th>
                <th class="num">{m.flatTaxMonthly}</th>
                <th class="num">{m.yearlyCost}</th>
              </tr>
            </thead>
            <tbody>
              {#each cmp.options as o (o.band)}
                <tr class:fits={cmp.lowest_band === o.band}>
                  <td>
                    {m.band(o.band)}
                    {#if cmp.lowest_band === o.band}<span class="tag">{m.fitsBand}</span>{/if}
                  </td>
                  <td class="num">{money(o.income_limit, CZK)}</td>
                  <td class="num">{o.monthly === null ? i18n.m.common.none : money(o.monthly, CZK)}</td>
                  <td class="num">{o.yearly === null ? i18n.m.common.none : money(o.yearly, CZK)}</td>
                </tr>
              {/each}
            </tbody>
          </table>
          {#if cmp.lowest_band === null}<p class="warning">{m.bandExceeded}</p>{/if}
          <p class="hint">{m.comparisonNote}</p>
        </section>
      {/if}

      <div class="columns">
        {#if e.activity === "secondary"}
          <section>
            <h2>{m.decisiveTitle}</h2>
            <p class="figure">{money(e.tax_base, CZK)}</p>
            <Meter
              label={m.decisiveTitle}
              value={e.tax_base}
              currency={CZK}
              limits={[{ label: m.decisiveLimit, amount: e.trackers.decisive_amount }]}
            />
            <p class="hint">{m.decisiveNote}</p>
          </section>
        {/if}
        <section>
          <h2>{m.higherRateTitle}</h2>
          <p class="figure">{money(e.tax_base, CZK)}</p>
          <Meter
            label={m.higherRateTitle}
            value={e.tax_base}
            currency={CZK}
            limits={[{ label: m.higherRateLimit, amount: e.trackers.higher_rate_threshold }]}
          />
          <p class="hint">{m.higherRateNote}</p>
        </section>
        <section>
          <h2>{m.vatTitle} {report.vat.year}</h2>
          <p class="figure">{money(report.vat.turnover, CZK)}</p>
          <Meter
            label={m.vatTitle}
            value={report.vat.turnover}
            currency={CZK}
            limits={[
              { label: i18n.m.dashboard.vatAnnual, amount: report.vat.annual_limit },
              { label: i18n.m.dashboard.vatImmediate, amount: report.vat.immediate_limit },
            ]}
          />
          <p class="hint">
            {report.vat.mode === "payer" ? i18n.m.dashboard.vatPayerNote : i18n.m.dashboard.vatNote}
          </p>
        </section>
      </div>
    {/if}

    <section>
      <h2>{m.deadlinesTitle}</h2>
      {#if report.deadlines.length === 0}
        <p class="muted">{m.noDeadlines(report.horizon_days)}</p>
      {:else}
        <table>
          <thead>
            <tr>
              <th>{m.date}</th>
              <th>{m.what}</th>
              <th>{m.period}</th>
              <th class="num">{m.amount}</th>
            </tr>
          </thead>
          <tbody>
            {#each report.deadlines as d (`${d.kind}-${d.date}-${d.period.year}-${d.period.month}`)}
              {@const soon = isSoon(d)}
              <tr class:soon>
                <td class="nowrap">
                  <span class:strong={soon}>{date(d.date)}</span>
                  {#if soon}<span class="tag warn">{m.soon}</span>{/if}
                  {#if d.date !== d.statutory_date}
                    <span class="shifted">{m.shiftedFrom(date(d.statutory_date))}</span>
                  {/if}
                </td>
                <td>{m.kind[d.kind]}</td>
                <td class="nowrap">
                  {d.period.month === null
                    ? m.periodYear(d.period.year)
                    : m.periodMonth(d.period.month, d.period.year)}
                </td>
                <td class="num">{d.amount === null ? i18n.m.common.none : money(d.amount, CZK)}</td>
              </tr>
            {/each}
          </tbody>
        </table>
        <p class="hint">{m.deadlinesNote(report.horizon_days, report.alert_days)}</p>
        {#if s.tax_regime === "standard"}<p class="hint">{m.alternativesNote}</p>{/if}
        <p class="hint">{m.creditedNote}</p>
      {/if}
    </section>
  {/if}

  <p class="hint disclaimer">{m.disclaimer}</p>
</div>

<style>
  .year-switch {
    border: 0;
    margin: 0;
    padding: 0;
  }
  .summary {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--space-1) var(--space-4);
  }
  .summary p {
    color: var(--text-muted);
  }
  .notice {
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    padding: var(--space-3) var(--space-4);
    background: var(--surface);
  }
  .prompt {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: var(--space-2);
  }
  .warning-box {
    border-color: var(--warning);
    background: var(--warning-subtle);
    color: var(--warning);
  }
  .figures {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: var(--space-4);
  }
  .label {
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    color: var(--text-muted);
  }
  .value {
    font-size: var(--size-title);
    font-weight: var(--weight-bold);
    white-space: nowrap;
  }
  .sub {
    font-size: var(--size-caption);
    color: var(--warning);
  }
  .cards {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: var(--space-4) var(--space-8);
    align-items: stretch;
  }
  /* Columns of the estimate, opened by a rule like the sections around
     them; nothing here is confirmed, so no frame. */
  .card {
    background: none;
    border: 0;
    border-top: 1px solid var(--border);
    border-radius: 0;
    padding: var(--space-3) 0 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .card h3 {
    margin: 0;
  }
  .amount {
    font-size: var(--size-figure);
    font-weight: var(--weight-bold);
    letter-spacing: -0.02em;
    white-space: nowrap;
  }
  .reason {
    font-size: var(--size-small);
    color: var(--text-muted);
  }
  dl {
    display: grid;
    grid-template-columns: 1fr auto;
    gap: var(--space-1) var(--space-3);
    margin: 0;
    font-size: var(--size-small);
  }
  dt {
    color: var(--text-muted);
  }
  dd {
    margin: 0;
    text-align: right;
    white-space: nowrap;
  }
  .strong {
    font-weight: var(--weight-bold);
  }
  .total {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    justify-content: space-between;
    gap: var(--space-2) var(--space-6);
    border-top: 1px solid var(--border);
    padding-top: var(--space-4);
  }
  .total p {
    display: flex;
    align-items: baseline;
    gap: var(--space-3);
  }
  .total .value {
    font-size: var(--size-figure);
    letter-spacing: -0.02em;
  }
  .set-aside {
    font-weight: var(--weight-bold);
    color: var(--accent);
  }
  .columns {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(300px, 1fr));
    gap: var(--space-4);
    align-items: start;
  }
  .figure {
    font-size: var(--size-figure);
    font-weight: var(--weight-bold);
    letter-spacing: -0.02em;
  }
  .tag {
    margin-left: var(--space-2);
    padding: 0 var(--space-2);
    border-radius: var(--radius-sm);
    background: var(--positive-subtle);
    color: var(--positive);
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
  }
  .tag.warn {
    background: var(--warning-subtle);
    color: var(--warning);
  }
  .shifted {
    display: block;
    font-size: var(--size-caption);
    color: var(--text-muted);
  }
  tr.soon td {
    background: var(--warning-subtle);
  }
  .nowrap {
    white-space: nowrap;
  }
  .warning {
    color: var(--warning);
  }
  .negative {
    color: var(--negative);
  }
  .positive {
    color: var(--positive);
  }
  .disclaimer {
    max-width: 880px;
  }
</style>

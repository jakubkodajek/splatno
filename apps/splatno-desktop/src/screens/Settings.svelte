<script lang="ts">
  import { tick } from "svelte";
  import AiConnect from "../components/AiConnect.svelte";
  import BackupSection from "../components/BackupSection.svelte";
  import BankConnection from "../components/BankConnection.svelte";
  import DesignsSection from "../components/DesignsSection.svelte";
  import ErrorBox from "../components/ErrorBox.svelte";
  import TagManager from "../components/TagManager.svelte";
  import ThemeSwitch from "../components/ThemeSwitch.svelte";
  import UpdateSection from "../components/UpdateSection.svelte";
  import { api } from "../lib/api";
  import { date, localToday, minorToInput } from "../lib/format";
  import { i18n, issueMessage } from "../lib/i18n/index.svelte";
  import type { SettingsSection } from "../lib/router.svelte";
  import { revealSection } from "../lib/settingsSection";
  import type {
    ExpenseRate,
    AppInfo,
    CommandError,
    ConnectionView,
    Issue,
    NewBankAccount,
    ObligationSettings,
    ObligationSettingsForm,
    Profile,
    Settings,
    VatMode,
    VatModeChange,
  } from "../lib/types";

  let { info, section }: { info: AppInfo; section?: SettingsSection } = $props();

  const vatModes: VatMode[] = ["non_payer", "identified", "payer"];
  const expenseRates: ExpenseRate[] = ["80", "60", "40", "30"];

  let settings = $state<Settings | null>(null);
  let profile = $state<Profile | null>(null);
  let account = $state<NewBankAccount>(blankAccount());
  let vatChange = $state<VatModeChange>({ mode: "non_payer", effective_from: localToday() });
  let connections = $state<ConnectionView[] | null>(null);
  let obligations = $state<ObligationSettingsForm | null>(null);
  let errors = $state<Record<string, CommandError | null>>({});
  let errorBoxes = $state<Record<string, ErrorBox | undefined>>({});
  let notices = $state<Record<string, boolean>>({});
  /** Counts saves of the backup folder, which the update section speaks of. */
  let backupSaves = $state(0);

  function blankAccount(): NewBankAccount {
    return {
      label: "",
      account_number: "",
      bank_code: "",
      iban: "",
      currency: "CZK",
      is_default: true,
    };
  }

  async function load(): Promise<void> {
    try {
      settings = await api.settings();
      // Only at first: a save elsewhere on the page must keep unsaved edits.
      profile ??= toProfileForm(settings.profile);
    } catch (e) {
      errors.load = e as CommandError;
    }
  }

  function toProfileForm(p: Profile): Profile {
    return {
      ...p,
      ico: p.ico ?? "",
      dic: p.dic ?? "",
      email: p.email ?? "",
      phone: p.phone ?? "",
    };
  }

  function toForm(o: ObligationSettings): ObligationSettingsForm {
    const text = (v: number | null) => (v === null ? "" : minorToInput(v));
    return {
      ...o,
      social_advance: text(o.social_advance),
      health_advance: text(o.health_advance),
      last_tax: text(o.last_tax),
    };
  }

  async function loadObligations(): Promise<void> {
    try {
      obligations = toForm(await api.obligationSettings());
    } catch (e) {
      errors.load = e as CommandError;
    }
  }

  async function loadConnections(): Promise<void> {
    try {
      connections = await api.bankConnections();
      errors.bank = null;
    } catch (e) {
      errors.bank = e as CommandError;
    }
  }

  $effect(() => {
    Promise.all([load(), loadConnections(), loadObligations()]).then(() => {
      if (section) {
        // Wait for the section to render.
        requestAnimationFrame(() => revealSection(section));
      }
    });
  });

  async function run(key: string, action: () => Promise<unknown>): Promise<void> {
    try {
      await action();
      errors[key] = null;
      notices[key] = true;
      await load();
    } catch (e) {
      errors[key] = e as CommandError;
      notices[key] = false;
      // The box is above the form, the button is below it.
      await tick();
      errorBoxes[key]?.focus();
    }
  }

  const opt = (v: string | null) => (v && v.trim() ? v : null);

  const saveProfile = () =>
    run("profile", async () => {
      if (!profile) return;
      const p = $state.snapshot(profile);
      const saved = await api.saveProfile({
        ...p,
        ico: opt(p.ico),
        dic: opt(p.dic),
        email: opt(p.email),
        phone: opt(p.phone),
      });
      // Show what core stored, unless the user has typed on meanwhile.
      if (JSON.stringify($state.snapshot(profile)) === JSON.stringify(p)) {
        profile = toProfileForm(saved);
      }
    });

  const addAccount = () =>
    run("account", async () => {
      const a = $state.snapshot(account);
      await api.addBankAccount({ ...a, iban: opt(a.iban) });
      account = blankAccount();
      await loadConnections();
    });

  const saveObligations = () =>
    run("obligations", async () => {
      if (!obligations) return;
      const o = $state.snapshot(obligations);
      obligations = toForm(
        await api.saveObligationSettings({ ...o, started_on: o.started_on ? o.started_on : null }),
      );
    });

  /** The issue core returned for an obligations field, if any. */
  const obligationIssue = (field: string): Issue | null =>
    errors.obligations?.issues.find((i) => i.field === field) ?? null;
  /** Id of the inline message under a field, for aria-describedby. */
  const issueId = (field: string) => `obligations-${field}-issue`;
  const describedBy = (field: string) => (obligationIssue(field) ? issueId(field) : undefined);

  const setVatMode = () => run("vat", () => api.setVatMode($state.snapshot(vatChange)));

  const m = $derived(i18n.m.settings);
  const c = $derived(i18n.m.contacts);
</script>

{#snippet fieldIssue(field: string)}
  {@const issue = obligationIssue(field)}
  {#if issue}<span class="field-issue error-text" id={issueId(field)}>{issueMessage(issue)}</span>{/if}
{/snippet}

<div class="screen">
  <div class="screen-header">
    <h1>{m.title}</h1>
  </div>
  <ErrorBox error={errors.load ?? null} />

  {#if profile}
    <section>
      <h2>{m.profile}</h2>
      <ErrorBox error={errors.profile ?? null} bind:this={errorBoxes.profile} />
      <div class="form-grid">
        <label class="field wide">
          {m.name}
          <input bind:value={profile.name} />
        </label>
        <label class="field">
          {c.ico}
          <input bind:value={profile.ico} inputmode="numeric" />
        </label>
        <label class="field">
          {c.dic}
          <input bind:value={profile.dic} />
        </label>
        <label class="field wide">
          {c.street}
          <input bind:value={profile.address.street} />
        </label>
        <label class="field">
          {c.city}
          <input bind:value={profile.address.city} />
        </label>
        <label class="field">
          {c.postalCode}
          <input bind:value={profile.address.postal_code} />
        </label>
        <label class="field">
          {c.country}
          <input bind:value={profile.address.country} maxlength="2" />
        </label>
        <label class="field">
          {c.email}
          <input type="email" bind:value={profile.email} />
        </label>
        <label class="field">
          {m.phone}
          <input type="tel" bind:value={profile.phone} />
        </label>
        <label class="field wide">
          {m.registrationNote}
          <input bind:value={profile.registration_note} />
          <span class="hint">{m.registrationNoteHint}</span>
        </label>
      </div>
      <h3>{m.numbering}</h3>
      <div class="form-grid">
        <label class="field">
          {m.numberPattern}
          <input class="mono" bind:value={profile.number_pattern} />
        </label>
        <label class="field">
          {m.defaultDueDays}
          <input class="number" type="number" min="0" max="365" bind:value={profile.default_due_days} />
        </label>
        <p class="hint wide">{m.numberPatternHint}</p>
      </div>
      <h3>{m.taxes}</h3>
      <div class="form-grid">
        <label class="field wide">
          {m.expenseRate}
          <select bind:value={profile.expense_rate}>
            {#each expenseRates as rate (rate)}
              <option value={rate}>{m.expenseRates[rate]}</option>
            {/each}
          </select>
          <span class="hint">{m.expenseRateHint}</span>
        </label>
      </div>
      <div class="row">
        <button class="primary" onclick={saveProfile}>{i18n.m.common.save}</button>
        {#if notices.profile}<span class="muted">{i18n.m.common.saved}</span>{/if}
      </div>
    </section>
  {/if}

  {#if settings}
    <section>
      <h2>{m.bankAccounts}</h2>
      {#if settings.bank_accounts.length === 0}
        <p class="muted">{m.noAccounts}</p>
      {:else}
        <table>
          <thead>
            <tr>
              <th>{m.accountLabel}</th>
              <th>{m.accountNumber}</th>
              <th>{m.iban}</th>
              <th>{i18n.m.editor.currency}</th>
              <th>{m.isDefault}</th>
            </tr>
          </thead>
          <tbody>
            {#each settings.bank_accounts as a (a.id)}
              <tr>
                <td>{a.label}</td>
                <td class="mono">{a.account_number}/{a.bank_code}</td>
                <td class="mono">{a.iban ?? i18n.m.common.none}</td>
                <td>{a.currency}</td>
                <td>{a.is_default ? i18n.m.common.yes : i18n.m.common.no}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
      <ErrorBox error={errors.account ?? null} bind:this={errorBoxes.account} />
      <div class="form-grid">
        <label class="field">
          {m.accountLabel}
          <input bind:value={account.label} />
        </label>
        <label class="field">
          {m.accountNumber}
          <input class="mono" bind:value={account.account_number} placeholder="19-2000145399" />
        </label>
        <label class="field">
          {m.bankCode}
          <input class="mono" bind:value={account.bank_code} maxlength="4" />
        </label>
        <label class="field">
          {m.iban}
          <input class="mono" bind:value={account.iban} />
        </label>
        <label class="field">
          {i18n.m.editor.currency}
          <select bind:value={account.currency}>
            <option value="CZK">CZK</option>
            <option value="EUR">EUR</option>
          </select>
        </label>
        <label class="check">
          <input type="checkbox" bind:checked={account.is_default} />
          {m.isDefault}
        </label>
      </div>
      <div><button onclick={addAccount}>{m.addAccount}</button></div>
    </section>

    <section id="settings-bank">
      <h2 id="settings-bank-title" tabindex="-1">{i18n.m.bank.title}</h2>
      <p class="hint">{i18n.m.bank.intro}</p>
      <ErrorBox error={errors.bank ?? null} />
      {#if connections && connections.length === 0}
        <p class="muted">{i18n.m.bank.noAccounts}</p>
      {/if}
      {#each connections ?? [] as connection (connection.bank_account_id)}
        <BankConnection {connection} onchanged={loadConnections} />
      {/each}
    </section>

    <section>
      <h2>{m.vat}</h2>
      {#if settings.vat_history.length === 0}
        <p class="muted">{m.vatHistoryEmpty}</p>
      {:else}
        <table>
          <thead>
            <tr><th>{m.effectiveFrom}</th><th>{m.vatMode}</th></tr>
          </thead>
          <tbody>
            {#each settings.vat_history as change (change.effective_from)}
              <tr>
                <td>{date(change.effective_from)}</td>
                <td>{i18n.m.vatMode[change.mode]}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
      <ErrorBox error={errors.vat ?? null} bind:this={errorBoxes.vat} />
      <div class="toolbar">
        <label class="field">
          {m.vatMode}
          <select bind:value={vatChange.mode}>
            {#each vatModes as mode (mode)}
              <option value={mode}>{i18n.m.vatMode[mode]}</option>
            {/each}
          </select>
        </label>
        <label class="field">
          {m.effectiveFrom}
          <input type="date" bind:value={vatChange.effective_from} />
        </label>
        <button disabled={!vatChange.effective_from} onclick={setVatMode}>{m.setVatMode}</button>
      </div>
    </section>
  {/if}

  <section id="tags">
    <h2>{i18n.m.tags.title}</h2>
    <TagManager />
  </section>
  <AiConnect />
  {#if obligations}
    <section id="settings-obligations">
      <h2 id="settings-obligations-title" tabindex="-1">{m.obligations}</h2>
      <p class="hint">{m.obligationsIntro}</p>
      <ErrorBox error={errors.obligations ?? null} bind:this={errorBoxes.obligations} />
      <fieldset>
        <legend>{m.activity}</legend>
        <div class="segmented">
          <label class:on={obligations.activity === "main"}>
            <input type="radio" name="activity" value="main" bind:group={obligations.activity} />
            {m.activityMain}
          </label>
          <label class:on={obligations.activity === "secondary"}>
            <input type="radio" name="activity" value="secondary" bind:group={obligations.activity} />
            {m.activitySecondary}
          </label>
        </div>
        <p class="hint">{m.activityHint}</p>
      </fieldset>
      <label class="check">
        <input type="checkbox" bind:checked={obligations.health_minimum} />
        {m.healthMinimum}
      </label>
      <p class="hint indent">{m.healthMinimumHint}</p>
      <fieldset>
        <legend>{m.taxRegime}</legend>
        <div class="toolbar">
          <div class="segmented">
            <label class:on={obligations.tax_regime === "standard"}>
              <input type="radio" name="tax_regime" value="standard" bind:group={obligations.tax_regime} />
              {m.regimeStandard}
            </label>
            <label class:on={obligations.tax_regime === "flat_tax"}>
              <input type="radio" name="tax_regime" value="flat_tax" bind:group={obligations.tax_regime} />
              {m.regimeFlatTax}
            </label>
          </div>
          {#if obligations.tax_regime === "flat_tax"}
            <label class="field">
              {m.flatTaxBand}
              <select
                bind:value={obligations.flat_tax_band}
                aria-invalid={obligationIssue("flat_tax_band") !== null}
                aria-describedby={describedBy("flat_tax_band")}
              >
                {#each [1, 2, 3] as band (band)}
                  <option value={band}>{i18n.m.obligations.band(band)}</option>
                {/each}
              </select>
              {@render fieldIssue("flat_tax_band")}
            </label>
          {/if}
        </div>
      </fieldset>
      <div class="checks">
        <label class="check">
          <input type="checkbox" bind:checked={obligations.student} />
          {m.student}
        </label>
        <label class="check">
          <input type="checkbox" bind:checked={obligations.reduced_start} />
          {m.reducedStart}
        </label>
        <p class="hint indent">{m.reducedStartHint}</p>
      </div>
      <div class="form-grid">
        <label class="field">
          {m.startedOn}
          <input
            type="date"
            bind:value={obligations.started_on}
            aria-invalid={obligationIssue("started_on") !== null}
            aria-describedby={describedBy("started_on")}
          />
          {@render fieldIssue("started_on")}
          <span class="hint">{m.startedOnHint}</span>
        </label>
      </div>
      <div class="form-grid">
        <label class="field">
          {m.socialAdvance}
          <input
            class="number"
            inputmode="decimal"
            bind:value={obligations.social_advance}
            aria-invalid={obligationIssue("social_advance") !== null}
            aria-describedby={describedBy("social_advance")}
          />
          {@render fieldIssue("social_advance")}
        </label>
        <label class="field">
          {m.healthAdvance}
          <input
            class="number"
            inputmode="decimal"
            bind:value={obligations.health_advance}
            aria-invalid={obligationIssue("health_advance") !== null}
            aria-describedby={describedBy("health_advance")}
          />
          {@render fieldIssue("health_advance")}
        </label>
        <label class="field">
          {m.lastTax}
          <input
            class="number"
            inputmode="decimal"
            bind:value={obligations.last_tax}
            aria-invalid={obligationIssue("last_tax") !== null}
            aria-describedby={describedBy("last_tax")}
          />
          {@render fieldIssue("last_tax")}
        </label>
        <p class="hint wide">{m.advancesHint} {m.lastTaxHint}</p>
      </div>
      <div class="row">
        <button class="primary" onclick={saveObligations}>{i18n.m.common.save}</button>
        {#if notices.obligations}<span class="muted">{i18n.m.common.saved}</span>{/if}
      </div>
    </section>
  {/if}
  <DesignsSection />
  <BackupSection onsaved={() => (backupSaves += 1)} />

  <section>
    <h2>{m.appearance}</h2>
    <div class="toolbar">
      <label class="field">
        {m.uiLanguage}
        <select disabled><option>{i18n.m.language.cs}</option></select>
      </label>
      <div class="field">
        <span id="theme-label">{m.theme}</span>
        <ThemeSwitch />
      </div>
    </div>
    <p class="hint">{m.laterNote}</p>
  </section>

  <UpdateSection version={info.version} {backupSaves} />

  <section>
    <h2>{m.data}</h2>
    <dl>
      <dt>{m.dbPath}</dt>
      <dd class="mono">{info.db_path ?? i18n.m.common.none}</dd>
      <dt>{m.version}</dt>
      <dd>{info.version}</dd>
    </dl>
  </section>
</div>

<style>
  section {
    max-width: 880px;
  }
  .row {
    display: flex;
    gap: var(--space-3);
    align-items: center;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    align-items: flex-start;
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    color: var(--text-muted);
  }
  fieldset {
    border: 0;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  legend {
    padding: 0;
    margin-bottom: var(--space-2);
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    color: var(--text-muted);
  }
  .field-issue {
    font-weight: var(--weight-regular);
  }
  .checks {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .indent {
    margin-top: calc(-1 * var(--space-2));
    padding-left: var(--space-6);
  }
  .checks .indent {
    margin-top: 0;
  }
  dl {
    display: grid;
    grid-template-columns: max-content 1fr;
    gap: var(--space-1) var(--space-6);
    margin: 0;
  }
  dt {
    color: var(--text-muted);
  }
  dd {
    margin: 0;
  }
</style>

<script lang="ts">
  import AiConnect from "../components/AiConnect.svelte";
  import ErrorBox from "../components/ErrorBox.svelte";
  import TagManager from "../components/TagManager.svelte";
  import ThemeSwitch from "../components/ThemeSwitch.svelte";
  import { api } from "../lib/api";
  import { date, localToday } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import type {
    ExpenseRate,
    AppInfo,
    CommandError,
    NewBankAccount,
    Profile,
    Settings,
    VatMode,
    VatModeChange,
  } from "../lib/types";

  let { info }: { info: AppInfo } = $props();

  const vatModes: VatMode[] = ["non_payer", "identified", "payer"];
  const expenseRates: ExpenseRate[] = ["80", "60", "40", "30"];

  let settings = $state<Settings | null>(null);
  let profile = $state<Profile | null>(null);
  let account = $state<NewBankAccount>(blankAccount());
  let vatChange = $state<VatModeChange>({ mode: "non_payer", effective_from: localToday() });
  let errors = $state<Record<string, CommandError | null>>({});
  let notices = $state<Record<string, boolean>>({});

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
      profile = {
        ...settings.profile,
        ico: settings.profile.ico ?? "",
        dic: settings.profile.dic ?? "",
        email: settings.profile.email ?? "",
        phone: settings.profile.phone ?? "",
      };
    } catch (e) {
      errors.load = e as CommandError;
    }
  }

  $effect(() => {
    load();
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
    }
  }

  const opt = (v: string | null) => (v && v.trim() ? v : null);

  const saveProfile = () =>
    run("profile", async () => {
      if (!profile) return;
      const p = $state.snapshot(profile);
      await api.saveProfile({
        ...p,
        ico: opt(p.ico),
        dic: opt(p.dic),
        email: opt(p.email),
        phone: opt(p.phone),
      });
    });

  const addAccount = () =>
    run("account", async () => {
      const a = $state.snapshot(account);
      await api.addBankAccount({ ...a, iban: opt(a.iban) });
      account = blankAccount();
    });

  const setVatMode = () => run("vat", () => api.setVatMode($state.snapshot(vatChange)));

  const m = $derived(i18n.m.settings);
  const c = $derived(i18n.m.contacts);
</script>

<div class="screen">
  <div class="screen-header">
    <h1>{m.title}</h1>
  </div>
  <ErrorBox error={errors.load ?? null} />

  {#if profile}
    <section>
      <h2>{m.profile}</h2>
      <ErrorBox error={errors.profile ?? null} />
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
      <ErrorBox error={errors.account ?? null} />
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
      <ErrorBox error={errors.vat ?? null} />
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

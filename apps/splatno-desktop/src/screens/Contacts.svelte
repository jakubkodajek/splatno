<script lang="ts">
  // Contact list on the left, the selected or new contact on the right.
  // "Load from ARES" fills the form; nothing is saved until Save.
  import { tick } from "svelte";
  import DesignPicker from "../components/DesignPicker.svelte";
  import ErrorBox from "../components/ErrorBox.svelte";
  import { api } from "../lib/api";
  import { minorToInput, timestamp } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import { router } from "../lib/router.svelte";
  import type { CommandError, Contact, ContactData, ContactForm } from "../lib/types";

  let { initialId, createNew = false }: { initialId?: number; createNew?: boolean } = $props();

  function blank(): ContactForm {
    return {
      name: "",
      ico: "",
      dic: "",
      address: { street: "", city: "", postal_code: "", country: "CZ" },
      email: "",
      default_due_days: null,
      language: "cs",
      due_from_delivery: false,
      send_by_day: null,
      mileage_rate: null,
      mileage_rate_input: "",
      ares_snapshot: null,
      ares_fetched_at: null,
    };
  }

  let query = $state("");
  let contacts = $state<Contact[]>([]);
  let selectedId = $state<number | null>(null);
  let selectedDesign = $state<number | null>(null);
  let form = $state<ContactForm | null>(null);
  let error = $state<CommandError | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  let notice = $state<string | null>(null);
  let busy = $state(false);
  /** Counts the forms opened, so a save can tell whether its own is still
   *  the open one. */
  let opening = 0;
  /** The running save; true once it is stored. Another contact opens only
   *  then: a refused save has to be put right here, or its text is gone. */
  let saving: Promise<boolean> | null = null;

  async function loadList(): Promise<void> {
    try {
      contacts = await api.listContacts(query);
    } catch (e) {
      error = e as CommandError;
    }
  }

  $effect(() => {
    void query;
    loadList();
  });

  $effect(() => {
    // The route too: the same command again opens the same route anew.
    void router.route;
    if (createNew) startNew();
    else if (initialId !== undefined) select(initialId);
  });

  async function select(id: number): Promise<void> {
    try {
      const contact = await api.getContact(id);
      if (saving && !(await saving)) return;
      opening += 1;
      selectedId = id;
      selectedDesign = contact.design_id;
      form = toForm(contact);
      error = null;
      notice = null;
    } catch (e) {
      error = e as CommandError;
    }
  }

  function toForm(c: ContactData): ContactForm {
    return {
      name: c.name,
      ico: c.ico ?? "",
      dic: c.dic ?? "",
      address: { ...c.address },
      email: c.email ?? "",
      default_due_days: c.default_due_days,
      language: c.language,
      due_from_delivery: c.due_from_delivery ?? false,
      send_by_day: c.send_by_day ?? null,
      mileage_rate: c.mileage_rate ?? null,
      mileage_rate_input: c.mileage_rate === null || c.mileage_rate === undefined ? "" : minorToInput(c.mileage_rate),
      ares_snapshot: c.ares_snapshot,
      ares_fetched_at: c.ares_fetched_at,
    };
  }

  async function startNew(): Promise<void> {
    if (saving && !(await saving)) return;
    opening += 1;
    selectedId = null;
    form = blank();
    error = null;
    notice = null;
  }

  /** Core treats null and "" alike, but sends null for empty optionals. */
  function payload(f: ContactForm): ContactForm {
    const opt = (v: string | null) => (v && v.trim() ? v : null);
    const whole = (v: number | null) => (typeof v === "number" && Number.isFinite(v) ? v : null);
    return {
      ...f,
      ico: opt(f.ico),
      dic: opt(f.dic),
      email: opt(f.email),
      default_due_days: whole(f.default_due_days),
      send_by_day: whole(f.send_by_day),
      // Core reads the typed text; this field is only a carrier.
      mileage_rate: null,
    };
  }

  /** The box is above the form, the pressed button below or disabled. */
  async function showError(): Promise<void> {
    await tick();
    errorBox?.focus();
  }

  async function lookup(): Promise<void> {
    if (!form?.ico) return;
    busy = true;
    try {
      const found = await api.lookupAres(form.ico);
      // ARES knows the company, not how it wants to be invoiced: keep those.
      form = {
        ...toForm(found),
        email: form.email,
        language: form.language,
        default_due_days: form.default_due_days,
        due_from_delivery: form.due_from_delivery,
        send_by_day: form.send_by_day,
        mileage_rate_input: form.mileage_rate_input,
      };
      notice = i18n.m.contacts.aresLoaded(timestamp(found.ares_fetched_at));
      error = null;
    } catch (e) {
      error = e as CommandError;
      notice = null;
      await showError();
    } finally {
      busy = false;
    }
  }

  async function save(): Promise<void> {
    saving = store();
    await saving;
    saving = null;
  }

  async function store(): Promise<boolean> {
    if (!form) return false;
    const sent = $state.snapshot(form);
    const formId = selectedId;
    const opened = opening;
    busy = true;
    try {
      const data = payload(sent);
      const saved =
        formId === null ? await api.createContact(data) : await api.updateContact(formId, data);
      // Another contact opened meanwhile stays open.
      if (opening === opened) {
        selectedId = saved.id;
        selectedDesign = saved.design_id;
        // What was typed during the save stays, still unsaved.
        const typedOn = JSON.stringify($state.snapshot(form)) !== JSON.stringify(sent);
        if (!typedOn) form = toForm(saved);
        notice = typedOn ? null : i18n.m.common.saved;
        error = null;
      }
      await loadList();
      return true;
    } catch (e) {
      error = e as CommandError;
      await showError();
      return false;
    } finally {
      busy = false;
    }
  }

  const m = $derived(i18n.m.contacts);
</script>

<div class="split">
  <div class="list">
    <div class="screen-header">
      <h1>{m.title}</h1>
      <button onclick={startNew}>{m.new}</button>
    </div>
    <input type="search" bind:value={query} placeholder={m.searchPlaceholder} />
    {#if contacts.length === 0}
      <p class="muted">{m.empty}</p>
    {:else}
      <table>
        <tbody>
          {#each contacts as c (c.id)}
            <tr class="clickable" class:selected={c.id === selectedId} onclick={() => select(c.id)}>
              <td>
                <button class="link" onclick={() => select(c.id)}>{c.name}</button>
              </td>
              <td class="num mono muted">{c.ico ?? ""}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    {/if}
  </div>

  <div class="detail">
    {#if form}
      <h2>{selectedId === null ? m.new : form.name}</h2>
      <ErrorBox {error} bind:this={errorBox} />
      {#if notice}<p class="muted">{notice}</p>{/if}
      <div class="form-grid">
        <div class="ico wide">
          <label class="field">
            {m.ico}
            <input bind:value={form.ico} inputmode="numeric" maxlength="12" />
          </label>
          <button disabled={busy || !form.ico} onclick={lookup}>{m.aresLookup}</button>
        </div>
        <label class="field wide">
          {m.name}
          <input bind:value={form.name} />
        </label>
        <label class="field">
          {m.dic}
          <input bind:value={form.dic} />
        </label>
        <label class="field">
          {m.email}
          <input type="email" bind:value={form.email} />
        </label>
        <label class="field wide">
          {m.street}
          <input bind:value={form.address.street} />
        </label>
        <label class="field">
          {m.city}
          <input bind:value={form.address.city} />
        </label>
        <label class="field">
          {m.postalCode}
          <input bind:value={form.address.postal_code} />
        </label>
        <label class="field">
          {m.country}
          <input bind:value={form.address.country} maxlength="2" />
        </label>
        <label class="field">
          {m.defaultDueDays}
          <input class="number" type="number" min="0" max="365" bind:value={form.default_due_days} />
        </label>
        <label class="field">
          {m.invoiceLanguage}
          <select bind:value={form.language}>
            <option value="cs">{i18n.m.language.cs}</option>
            <option value="en">{i18n.m.language.en}</option>
          </select>
        </label>
      </div>
      <section class="rules">
        <h3>{m.rulesTitle}</h3>
        <p class="hint">{m.rulesHint}</p>
        <div class="form-grid">
          <label class="check wide">
            <input type="checkbox" bind:checked={form.due_from_delivery} />
            {m.dueFromDelivery}
          </label>
          <label class="field">
            {m.sendByDay}
            <input class="number" type="number" min="1" max="28" bind:value={form.send_by_day} />
            <span class="hint">{m.sendByDayHint}</span>
          </label>
          <label class="field">
            {m.mileageRate}
            <input class="number" inputmode="decimal" bind:value={form.mileage_rate_input} />
            <span class="hint">{m.mileageRateHint}</span>
          </label>
        </div>
      </section>
      {#if form.ares_fetched_at}
        <p class="hint">{m.aresFetchedAt(timestamp(form.ares_fetched_at))}</p>
      {/if}
      <div>
        <button class="primary" disabled={busy} onclick={save}>{i18n.m.common.save}</button>
      </div>
      {#if selectedId !== null}
        {#key selectedId}
          <DesignPicker
            contactId={selectedId}
            designId={selectedDesign}
            language={form.language}
            onsaved={(id) => (selectedDesign = id)}
          />
        {/key}
      {:else}
        <p class="hint">{m.designAfterSave}</p>
      {/if}
    {:else}
      <p class="muted">{m.pickToEdit}</p>
    {/if}
  </div>
</div>

<style>
  .split {
    display: grid;
    grid-template-columns: minmax(280px, 380px) 1fr;
    min-height: 100%;
  }
  .list {
    border-right: 1px solid var(--border);
    background: var(--sidebar);
    padding: var(--space-6);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .detail {
    padding: var(--space-8) var(--space-10);
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
    max-width: 880px;
  }
  .ico {
    display: flex;
    align-items: flex-end;
    gap: var(--space-3);
  }
  .rules {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .rules h3 {
    margin: 0;
  }
  tr.selected td {
    background: var(--accent-subtle);
    color: var(--accent);
    font-weight: var(--weight-bold);
  }
</style>

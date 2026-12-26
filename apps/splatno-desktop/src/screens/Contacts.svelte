<script lang="ts">
  // Contact list on the left, the selected or new contact on the right.
  // "Load from ARES" fills the form; nothing is saved until Save.
  import DesignPicker from "../components/DesignPicker.svelte";
  import ErrorBox from "../components/ErrorBox.svelte";
  import { api } from "../lib/api";
  import { timestamp } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import type { CommandError, Contact, ContactData } from "../lib/types";

  let { initialId, createNew = false }: { initialId?: number; createNew?: boolean } = $props();

  function blank(): ContactData {
    return {
      name: "",
      ico: "",
      dic: "",
      address: { street: "", city: "", postal_code: "", country: "CZ" },
      email: "",
      default_due_days: null,
      language: "cs",
      ares_snapshot: null,
      ares_fetched_at: null,
    };
  }

  let query = $state("");
  let contacts = $state<Contact[]>([]);
  let selectedId = $state<number | null>(null);
  let selectedDesign = $state<number | null>(null);
  let form = $state<ContactData | null>(null);
  let error = $state<CommandError | null>(null);
  let notice = $state<string | null>(null);
  let busy = $state(false);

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
    if (createNew) startNew();
    else if (initialId !== undefined) select(initialId);
  });

  async function select(id: number): Promise<void> {
    try {
      const contact = await api.getContact(id);
      selectedId = id;
      selectedDesign = contact.design_id;
      form = toForm(contact);
      error = null;
      notice = null;
    } catch (e) {
      error = e as CommandError;
    }
  }

  function toForm(c: ContactData): ContactData {
    return {
      name: c.name,
      ico: c.ico ?? "",
      dic: c.dic ?? "",
      address: { ...c.address },
      email: c.email ?? "",
      default_due_days: c.default_due_days,
      language: c.language,
      ares_snapshot: c.ares_snapshot,
      ares_fetched_at: c.ares_fetched_at,
    };
  }

  function startNew(): void {
    selectedId = null;
    form = blank();
    error = null;
    notice = null;
  }

  /** Core treats null and "" alike, but sends null for empty optionals. */
  function payload(f: ContactData): ContactData {
    const opt = (v: string | null) => (v && v.trim() ? v : null);
    return {
      ...f,
      ico: opt(f.ico),
      dic: opt(f.dic),
      email: opt(f.email),
      default_due_days:
        typeof f.default_due_days === "number" && Number.isFinite(f.default_due_days)
          ? f.default_due_days
          : null,
    };
  }

  async function lookup(): Promise<void> {
    if (!form?.ico) return;
    busy = true;
    try {
      const found = await api.lookupAres(form.ico);
      form = { ...toForm(found), email: form.email, default_due_days: form.default_due_days };
      notice = i18n.m.contacts.aresLoaded(timestamp(found.ares_fetched_at));
      error = null;
    } catch (e) {
      error = e as CommandError;
      notice = null;
    } finally {
      busy = false;
    }
  }

  async function save(): Promise<void> {
    if (!form) return;
    busy = true;
    try {
      const data = payload($state.snapshot(form));
      const saved =
        selectedId === null
          ? await api.createContact(data)
          : await api.updateContact(selectedId, data);
      selectedId = saved.id;
      selectedDesign = saved.design_id;
      form = toForm(saved);
      notice = i18n.m.common.saved;
      error = null;
      await loadList();
    } catch (e) {
      error = e as CommandError;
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
      <ErrorBox {error} />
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
  tr.selected td {
    background: var(--accent-subtle);
    color: var(--accent);
    font-weight: var(--weight-bold);
  }
</style>

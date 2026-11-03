<script lang="ts">
  import ErrorBox from "../components/ErrorBox.svelte";
  import StatusLabel from "../components/StatusLabel.svelte";
  import { newDraft } from "../lib/actions";
  import { api } from "../lib/api";
  import { date, money } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import { router } from "../lib/router.svelte";
  import type { CommandError, Contact, InvoiceRow, InvoiceStatus } from "../lib/types";

  let { focusSearch = false }: { focusSearch?: boolean } = $props();

  const PAGE_SIZE = 100;
  const statuses: InvoiceStatus[] = ["draft", "issued", "partially_paid", "paid", "cancelled"];
  const thisYear = new Date().getFullYear();
  const years = Array.from({ length: 6 }, (_, i) => thisYear - i);

  let status = $state<InvoiceStatus | "">("");
  let year = $state<number | "">("");
  let contactId = $state<number | "">("");
  let query = $state("");
  let rows = $state<InvoiceRow[]>([]);
  let hasMore = $state(false);
  let contacts = $state<Contact[]>([]);
  let error = $state<CommandError | null>(null);
  let searchInput: HTMLInputElement | undefined = $state();

  $effect(() => {
    if (focusSearch) searchInput?.focus();
  });

  $effect(() => {
    api.listContacts("").then((c) => (contacts = c)).catch((e: CommandError) => (error = e));
  });

  async function load(offset: number): Promise<void> {
    try {
      const page = await api.listInvoices({
        status: status || null,
        year: year || null,
        contact_id: contactId || null,
        offset,
      });
      rows = offset === 0 ? page : [...rows, ...page];
      hasMore = page.length === PAGE_SIZE;
      error = null;
    } catch (e) {
      error = e as CommandError;
    }
  }

  // Reload from the first page whenever a filter changes.
  $effect(() => {
    void [status, year, contactId];
    load(0);
  });

  // Text search over what is loaded: number or customer name.
  const visible = $derived.by(() => {
    const q = query.trim().toLocaleLowerCase();
    if (!q) return rows;
    return rows.filter(
      (r) =>
        (r.number ?? "").toLocaleLowerCase().includes(q) ||
        r.customer_name.toLocaleLowerCase().includes(q),
    );
  });

  const m = $derived(i18n.m.invoices);
</script>

<div class="screen">
  <div class="screen-header">
    <h1>{m.title}</h1>
    <button class="primary" onclick={newDraft}>{m.new}</button>
  </div>

  <div class="toolbar">
    <label class="field">
      {i18n.m.common.search}
      <input
        bind:this={searchInput}
        bind:value={query}
        type="search"
        placeholder={m.searchPlaceholder}
      />
    </label>
    <label class="field">
      {m.filterStatus}
      <select bind:value={status}>
        <option value="">{i18n.m.common.all}</option>
        {#each statuses as s (s)}
          <option value={s}>{i18n.m.status[s]}</option>
        {/each}
      </select>
    </label>
    <label class="field">
      {m.filterYear}
      <select bind:value={year}>
        <option value="">{i18n.m.common.all}</option>
        {#each years as y (y)}
          <option value={y}>{y}</option>
        {/each}
      </select>
    </label>
    <label class="field">
      {m.filterContact}
      <select bind:value={contactId}>
        <option value="">{i18n.m.common.all}</option>
        {#each contacts as c (c.id)}
          <option value={c.id}>{c.name}</option>
        {/each}
      </select>
    </label>
  </div>

  <ErrorBox {error} />

  {#if visible.length === 0}
    <p class="muted">{m.empty}</p>
  {:else}
    <table>
      <thead>
        <tr>
          <th>{m.number}</th>
          <th>{m.customer}</th>
          <th>{m.issueDate}</th>
          <th>{m.dueDate}</th>
          <th>{m.status}</th>
          <th>{m.origin}</th>
          <th class="num">{m.total}</th>
        </tr>
      </thead>
      <tbody>
        {#each visible as row (row.id)}
          <tr class="clickable" onclick={() => router.go({ name: "invoice", id: row.id })}>
            <td class="mono">
              <button class="link" onclick={() => router.go({ name: "invoice", id: row.id })}>
                {row.number ?? m.draftNumber}
              </button>
            </td>
            <td>{row.customer_name || i18n.m.common.none}</td>
            <td>{date(row.issue_date)}</td>
            <td>{date(row.due_date)}</td>
            <td><StatusLabel status={row.status} overdue={row.overdue} /></td>
            <td class="muted">{i18n.m.actor[row.created_by]}</td>
            <td class="num">{money(row.total, row.currency)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if hasMore}
      <div><button onclick={() => load(rows.length)}>{m.loadMore}</button></div>
    {/if}
  {/if}
</div>

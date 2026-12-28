<script lang="ts">
  import ErrorBox from "../components/ErrorBox.svelte";
  import StatusLabel from "../components/StatusLabel.svelte";
  import TagChip from "../components/TagChip.svelte";
  import TagPicker from "../components/TagPicker.svelte";
  import { newDraft } from "../lib/actions";
  import { api } from "../lib/api";
  import { date, money } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import { router } from "../lib/router.svelte";
  import { refresh } from "../lib/refresh.svelte";
  import type { CommandError, Contact, InvoiceRow, InvoiceStatus, Tag } from "../lib/types";

  let { focusSearch = false }: { focusSearch?: boolean } = $props();

  const PAGE_SIZE = 100;
  const statuses: InvoiceStatus[] = ["draft", "issued", "partially_paid", "paid", "cancelled"];
  const thisYear = new Date().getFullYear();
  const years = Array.from({ length: 6 }, (_, i) => thisYear - i);

  let status = $state<InvoiceStatus | "">("");
  let year = $state<number | "">("");
  let contactId = $state<number | "">("");
  let tagId = $state<number | null>(null);
  let tags = $state<Tag[]>([]);
  let query = $state("");
  let rows = $state<InvoiceRow[]>([]);
  let hasMore = $state(false);
  let contacts = $state<Contact[]>([]);
  let error = $state<CommandError | null>(null);
  let searchInput: HTMLInputElement | undefined = $state();

  $effect(() => {
    // The route too: pressing Ctrl+F again opens the same route anew.
    void router.route;
    if (focusSearch) searchInput?.focus();
  });

  $effect(() => {
    api.listContacts("").then((c) => (contacts = c)).catch((e: CommandError) => (error = e));
  });

  $effect(() => {
    void refresh.tick;
    api
      .listTags()
      .then((t) => {
        tags = t;
        // A deleted tag can no longer filter.
        if (tagId !== null && !t.some((tag) => tag.id === tagId)) tagId = null;
      })
      .catch((e: CommandError) => (error = e));
  });

  async function load(offset: number): Promise<void> {
    try {
      const page = await api.listInvoices({
        status: status || null,
        year: year || null,
        contact_id: contactId || null,
        tag_id: tagId,
        offset,
      });
      // An invoice added meanwhile (by the CLI or an AI) shifts the pages, so
      // the next one can repeat a row; the list needs each id once.
      const shown = new Set(offset === 0 ? [] : rows.map((r) => r.id));
      rows = [...(offset === 0 ? [] : rows), ...page.filter((r) => !shown.has(r.id))];
      hasMore = page.length === PAGE_SIZE;
      error = null;
    } catch (e) {
      error = e as CommandError;
    }
  }

  // Reload from the first page whenever a filter changes.
  $effect(() => {
    void [status, year, contactId, tagId];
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

  {#if tags.length > 0}
    <div class="tag-filter">
      <span class="filter-label">{m.filterTag}</span>
      <TagPicker
        {tags}
        selected={tagId === null ? [] : [tagId]}
        multiple={false}
        label={m.filterTag}
        onchange={(ids) => (tagId = ids[0] ?? null)}
      />
    </div>
  {/if}

  <ErrorBox {error} />

  {#if visible.length === 0}
    <p class="muted">{m.empty}</p>
  {:else}
    <table>
      <thead>
        <tr>
          <th>{m.number}</th>
          <th>{m.customer}</th>
          <th>{m.tags}</th>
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
            <td class="customer">{row.customer_name || i18n.m.common.none}</td>
            <td class="tags-cell">
              {#if row.tags.length > 0}
                <div class="row-tags">
                  {#each row.tags as tag (tag.id)}
                    <span class="row-tag" title={tag.name}><TagChip {tag} /></span>
                  {/each}
                </div>
              {:else}
                <span class="muted">{i18n.m.common.none}</span>
              {/if}
            </td>
            <td class="nowrap">{date(row.issue_date)}</td>
            <td class="nowrap">{date(row.due_date)}</td>
            <td>
              <StatusLabel status={row.status} overdue={row.overdue} />
              {#if row.payment_reversed}
                <div class="warning small">{i18n.m.owed.reversed}</div>
              {/if}
            </td>
            <td class="muted nowrap">{i18n.m.actor[row.created_by]}</td>
            <td class="num">
              {money(row.total, row.currency)}
              {#if row.outstanding > 0 && (row.received > 0 || row.payment_reversed)}
                <div class="muted small">
                  {i18n.m.owed.restOf(money(row.outstanding, row.currency))}
                </div>
              {/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if hasMore}
      <div><button onclick={() => load(rows.length)}>{m.loadMore}</button></div>
    {/if}
  {/if}
</div>

<style>
  .tag-filter {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    flex-wrap: wrap;
  }
  .filter-label {
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    color: var(--text-muted);
  }
  .customer {
    min-width: 120px;
  }
  .warning {
    color: var(--warning);
  }
  /* Up to three tags (core's limit) in a fixed-width column. Chips wrap
     onto a second line rather than widening the table, and a long name
     ends in an ellipsis (the full name is in the tooltip). */
  .tags-cell {
    width: 220px;
    max-width: 220px;
  }
  .row-tags {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1);
    padding: var(--space-1) 0;
  }
  .row-tag {
    display: flex;
    min-width: 0;
    max-width: 100%;
  }
  .row-tag :global(.chip) {
    min-width: 0;
  }
</style>

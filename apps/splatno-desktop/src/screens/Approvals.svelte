<script lang="ts">
  // Requests from AI clients. Each shows the invoice exactly as it will be
  // issued: current draft, current contact, supplier profile and account.
  import { tick } from "svelte";
  import ErrorBox from "../components/ErrorBox.svelte";
  import { api } from "../lib/api";
  import { date, decimalToInput, money, timestamp } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import { refresh } from "../lib/refresh.svelte";
  import { router } from "../lib/router.svelte";
  import type { Address, ApprovalItem, CommandError, Uuid } from "../lib/types";

  let items = $state<ApprovalItem[]>([]);
  let loaded = $state(false);
  let error = $state<CommandError | null>(null);
  let errorFor = $state<Uuid | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  /** The refused request may be gone from the reloaded list. */
  const errorInList = $derived(items.some((item) => item.request.id === errorFor));
  let reasons = $state<Record<Uuid, string>>({});
  /** PNG pages of each request's invoice, rendered by core. */
  let previews = $state<Record<Uuid, string[]>>({});
  let busy = $state(false);

  async function load(): Promise<void> {
    try {
      items = await api.listApprovals();
      loaded = true;
      for (const item of items) {
        const invoiceId = item.detail.invoice.id;
        api
          .renderPreview(invoiceId)
          .then((pages) => (previews[invoiceId] = pages))
          .catch(() => (previews[invoiceId] = []));
      }
    } catch (e) {
      error = e as CommandError;
      errorFor = null;
    }
  }

  $effect(() => {
    void refresh.tick;
    load();
  });

  async function decide(id: Uuid, action: () => Promise<unknown>): Promise<void> {
    busy = true;
    try {
      await action();
      error = null;
      errorFor = null;
      refresh.bump();
    } catch (e) {
      error = e as CommandError;
      errorFor = id;
      await load();
      await tick();
      errorBox?.focus();
    } finally {
      busy = false;
    }
  }

  function addressLine(a: Address): string {
    return [a.street, `${a.postal_code} ${a.city}`.trim(), a.country].filter(Boolean).join(", ");
  }

  const m = $derived(i18n.m.approvals);
</script>

<div class="screen">
  <div class="screen-header">
    <h1>{m.title}</h1>
  </div>

  {#if !errorInList}<ErrorBox {error} bind:this={errorBox} />{/if}

  {#if loaded && items.length === 0}
    <p class="muted">{m.empty}</p>
  {/if}

  {#each items as item (item.request.id)}
    {@const inv = item.detail.invoice}
    {@const contact = item.detail.contact}
    <article>
      <header>
        <h2>{m.kind[item.request.action]}</h2>
        <p class="muted small">
          {m.requestedBy(i18n.m.actor[item.request.requested_by], timestamp(item.request.created_at))}
        </p>
      </header>

      {#if !item.is_current}
        <p class="warning">{m.changed}</p>
      {/if}

      <p>{m.willBeIssued}</p>
      <div class="parties">
        <div>
          <h3>{i18n.m.editor.supplier}</h3>
          {#if item.profile}
            <p>{item.profile.name}</p>
            <p class="muted">{addressLine(item.profile.address)}</p>
            <p class="muted">
              {i18n.m.contacts.ico} {item.profile.ico ?? i18n.m.common.none}
            </p>
          {:else}
            <p class="error-text">{m.noProfile}</p>
          {/if}
          {#if item.bank_account}
            <p class="muted mono">
              {i18n.m.editor.bankAccount}: {item.bank_account.account_number}/{item.bank_account
                .bank_code}
            </p>
          {:else}
            <p class="error-text">{m.noAccount}</p>
          {/if}
        </div>
        <div>
          <h3>{i18n.m.editor.customer}</h3>
          {#if contact}
            <p>{contact.name}</p>
            <p class="muted">{addressLine(contact.address)}</p>
            <p class="muted">
              {i18n.m.contacts.ico} {contact.ico ?? i18n.m.common.none}
              {#if contact.dic}· {i18n.m.contacts.dic} {contact.dic}{/if}
            </p>
          {:else}
            <p class="error-text">{i18n.m.editor.pickCustomer}</p>
          {/if}
        </div>
        <div>
          <h3>{i18n.m.editor.issueDate}</h3>
          <p>{inv.issue_date ? date(inv.issue_date) : m.issueOnApproval}</p>
          <p>{m.dueIn(inv.due_days)}</p>
          <p class="muted">{i18n.m.language[inv.language]} · {inv.currency}</p>
        </div>
      </div>

      <table>
        <thead>
          <tr>
            <th>{i18n.m.editor.description}</th>
            <th class="num">{i18n.m.editor.quantity}</th>
            <th>{i18n.m.editor.unit}</th>
            <th class="num">{i18n.m.editor.unitPrice}</th>
            <th class="num">{i18n.m.editor.lineTotal}</th>
          </tr>
        </thead>
        <tbody>
          {#each inv.lines as line (line.position)}
            <tr>
              <td>{line.description}</td>
              <td class="num">{decimalToInput(line.quantity)}</td>
              <td>{line.unit}</td>
              <td class="num">{money(line.unit_price, inv.currency)}</td>
              <td class="num">{money(line.total, inv.currency)}</td>
            </tr>
          {/each}
          <tr class="grand">
            <td colspan="4">{i18n.m.editor.total}</td>
            <td class="num">{money(inv.totals.total, inv.currency)}</td>
          </tr>
        </tbody>
      </table>
      {#if inv.note}<p class="muted">{inv.note}</p>{/if}
      {#if (previews[inv.id] ?? []).length > 0}
        <div class="pages">
          {#each previews[inv.id] ?? [] as page, i (i)}
            <img src={page} alt="{i18n.m.editor.preview} {i + 1}" />
          {/each}
        </div>
      {/if}
      <p class="hint">{m.supplierNote}</p>

      {#if errorFor === item.request.id}<ErrorBox {error} bind:this={errorBox} />{/if}

      <div class="decide">
        <button
          class="primary"
          disabled={busy || !item.is_current}
          onclick={() => decide(item.request.id, () => api.approve(item.request.id))}
        >
          {m.approve}
        </button>
        <button class="link" onclick={() => router.go({ name: "invoice", id: inv.id })}>
          {i18n.m.common.edit}
        </button>
        <span class="spacer"></span>
        <label class="field reason">
          {m.reason}
          <input bind:value={reasons[item.request.id]} placeholder={m.reasonHint} />
        </label>
        <button
          class="danger"
          disabled={busy || !(reasons[item.request.id] ?? "").trim()}
          onclick={() =>
            decide(item.request.id, () =>
              api.reject(item.request.id, reasons[item.request.id] ?? ""),
            )}
        >
          {m.reject}
        </button>
      </div>
    </article>
  {/each}
</div>

<style>
  article {
    background: var(--surface);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    padding: var(--space-6);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .parties {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--space-6);
  }
  .pages {
    display: flex;
    gap: var(--space-3);
  }
  .pages img {
    width: min(420px, 100%);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--paper);
  }
  .grand td {
    font-weight: var(--weight-bold);
  }
  .decide {
    display: flex;
    align-items: flex-end;
    gap: var(--space-3);
  }
  .spacer {
    flex: 1;
  }
  .reason input {
    width: 320px;
  }
  .warning {
    color: var(--warning);
  }
</style>

<script lang="ts">
  // The dashboard's word on bank sync when something needs the user: the
  // downloads stopped, days are missing, or the bank took a payment back.
  // Without this, "no payment" and "not downloading" look the same.
  import BankGap from "./BankGap.svelte";
  import { onlyPassing } from "../lib/bank";
  import { date } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import { router } from "../lib/router.svelte";
  import type { BankOverview, ConnectionView } from "../lib/types";

  let {
    connections,
    reversed,
    onchanged,
  }: {
    connections: ConnectionView[];
    reversed: BankOverview["reversed_payments"];
    onchanged: () => Promise<void>;
  } = $props();

  const m = $derived(i18n.m.payments);
  const connected = $derived(connections.filter((c) => c.provider === "fio"));
  const stopped = $derived(connected.filter((c) => c.last_error !== null || !c.token_set));
  const gaps = $derived(connections.filter((c) => c.gap !== null));
  const label = (account: ConnectionView) => (connections.length > 1 ? account.label : null);
</script>

{#if stopped.length > 0 || gaps.length > 0 || reversed.length > 0}
  <section class="card" aria-labelledby="bank-notices">
    <h2 id="bank-notices" tabindex="-1">{m.noticesTitle}</h2>
    {#each stopped as account (account.bank_account_id)}
      <div class="notice">
        <p class="warning">
          {onlyPassing(account)
            ? m.lastDownloadFailed(label(account))
            : m.notDownloading(label(account))}
          {#if account.synced_to}{m.lastDay(date(account.synced_to))}{/if}
        </p>
        <button onclick={() => router.go({ name: "settings", section: "bank" })}>
          {m.findOutWhy}
        </button>
      </div>
    {/each}
    {#each gaps as account (account.bank_account_id)}
      <BankGap connection={account} label={label(account)} {onchanged} />
    {/each}
    {#each reversed as item (item.movement.id)}
      <div class="notice">
        <p class="warning">{m.reversedFor(item.number)}</p>
        <button onclick={() => router.go({ name: "payments" })}>{m.showPayments}</button>
      </div>
    {/each}
  </section>
{/if}

<style>
  .notice {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }
  .warning {
    color: var(--warning);
  }
</style>

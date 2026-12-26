<script lang="ts">
  // One connected account on the Platby screen: when it was last downloaded,
  // what went wrong, and a button to download now.
  import { onDestroy, tick } from "svelte";
  import BankGap from "./BankGap.svelte";
  import ErrorBox from "./ErrorBox.svelte";
  import { api } from "../lib/api";
  import { openErrors, waitSeconds } from "../lib/bank";
  import { date, timestamp } from "../lib/format";
  import { errorMessage, i18n } from "../lib/i18n/index.svelte";
  import type { CommandError, ConnectionView, SyncReport } from "../lib/types";

  let {
    account,
    onchanged,
  }: { account: ConnectionView; onchanged: () => Promise<void> } = $props();

  let running = $state(false);
  let report = $state<SyncReport | null>(null);
  let error = $state<CommandError | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  let now = $state(Date.now());

  const timer = setInterval(() => (now = Date.now()), 1000);
  onDestroy(() => clearInterval(timer));

  const m = $derived(i18n.m.payments);
  const uid = $derived(`download-${account.bank_account_id}`);
  const wait = $derived(waitSeconds(account, now));
  const blocked = $derived(running || wait > 0);

  async function download(): Promise<void> {
    if (blocked) return;
    running = true;
    report = null;
    error = null;
    try {
      report = await api.syncBankAccount(account.bank_account_id);
    } catch (e) {
      error = e as CommandError;
    }
    await onchanged();
    now = Date.now();
    running = false;
    // The button keeps the focus, unless it went away with the token.
    await tick();
    if (error && document.activeElement === document.body) errorBox?.focus();
  }
</script>

<div class="account">
  <div class="row">
    <p class="hint">
      {account.last_success_at
        ? m.accountState(account.label, timestamp(account.last_success_at))
        : m.accountNever(account.label)}
    </p>
    {#if account.token_set}
      <!-- aria-disabled, not disabled: the pressed button keeps the focus. -->
      <button
        aria-disabled={blocked}
        aria-label={m.actionFor(m.download, account.label)}
        aria-describedby="{uid}-wait"
        onclick={download}
      >
        {m.download}
      </button>
    {/if}
    <span class="hint" id="{uid}-wait">
      {#if !running && wait > 0}{i18n.m.bank.wait(wait)}{/if}
    </span>
  </div>
  <div role="status">
    {#if running}
      <p class="muted">{i18n.m.bank.syncing}</p>
    {:else if report}
      <p class="positive">{m.downloaded(report.inserted)}</p>
      {#each report.changed as moved (moved.bank_ref)}
        <p class="warning">
          {i18n.m.bank.changedDay(moved.bank_ref, date(moved.stored_on), date(moved.reported_on))}
        </p>
      {/each}
    {/if}
  </div>
  <ErrorBox {error} bind:this={errorBox} />
  {#if !running}
    {#each openErrors(account, error?.code) as { code } (code)}
      <p class="error-text">{errorMessage({ code, issues: [] })}</p>
    {/each}
  {/if}
  <BankGap connection={account} label={account.label} {onchanged} />
</div>

<style>
  .account {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-4);
  }
  button[aria-disabled="true"] {
    color: var(--text-muted);
    cursor: default;
    opacity: 0.6;
  }
  .positive {
    color: var(--positive);
  }
  .warning {
    color: var(--warning);
  }
</style>

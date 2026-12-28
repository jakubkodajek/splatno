<script lang="ts">
  // The bank connection of one account: where its movements come from, the
  // token, checking the connection and downloading. The token only goes in:
  // the field is emptied once it is saved, and core never sends it back.
  import { onDestroy, tick } from "svelte";
  import BankGap from "./BankGap.svelte";
  import ErrorBox from "./ErrorBox.svelte";
  import { api } from "../lib/api";
  import { isKeychainError, openErrors, waitSeconds } from "../lib/bank";
  import { date, timestamp } from "../lib/format";
  import { errorMessage, i18n } from "../lib/i18n/index.svelte";
  import { refresh } from "../lib/refresh.svelte";
  import { router } from "../lib/router.svelte";
  import type { BankProvider, CommandError, ConnectionView, SyncReport } from "../lib/types";

  let {
    connection,
    onchanged,
  }: { connection: ConnectionView; onchanged: () => Promise<void> } = $props();

  type Action = "provider" | "token" | "remove" | "verify" | "sync";

  const providers: BankProvider[] = ["none", "fio", "moneta", "other"];
  const FIO_BANK_CODE = "2010";

  /** The unsaved choice; null = as stored. */
  let choice = $state<BankProvider | null>(null);
  let token = $state("");
  let replacing = $state(false);
  let removing = $state(false);
  let running = $state<Action | null>(null);
  let error = $state<CommandError | null>(null);
  let failed = $state<Action | null>(null);
  let notice = $state<string | null>(null);
  /** The token was forgotten, but this computer has no password store. */
  let tokenMayRemain = $state(false);
  let report = $state<SyncReport | null>(null);
  let now = $state(Date.now());
  let tokenInput: HTMLInputElement | undefined = $state();
  let result: HTMLDivElement | undefined = $state();
  let errorBox: ErrorBox | undefined = $state();
  let root: HTMLDivElement | undefined = $state();
  let removePanel: HTMLDivElement | undefined = $state();
  let replaceButton: HTMLButtonElement | undefined = $state();
  let removeButton: HTMLButtonElement | undefined = $state();

  const timer = setInterval(() => (now = Date.now()), 1000);
  onDestroy(() => clearInterval(timer));

  const m = $derived(i18n.m.bank);
  const uid = $derived(`bank-${connection.bank_account_id}`);
  const isFioAccount = $derived(connection.bank_code === FIO_BANK_CODE);
  const selected = $derived(choice ?? connection.provider);
  const deletesToken = $derived(
    connection.token_set && connection.provider === "fio" && selected !== "fio",
  );
  const wait = $derived(waitSeconds(connection, now));
  const blocked = $derived(running !== null || wait > 0);
  /** Saved, but the system does not hand it over: no green mark then. */
  const unreadable = $derived(
    connection.token_set && isKeychainError(error ? error.code : connection.last_error),
  );
  /** The token had to go first and could not, so nothing changed. */
  const removeFailed = $derived(
    (failed === "remove" || failed === "provider") && isKeychainError(error?.code),
  );
  const tokenError = $derived(failed === "token" && error?.code === "validation_failed");

  function available(provider: BankProvider): boolean {
    if (provider === "moneta") return false;
    return provider !== "fio" || isFioAccount;
  }

  /** Runs one action and reloads the connection, also after a failure: that
   *  is stored with it, and so is the time of the next allowed request. */
  async function run(action: Action, work: () => Promise<string | null>): Promise<void> {
    if (running) return;
    running = action;
    error = null;
    failed = null;
    notice = null;
    tokenMayRemain = false;
    report = null;
    try {
      notice = await work();
    } catch (e) {
      error = e as CommandError;
      failed = action;
    }
    await onchanged();
    now = Date.now();
    running = null;
    // The pressed button may be gone or was disabled. The two request
    // buttons keep the focus themselves, unless they went with the token.
    await tick();
    const keepsFocus =
      (action === "verify" || action === "sync") && document.activeElement !== document.body;
    if (keepsFocus) return;
    if (failed === "token") tokenInput?.focus();
    else if (failed) errorBox?.focus();
    else result?.focus();
  }

  const saveProvider = () =>
    run("provider", async () => {
      const done = await api.setBankProvider(connection.bank_account_id, selected);
      tokenMayRemain = done.token_may_remain;
      choice = null;
      token = "";
      replacing = false;
      removing = false;
      return i18n.m.common.saved;
    });

  const saveToken = () =>
    run("token", async () => {
      await api.saveBankToken(connection.bank_account_id, token);
      token = "";
      replacing = false;
      return m.tokenSavedNotice;
    });

  const removeToken = () =>
    run("remove", async () => {
      const done = await api.removeBankToken(connection.bank_account_id);
      tokenMayRemain = done.token_may_remain;
      removing = false;
      return tokenMayRemain ? null : m.removed;
    });

  function verify(): void {
    if (blocked) return;
    run("verify", async () => {
      await api.verifyBankConnection(connection.bank_account_id);
      return m.verified;
    });
  }

  function sync(): void {
    if (blocked) return;
    run("sync", async () => {
      report = await api.syncBankAccount(connection.bank_account_id);
      refresh.bump();
      return null;
    });
  }

  async function toggleReplace(): Promise<void> {
    token = "";
    replacing = !replacing;
    removing = false;
    if (failed === "token") error = null;
    await tick();
    (replacing ? tokenInput : replaceButton)?.focus();
  }

  async function toggleRemove(): Promise<void> {
    token = "";
    removing = !removing;
    replacing = false;
    await tick();
    (removing ? removePanel : removeButton)?.focus();
  }

  async function cancelProvider(): Promise<void> {
    choice = null;
    await tick();
    root?.querySelector<HTMLInputElement>("input[type=radio]:checked")?.focus();
  }

  /** Closes an open panel with Escape, like its Zrušit button. */
  function onEscape(event: KeyboardEvent, close: () => void): void {
    if (event.key === "Escape" && running === null) close();
  }
</script>

<div class="connection" role="group" aria-labelledby="{uid}-title" bind:this={root}>
  <h3 id="{uid}-title" tabindex="-1">
    {connection.label}
    <span class="muted mono">
      {connection.account_number}/{connection.bank_code} · {connection.currency}
    </span>
  </h3>

  <fieldset disabled={running !== null}>
    <legend>{m.source}</legend>
    <div class="choices">
      {#each providers as provider (provider)}
        <label class="check" class:muted={!available(provider)}>
          <input
            type="radio"
            name="{uid}-provider"
            value={provider}
            checked={selected === provider}
            disabled={!available(provider)}
            onchange={() => (choice = provider)}
          />
          {m.provider[provider]}
        </label>
      {/each}
    </div>
    {#if !isFioAccount}<p class="hint">{m.fioWrongBank(connection.bank_code)}</p>{/if}
    {#if selected === "other"}<p class="hint">{m.otherHint}</p>{/if}
  </fieldset>

  {#if selected !== connection.provider}
    {#if deletesToken}<p class="warning">{m.deletesToken}</p>{/if}
    <div class="row">
      <button class="primary" disabled={running !== null} onclick={saveProvider}>
        {deletesToken ? m.saveProviderDeletes : m.saveProvider}
      </button>
      <button disabled={running !== null} onclick={cancelProvider}>
        {i18n.m.common.cancel}
      </button>
    </div>
  {:else if connection.provider === "fio"}
    <div class="row">
      <span class="pill" class:positive={connection.token_set && !unreadable}>
        <span class="dot" aria-hidden="true"></span>
        {unreadable ? m.tokenUnreadable : connection.token_set ? m.tokenSaved : m.tokenMissing}
      </span>
      {#if connection.token_set}
        <button
          bind:this={replaceButton}
          disabled={running !== null}
          aria-expanded={replacing}
          onclick={toggleReplace}
        >
          {m.replaceToken}
        </button>
        <button
          class="danger"
          bind:this={removeButton}
          disabled={running !== null}
          aria-expanded={removing}
          onclick={toggleRemove}
        >
          {m.removeToken}
        </button>
      {/if}
    </div>

    {#if removing && connection.token_set}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div
        class="panel"
        role="group"
        aria-label={m.removeToken}
        tabindex="-1"
        bind:this={removePanel}
        onkeydown={(event) => onEscape(event, toggleRemove)}
      >
        <p>{m.removeConfirm}</p>
        <div class="row">
          <button class="danger" disabled={running !== null} onclick={removeToken}>
            {m.removeYes}
          </button>
          <button disabled={running !== null} onclick={toggleRemove}>
            {i18n.m.common.cancel}
          </button>
        </div>
      </div>
    {/if}

    {#if !connection.token_set || replacing}
      <form
        onsubmit={(event) => {
          event.preventDefault();
          saveToken();
        }}
      >
        <div class="hint help" id="{uid}-help">
          <p>{m.tokenIntro}</p>
          <ol>
            {#each m.tokenSteps as step (step)}<li>{step}</li>{/each}
          </ol>
          <p>{m.tokenOnlyHere}</p>
          <p>{m.tokenStorage}</p>
        </div>
        <label class="field">
          {connection.token_set ? m.newToken : m.token}
          <input
            type="password"
            autocomplete="off"
            spellcheck="false"
            bind:this={tokenInput}
            bind:value={token}
            readonly={running !== null}
            aria-invalid={tokenError}
            aria-describedby="{uid}-help"
            onkeydown={(event) => {
              if (replacing) onEscape(event, toggleReplace);
            }}
          />
        </label>
        <div class="row">
          <button class="primary" type="submit" disabled={running !== null || !token.trim()}>
            {running === "token" ? m.savingToken : m.saveToken}
          </button>
          {#if replacing}
            <button type="button" disabled={running !== null} onclick={toggleReplace}>
              {i18n.m.common.cancel}
            </button>
          {/if}
        </div>
      </form>
    {/if}

    {#if connection.token_set}
      <!-- aria-disabled, not disabled: the pressed button keeps the focus. -->
      <div class="row">
        <button
          class:primary={!connection.verified_at && !replacing}
          aria-disabled={blocked}
          aria-describedby="{uid}-wait"
          onclick={verify}
        >
          {m.verify}
        </button>
        <button aria-disabled={blocked} aria-describedby="{uid}-wait" onclick={sync}>
          {m.sync}
        </button>
        <span class="hint" id="{uid}-wait">
          {#if running === null && wait > 0}{m.wait(wait)}{/if}
        </span>
      </div>
    {/if}
  {/if}

  <div class="result" role="status" tabindex="-1" bind:this={result}>
    {#if running === "sync"}
      <p class="muted">{m.syncing}</p>
    {:else if running === "verify"}
      <p class="muted">{m.verifying}</p>
    {:else if report}
      <p class="positive-text">
        {m.synced(date(report.from), date(report.to), report.received, report.inserted)}
      </p>
      {#if report.exact > 0 || report.to_check > 0}
        <p>{m.syncedMatches(report.exact, report.to_check)}</p>
      {/if}
      {#each report.changed as moved (moved.bank_ref)}
        <p class="warning">
          {m.changedDay(moved.bank_ref, date(moved.stored_on), date(moved.reported_on))}
        </p>
      {/each}
    {:else if notice}
      <p class="positive-text">{notice}</p>
    {/if}
    {#if tokenMayRemain}<p class="warning">{m.tokenMayRemain}</p>{/if}
  </div>
  {#if report}
    <div>
      <button class="link" onclick={() => router.go({ name: "payments" })}>
        {m.openPayments}
      </button>
    </div>
  {/if}
  <ErrorBox {error} bind:this={errorBox} />
  {#if removeFailed}<p class="warning">{m.removeFailed}</p>{/if}
  <BankGap {connection} {onchanged} />

  {#if connection.provider === "fio" && selected === "fio"}
    {#if !running}
      {#each openErrors(connection, error?.code) as { code, at }}
        <div>
          <p class="hint">{m.failedAt(timestamp(at))}</p>
          <p class="error-text">{errorMessage({ code, issues: [] })}</p>
        </div>
      {/each}
    {/if}
    <dl>
      <dt>{m.lastSuccess}</dt>
      <dd>{connection.last_success_at ? timestamp(connection.last_success_at) : m.never}</dd>
      {#if connection.synced_to}
        <dt>{m.syncedTo}</dt>
        <dd>{date(connection.synced_to)}</dd>
      {/if}
      {#if connection.verified_at}
        <dt>{m.verifiedAt}</dt>
        <dd>{timestamp(connection.verified_at)}</dd>
      {/if}
    </dl>
  {/if}
</div>

<style>
  .connection {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding-top: var(--space-4);
    border-top: 1px solid var(--border);
  }
  h3 {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-3);
    overflow-wrap: anywhere;
  }
  h3 .muted {
    font-weight: var(--weight-regular);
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
  .choices {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2) var(--space-6);
  }
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  form input {
    max-width: 480px;
  }
  .panel {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .help ol {
    margin: 0;
    padding-left: var(--space-6);
  }
  .help {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    max-width: 72ch;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-3);
  }
  .result {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  button[aria-disabled="true"]:not(.primary) {
    color: var(--text-muted);
  }
  button[aria-disabled="true"] {
    cursor: default;
    opacity: 0.6;
  }
  button[aria-disabled="true"]:not(.primary):hover {
    background: var(--surface);
  }
  .pill {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    height: 24px;
    padding: 0 var(--space-2);
    border-radius: 12px;
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    background: var(--surface-subtle);
    color: var(--text-muted);
  }
  .pill.positive {
    background: var(--positive-subtle);
    color: var(--positive);
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 3px;
    background: currentColor;
  }
  .positive-text {
    color: var(--positive);
  }
  .warning {
    color: var(--warning);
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

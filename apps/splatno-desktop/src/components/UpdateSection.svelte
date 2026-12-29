<script lang="ts">
  // "Aktualizace": look for a new version and install it. Also shown when
  // the database cannot be opened, where a newer version may be the cure
  // (`closed`: there are no other screens to link to).
  import { tick } from "svelte";
  import ErrorBox from "./ErrorBox.svelte";
  import { api } from "../lib/api";
  import { timestamp } from "../lib/format";
  import { errorMessage, i18n } from "../lib/i18n/index.svelte";
  import { openSection } from "../lib/settingsSection";
  import type { CommandError } from "../lib/types";
  import { updates } from "../lib/updates.svelte";

  // `backupSaves` changes when the backup folder was saved on this screen.
  let {
    version,
    closed = false,
    backupSaves = 0,
  }: { version: string; closed?: boolean; backupSaves?: number } = $props();

  /** Why the last press was refused; a failure of the work itself is in the
   *  status. */
  let refused = $state<CommandError | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  let section: HTMLElement | undefined = $state();
  let heading: HTMLElement | undefined = $state();
  let noBackup = $state(false);
  /** The user pressed a button here and has not been told the result. */
  let pressed = false;

  const m = $derived(i18n.m.updates);
  const status = $derived(updates.status);
  const phase = $derived(status?.phase ?? "idle");
  const offered = $derived(status?.version ?? null);

  const failure = $derived<CommandError | null>(
    refused ?? (phase === "failed" && status?.error ? { code: status.error, issues: [] } : null),
  );
  const failureTitle = $derived(
    failure && !refused && status?.backup_failed
      ? `${m.backupFailed} ${errorMessage(failure)}`
      : undefined,
  );

  /** One sentence per phase; UpdateProgress words those of an install. */
  const phaseText = $derived.by((): string => {
    if (!status) return "";
    switch (phase) {
      case "idle":
        return m.notChecked;
      case "checking":
        return m.checking;
      case "up_to_date":
        return m.upToDate(version, timestamp(status.checked_at));
      case "available":
        return status.self_install ? m.available(offered ?? "") : m.availableLinux(offered ?? "");
      default:
        return "";
    }
  });

  updates.load();

  // The missing backup folder is said before the button is pressed.
  $effect(() => {
    void backupSaves;
    if (closed || !offered) return;
    api
      .backupStatus()
      .then((backup) => (noBackup = backup.folder === null))
      .catch(() => (noBackup = false));
  });

  // When what was started here ends, its button may be gone, and an install
  // took the focus (UpdateProgress). The focus goes to the error, or to the heading, but only if the user has not moved on.
  $effect(() => {
    if (updates.running || !pressed) return;
    pressed = false;
    tick().then(() => {
      const focused = document.activeElement;
      const here = !focused || focused === document.body || section?.contains(focused);
      if (!here) return;
      if (failure) errorBox?.focus();
      else if (!focused || focused === document.body) heading?.focus();
    });
  });

  async function run(action: () => Promise<void>): Promise<void> {
    refused = null;
    try {
      await action();
    } catch (e) {
      pressed = false;
      refused = e as CommandError;
      await tick();
      errorBox?.focus();
    }
  }

  /** For the work that runs in the background, one at a time. */
  async function start(action: () => Promise<void>): Promise<void> {
    if (updates.running) return;
    pressed = true;
    await run(action);
  }
  const check = () => start(updates.check);
  const install = (withoutBackup: boolean) =>
    start(async () => {
      if (offered) await updates.install(offered, withoutBackup);
    });
  const openPage = () => run(api.openUpdatePage);

  async function toggle(event: Event & { currentTarget: HTMLInputElement }): Promise<void> {
    const input = event.currentTarget;
    await run(() => updates.setCheckOnStart(input.checked));
    // Shows what is saved, also after a refusal.
    input.checked = status?.check_on_start ?? true;
  }
</script>

<section id="settings-updates" bind:this={section}>
  <h2 id="settings-updates-title" tabindex="-1" bind:this={heading}>{m.title}</h2>
  {#if status && !status.configured}
    <p class="muted">{m.notConfigured}</p>
  {:else if status}
    <!-- Always there: a live region announces only changes. -->
    <div role="status"><p>{phaseText}</p></div>
    <ErrorBox error={failure} title={failureTitle} bind:this={errorBox} />

    {#if phase === "available"}
      {#if status.notes?.trim()}
        <h3>{m.whatsNew}</h3>
        <!-- Focusable, so that long notes scroll with the keyboard. -->
        <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
        <div class="notes" role="region" aria-label={m.whatsNew} tabindex="0">{status.notes.trim()}</div>
      {/if}
      {#if status.self_install}
        <ul class="hint">
          <li>{m.restarts}</li>
          <!-- With a closed database there is nothing to save. -->
          {#if !closed}<li>{m.saveFirst}</li>{/if}
          <li>{m.quitAi}</li>
        </ul>
      {:else}
        <ul class="hint">
          {#if !closed}<li>{m.linuxBackup}</li>{/if}
          <li>{m.linuxQuit}</li>
        </ul>
      {/if}
    {/if}
    <!-- Also after a failure, where the button says "Zkusit znovu". -->
    {#if offered && noBackup && !closed}
      <p class="warning">
        {status.self_install ? m.noBackup : m.noBackupLinux}
        <button class="link" onclick={() => openSection("backups")}>{i18n.m.backups.open}</button>
      </p>
    {/if}
    {#if closed && offered && status.self_install}
      <p class="warning">{m.closedNoBackup}</p>
    {/if}

    <!-- aria-disabled, not disabled: the pressed button keeps the focus. -->
    <div class="toolbar">
      {#if offered && !status.self_install}
        <button class="primary" onclick={openPage}>{m.openPage}</button>
      {:else if offered}
        <!-- No backup can be made of a closed database, so the choice is made
             here and not after a download that would end at the backup. -->
        <button class="primary" aria-disabled={updates.running} onclick={() => install(closed)}>
          {closed ? m.installWithoutBackup : phase === "failed" ? m.retry : m.install}
        </button>
        {#if status.backup_failed && !closed}
          <button onclick={() => install(true)}>{m.withoutBackup}</button>
        {:else if status.error === "update_install_failed" || status.error === "update_not_writable"}
          <button onclick={openPage}>{m.openPage}</button>
        {/if}
      {/if}
      <!-- One button in every state: with a version on offer too, because the
           release may have been replaced or a newer one published. -->
      <button aria-disabled={updates.running} onclick={check}>
        {phase === "failed" && !offered ? m.retry : m.check}
      </button>
    </div>

    {#if status.check_on_start !== null}
      <div>
        <label class="check">
          <input
            type="checkbox"
            checked={status.check_on_start}
            aria-describedby="update-check-hint"
            onchange={toggle}
          />
          {m.checkOnStart}
        </label>
        <p class="hint indent" id="update-check-hint">
          {m.checkOnStartHint}
          {#if !status.check_on_start}{m.checkOff}{/if}
        </p>
      </div>
    {/if}
  {/if}
</section>

<style>
  section {
    max-width: 880px;
  }
  button[aria-disabled="true"] {
    cursor: default;
    opacity: 0.6;
  }
  .notes {
    max-height: 240px;
    overflow: auto;
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
  ul {
    margin: 0;
    padding-left: var(--space-4);
  }
  .warning {
    color: var(--warning);
  }
  .indent {
    margin-top: var(--space-1);
    padding-left: var(--space-6);
  }
</style>

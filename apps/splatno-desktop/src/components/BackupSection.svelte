<script lang="ts">
  // "Zálohy": where backups go, when the last one was made and a button to
  // make one now. Says so while no folder is chosen: an app without backups
  // looks the same as one with them until the disk fails.
  import { tick } from "svelte";
  import ErrorBox from "./ErrorBox.svelte";
  import { api } from "../lib/api";
  import { timestamp } from "../lib/format";
  import { errorMessage, i18n } from "../lib/i18n/index.svelte";
  import type { BackupStatus, CommandError } from "../lib/types";

  /** `onsaved`: the folder was changed; the update section speaks of it. */
  let { onsaved }: { onsaved?: () => void } = $props();

  let status = $state<BackupStatus | null>(null);
  let folder = $state("");
  let error = $state<CommandError | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  let busy = $state<"save" | "backup" | null>(null);
  let done = $state<"save" | "backup" | null>(null);

  const m = $derived(i18n.m.backups);

  async function load(): Promise<void> {
    try {
      status = await api.backupStatus();
      folder = status?.folder ?? "";
    } catch (e) {
      error = e as CommandError;
    }
  }

  async function run(what: "save" | "backup", action: () => Promise<BackupStatus>): Promise<void> {
    if (busy) return;
    busy = what;
    done = null;
    error = null;
    try {
      status = await action();
      done = what;
    } catch (e) {
      error = e as CommandError;
    }
    busy = null;
    if (error) {
      // What the refused backup says about the folder is in the status too.
      if (what === "backup") status = await api.backupStatus().catch(() => status);
      await tick();
      errorBox?.focus();
    }
  }

  async function save(): Promise<void> {
    const sent = folder;
    await run("save", () => api.setBackupFolder(sent));
    if (done !== "save") return;
    onsaved?.();
    // What was typed during the save stays, and is not saved.
    if (folder === sent) folder = status?.folder ?? "";
    else done = null;
  }
  const backUp = () => run("backup", api.backUpNow);

  load();
</script>

<section id="settings-backups">
  <h2 id="settings-backups-title" tabindex="-1">{m.title}</h2>
  <p class="hint">{m.intro}</p>
  {#if status}
    {#if status.folder === null}
      <p class="warning">{m.off}</p>
    {:else}
      <div>
        <p class="path">{m.current(status.folder)}</p>
        <p class="muted">
          {status.last_backup_at ? m.last(timestamp(status.last_backup_at)) : m.never}
        </p>
      </div>
      {#if status.problem && status.problem !== error?.code}
        <p class="error-text">{errorMessage({ code: status.problem, issues: [] })}</p>
      {/if}
      {#if status.same_volume}<p class="warning">{m.sameVolume}</p>{/if}
    {/if}
  {/if}
  <ErrorBox {error} bind:this={errorBox} />
  {#if status}
    <div class="form-grid">
      <label class="field wide">
        {m.folder}
        <input bind:value={folder} spellcheck="false" autocomplete="off" />
        <span class="hint">{m.folderHint}</span>
      </label>
    </div>
    <div class="toolbar">
      <!-- aria-disabled, not disabled: the pressed button keeps the focus. -->
      <button class:primary={status.folder === null} aria-disabled={busy !== null} onclick={save}>
        {i18n.m.common.save}
      </button>
      {#if status.folder !== null}
        <button aria-disabled={busy !== null} onclick={backUp}>{m.backUpNow}</button>
      {/if}
    </div>
  {/if}
  <div role="status">
    {#if busy === "backup"}
      <p class="muted">{m.running}</p>
    {:else if done === "backup"}
      <p class="muted">{m.done}</p>
    {:else if done === "save"}
      <p class="muted">{i18n.m.common.saved}</p>
    {/if}
  </div>
</section>

<style>
  section {
    max-width: 880px;
  }
  button[aria-disabled="true"] {
    color: var(--text-muted);
    cursor: default;
    opacity: 0.6;
  }
  .path {
    overflow-wrap: anywhere;
  }
  .warning {
    color: var(--warning);
  }
</style>

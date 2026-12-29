<script lang="ts">
  // Covers the window from the press of "Stáhnout a nainstalovat" to the end.
  // The app then restarts without asking, so nothing may be typed meanwhile:
  // App.svelte makes the rest `inert` and ignores the shortcuts.
  import { i18n } from "../lib/i18n/index.svelte";
  import { updates } from "../lib/updates.svelte";

  let box: HTMLDivElement | undefined = $state();

  const m = $derived(i18n.m.updates);
  const status = $derived(updates.status);

  /** One sentence per phase. The numbers of the download are not in it, so a
   *  screen reader is told once and not twice a second. */
  const text = $derived.by((): string => {
    switch (status?.phase) {
      case "backing_up":
        return m.backingUp;
      case "waiting":
        return m.waiting;
      case "installing":
        return m.installing;
      default:
        return m.downloading(status?.version ?? "");
    }
  });

  // UpdateSection takes the focus back when this ends.
  $effect(() => {
    box?.focus();
  });
</script>

<div class="backdrop"></div>
<div
  class="box"
  role="dialog"
  aria-modal="true"
  aria-labelledby="update-progress-title"
  aria-describedby="update-progress-text update-progress-hint"
  tabindex="-1"
  bind:this={box}
>
  <h2 id="update-progress-title">{m.updating(status?.version ?? "")}</h2>
  <div role="status"><p id="update-progress-text">{text}</p></div>
  {#if status?.phase === "downloading"}
    <div class="progress">
      <progress
        aria-label={m.progress}
        max={status.total ?? undefined}
        value={status.total ? status.downloaded : undefined}
      ></progress>
      <span class="muted mono">{m.megabytes(status.downloaded, status.total)}</span>
    </div>
    <p class="hint" id="update-progress-hint">{m.closeWhileDownloading}</p>
  {/if}
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: var(--bg);
    opacity: 0.6;
  }
  .box {
    position: fixed;
    top: 30vh;
    left: 50%;
    transform: translateX(-50%);
    width: min(520px, 90vw);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-6);
    background: var(--surface);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
  }
  .progress {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  progress {
    flex: 1;
    min-width: 0;
    accent-color: var(--accent);
  }
</style>

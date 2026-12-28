<script lang="ts">
  // Days nobody downloaded: shown on the dashboard, in Platby and in Settings
  // until the user says they were checked in internet banking. That asks
  // twice, because nothing brings the reminder back.
  import { tick } from "svelte";
  import ErrorBox from "./ErrorBox.svelte";
  import { api } from "../lib/api";
  import { date } from "../lib/format";
  import { i18n } from "../lib/i18n/index.svelte";
  import type { CommandError, ConnectionView, DateGap } from "../lib/types";

  let {
    connection,
    label = null,
    onchanged,
  }: {
    connection: ConnectionView;
    /** The account's name, when it is not clear which one is meant. */
    label?: string | null;
    onchanged: () => Promise<void>;
  } = $props();

  let asking = $state(false);
  let busy = $state(false);
  let error = $state<CommandError | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  let question: HTMLDivElement | undefined = $state();
  let opener: HTMLButtonElement | undefined = $state();

  const m = $derived(i18n.m.bank);

  async function ask(): Promise<void> {
    asking = true;
    await tick();
    question?.focus();
  }

  async function cancel(): Promise<void> {
    asking = false;
    await tick();
    opener?.focus();
  }

  async function clear(seen: DateGap): Promise<void> {
    if (busy) return;
    busy = true;
    error = null;
    // After success this element is gone, on the dashboard perhaps with its
    // card. The nearest heading that is left keeps a keyboard user's place.
    const headings = [".connection", "section", ".screen"]
      .map((area) => question?.closest(area)?.querySelector<HTMLElement>("h1, h2, h3"))
      .filter((heading) => heading !== undefined && heading !== null);
    try {
      await api.clearBankGap(connection.bank_account_id, $state.snapshot(seen));
    } catch (e) {
      error = e as CommandError;
    }
    asking = false;
    await onchanged();
    busy = false;
    await tick();
    if (error) {
      errorBox?.focus();
      return;
    }
    const heading = headings.find((candidate) => candidate.isConnected);
    if (heading) {
      heading.tabIndex = -1;
      heading.focus();
    }
  }

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === "Escape" && !busy) cancel();
  }
</script>

{#if connection.gap}
  {@const gap = connection.gap}
  <div class="gap">
    <p class="warning">
      {#if label}{m.gapAccount(label)}{/if}
      {m.gap(date(gap.from), date(gap.to))}
    </p>
    {#if asking}
      <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
      <div
        class="question"
        role="group"
        aria-label={m.gapDone}
        tabindex="-1"
        bind:this={question}
        {onkeydown}
      >
        <p>{m.gapConfirm(date(gap.from), date(gap.to))}</p>
        <div class="row">
          <button disabled={busy} onclick={() => clear(gap)}>{m.gapYes}</button>
          <button disabled={busy} onclick={cancel}>{i18n.m.common.cancel}</button>
        </div>
      </div>
    {:else}
      <div><button bind:this={opener} disabled={busy} onclick={ask}>{m.gapDone}</button></div>
    {/if}
    <ErrorBox {error} bind:this={errorBox} />
  </div>
{/if}

<style>
  .gap,
  .question {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-3);
  }
  .warning {
    color: var(--warning);
  }
</style>

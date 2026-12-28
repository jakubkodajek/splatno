<script lang="ts">
  import { tick, untrack } from "svelte";
  // The invoice design of one saved contact, with a sample of how its
  // invoices will look. Saved as soon as it changes, separately from the
  // contact form, so saving the form never resets it.
  import ErrorBox from "./ErrorBox.svelte";
  import { api } from "../lib/api";
  import { i18n } from "../lib/i18n/index.svelte";
  import type { CommandError, DesignSummary, Language } from "../lib/types";

  let {
    contactId,
    designId,
    language,
    onsaved,
  }: {
    contactId: number;
    designId: number | null;
    language: Language;
    /** Tells the contact screen which design is now stored. */
    onsaved: (designId: number | null) => void;
  } = $props();

  let designs = $state<DesignSummary[]>([]);
  let chosen = $state<number | null>(null);
  let thumb = $state<string | null>(null);
  let error = $state<CommandError | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  let saved = $state(false);

  $effect(() => {
    // `onsaved` passes back what was just chosen here; that keeps the notice.
    if (designId === untrack(() => chosen)) return;
    chosen = designId;
    saved = false;
  });

  $effect(() => {
    api.listDesigns().then(
      (list) => (designs = list),
      (e) => (error = e as CommandError),
    );
  });

  $effect(() => {
    const id = chosen;
    const lang = language;
    thumb = null;
    api.previewDesign(id, lang).then(
      (pages) => {
        if (chosen === id) thumb = pages[0] ?? null;
      },
      (e) => (error = e as CommandError),
    );
  });

  async function change(event: Event): Promise<void> {
    const select = event.currentTarget as HTMLSelectElement;
    const value = select.value;
    const id = value === "" ? null : Number(value);
    try {
      await api.setContactDesign(contactId, id);
      chosen = id;
      saved = true;
      error = null;
      onsaved(id);
    } catch (e) {
      error = e as CommandError;
      saved = false;
      // Show what is still stored.
      select.value = chosen === null ? "" : String(chosen);
      // The last thing on the screen: it may be below the window.
      await tick();
      errorBox?.focus();
    }
  }

  const m = $derived(i18n.m.contacts);
</script>

<div class="picker">
  <div class="controls">
    <label class="field">
      {m.design}
      <select value={chosen === null ? "" : String(chosen)} onchange={change}>
        <option value="">{m.designBuiltIn}</option>
        {#each designs as d (d.id)}
          <option value={String(d.id)}>{d.name}</option>
        {/each}
      </select>
    </label>
    <p class="hint">{m.designHint}</p>
    {#if saved}<p class="muted" role="status">{m.designSaved}</p>{/if}
    <ErrorBox {error} bind:this={errorBox} />
  </div>
  <div class="thumb">
    {#if thumb}
      <img src={thumb} alt={i18n.m.settings.designPreview(designs.find((d) => d.id === chosen)?.name ?? m.designBuiltIn)} />
    {/if}
  </div>
</div>

<style>
  .picker {
    display: grid;
    grid-template-columns: 1fr 160px;
    gap: var(--space-6);
    align-items: start;
    border-top: 1px solid var(--border);
    padding-top: var(--space-4);
  }
  .controls {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .thumb {
    aspect-ratio: 210 / 297;
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--paper);
    overflow: hidden;
  }
  .thumb img {
    width: 100%;
    display: block;
  }
</style>

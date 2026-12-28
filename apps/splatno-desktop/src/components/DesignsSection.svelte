<script lang="ts">
  // Settings section for invoice designs: import a design file, see each
  // design on a sample invoice, show its file to copy and edit, delete an
  // unused one. Which customer uses which design is chosen on the contact.
  import { tick } from "svelte";
  import ErrorBox from "./ErrorBox.svelte";
  import { api } from "../lib/api";
  import { i18n } from "../lib/i18n/index.svelte";
  import type { CommandError, DesignSummary } from "../lib/types";

  let designs = $state<DesignSummary[]>([]);
  let thumbs = $state<Record<string, string>>({});
  let error = $state<CommandError | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  let notice = $state<string | null>(null);
  let busy = $state(false);
  let openFile = $state<{ key: string; text: string } | null>(null);
  let confirmDelete = $state<number | null>(null);
  let fileInput: HTMLInputElement | undefined = $state();

  /** Same cap as core (domain::design::MAX_FILE_BYTES); checked here only so
   * a huge file is never read into memory. */
  const MAX_FILE_BYTES = 3 * 1024 * 1024;

  const keyOf = (id: number | null) => (id === null ? "builtin" : String(id));

  async function load(): Promise<void> {
    try {
      designs = await api.listDesigns();
      for (const id of [null, ...designs.map((d) => d.id)]) loadThumb(id);
    } catch (e) {
      error = e as CommandError;
    }
  }

  async function loadThumb(id: number | null): Promise<void> {
    const key = keyOf(id);
    if (thumbs[key]) return;
    try {
      const pages = await api.previewDesign(id, "cs");
      if (pages[0]) thumbs[key] = pages[0];
    } catch (e) {
      error = e as CommandError;
    }
  }

  $effect(() => {
    load();
  });

  /** Shows why an action was refused. The box is above the cards, so the
   *  pressed button may be far below it. */
  async function refuse(e: CommandError): Promise<void> {
    error = e;
    notice = null;
    await tick();
    errorBox?.focus();
  }

  async function importChosen(event: Event): Promise<void> {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = "";
    if (!file) return;
    if (file.size > MAX_FILE_BYTES) {
      await refuse({
        code: "validation_failed",
        issues: [{ code: "out_of_range", field: "design.file" }],
      });
      return;
    }
    busy = true;
    try {
      const imported = await api.importDesign(await file.text());
      await load();
      const name = designs.find((d) => d.id === imported.id)?.name ?? "";
      notice = imported.created ? m.designImported(name) : m.designDuplicate;
      error = null;
    } catch (e) {
      await refuse(e as CommandError);
    } finally {
      busy = false;
    }
  }

  async function toggleFile(id: number | null): Promise<void> {
    const key = keyOf(id);
    if (openFile?.key === key) {
      openFile = null;
      return;
    }
    try {
      openFile = { key, text: await api.designFile(id) };
    } catch (e) {
      await refuse(e as CommandError);
    }
  }

  async function remove(id: number): Promise<void> {
    if (confirmDelete !== id) {
      confirmDelete = id;
      return;
    }
    confirmDelete = null;
    busy = true;
    try {
      await api.deleteDesign(id);
      delete thumbs[keyOf(id)];
      notice = null;
      error = null;
      if (openFile?.key === keyOf(id)) openFile = null;
      await load();
    } catch (e) {
      await refuse(e as CommandError);
    } finally {
      busy = false;
    }
  }

  const m = $derived(i18n.m.settings);
</script>

<section>
  <div class="head">
    <h2>{m.designs}</h2>
    <button disabled={busy} onclick={() => fileInput?.click()}>{m.designImport}</button>
    <input
      bind:this={fileInput}
      class="hidden"
      type="file"
      accept=".json,application/json"
      onchange={importChosen}
      tabindex="-1"
      aria-hidden="true"
    />
  </div>
  <p class="hint">{m.designsHint}</p>
  <ErrorBox {error} bind:this={errorBox} />
  {#if notice}<p class="muted" role="status">{notice}</p>{/if}

  <ul class="cards">
    {#snippet card(
      id: number | null,
      name: string,
      details: string,
      usage: string | null,
      texts: DesignSummary["texts"] | null,
    )}
      <li class="card">
        <div class="thumb">
          {#if thumbs[keyOf(id)]}
            <img src={thumbs[keyOf(id)]} alt={m.designPreview(name)} />
          {/if}
        </div>
        <div class="meta">
          <strong>{name}</strong>
          <span class="muted">{details}</span>
          {#if usage}<span class="muted">{usage}</span>{/if}
          {#if texts}
            {#each [["cs", texts.cs], ["en", texts.en]] as const as [lang, t] (lang)}
              {#if t.tagline || t.footer}
                <span class="texts">
                  <span class="muted">{m.designTexts(i18n.m.language[lang])}</span>
                  {#if t.tagline}<span>{t.tagline}</span>{/if}
                  {#if t.footer}<span class="footer">{t.footer}</span>{/if}
                </span>
              {/if}
            {/each}
          {/if}
        </div>
        <div class="actions">
          <button class="small" onclick={() => toggleFile(id)}>
            {openFile?.key === keyOf(id) ? m.designHideFile : m.designShowFile}
          </button>
          {#if id !== null}
            {@const design = designs.find((d) => d.id === id)}
            <button
              class="small danger"
              disabled={busy || (design?.issued_invoices ?? 0) > 0}
              title={(design?.issued_invoices ?? 0) > 0 ? m.designInUse : undefined}
              onclick={() => remove(id)}
            >
              {confirmDelete === id ? m.designDeleteConfirm : m.designDelete}
            </button>
          {/if}
        </div>
      </li>
    {/snippet}

    {@render card(null, m.designBuiltIn, `${m.designLayouts.classic} · ${m.designFonts.sans}`, null, null)}
    {#each designs as d (d.id)}
      {@render card(
        d.id,
        d.name,
        [m.designLayouts[d.layout], m.designFonts[d.font], d.has_logo ? m.designWithLogo : null]
          .filter(Boolean)
          .join(" · "),
        m.designUsage(d.contacts, d.issued_invoices),
        d.texts,
      )}
    {/each}
  </ul>

  {#if openFile}
    <label class="field">
      {m.designFileHint}
      <textarea readonly rows="14" value={openFile.text} onfocus={(e) => e.currentTarget.select()}
      ></textarea>
    </label>
  {/if}
</section>

<style>
  section {
    max-width: 880px;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  .head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }
  .hidden {
    display: none;
  }
  .cards {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: var(--space-4);
  }
  .card {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--surface);
    padding: var(--space-3);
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
    height: 100%;
    object-fit: cover;
    object-position: top;
    display: block;
  }
  .meta {
    display: flex;
    flex-direction: column;
    gap: var(--space-0-5);
    font-size: var(--size-small);
  }
  .texts {
    display: flex;
    flex-direction: column;
    border-left: 2px solid var(--border-strong);
    padding-left: var(--space-2);
    margin-top: var(--space-1);
  }
  .footer {
    white-space: pre-line;
  }
  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
    font-size: var(--size-caption);
    color: var(--text-muted);
  }
  .field textarea {
    font-family: var(--font-mono);
    font-size: var(--size-caption);
  }
</style>

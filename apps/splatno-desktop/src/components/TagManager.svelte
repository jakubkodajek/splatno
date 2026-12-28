<script lang="ts">
  // The tag list in Settings: add, edit (name, icon, colour) and delete.
  // Rules (unique names, length, allowed characters) are checked in core;
  // this form only collects the choice and shows core's errors.
  import { tick } from "svelte";
  import { api } from "../lib/api";
  import { i18n } from "../lib/i18n/index.svelte";
  import { refresh } from "../lib/refresh.svelte";
  import { tagIconNames } from "../lib/tagIcons";
  import { tagColors, type CommandError, type TagData, type TagUsage } from "../lib/types";
  import ErrorBox from "./ErrorBox.svelte";
  import Icon from "./Icon.svelte";
  import TagChip from "./TagChip.svelte";

  let tags = $state<TagUsage[] | null>(null);
  let form = $state<TagData>(blank());
  let editingId = $state<number | null>(null);
  let confirmingDelete = $state<number | null>(null);
  let error = $state<CommandError | null>(null);
  let errorBox: ErrorBox | undefined = $state();
  let loadError = $state<CommandError | null>(null);
  let busy = $state(false);

  const m = $derived(i18n.m.tags);
  const editing = $derived(tags?.find((t) => t.id === editingId) ?? null);

  function blank(): TagData {
    return { name: "", icon: "tag", color: "blue" };
  }

  async function load(): Promise<void> {
    try {
      tags = await api.listTags();
      loadError = null;
    } catch (e) {
      loadError = e as CommandError;
    }
  }

  $effect(() => {
    load();
  });

  async function run(action: () => Promise<unknown>): Promise<void> {
    busy = true;
    try {
      await action();
      error = null;
      await load();
      refresh.bump();
    } catch (e) {
      error = e as CommandError;
      // The pressed button may be far from the box: in the list or below.
      await tick();
      errorBox?.focus();
    } finally {
      busy = false;
    }
  }

  const save = () =>
    run(async () => {
      const data = $state.snapshot(form);
      if (editingId === null) await api.createTag(data);
      else await api.updateTag(editingId, data);
      cancel();
    });

  function edit(tag: TagUsage): void {
    editingId = tag.id;
    form = { name: tag.name, icon: tag.icon, color: tag.color };
    confirmingDelete = null;
    error = null;
  }

  function cancel(): void {
    editingId = null;
    form = blank();
  }

  const remove = (id: number) =>
    run(async () => {
      await api.deleteTag(id);
      confirmingDelete = null;
      if (editingId === id) cancel();
    });
</script>

<p class="hint">{m.intro}</p>
<ErrorBox error={loadError} />

{#if tags === null && !loadError}
  <p class="muted">{i18n.m.common.loading}</p>
{:else if tags && tags.length === 0}
  <p class="muted">{m.empty}</p>
{:else if tags}
  <ul class="tag-list">
    {#each tags as tag (tag.id)}
      <li class:current={tag.id === editingId}>
        <span class="chip-cell"><TagChip {tag} /></span>
        <span class="muted usage">{m.usage(tag.invoice_count)}</span>
        <span class="actions">
          {#if confirmingDelete === tag.id}
            <button class="danger" disabled={busy} onclick={() => remove(tag.id)}>
              {m.confirmDelete(tag.invoice_count)}
            </button>
            <button disabled={busy} onclick={() => (confirmingDelete = null)}>
              {i18n.m.common.cancel}
            </button>
          {:else}
            <button class="link" onclick={() => edit(tag)} aria-label={`${m.edit}: ${tag.name}`}>
              {m.edit}
            </button>
            <button
              class="link"
              onclick={() => (confirmingDelete = tag.id)}
              aria-label={`${m.delete}: ${tag.name}`}
            >
              {m.delete}
            </button>
          {/if}
        </span>
      </li>
    {/each}
  </ul>
{/if}

<div class="tag-form">
  <h3>{editing ? m.editing(editing.name) : m.add}</h3>
  <ErrorBox {error} bind:this={errorBox} />
  <div class="form-grid">
    <label class="field">
      {m.name}
      <input bind:value={form.name} maxlength="40" placeholder={m.namePlaceholder} />
    </label>
    <div class="preview-field">
      <span class="caption">{m.preview}</span>
      <div class="preview"><TagChip tag={form} /></div>
    </div>
  </div>

  <fieldset>
    <legend>{m.icon}</legend>
    <div class="options">
      {#each tagIconNames as icon (icon)}
        <label class="option icon-option" title={m.icons[icon]}>
          <input class="visually-hidden" type="radio" bind:group={form.icon} value={icon} />
          <Icon name={icon} size={18} />
          <span class="visually-hidden">{m.icons[icon]}</span>
        </label>
      {/each}
    </div>
  </fieldset>

  <fieldset>
    <legend>{m.color}</legend>
    <div class="options">
      {#each tagColors as color (color)}
        <label class="option" title={m.colors[color]}>
          <input class="visually-hidden" type="radio" bind:group={form.color} value={color} />
          <span
            class="swatch"
            style:--swatch-fg={`var(--tag-${color})`}
            style:--swatch-bg={`var(--tag-${color}-subtle)`}
          ></span>
          <span class="visually-hidden">{m.colors[color]}</span>
        </label>
      {/each}
    </div>
  </fieldset>

  <div class="row">
    <button class="primary" disabled={busy || !form.name.trim()} onclick={save}>
      {editing ? m.save : m.add}
    </button>
    {#if editing}
      <button disabled={busy} onclick={cancel}>{i18n.m.common.cancel}</button>
    {/if}
  </div>
</div>

<style>
  .tag-list {
    list-style: none;
    margin: 0;
    padding: 0;
    /* Rows on hairlines, like the tables. */
    border-top: 1px solid var(--border-strong);
    border-bottom: 1px solid var(--border);
  }
  .tag-list li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    align-items: center;
    gap: var(--space-4);
    min-height: var(--row-height);
    padding: 0;
  }
  .tag-list li + li {
    border-top: 1px solid var(--border);
  }
  .tag-list li.current {
    background: var(--surface-subtle);
  }
  .usage {
    font-size: var(--size-small);
  }
  .actions {
    display: flex;
    gap: var(--space-3);
    align-items: center;
  }
  .tag-form {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    margin-top: var(--space-4);
  }
  h3 {
    margin: 0;
    font-size: var(--size-body);
  }
  .chip-cell {
    min-width: 0;
  }
  .preview-field {
    display: flex;
    flex-direction: column;
    gap: var(--space-1);
  }
  .caption {
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    color: var(--text-muted);
  }
  .preview {
    display: flex;
    align-items: center;
    min-height: var(--control-height);
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: 0;
  }
  legend {
    padding: 0;
    margin-bottom: var(--space-1);
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    color: var(--text-muted);
  }
  .options {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .option {
    position: relative;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: var(--control-height);
    height: var(--control-height);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
    color: var(--text-muted);
    cursor: pointer;
    transition:
      border-color var(--motion) var(--ease),
      color var(--motion) var(--ease);
  }
  .option:hover {
    border-color: var(--border-strong);
    color: var(--text);
  }
  .option:has(input:checked) {
    border-color: var(--accent);
    background: var(--accent-subtle);
    color: var(--accent);
  }
  .option:has(input:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .swatch {
    width: 20px;
    height: 20px;
    border-radius: 999px;
    border: 6px solid var(--swatch-bg);
    background: var(--swatch-fg);
  }
  .row {
    display: flex;
    gap: var(--space-3);
  }
</style>

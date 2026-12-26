<script lang="ts">
  // A row of tag chips that toggle. `multiple` picks any number (an
  // invoice's tags); otherwise at most one (the list filter), and picking
  // the selected chip again clears it. Each chip is a button with
  // aria-pressed, so the group works by keyboard and screen reader.
  import type { Tag } from "../lib/types";
  import TagChip from "./TagChip.svelte";

  let {
    tags,
    selected,
    onchange,
    label,
    multiple = true,
    disabled = false,
    max = Infinity,
  }: {
    tags: Tag[];
    selected: number[];
    onchange: (ids: number[]) => void;
    label: string;
    multiple?: boolean;
    disabled?: boolean;
    /** With `multiple`: once this many are picked, the others are disabled. */
    max?: number;
  } = $props();

  const full = $derived(multiple && selected.length >= max);

  function toggle(id: number): void {
    const on = selected.includes(id);
    if (multiple) {
      onchange(on ? selected.filter((s) => s !== id) : [...selected, id]);
    } else {
      onchange(on ? [] : [id]);
    }
  }
</script>

<div class="picker" role="group" aria-label={label}>
  {#each tags as tag (tag.id)}
    {@const on = selected.includes(tag.id)}
    <button
      type="button"
      class="toggle"
      aria-pressed={on}
      disabled={disabled || (full && !on)}
      onclick={() => toggle(tag.id)}
    >
      <TagChip {tag} muted={!on} />
    </button>
  {/each}
</div>

<style>
  .picker {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
  }
  .toggle {
    all: unset;
    display: inline-flex;
    border-radius: 999px;
    cursor: pointer;
  }
  .toggle:hover :global(.chip.muted) {
    border-color: var(--border-strong);
    color: var(--text);
  }
  .toggle:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .toggle:disabled {
    cursor: default;
  }
  .toggle:disabled:not([aria-pressed="true"]) {
    opacity: 0.5;
  }
</style>

<script lang="ts">
  // One tag as a small chip: its icon and name in the tag's colour on the
  // matching subtle fill (tokens.css, --tag-<colour>). Display only; the
  // TagPicker wraps chips in toggle buttons.
  import type { TagData } from "../lib/types";
  import Icon from "./Icon.svelte";

  let { tag, muted = false }: { tag: TagData; muted?: boolean } = $props();
</script>

<span
  class="chip"
  class:muted
  style:--chip-fg={`var(--tag-${tag.color})`}
  style:--chip-bg={`var(--tag-${tag.color}-subtle)`}
>
  <Icon name={tag.icon} size={14} />
  <span class="name">{tag.name || "…"}</span>
</span>

<style>
  .chip {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    max-width: 100%;
    padding: var(--space-0-5) var(--space-2);
    border: 1px solid transparent;
    border-radius: 999px;
    background: var(--chip-bg);
    color: var(--chip-fg);
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    line-height: 18px;
    white-space: nowrap;
  }
  .name {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  /* Not selected in a picker: outline only, so selected chips stand out. */
  .chip.muted {
    background: transparent;
    border-color: var(--border);
    color: var(--text-muted);
  }
</style>

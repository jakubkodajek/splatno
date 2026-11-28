<script lang="ts">
  // The Splatno mark (src-tauri/icons/logo.svg) in theme colours, so it
  // follows light and dark mode. Decorative next to the visible name.
  let { size = 28 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" focusable="false">
  <rect class="tile" width="32" height="32" rx="8" />
  <path
    class="glyph"
    d="M21.5 8.5H13.75a3.75 3.75 0 0 0 0 7.5h4.5a3.75 3.75 0 0 1 0 7.5H10.5"
  />
</svg>

<style>
  svg {
    flex: none;
    display: block;
  }
  .tile {
    fill: var(--accent);
  }
  .glyph {
    fill: none;
    stroke: var(--accent-text);
    stroke-width: 2.75;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
</style>

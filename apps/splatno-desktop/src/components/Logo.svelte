<script lang="ts">
  // The Splatno mark (src-tauri/icons/logo.svg) in theme colours, so it
  // follows light and dark mode. Decorative next to the visible name.
  let { size = 28 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" focusable="false">
  <rect class="tile" width="32" height="32" rx="8" />
  <g class="glyph">
    <path d="M9.5 8a2 2 0 0 1 2-2h6.5l4.5 4.5V24a2 2 0 0 1-2 2h-9a2 2 0 0 1-2-2z" />
    <path d="M18 6v4.5h4.5" />
    <path d="M12.5 15h7M12.5 18.5h4" />
    <path class="total" d="M16 22.5h3.5" />
  </g>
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
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .total {
    stroke-width: 2.5;
  }
</style>

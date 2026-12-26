<script lang="ts">
  // The Splatno mark (src-tauri/icons/logo.svg) in theme colours, so it
  // follows light and dark mode: an ink tile in light mode, a light tile in
  // dark mode. Decorative next to the visible name.
  let { size = 28 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 32 32" aria-hidden="true" focusable="false">
  <rect class="tile" width="32" height="32" rx="8" />
  <g class="glyph">
    <!-- A receipt: zigzag tear-off edge, two lines and the total. -->
    <path d="M10 6.5h12v19l-2-1.5-2 1.5-2-1.5-2 1.5-2-1.5-2 1.5z" />
    <path d="M13.5 11.5h5M13.5 15h5" />
    <path class="total" d="M15.5 20h3" />
  </g>
</svg>

<style>
  svg {
    flex: none;
    display: block;
  }
  .tile {
    fill: var(--text);
  }
  .glyph {
    fill: none;
    stroke: var(--surface);
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .total {
    stroke-width: 2.5;
  }
</style>

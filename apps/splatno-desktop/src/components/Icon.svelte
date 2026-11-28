<script lang="ts">
  // A Phosphor icon (see lib/icons.ts), drawn in the current text colour.
  // Decorative: the button or link around it carries the accessible name.
  import { icons, type IconName } from "../lib/icons";

  let { name, size = 18 }: { name: IconName; size?: number } = $props();
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 256 256"
  fill="currentColor"
  aria-hidden="true"
  focusable="false"
>
  <path d={icons[name]} />
</svg>

<style>
  svg {
    flex: none;
    display: block;
  }
</style>

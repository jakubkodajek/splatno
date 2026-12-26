<script lang="ts">
  // A Phosphor icon (see lib/icons.ts and lib/tagIcons.ts), drawn in the
  // current text colour. Decorative: the button or link around it carries
  // the accessible name.
  import { icons, type IconName } from "../lib/icons";
  import { tagIcons, type TagIconName } from "../lib/tagIcons";

  let { name, size = 18 }: { name: IconName | TagIconName; size?: number } = $props();

  const path = $derived(name in icons ? icons[name as IconName] : tagIcons[name as TagIconName]);
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 256 256"
  fill="currentColor"
  aria-hidden="true"
  focusable="false"
>
  <path d={path} />
</svg>

<style>
  svg {
    flex: none;
    display: block;
  }
</style>

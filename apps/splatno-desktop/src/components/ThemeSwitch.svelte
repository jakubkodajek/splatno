<script lang="ts">
  // System / light / dark, as a three-way segmented control.
  import { i18n } from "../lib/i18n/index.svelte";
  import type { IconName } from "../lib/icons";
  import { theme, type ThemeChoice } from "../lib/theme.svelte";
  import Icon from "./Icon.svelte";

  const icon: Record<ThemeChoice, IconName> = { system: "system", light: "sun", dark: "moon" };
</script>

<div class="switch" role="radiogroup" aria-label={i18n.m.settings.theme}>
  {#each theme.choices as choice (choice)}
    <button
      role="radio"
      aria-checked={theme.choice === choice}
      class:on={theme.choice === choice}
      title={i18n.m.settings.themes[choice]}
      aria-label={i18n.m.settings.themes[choice]}
      onclick={() => theme.set(choice)}
    >
      <Icon name={icon[choice]} size={16} />
    </button>
  {/each}
</div>

<style>
  .switch {
    display: inline-flex;
    gap: var(--space-0-5);
    padding: var(--space-0-5);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
  }
  button {
    height: 28px;
    width: 32px;
    padding: 0;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    color: var(--text-muted);
  }
  button.on {
    background: var(--accent-subtle);
    color: var(--accent);
  }
</style>

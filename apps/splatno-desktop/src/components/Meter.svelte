<script lang="ts">
  // A horizontal bar for "value against limits". Widths are set through
  // style: directives (CSSOM), which the strict CSP allows.
  import { money, percentOf } from "../lib/format";
  import type { Currency, Minor } from "../lib/types";

  let {
    value,
    limits,
    currency,
    label,
  }: {
    value: Minor;
    limits: { label: string; amount: Minor }[];
    currency: Currency;
    label: string;
  } = $props();

  const max = $derived(Math.max(...limits.map((l) => l.amount), 1));
  const over = $derived(limits.length > 0 && value > (limits[0]?.amount ?? Infinity));
</script>

<div class="meter">
  <div
    class="track"
    role="meter"
    aria-label={label}
    aria-valuemin={0}
    aria-valuemax={max}
    aria-valuenow={Math.min(value, max)}
  >
    <div class="fill" class:over style:width="{percentOf(value, max)}%"></div>
    {#each limits as limit (limit.label)}
      <div class="mark" style:left="{percentOf(limit.amount, max)}%"></div>
    {/each}
  </div>
  <table class="limits">
    <tbody>
      {#each limits as limit (limit.label)}
        <tr>
          <td>{limit.label}</td>
          <td class="num">{money(limit.amount, currency)}</td>
        </tr>
      {/each}
    </tbody>
  </table>
</div>

<style>
  .meter {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }
  .track {
    position: relative;
    height: 8px;
    background: var(--surface-subtle);
    border-radius: 4px;
  }
  .fill {
    height: 100%;
    border-radius: 4px;
    background: var(--accent);
    transition: width var(--motion-layout) var(--ease);
  }
  .fill.over {
    background: var(--warning);
  }
  .mark {
    position: absolute;
    top: -3px;
    bottom: -3px;
    width: 1px;
    background: var(--border-strong);
  }
  .limits {
    border: 0;
    border-radius: 0;
    background: none;
  }
  .limits td {
    height: auto;
    padding: var(--space-1) 0;
    border: 0;
    color: var(--text-muted);
    font-size: var(--size-small);
  }
</style>

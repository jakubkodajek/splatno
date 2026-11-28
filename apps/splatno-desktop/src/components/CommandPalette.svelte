<script module lang="ts">
  export interface PaletteCommand {
    id: string;
    label: string;
    shortcut?: string;
    run: () => void;
  }
</script>

<script lang="ts">
  // Ctrl+K: type to filter, Enter to run. Lists screens and the main actions.
  import { i18n } from "../lib/i18n/index.svelte";

  let { commands, onclose }: { commands: PaletteCommand[]; onclose: () => void } = $props();

  let query = $state("");
  let selected = $state(0);
  let input: HTMLInputElement | undefined = $state();

  const matches = $derived(
    commands.filter((c) => c.label.toLocaleLowerCase().includes(query.trim().toLocaleLowerCase())),
  );

  $effect(() => {
    input?.focus();
  });

  function onkeydown(event: KeyboardEvent): void {
    if (event.key === "Escape") {
      event.preventDefault();
      onclose();
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      selected = Math.min(selected + 1, matches.length - 1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      selected = Math.max(selected - 1, 0);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const command = matches[selected];
      if (command) {
        onclose();
        command.run();
      }
    }
  }
</script>

<div class="backdrop" role="presentation" onclick={onclose}></div>
<div class="palette" role="dialog" aria-modal="true" aria-label={i18n.m.palette.placeholder}>
  <input
    bind:this={input}
    bind:value={query}
    oninput={() => (selected = 0)}
    {onkeydown}
    placeholder={i18n.m.palette.placeholder}
    aria-controls="palette-list"
  />
  <ul id="palette-list" role="listbox">
    {#each matches as command, i (command.id)}
      <li role="option" aria-selected={i === selected}>
        <button
          class:selected={i === selected}
          onclick={() => {
            onclose();
            command.run();
          }}
        >
          <span>{command.label}</span>
          {#if command.shortcut}<kbd>{command.shortcut}</kbd>{/if}
        </button>
      </li>
    {:else}
      <li class="muted empty">{i18n.m.palette.noMatch}</li>
    {/each}
  </ul>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: var(--bg);
    opacity: 0.6;
  }
  .palette {
    position: fixed;
    top: 15vh;
    left: 50%;
    transform: translateX(-50%);
    width: min(520px, 90vw);
    background: var(--surface);
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-lg);
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }
  input {
    border: 0;
    border-bottom: 1px solid var(--border);
    border-radius: 0;
    height: 48px;
    padding: 0 var(--space-4);
    font-size: var(--size-title);
    outline: none;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: var(--space-2);
    max-height: 50vh;
    overflow: auto;
  }
  li button {
    width: 100%;
    display: flex;
    justify-content: space-between;
    border: 0;
    border-radius: var(--radius-sm);
    background: none;
    height: 40px;
    padding: 0 var(--space-3);
    font-weight: var(--weight-regular);
    font-size: var(--size-body);
  }
  li button.selected {
    background: var(--accent-subtle);
    color: var(--accent);
  }
  .empty {
    padding: var(--space-2) var(--space-3);
  }
  kbd {
    background: none;
  }
</style>

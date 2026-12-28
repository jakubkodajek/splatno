<script lang="ts">
  // "Připojit AI": adds Splatno's MCP server (this app started as
  // `<exe> mcp`) to the AI apps installed on this computer, and shows the
  // command and settings for any other app. The Rust side
  // (commands/ai.rs, splatno_mcp::assistants) reads and writes the files;
  // this component only draws the result.
  import { tick } from "svelte";
  import ErrorBox from "./ErrorBox.svelte";
  import Icon from "./Icon.svelte";
  import { api } from "../lib/api";
  import { i18n } from "../lib/i18n/index.svelte";
  import type { AiAssistant, AiAssistantId, AiSetup, CommandError } from "../lib/types";

  let setup = $state<AiSetup | null>(null);
  let loadError = $state<CommandError | null>(null);
  let busy = $state<AiAssistantId | null>(null);
  let connected = $state<AiAssistantId | null>(null);
  let errors = $state<Partial<Record<AiAssistantId, CommandError>>>({});
  let errorBoxes = $state<Partial<Record<AiAssistantId, ErrorBox>>>({});
  let copied = $state<string | null>(null);

  const m = $derived(i18n.m.ai);

  async function load(): Promise<void> {
    try {
      setup = await api.aiSetup();
      loadError = null;
    } catch (e) {
      loadError = e as CommandError;
    }
  }

  async function connect(app: AiAssistant): Promise<void> {
    busy = app.id;
    connected = null;
    try {
      await api.connectAiAssistant(app.id);
      errors[app.id] = undefined;
      connected = app.id;
      await load();
    } catch (e) {
      errors[app.id] = e as CommandError;
      await tick();
      errorBoxes[app.id]?.focus();
    } finally {
      busy = null;
    }
  }

  async function copy(key: string, text: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      copied = key;
      setTimeout(() => {
        if (copied === key) copied = null;
      }, 2000);
    } catch {
      // No clipboard access: the text stays selectable on screen.
    }
  }

  const tone = (app: AiAssistant) =>
    app.state === "connected" ? "positive" : app.state === "outdated" ? "warning" : "muted";

  load();
</script>

<section aria-labelledby="ai-title">
  <h2 id="ai-title">{m.title}</h2>
  <p class="lead">{m.lead}</p>
  <ErrorBox error={loadError} />

  {#if !setup}
    {#if !loadError}<p class="hint">{m.loading}</p>{/if}
  {:else}
    <h3>{m.apps}</h3>
    <ul class="apps">
      {#each setup.assistants as app (app.id)}
        <li>
          <div class="app">
            <div class="name">
              <strong>{app.name}</strong>
              <span class="state {tone(app)}">
                <span class="dot" aria-hidden="true"></span>{m.state[app.state]}
              </span>
            </div>
            {#if app.state !== "not_installed" && app.state !== "connected"}
              <button
                class="primary"
                disabled={busy !== null}
                onclick={() => connect(app)}
              >
                {busy === app.id
                  ? m.connecting
                  : app.state === "outdated"
                    ? m.reconnect
                    : m.connect}
              </button>
            {/if}
          </div>
          {#if app.files.length > 0 && app.state !== "not_installed"}
            <p class="hint">{m.files} <span class="mono">{app.files.join(", ")}</span></p>
          {/if}
          {#if connected === app.id}
            <p class="done" role="status"><Icon name="check" size={16} />{m.restart[app.id]}</p>
          {/if}
          <ErrorBox error={errors[app.id] ?? null} bind:this={errorBoxes[app.id]} />
        </li>
      {/each}
    </ul>

    <h3>{m.other}</h3>
    {#each [{ key: "claude_code", label: m.claudeCode, text: setup.claude_code_command }, { key: "json", label: m.json, text: setup.json_config }] as snippet (snippet.key)}
      <div class="snippet">
        <div class="snippet-head">
          <span id="snippet-{snippet.key}">{snippet.label}</span>
          <button
            aria-describedby="snippet-{snippet.key}"
            onclick={() => copy(snippet.key, snippet.text)}
          >
            <Icon name={copied === snippet.key ? "check" : "copy"} size={16} />
            {copied === snippet.key ? m.copied : m.copy}
          </button>
        </div>
        <pre class="mono">{snippet.text}</pre>
      </div>
    {/each}
    <p class="hint">{m.try}</p>
  {/if}
</section>

<style>
  section {
    max-width: 880px;
  }
  .lead {
    max-width: 68ch;
  }
  h3 {
    font-size: var(--size-body);
    font-weight: var(--weight-bold);
    margin: var(--space-4) 0 var(--space-2);
  }
  .apps {
    list-style: none;
    margin: 0;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: var(--radius);
    background: var(--surface);
  }
  .apps li {
    padding: var(--space-3) var(--space-4);
  }
  .apps li + li {
    border-top: 1px solid var(--border);
  }
  .app {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    min-height: var(--control-height);
  }
  .name {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .apps .hint {
    margin: var(--space-1) 0 0;
    overflow-wrap: anywhere;
  }
  .state {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    height: 24px;
    padding: 0 var(--space-2);
    border-radius: 12px;
    font-size: var(--size-caption);
    font-weight: var(--weight-bold);
    white-space: nowrap;
    background: var(--surface-subtle);
    color: var(--text-muted);
  }
  .dot {
    width: 6px;
    height: 6px;
    border-radius: 3px;
    background: currentColor;
  }
  .positive {
    background: var(--positive-subtle);
    color: var(--positive);
  }
  .warning {
    background: var(--warning-subtle);
    color: var(--warning);
  }
  .done {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
    margin: var(--space-2) 0 0;
    color: var(--positive);
  }
  .snippet {
    margin-bottom: var(--space-3);
  }
  .snippet-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
    margin-bottom: var(--space-1);
    font-size: var(--size-caption);
    color: var(--text-muted);
  }
  .snippet-head button {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
  }
  pre {
    margin: 0;
    padding: var(--space-3);
    border: 1px solid var(--border);
    border-radius: var(--radius-sm);
    background: var(--surface-subtle);
    color: var(--text);
    font-size: var(--size-small);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
  }
</style>

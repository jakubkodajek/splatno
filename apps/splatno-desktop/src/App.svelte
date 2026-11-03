<script lang="ts">
  // The window: sidebar with text labels, the current screen, the command
  // palette and global shortcuts.
  import { onMount } from "svelte";
  import CommandPalette, { type PaletteCommand } from "./components/CommandPalette.svelte";
  import { api } from "./lib/api";
  import { errorMessage, i18n } from "./lib/i18n/index.svelte";
  import { refresh } from "./lib/refresh.svelte";
  import { router, type Route } from "./lib/router.svelte";
  import type { AppInfo } from "./lib/types";
  import Approvals from "./screens/Approvals.svelte";
  import Contacts from "./screens/Contacts.svelte";
  import Dashboard from "./screens/Dashboard.svelte";
  import InvoiceEditor from "./screens/InvoiceEditor.svelte";
  import Invoices from "./screens/Invoices.svelte";
  import Settings from "./screens/Settings.svelte";
  import { newDraft } from "./lib/actions";

  let info = $state<AppInfo | null>(null);
  let pendingCount = $state(0);
  let paletteOpen = $state(false);

  const nav: { route: Route["name"]; label: () => string; shortcut: string }[] = [
    { route: "dashboard", label: () => i18n.m.nav.dashboard, shortcut: "Ctrl+1" },
    { route: "invoices", label: () => i18n.m.nav.invoices, shortcut: "Ctrl+2" },
    { route: "contacts", label: () => i18n.m.nav.contacts, shortcut: "Ctrl+3" },
    { route: "approvals", label: () => i18n.m.nav.approvals, shortcut: "Ctrl+4" },
    { route: "settings", label: () => i18n.m.nav.settings, shortcut: "Ctrl+," },
  ];

  const active = $derived(router.route.name === "invoice" ? "invoices" : router.route.name);

  const commands = $derived<PaletteCommand[]>([
    { id: "new-invoice", label: i18n.m.palette.newInvoice, shortcut: "Ctrl+N", run: newDraft },
    {
      id: "search",
      label: i18n.m.palette.search,
      shortcut: "Ctrl+F",
      run: () => router.go({ name: "invoices", focusSearch: true }),
    },
    {
      id: "new-contact",
      label: i18n.m.palette.newContact,
      run: () => router.go({ name: "contacts", createNew: true }),
    },
    ...nav.map((item) => ({
      id: `go-${item.route}`,
      label: item.label(),
      shortcut: item.shortcut,
      run: () => router.go({ name: item.route } as Route),
    })),
  ]);

  onMount(async () => {
    info = await api.appInfo();
  });

  // Reload the approvals count whenever a screen reports a change.
  $effect(() => {
    void refresh.tick;
    void router.route;
    if (info && !info.db_error) {
      api
        .dashboard()
        .then((d) => (pendingCount = d.pending_approvals))
        .catch(() => {});
    }
  });

  function onkeydown(event: KeyboardEvent): void {
    const mod = event.ctrlKey || event.metaKey;
    if (!mod) return;
    const key = event.key.toLowerCase();
    const go = (route: Route) => {
      event.preventDefault();
      router.go(route);
    };
    if (key === "k") {
      event.preventDefault();
      paletteOpen = !paletteOpen;
    } else if (key === "n") {
      event.preventDefault();
      newDraft();
    } else if (key === "f") {
      go({ name: "invoices", focusSearch: true });
    } else if (key === ",") {
      go({ name: "settings" });
    } else if (key >= "1" && key <= "4") {
      const item = nav[Number(key) - 1];
      if (item) go({ name: item.route } as Route);
    }
  }
</script>

<svelte:window {onkeydown} />

{#if info?.db_error}
  <main class="fatal">
    <h1>{i18n.m.app.dbErrorTitle}</h1>
    <p>{errorMessage({ code: info.db_error, issues: [] })}</p>
    {#if info.db_path}
      <p class="muted">{i18n.m.app.dbErrorPath}: <span class="mono">{info.db_path}</span></p>
    {/if}
  </main>
{:else if info}
  <div class="layout">
    <nav aria-label={i18n.m.app.name}>
      <p class="brand">{i18n.m.app.name}</p>
      <ul>
        {#each nav as item (item.route)}
          <li>
            <button
              class:active={active === item.route}
              aria-current={active === item.route ? "page" : undefined}
              onclick={() => router.go({ name: item.route } as Route)}
            >
              <span>{item.label()}</span>
              {#if item.route === "approvals" && pendingCount > 0}
                <span class="badge">{pendingCount}</span>
              {/if}
            </button>
          </li>
        {/each}
      </ul>
      <p class="hint palette-hint">Ctrl+K</p>
    </nav>
    <main>
      {#if router.route.name === "dashboard"}
        <Dashboard />
      {:else if router.route.name === "invoices"}
        <Invoices focusSearch={router.route.focusSearch ?? false} />
      {:else if router.route.name === "invoice"}
        {#key router.route.id}
          <InvoiceEditor id={router.route.id} />
        {/key}
      {:else if router.route.name === "contacts"}
        <Contacts initialId={router.route.id} createNew={router.route.createNew ?? false} />
      {:else if router.route.name === "approvals"}
        <Approvals />
      {:else if router.route.name === "settings"}
        <Settings {info} />
      {/if}
    </main>
  </div>
  {#if paletteOpen}
    <CommandPalette {commands} onclose={() => (paletteOpen = false)} />
  {/if}
{/if}

<style>
  .layout {
    display: grid;
    grid-template-columns: var(--sidebar-width) 1fr;
    height: 100%;
  }
  nav {
    border-right: 1px solid var(--border);
    padding: var(--space-4) var(--space-3);
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }
  .brand {
    font-weight: var(--weight-bold);
    padding: 0 var(--space-2);
  }
  nav ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  nav button {
    width: 100%;
    display: flex;
    justify-content: space-between;
    align-items: center;
    border: 0;
    background: none;
    text-align: left;
    padding: 0 var(--space-2);
  }
  nav button:hover {
    background: var(--surface);
  }
  nav button.active {
    background: var(--surface);
    border: 1px solid var(--border);
    font-weight: var(--weight-bold);
  }
  .badge {
    color: var(--warning);
    font-weight: var(--weight-bold);
  }
  .palette-hint {
    margin-top: auto;
    padding: 0 var(--space-2);
  }
  main {
    overflow: auto;
    min-width: 0;
  }
  .fatal {
    padding: var(--space-8);
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    max-width: 640px;
  }
</style>

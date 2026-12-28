<script lang="ts">
  // The window: sidebar with the logo, icon + text navigation and the theme
  // switch, the current screen, the command palette and global shortcuts.
  import { onMount, tick } from "svelte";
  import CommandPalette, { type PaletteCommand } from "./components/CommandPalette.svelte";
  import ErrorBox from "./components/ErrorBox.svelte";
  import Icon from "./components/Icon.svelte";
  import Logo from "./components/Logo.svelte";
  import ThemeSwitch from "./components/ThemeSwitch.svelte";
  import UpdateProgress from "./components/UpdateProgress.svelte";
  import UpdateSection from "./components/UpdateSection.svelte";
  import { actionError } from "./lib/actionError.svelte";
  import type { IconName } from "./lib/icons";
  import { api } from "./lib/api";
  import { errorMessage, i18n } from "./lib/i18n/index.svelte";
  import { refresh } from "./lib/refresh.svelte";
  import { router, type Route } from "./lib/router.svelte";
  import { openSection } from "./lib/settingsSection";
  import type { AppInfo } from "./lib/types";
  import { updates } from "./lib/updates.svelte";
  import Approvals from "./screens/Approvals.svelte";
  import Contacts from "./screens/Contacts.svelte";
  import Dashboard from "./screens/Dashboard.svelte";
  import InvoiceEditor from "./screens/InvoiceEditor.svelte";
  import Invoices from "./screens/Invoices.svelte";
  import Obligations from "./screens/Obligations.svelte";
  import Payments from "./screens/Payments.svelte";
  import Settings from "./screens/Settings.svelte";
  import { newDraft } from "./lib/actions";

  let info = $state<AppInfo | null>(null);
  let pendingCount = $state(0);
  let paletteOpen = $state(false);
  let errorBox: ErrorBox | undefined = $state();

  const nav: { route: Route["name"] & IconName; label: () => string; shortcut: string }[] = [
    { route: "dashboard", label: () => i18n.m.nav.dashboard, shortcut: "Ctrl+1" },
    { route: "invoices", label: () => i18n.m.nav.invoices, shortcut: "Ctrl+2" },
    { route: "contacts", label: () => i18n.m.nav.contacts, shortcut: "Ctrl+3" },
    { route: "approvals", label: () => i18n.m.nav.approvals, shortcut: "Ctrl+4" },
    { route: "obligations", label: () => i18n.m.nav.obligations, shortcut: "Ctrl+5" },
    { route: "payments", label: () => i18n.m.nav.payments, shortcut: "Ctrl+6" },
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
    // Follows the check the app makes when it starts.
    await updates.load();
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

  // An error above the screen ends with the screen; a new one gets the focus.
  $effect(() => {
    void router.route;
    actionError.current = null;
  });
  $effect(() => {
    if (actionError.current) tick().then(() => errorBox?.focus());
  });

  /** The number of a digit key, or null. Czech keyboards type "ě" on the key
   *  of 2, so the key's place counts too; not with Alt, because AltGr types
   *  characters there and Windows reports it as Ctrl+Alt. */
  function digit(event: KeyboardEvent): number | null {
    const place = event.altKey ? undefined : /^Digit(\d)$/.exec(event.code)?.[1];
    const typed = /^\d$/.test(event.key) ? event.key : place;
    return typed === undefined ? null : Number(typed);
  }

  function onkeydown(event: KeyboardEvent): void {
    // `inert` below does not stop shortcuts: they are heard on the window.
    if (updates.installing) return;
    // Without an open database there is no screen to go to.
    if (!info || info.db_error) return;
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
    } else {
      const item = nav.slice(0, 6)[(digit(event) ?? 0) - 1];
      if (item) go({ name: item.route } as Route);
    }
  }
</script>

<svelte:window {onkeydown} />

{#if info?.db_error}
  <main class="fatal" inert={updates.installing}>
    <h1>{i18n.m.app.dbErrorTitle}</h1>
    <p>{errorMessage({ code: info.db_error, issues: [] })}</p>
    {#if info.db_path}
      <p class="muted">{i18n.m.app.dbErrorPath}: <span class="mono">{info.db_path}</span></p>
    {/if}
    <UpdateSection version={info.version} closed />
  </main>
{:else if info}
  <div class="layout" inert={updates.installing}>
    <nav aria-label={i18n.m.app.name}>
      <div class="brand">
        <Logo />
        <span>{i18n.m.app.name}</span>
      </div>
      <ul>
        {#each nav as item (item.route)}
          <li>
            <button
              class:active={active === item.route}
              aria-current={active === item.route ? "page" : undefined}
              onclick={() => router.go({ name: item.route } as Route)}
            >
              <Icon name={item.route} />
              <span class="label">{item.label()}</span>
              {#if item.route === "approvals" && pendingCount > 0}
                <span class="badge">{pendingCount}</span>
              {/if}
            </button>
          </li>
        {/each}
      </ul>
      <div class="foot">
        <!-- Always there: a live region announces only changes. -->
        <div class="notice" role="status">
          {#if updates.status?.version}
            <button class="update" onclick={() => openSection("updates")}>
              <Icon name="update" size={16} />
              <span class="label">
                {updates.status.phase === "failed"
                  ? i18n.m.updates.noticeFailed
                  : i18n.m.updates.notice(updates.status.version)}
              </span>
            </button>
          {/if}
        </div>
        <button class="palette" onclick={() => (paletteOpen = true)}>
          <Icon name="search" size={16} />
          <span class="label">{i18n.m.palette.open}</span>
          <kbd>Ctrl K</kbd>
        </button>
        <ThemeSwitch />
      </div>
    </nav>
    <main>
      <ErrorBox error={actionError.current} bind:this={errorBox} />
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
      {:else if router.route.name === "obligations"}
        <Obligations />
      {:else if router.route.name === "payments"}
        <Payments />
      {:else if router.route.name === "settings"}
        {#key router.route.section}
          <Settings {info} section={router.route.section} />
        {/key}
      {/if}
    </main>
  </div>
  {#if paletteOpen && !updates.installing}
    <CommandPalette {commands} onclose={() => (paletteOpen = false)} />
  {/if}
{/if}
{#if updates.installing}
  <UpdateProgress />
{/if}

<style>
  .layout {
    display: grid;
    grid-template-columns: var(--sidebar-width) 1fr;
    height: 100%;
  }
  nav {
    background: var(--sidebar);
    border-right: 1px solid var(--border);
    padding: var(--space-4) var(--space-3);
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
  }
  .brand {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    padding: var(--space-1) var(--space-2);
    font-size: var(--size-title);
    font-weight: var(--weight-bold);
    letter-spacing: -0.01em;
  }
  nav ul {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: var(--space-0-5);
  }
  nav ul button {
    width: 100%;
    justify-content: flex-start;
    gap: var(--space-3);
    border: 0;
    background: none;
    color: var(--text-muted);
    font-size: var(--size-body);
    padding: 0 var(--space-3);
  }
  nav ul button:hover:not(:disabled) {
    background: var(--surface-hover);
    color: var(--text);
  }
  nav ul button.active {
    background: var(--surface);
    color: var(--text);
  }
  nav ul button.active :global(svg) {
    color: var(--accent);
  }
  .label {
    flex: 1;
    text-align: left;
  }
  .badge {
    min-width: 20px;
    height: 20px;
    padding: 0 var(--space-1);
    border-radius: 10px;
    background: var(--warning-subtle);
    color: var(--warning);
    font-size: var(--size-caption);
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .foot {
    margin-top: auto;
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
  }
  /* Without a notice it takes no room, not even the gap. */
  .notice:empty {
    margin-bottom: calc(-1 * var(--space-3));
  }
  .palette {
    width: 100%;
    justify-content: flex-start;
    gap: var(--space-2);
    color: var(--text-muted);
    font-weight: var(--weight-regular);
    padding: 0 var(--space-3);
  }
  .update {
    width: 100%;
    justify-content: flex-start;
    color: var(--accent);
    padding: 0 var(--space-3);
  }
  main {
    /* Also holds the absolutely positioned inputs of the screens (radio
       buttons drawn as segments): without it they lengthen the document and
       the whole window scrolls. */
    position: relative;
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

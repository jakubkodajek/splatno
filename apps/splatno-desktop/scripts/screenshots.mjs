// Screenshots of the Splatno frontend with Tauri IPC answered from recorded fixtures.
// usage: node scripts/screenshots.mjs FIXTURES.json OUTDIR [light|dark] [URL]
// See README.md, "Screenshots without a window".
import { chromium } from "playwright-core";
import fs from "node:fs";
import path from "node:path";

const [fixturesPath, outDir, scheme = "light", url = "http://127.0.0.1:5173"] = process.argv.slice(2);
const fixtures = JSON.parse(fs.readFileSync(fixturesPath, "utf8"));
fs.mkdirSync(outDir, { recursive: true });

const browser = await chromium.launch({ channel: "chrome", headless: true });
const page = await browser.newPage({ viewport: { width: 1280, height: 820 }, deviceScaleFactor: 2, colorScheme: scheme });
page.on("console", (m) => { if (m.type() === "error") console.error("console:", m.text()); });
page.on("pageerror", (e) => console.error("pageerror:", e.message));

await page.addInitScript((fx) => {
  let cb = 0;
  window.__fixtures = fx; // changed below to show other bank states
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback: () => ++cb,
    unregisterCallback: () => {},
    convertFileSrc: (p) => p,
    invoke: async (cmd, args = {}) => {
      const arg = args.id ?? args.year ?? args.movement_id;
      const key = arg !== undefined && arg !== null ? `${cmd}:${arg}` : cmd;
      if (key in fx) return structuredClone(fx[key]);
      if (cmd in fx) return structuredClone(fx[cmd]);
      if (cmd === "preview_totals") return null;
      console.error("unmocked command", key);
      throw { code: "internal" };
    },
  };
}, fixtures);

const shot = async (name) => {
  await page.waitForTimeout(500);
  await page.screenshot({ path: path.join(outDir, name + ".png") });
  console.log("saved", name);
};
// <main> keeps its scroll position from one screen to the next.
const toTop = () => page.locator("main").evaluate((main) => main.scrollTo(0, 0));
const nav = (label) => page.getByRole("navigation").getByRole("button", { name: label }).click();

await page.goto(url);
await page.waitForLoadState("networkidle");
await shot("1-prehled");

await nav(/Faktury/);
await shot("2-faktury");
// Filtered by the first tag, when the fixtures have tags.
const firstTag = (fixtures.list_tags ?? [])[0];
if (firstTag) {
  await page.getByRole("group", { name: "Štítek" }).getByRole("button", { name: firstTag.name }).click();
  await shot("2b-faktury-filtr-stitek");
  await page.getByRole("group", { name: "Štítek" }).getByRole("button", { name: firstTag.name }).click();
}

// Issued, overdue invoice detail
const rows = fixtures.list_invoices;
const issued = rows.find((r) => r.status === "issued") ?? rows.find((r) => r.number);
const draft = rows.find((r) => r.status === "draft");
if (issued) {
  await page.getByText(issued.number, { exact: true }).first().click();
  await shot("3-vystavena-faktura");
  await page.screenshot({ path: path.join(outDir, "3b-vystavena-faktura-cela.png"), fullPage: true });
  await nav(/Faktury/);
}
// An invoice paid with a confirmed bank payment.
const linked = rows.find((r) => fixtures[`invoice_bank_payments:${r.id}`]?.linked.length > 0);
if (linked) {
  await page.getByText(linked.number, { exact: true }).first().click();
  await page.getByRole("heading", { name: "Platby z banky" }).scrollIntoViewIfNeeded();
  await shot("3c-faktura-s-platbou");
  await page.screenshot({ path: path.join(outDir, "3d-faktura-s-platbou-cela.png"), fullPage: true });
  await nav(/Faktury/);
}
if (draft) {
  await page.getByRole("row").filter({ hasText: draft.customer_name }).first().click();
  await page.waitForTimeout(1200);
  await shot("4-editor-konceptu");
  await page.screenshot({ path: path.join(outDir, "4b-editor-konceptu-cely.png"), fullPage: true });
}
await nav(/Kontakty/);
await shot("5-kontakty");
await nav(/Ke schválení/);
await page.waitForTimeout(1200);
await shot("6-ke-schvaleni");
if (fixtures.bank_overview) {
  await nav(/Platby/);
  await shot("8-platby");
  // The page itself does not scroll, <main> does: a taller window shows all.
  await page.setViewportSize({ width: 1280, height: 1500 });
  await shot("8b-platby-cele");
  await page.setViewportSize({ width: 1280, height: 820 });
  // A payment of another amount: the whole invoice would become paid.
  const review = page.getByRole("button", { name: /^Potvrdit…/ }).first();
  if (await review.count()) {
    await review.click();
    await page.locator(".confirm").scrollIntoViewIfNeeded();
    await shot("8d-platby-jina-castka");
    await page.keyboard.press("Escape");
  }
  const assign = page.getByRole("button", { name: /^Přiřadit k faktuře/ }).first();
  if (await assign.count()) {
    await assign.click();
    await page.getByRole("button", { name: /^Vybrat/ }).first().click();
    await shot("8c-platby-prirazeni");
  }
}
await nav(/Nastavení/);
await shot("7-nastaveni");
await page.screenshot({ path: path.join(outDir, "7b-nastaveni-cele.png"), fullPage: true });
const bankSection = page.locator("#settings-bank");
if (await bankSection.count()) {
  const bankShot = async (name) => {
    await page.waitForTimeout(500);
    await bankSection.screenshot({ path: path.join(outDir, name + ".png") });
    console.log("saved", name);
  };
  await bankShot("7d-nastaveni-banka");
  // The states (made up from the recorded account) that a freshly synced demo
  // account does not have.
  const bankState = async (name, change) => {
    await page.evaluate((c) => Object.assign(window.__fixtures.bank_connections[0], c), change);
    await nav(/Přehled/);
    await nav(/Nastavení/);
    await bankShot(name);
  };
  const failedAt = fixtures.bank_connections[0]?.last_success_at;
  // Refused for a week, so the last download is not today's.
  const { last_success_at, synced_to } = fixtures.bank_connections[0];
  const weekBefore = (time) => new Date(new Date(time).getTime() - 7 * 86_400_000).toISOString();
  await bankState("7e-nastaveni-banka-chyba", {
    last_error: "bank_token_rejected", last_error_at: failedAt,
    last_success_at: weekBefore(last_success_at), verified_at: weekBefore(last_success_at),
    synced_to: weekBefore(synced_to).slice(0, 10),
  });
  // The dashboard says so too, and names days nobody downloaded.
  await nav(/Přehled/);
  await page.waitForTimeout(300);
  await toTop();
  await shot("1b-prehled-chyba-stahovani");
  const gap = { from: "2026-08-14", to: "2026-09-28" };
  await bankState("7g-nastaveni-banka-mezera", { last_error: null, last_error_at: null, last_success_at, verified_at: last_success_at, synced_to, gap });
  await nav(/Přehled/);
  await page.waitForTimeout(300);
  await toTop();
  await shot("1c-prehled-mezera");
  await nav(/Platby/);
  await page.waitForTimeout(300);
  await toTop();
  await shot("8e-platby-mezera");
  // A confirmed payment the bank took back, on the dashboard and its invoice.
  const paidBy = linked && fixtures[`invoice_bank_payments:${linked.id}`].linked[0];
  if (paidBy) {
    await page.evaluate(([id, number, movement]) => {
      const fx = window.__fixtures;
      fx.bank_connections[0].gap = null;
      fx.bank_overview.reversed_payments = [{ invoice_id: id, number, movement }];
      fx[`invoice_bank_payments:${id}`].linked[0].reversed = true;
    }, [linked.id, linked.number, paidBy]);
    await nav(/Přehled/);
    await page.waitForTimeout(300);
    await toTop();
    await shot("1d-prehled-vracena-platba");
    await nav(/Faktury/);
    await page.getByText(linked.number, { exact: true }).first().click();
    await page.getByRole("heading", { name: "Platby z banky" }).scrollIntoViewIfNeeded();
    await shot("3e-faktura-vracena-platba");
  }
  await bankState("7f-nastaveni-banka-bez-tokenu", {
    token_set: false, verified_at: null, last_success_at: null, synced_to: null, gap: null,
    last_error: null, last_error_at: null, earlier_error: null, earlier_error_at: null,
  });
}
if (fixtures.update_status) {
  // Every state of the update section, each after opening the page again,
  // because the window asks for the status only when it starts.
  const offer = { phase: "available", version: "0.2.1", notes: "- Oprava zaokrouhlení\n- Rychlejší start" };
  const failed = { ...offer, phase: "failed" };
  const states = {
    "nekontrolovano": { phase: "idle", check_on_start: false },
    "zjistuji": { phase: "checking" },
    "aktualni": {},
    "k-dispozici": offer,
    "linux": { ...offer, self_install: false },
    "zaloha-selhala": { ...failed, error: "backup_folder_missing", backup_failed: true },
    "instalace-selhala": { ...failed, error: "update_install_failed" },
    "nejde-prepsat": { ...failed, error: "update_not_writable" },
    "offline": { phase: "failed", error: "update_offline" },
    "vyvojova": { configured: false },
  };
  const open = async (state, info = {}) => {
    await page.goto(url);
    // Before the page asks: the fixtures are set up again on every load.
    await page.addInitScript(([s, i]) => {
      Object.assign(window.__fixtures.update_status, s);
      Object.assign(window.__fixtures.app_info, i);
    }, [{ ...fixtures.update_status, ...state }, { ...fixtures.app_info, ...info }]);
    await page.reload();
    await page.waitForLoadState("networkidle");
  };
  for (const [name, state] of Object.entries(states)) {
    await open(state);
    await nav(/Nastavení/);
    const updateSection = page.locator("#settings-updates");
    await updateSection.scrollIntoViewIfNeeded();
    await page.waitForTimeout(300);
    await updateSection.screenshot({ path: path.join(outDir, `9-aktualizace-${name}.png`) });
    console.log(`saved 9-aktualizace-${name}`);
  }
  // An install covers the whole window.
  const steps = {
    "stahuji": { phase: "downloading", downloaded: 12e6, total: 34e6 },
    "zalohuji": { phase: "backing_up" },
    "cekam": { phase: "waiting" },
    "instaluji": { phase: "installing" },
  };
  for (const [name, state] of Object.entries(steps)) {
    await open({ ...offer, ...state });
    await shot(`9-aktualizace-${name}`);
  }
  await open(offer);
  await page.getByRole("button", { name: "Nová verze 0.2.1" }).click();
  await shot("9b-aktualizace-z-listy");
  // The switch cannot be read there.
  await open({ ...offer, check_on_start: null }, { db_error: "schema_too_new" });
  await shot("9c-aktualizace-databaze-nejde-otevrit");
  await open({}, { db_error: null });
  await nav(/Nastavení/);
}
const tagsSection = page.locator("#tags");
if (await tagsSection.count()) {
  await tagsSection.scrollIntoViewIfNeeded();
  await page.waitForTimeout(300);
  await tagsSection.screenshot({ path: path.join(outDir, "7c-nastaveni-stitky.png") });
  console.log("saved 7c-nastaveni-stitky");
}

await browser.close();

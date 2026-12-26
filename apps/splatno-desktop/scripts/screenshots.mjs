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
  // The states a freshly synced demo account does not have.
  const bankState = async (name, change) => {
    await page.evaluate((c) => Object.assign(window.__fixtures.bank_connections[0], c), change);
    await nav(/Přehled/);
    await nav(/Nastavení/);
    await bankShot(name);
  };
  const failedAt = fixtures.bank_connections[0]?.last_success_at;
  await bankState("7e-nastaveni-banka-chyba", { last_error: "bank_token_rejected", last_error_at: failedAt });
  await bankState("7f-nastaveni-banka-bez-tokenu", {
    token_set: false, verified_at: null, last_success_at: null, synced_to: null, last_error: null, last_error_at: null,
  });
}
const tagsSection = page.locator("#tags");
if (await tagsSection.count()) {
  await tagsSection.scrollIntoViewIfNeeded();
  await page.waitForTimeout(300);
  await tagsSection.screenshot({ path: path.join(outDir, "7c-nastaveni-stitky.png") });
  console.log("saved 7c-nastaveni-stitky");
}

await browser.close();

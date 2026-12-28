// Checks src/lib/updates.svelte.ts when Rust answers in another order than it
// was asked: an answer older than a press must not take the cover off the
// window (App.svelte), because the app restarts at the end of an install.
//
// Loads the real module through Vite, with Tauri's `invoke` answered here.
//
// Run: npm run check:updates

import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";

const POLL_MS = 500;
const offer = {
  phase: "available", version: "0.2.1", notes: null, checked_at: null, error: null,
  backup_failed: false, downloaded: 0, total: null, configured: true, self_install: true,
  check_on_start: true,
};
const downloading = { ...offer, phase: "downloading" };

/** Questions without an answer yet, the oldest first. */
let asked = [];
globalThis.window = globalThis;
globalThis.__TAURI_INTERNALS__ = {
  invoke: (command) =>
    new Promise((resolve, reject) => asked.push({ command, resolve, reject })),
};

/** Takes the oldest unanswered question of this kind. */
function question(command) {
  const index = asked.findIndex((q) => q.command === command);
  assert.notEqual(index, -1, `${command} was not asked`);
  return asked.splice(index, 1)[0];
}
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const settle = () => sleep(0);

const server = await createServer({
  root: fileURLToPath(new URL("..", import.meta.url)),
  server: { middlewareMode: true, hmr: false, ws: false, watch: null },
  appType: "custom",
  optimizeDeps: { noDiscovery: true },
  logLevel: "error",
});

/** The module as in a new window that shows an offer. */
async function start() {
  asked = [];
  server.moduleGraph.invalidateAll();
  const { updates } = await server.ssrLoadModule("/src/lib/updates.svelte.ts");
  updates.load();
  question("update_status").resolve(offer);
  await settle();
  assert.equal(updates.status.phase, "available");
  return updates;
}

const cases = {
  async "an answer from before the press comes after the press's own"() {
    const updates = await start();
    updates.load();
    const old = question("update_status");
    const press = updates.install("0.2.1", false);
    question("install_update").resolve(downloading);
    await press;
    old.resolve(offer);
    await settle();
    assert.equal(updates.installing, true);
    await sleep(POLL_MS + 100);
    question("update_status").resolve({ ...offer, phase: "installing" });
    await settle();
    assert.equal(updates.status.phase, "installing", "it still asks");
  },
  async "a question asked during the press is answered first"() {
    const updates = await start();
    const press = updates.install("0.2.1", false);
    updates.load();
    question("update_status").resolve(offer);
    await settle();
    assert.equal(updates.installing, true);
    question("install_update").resolve(downloading);
    await press;
    assert.equal(updates.status.phase, "downloading");
  },
  async "a refused press asks for the status again"() {
    const updates = await start();
    updates.load();
    const old = question("update_status");
    const press = updates.install("0.2.1", false);
    old.resolve(offer);
    question("install_update").reject({ code: "update_in_progress", issues: [] });
    await assert.rejects(press, { code: "update_in_progress" });
    question("update_status").resolve(downloading);
    await settle();
    assert.equal(updates.installing, true);
  },
  async "the switch changes nothing but the switch"() {
    const updates = await start();
    const change = updates.setCheckOnStart(false);
    const press = updates.install("0.2.1", false);
    question("install_update").resolve(downloading);
    await press;
    question("set_update_check").resolve({ ...offer, check_on_start: false });
    await change;
    assert.equal(updates.installing, true);
    assert.equal(updates.status.check_on_start, false);
    question("update_status").reject({ code: "internal", issues: [] });
    await settle();
    await sleep(POLL_MS + 100);
    question("update_status");
  },
};

let failed = 0;
try {
  for (const [name, check] of Object.entries(cases)) {
    try {
      await check();
      console.log(`ok   ${name}`);
    } catch (error) {
      failed += 1;
      console.error(`FAIL ${name}\n${error.stack}`);
    }
  }
} finally {
  await server.close();
}
// Exits at once: a question may still be planned.
process.exit(failed ? 1 : 0);

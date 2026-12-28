// The updater's state, shared by the sidebar notice and Settings. The window
// gets no events from Rust, so it asks while something runs.

import { api } from "./api";
import type { UpdatePhase, UpdateStatus } from "./types";

const RUNNING: readonly UpdatePhase[] = ["checking", "downloading", "backing_up", "installing"];
const POLL_MS = 500;
/** While the check that runs when the app starts has not begun yet. */
const POLL_START_MS = 2000;

let status = $state<UpdateStatus | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;

function wait(): number | null {
  if (!status) return null;
  if (RUNNING.includes(status.phase)) return POLL_MS;
  const starting = status.phase === "idle" && status.configured && status.check_on_start === true;
  return starting ? POLL_START_MS : null;
}

function show(next: UpdateStatus): void {
  // Unreadable while an install runs; the switch keeps its last position.
  status = { ...next, check_on_start: next.check_on_start ?? status?.check_on_start ?? null };
  clearTimeout(timer);
  const ms = wait();
  if (ms !== null) timer = setTimeout(load, ms);
}

async function load(): Promise<void> {
  try {
    show(await api.updateStatus());
  } catch {
    // Asked again only if something was running; it does not stop for us.
    const ms = wait();
    clearTimeout(timer);
    if (ms !== null) timer = setTimeout(load, ms);
  }
}

export const updates = {
  get status(): UpdateStatus | null {
    return status;
  },
  get running(): boolean {
    return status !== null && RUNNING.includes(status.phase);
  },
  load,
  // These throw a CommandError when refused.
  async check(): Promise<void> {
    show(await api.checkForUpdate());
  },
  async install(version: string, withoutBackup: boolean): Promise<void> {
    show(await api.installUpdate(version, withoutBackup));
  },
  async setCheckOnStart(on: boolean): Promise<void> {
    show(await api.setUpdateCheck(on));
  },
};

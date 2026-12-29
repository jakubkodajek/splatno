// The updater's state, shared by the sidebar notice, Settings and the cover
// during an install. The window gets no events from Rust, so it asks while
// something runs.

import { api } from "./api";
import type { UpdatePhase, UpdateStatus } from "./types";

const INSTALLING: readonly UpdatePhase[] = ["downloading", "backing_up", "waiting", "installing"];
const RUNNING: readonly UpdatePhase[] = ["checking", ...INSTALLING];
const POLL_MS = 500;
/** While the check that runs when the app starts has not begun yet. */
const POLL_START_MS = 2000;
/** How long after the first answer that check may still begin. Later nothing
 *  is to come, also when the switch in Settings is turned on. */
const START_MS = 30_000;

let status = $state<UpdateStatus | null>(null);
/** From the press of a button until Rust has answered it. */
let pressed = $state<"check" | "install" | null>(null);
let timer: ReturnType<typeof setTimeout> | undefined;
let startUntil: number | undefined;
/** Rust answers in any order, so an answer may be older than what is shown.
 *  Every question takes a number, and a press or a change another when it
 *  ends; an answer to `load` counts only while its number is the newest. */
let newest = 0;

function wait(): number | null {
  if (!status) return null;
  if (RUNNING.includes(status.phase)) return POLL_MS;
  const starting =
    status.phase === "idle" &&
    status.configured &&
    status.check_on_start === true &&
    startUntil !== undefined &&
    performance.now() < startUntil;
  return starting ? POLL_START_MS : null;
}

function show(next: UpdateStatus): void {
  startUntil ??= performance.now() + START_MS;
  // Unreadable while an install runs; the switch keeps its last position.
  status = { ...next, check_on_start: next.check_on_start ?? status?.check_on_start ?? null };
  clearTimeout(timer);
  const ms = wait();
  if (ms !== null) timer = setTimeout(load, ms);
}

async function load(): Promise<void> {
  const number = ++newest;
  try {
    const next = await api.updateStatus();
    if (number === newest) show(next);
  } catch {
    if (number !== newest) return;
    // Asked again only if something was running; it does not stop for us.
    const ms = wait();
    clearTimeout(timer);
    if (ms !== null) timer = setTimeout(load, ms);
  }
}

async function press(what: "check" | "install", action: () => Promise<UpdateStatus>): Promise<void> {
  pressed = what;
  newest++;
  try {
    const next = await action();
    newest++;
    show(next);
  } catch (e) {
    // An answer that came meanwhile was ignored, so ask again.
    void load();
    throw e;
  } finally {
    pressed = null;
  }
}

export const updates = {
  get status(): UpdateStatus | null {
    return status;
  },
  get running(): boolean {
    return pressed !== null || (status !== null && RUNNING.includes(status.phase));
  },
  /** From the press to the end. The app restarts then without asking, so the
   *  window must not take any input meanwhile (App.svelte). */
  get installing(): boolean {
    return pressed === "install" || (status !== null && INSTALLING.includes(status.phase));
  },
  load,
  // These throw a CommandError when refused.
  check: (): Promise<void> => press("check", api.checkForUpdate),
  install: (version: string, withoutBackup: boolean): Promise<void> =>
    press("install", () => api.installUpdate(version, withoutBackup)),
  async setCheckOnStart(on: boolean): Promise<void> {
    newest++;
    try {
      await api.setUpdateCheck(on);
      // Only the switch: the rest of the answer may be older than a press.
      if (status) status = { ...status, check_on_start: on };
    } finally {
      void load();
    }
  },
};

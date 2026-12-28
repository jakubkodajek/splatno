// Which screen is open. A tiny in-memory router: the app has one window and
// no URLs worth sharing, so there is no history API involved.

import type { Uuid } from "./types";

/** A part of Settings that other screens link to. */
export type SettingsSection = "obligations" | "bank" | "backups" | "updates";

export type Route =
  | { name: "dashboard" }
  | { name: "invoices"; focusSearch?: boolean }
  | { name: "invoice"; id: Uuid }
  | { name: "contacts"; id?: number; createNew?: boolean }
  | { name: "approvals" }
  | { name: "obligations" }
  | { name: "payments" }
  | { name: "settings"; section?: SettingsSection };

let current = $state<Route>({ name: "dashboard" });

/** Asked before the screen changes. Returns true if it stops the change; it
 *  then calls `proceed` itself once the user has decided. */
type Guard = (proceed: () => void) => boolean;
let guard: Guard | null = null;

export const router = {
  get route(): Route {
    return current;
  },
  go(route: Route): void {
    router.leave(() => (current = route));
  },
  /** Runs an action that ends on another screen, after the open screen has
   *  had the chance to ask about unsaved changes. */
  leave(action: () => void): void {
    if (!guard?.(action)) action();
  },
  /** Sets the guard of the open screen; the result removes it. */
  guard(ask: Guard): () => void {
    guard = ask;
    return () => {
      if (guard === ask) guard = null;
    };
  },
};

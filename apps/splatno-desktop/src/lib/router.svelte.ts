// Which screen is open. A tiny in-memory router: the app has one window and
// no URLs worth sharing, so there is no history API involved.

import type { Uuid } from "./types";

/** A part of Settings that other screens link to. */
export type SettingsSection = "obligations" | "bank";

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

export const router = {
  get route(): Route {
    return current;
  },
  go(route: Route): void {
    current = route;
  },
};

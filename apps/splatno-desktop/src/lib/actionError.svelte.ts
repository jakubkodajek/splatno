// The failure of an action that belongs to no screen (a new draft from a
// shortcut or the palette). App shows it above the current screen.

import type { CommandError } from "./types";

let current = $state<CommandError | null>(null);

export const actionError = {
  get current(): CommandError | null {
    return current;
  },
  set current(error: CommandError | null) {
    current = error;
  },
};

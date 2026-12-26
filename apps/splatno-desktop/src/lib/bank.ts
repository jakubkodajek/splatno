// Small rules the bank screens share. Display only: core decides what is
// allowed and refuses the rest.

import type { ConnectionView } from "./types";

/** Longer waits only come from a clock that was moved back; core ignores
 *  them too. The rule itself (31 s) is in core. */
const MAX_WAIT_S = 35;

/** Seconds until the bank may be asked again; 0 = now. */
export function waitSeconds(connection: ConnectionView, now: number): number {
  if (!connection.next_request_at) return 0;
  const seconds = Math.ceil((new Date(connection.next_request_at).getTime() - now) / 1000);
  return seconds > 0 && seconds <= MAX_WAIT_S ? seconds : 0;
}

/** Errors of the system's password store, not of the bank. */
export function isKeychainError(code: string | null | undefined): boolean {
  return code === "keychain_unavailable" || code === "keychain_locked";
}

// Small rules the bank screens share. Display only: core decides what is
// allowed and refuses the rest.

import { date, money } from "./format";
import { i18n } from "./i18n/index.svelte";
import type { ConnectionView, InvoiceCandidate, MovementView } from "./types";

/** What an open invoice still misses after this payment; 0 = it gets paid. */
export function restAfter(movement: MovementView, candidate: InvoiceCandidate): number {
  return Math.max(0, candidate.expected - movement.amount);
}

/** The day the invoice counts as paid if this payment completes it: the latest
 *  booking day of its payments. ISO dates compare as text. */
export function paidOn(movement: MovementView, candidate: InvoiceCandidate): string {
  const last = candidate.last_payment_on;
  return last !== null && last > movement.booked_on ? last : movement.booked_on;
}

/** Whether to name what is owed next to the total: a part was paid, or the
 *  invoice is marked paid and the bank took money back. */
export function showsRest(candidate: InvoiceCandidate): boolean {
  return (
    candidate.outstanding > 0 &&
    (candidate.outstanding !== candidate.total || candidate.status === "paid")
  );
}

/** What the window says once the payment is confirmed. */
export function confirmedNotice(movement: MovementView, candidate: InvoiceCandidate): string {
  const m = i18n.m.payments;
  if (candidate.status === "paid") return m.linkedTo(candidate.number);
  const rest = restAfter(movement, candidate);
  return rest > 0
    ? m.partlyPaid(candidate.number, money(rest, candidate.currency))
    : m.paid(candidate.number, date(paidOn(movement, candidate)));
}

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

/** Failures that pass by themselves; the next download may well work. */
const PASSING = ["bank_unavailable", "bank_busy", "keychain_locked"];

/** The stored failures that are not over, newest first. A download and a check
 *  can fail with the same code; the newer one says it all. `shown` is the code
 *  of an error the screen shows already. */
export function openErrors(
  connection: ConnectionView,
  shown?: string,
): { code: string; at: string | null }[] {
  const { last_error, last_error_at, earlier_error, earlier_error_at } = connection;
  return [
    { code: last_error, at: last_error_at },
    { code: earlier_error === last_error ? null : earlier_error, at: earlier_error_at },
  ].flatMap(({ code, at }) => (code !== null && code !== shown ? [{ code, at }] : []));
}

/** Whether nothing but a passing failure stands in the way of downloads. */
export function onlyPassing(connection: ConnectionView): boolean {
  return connection.token_set && openErrors(connection).every(({ code }) => PASSING.includes(code));
}

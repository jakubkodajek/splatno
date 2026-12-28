// Display formatting only: turning stored values into text. No rounding or
// arithmetic on money happens here beyond placing the decimal point.

import { i18n } from "./i18n/index.svelte";
import type { Currency, IsoDate, Minor, Timestamp } from "./types";

const MINOR_PER_UNIT = 100;

/** `currency` is any ISO 4217 code: bank payments are not limited to the
 *  currencies invoices use. */
export function money(minor: Minor, currency: Currency | string): string {
  return new Intl.NumberFormat(i18n.intlTag, {
    style: "currency",
    currency,
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
  }).format(minor / MINOR_PER_UNIT);
}

/** Like `money`, but without a sign, for amounts whose label already says
 *  the direction (doplatek / přeplatek). Formatting only. */
export function moneyUnsigned(minor: Minor, currency: Currency): string {
  return new Intl.NumberFormat(i18n.intlTag, {
    style: "currency",
    currency,
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
    signDisplay: "never",
  }).format(minor / MINOR_PER_UNIT);
}

/** Minor units as an editable number ("1234,50"), without grouping. */
export function minorToInput(minor: Minor): string {
  return new Intl.NumberFormat(i18n.intlTag, {
    minimumFractionDigits: 2,
    maximumFractionDigits: 2,
    useGrouping: false,
  }).format(minor / MINOR_PER_UNIT);
}

/** A decimal string from core ("1.5") written the local way ("1,5"). */
export function decimalToInput(value: string | null): string {
  if (value === null) return "";
  return i18n.locale === "cs" ? value.replace(".", ",") : value;
}

export function date(value: IsoDate | null): string {
  if (!value) return i18n.m.common.none;
  const [y, m, d] = value.split("-").map(Number);
  if (!y || !m || !d) return value;
  return new Intl.DateTimeFormat(i18n.intlTag).format(new Date(y, m - 1, d));
}

export function timestamp(value: Timestamp | null): string {
  if (!value) return i18n.m.common.none;
  return new Intl.DateTimeFormat(i18n.intlTag, {
    dateStyle: "medium",
    timeStyle: "short",
  }).format(new Date(value));
}

/** Share of a limit as a 0..100 number for progress bars. */
export function percentOf(value: Minor, limit: Minor): number {
  if (limit <= 0) return 0;
  return Math.min(100, Math.max(0, (value / limit) * 100));
}

/** Today's local date as "YYYY-MM-DD" (not UTC, which is a day off at night). */
export function localToday(): IsoDate {
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

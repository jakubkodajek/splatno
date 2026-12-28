// Checks of number and date fields before a command is called. Tauri refuses
// a value that does not fit the Rust type (7.5, -1, an empty date) with a bare
// sentence that names no field, so the window reports those itself. Everything
// that fits is judged by core.

import type { CommandError, Issue } from "./types";

/** The largest value of Rust's `u32`, the type of these fields. */
const MAX_U32 = 4_294_967_295;

/** A number input is empty as null or undefined. */
export function wholeNumber(field: string, value: unknown, required = false): Issue[] {
  if (value === null || value === undefined || value === "") {
    return required ? [{ code: "required", field }] : [];
  }
  if (!Number.isInteger(value)) return [{ code: "invalid_format", field }];
  const n = value as number;
  return n < 0 || n > MAX_U32 ? [{ code: "out_of_range", field }] : [];
}

/** A date input gives YYYY-MM-DD, but also years of five or six digits. */
export function isoDate(field: string, value: string | null, required = false): Issue[] {
  if (!value) return required ? [{ code: "required", field }] : [];
  if (/^\d{5,}-/.test(value)) return [{ code: "out_of_range", field }];
  const day = /^\d{4}-\d{2}-\d{2}$/.test(value) ? new Date(`${value}T00:00:00Z`) : null;
  const exists =
    day !== null && !Number.isNaN(day.getTime()) && day.toISOString().startsWith(value);
  return exists ? [] : [{ code: "invalid_format", field }];
}

/** Fails like core's validation if there is any issue. */
export function refuse(...issues: Issue[][]): void {
  const all = issues.flat();
  if (all.length === 0) return;
  const error: CommandError = { code: "validation_failed", issues: all };
  throw error;
}

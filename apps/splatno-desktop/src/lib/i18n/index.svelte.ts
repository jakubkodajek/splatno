// The active message catalog. Components read `i18n.m.<section>.<key>`;
// because `current` is reactive state, switching the locale re-renders the
// window without a restart (spec F24). Only Czech ships in the MVP.

import { cs, type Messages } from "./cs";
import type { CommandError, Issue } from "../types";

export type Locale = "cs";

const catalogs: Record<Locale, Messages> = { cs };
/** BCP 47 tags for Intl number and date formatting. */
const intlTags: Record<Locale, string> = { cs: "cs-CZ" };

let current = $state<Locale>("cs");

export const i18n = {
  get locale(): Locale {
    return current;
  },
  set locale(locale: Locale) {
    current = locale;
    document.documentElement.lang = locale;
  },
  get m(): Messages {
    return catalogs[current];
  },
  get intlTag(): string {
    return intlTags[current];
  },
};

/** The sentence for an error code from core. */
export function errorMessage(error: CommandError): string {
  const errors = i18n.m.errors as Record<string, unknown>;
  const withDay = error.day ? i18n.m.errorsWithDay[error.code] : undefined;
  if (error.day && withDay) {
    return withDay(new Intl.DateTimeFormat(i18n.intlTag).format(new Date(`${error.day}T00:00`)));
  }
  const text = errors[error.code];
  return typeof text === "string" ? text : i18n.m.errors.unknown(error.code);
}

/** "Množství (řádek 2): má špatný formát" */
export function issueMessage(issue: Issue): string {
  const m = i18n.m;
  const specific = issue.line === undefined ? m.issueText[`${issue.field}.${issue.code}`] : undefined;
  if (specific) return specific;
  const field = m.fields[issue.field] ?? issue.field;
  const where = issue.line === undefined ? field : `${field} (${m.issues.onLine(issue.line + 1)})`;
  return `${where}: ${m.issues[issue.code] ?? issue.code}`;
}

// Actions reachable from several places (sidebar, palette, shortcuts).

import { api } from "./api";
import { router } from "./router.svelte";
import type { DraftForm } from "./types";

/** An empty editor line. */
export function blankLine(): DraftForm["lines"][number] {
  return { description: "", quantity: "1", unit: "", unit_price: "", vat_rate: "" };
}

/**
 * Creates an empty draft and opens it. Drafts are stored right away so the
 * editor always edits a saved invoice; an abandoned one can be deleted.
 */
export async function newDraft(): Promise<void> {
  const draft = await api.createDraft({
    contact_id: null,
    issue_date: null,
    taxable_supply_date: null,
    due_days: null,
    currency: null,
    language: null,
    note: "",
    due_from_delivery: null,
    email_note: "",
    lines: [],
  });
  router.go({ name: "invoice", id: draft.id });
}

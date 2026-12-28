// Typed wrappers around the Tauri commands. This file is the only place
// that calls `invoke`; screens import these functions. Argument names match
// the Rust parameter names (the commands use rename_all = "snake_case").

import { invoke } from "@tauri-apps/api/core";
import { isoDate, refuse, wholeNumber } from "./checks";
import type {
  AiAssistantId,
  AiConnectChange,
  AiSetup,
  AppInfo,
  ApprovalItem,
  BackupStatus,
  BankOverview,
  BankProvider,
  CommandError,
  ConnectionView,
  Contact,
  ContactData,
  ContactForm,
  Dashboard,
  DateGap,
  DesignSummary,
  ImportedDesign,
  Language,
  Disconnected,
  EmailText,
  PaymentAlerts,
  Deadline,
  DraftForm,
  Invoice,
  InvoiceCandidate,
  InvoiceDetail,
  InvoicePayments,
  InvoiceRow,
  IsoDate,
  LineForm,
  ListFilter,
  NewBankAccount,
  ObligationSettings,
  ObligationSettingsForm,
  ObligationsReport,
  PendingAction,
  Profile,
  SavedAttachments,
  TripExpense,
  TripForm,
  Settings,
  SyncReport,
  Tag,
  TagData,
  TagUsage,
  TotalsPreview,
  UpdateStatus,
  Uuid,
  VatModeChange,
} from "./types";

/** Calls a command and normalizes every failure into a CommandError. */
async function call<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(command, args);
  } catch (error) {
    throw toCommandError(error);
  }
}

export function toCommandError(error: unknown): CommandError {
  if (
    typeof error === "object" &&
    error !== null &&
    "code" in error &&
    typeof (error as { code: unknown }).code === "string"
  ) {
    const e = error as { code: string; issues?: unknown; day?: unknown };
    return {
      code: e.code,
      issues: Array.isArray(e.issues) ? e.issues : [],
      ...(typeof e.day === "string" ? { day: e.day } : {}),
    };
  }
  return { code: "internal", issues: [] };
}

function checkDraft(form: DraftForm): void {
  refuse(
    isoDate("issue_date", form.issue_date),
    isoDate("taxable_supply_date", form.taxable_supply_date),
    wholeNumber("due_days", form.due_days),
  );
}

function checkContact(data: ContactForm): void {
  refuse(
    wholeNumber("contact.default_due_days", data.default_due_days),
    wholeNumber("contact.send_by_day", data.send_by_day),
  );
}

export const api = {
  appInfo: () => call<AppInfo>("app_info"),
  dashboard: () => call<Dashboard>("get_dashboard"),

  listInvoices: (filter: ListFilter) => call<InvoiceRow[]>("list_invoices", { filter }),
  getInvoice: (id: Uuid) => call<InvoiceDetail>("get_invoice", { id }),
  createDraft: async (form: DraftForm) => {
    checkDraft(form);
    return call<Invoice>("create_draft", { form });
  },
  updateDraft: async (id: Uuid, form: DraftForm) => {
    checkDraft(form);
    return call<Invoice>("update_draft", { id, form });
  },
  previewTotals: (lines: LineForm[]) => call<TotalsPreview>("preview_totals", { lines }),
  duplicateInvoice: (id: Uuid) => call<Invoice>("duplicate_invoice", { id }),
  deleteDraft: (id: Uuid) => call<void>("delete_draft", { id }),
  issueInvoice: (id: Uuid) => call<Invoice>("issue_invoice", { id }),
  markPaid: async (id: Uuid, paidOn: IsoDate) => {
    refuse(isoDate("paid_on", paidOn, true));
    return call<Invoice>("mark_paid", { id, paid_on: paidOn });
  },
  markDelivered: async (id: Uuid, deliveredOn: IsoDate) => {
    refuse(isoDate("delivered_on", deliveredOn, true));
    return call<Invoice>("mark_delivered", { id, delivered_on: deliveredOn });
  },
  tripExpense: async (contactId: number, trip: TripForm, language: Language) => {
    refuse(isoDate("trip.date", trip.date, true));
    return call<TripExpense>("trip_expense", { contact_id: contactId, trip, language });
  },
  saveAttachments: (id: Uuid) => call<SavedAttachments>("save_attachments", { id }),
  renderPreview: (id: Uuid) => call<string[]>("render_preview", { id }),
  openInvoicePdf: (id: Uuid) => call<void>("open_invoice_pdf", { id }),
  emailText: (id: Uuid) => call<EmailText>("email_text", { id }),
  reminderText: (id: Uuid) => call<EmailText>("reminder_text", { id }),
  paymentAlerts: () => call<PaymentAlerts>("payment_alerts"),

  listContacts: (query: string) => call<Contact[]>("list_contacts", { query }),
  getContact: (id: number) => call<Contact>("get_contact", { id }),
  createContact: async (data: ContactForm) => {
    checkContact(data);
    return call<Contact>("create_contact", { data });
  },
  updateContact: async (id: number, data: ContactForm) => {
    checkContact(data);
    return call<Contact>("update_contact", { id, data });
  },
  lookupAres: (ico: string) => call<ContactData>("lookup_ares", { ico }),
  setContactDesign: (contactId: number, designId: number | null) =>
    call<void>("set_contact_design", { contact_id: contactId, design_id: designId }),

  listDesigns: () => call<DesignSummary[]>("list_designs"),
  importDesign: (content: string) => call<ImportedDesign>("import_design", { content }),
  deleteDesign: (id: number) => call<void>("delete_design", { id }),
  designFile: (id: number | null) => call<string>("design_file", { id }),
  previewDesign: (id: number | null, language: Language) =>
    call<string[]>("preview_design", { id, language }),

  listApprovals: () => call<ApprovalItem[]>("list_approvals"),
  approve: (id: Uuid) => call<PendingAction>("approve_request", { id }),
  reject: (id: Uuid, reason: string) => call<PendingAction>("reject_request", { id, reason }),

  settings: () => call<Settings>("get_settings"),
  saveProfile: async (profile: Profile) => {
    refuse(wholeNumber("profile.default_due_days", profile.default_due_days, true));
    return call<Profile>("save_profile", { profile });
  },
  addBankAccount: (account: NewBankAccount) => call<number>("add_bank_account", { account }),
  setVatMode: async (change: VatModeChange) => {
    refuse(isoDate("effective_from", change.effective_from, true));
    return call<void>("set_vat_mode", { change });
  },

  listTags: () => call<TagUsage[]>("list_tags"),
  createTag: (data: TagData) => call<Tag>("create_tag", { data }),
  updateTag: (id: number, data: TagData) => call<Tag>("update_tag", { id, data }),
  deleteTag: (id: number) => call<void>("delete_tag", { id }),
  setInvoiceTags: (id: Uuid, tagIds: number[]) =>
    call<Tag[]>("set_invoice_tags", { id, tag_ids: tagIds }),
  aiSetup: () => call<AiSetup>("ai_setup"),
  connectAiAssistant: (id: AiAssistantId) =>
    call<AiConnectChange>("connect_ai_assistant", { id }),
  obligationSettings: () => call<ObligationSettings>("obligation_settings"),
  saveObligationSettings: async (form: ObligationSettingsForm) => {
    refuse(isoDate("started_on", form.started_on));
    return call<ObligationSettings>("save_obligation_settings", { form });
  },

  /** The watchdog report; `null` means the current year. */
  obligations: (year: number | null) => call<ObligationsReport>("obligations", { year }),
  /** Deadlines in the next few days, the ones the screen highlights. */
  obligationAlerts: () => call<Deadline[]>("obligation_alerts"),

  backupStatus: () => call<BackupStatus>("backup_status"),
  setBackupFolder: (folder: string) => call<BackupStatus>("set_backup_folder", { folder }),
  backUpNow: () => call<BackupStatus>("back_up_now"),

  /** The three that start something return at once; ask `updateStatus`
   *  while it runs (lib/updates.svelte.ts). */
  updateStatus: () => call<UpdateStatus>("update_status"),
  checkForUpdate: () => call<UpdateStatus>("check_for_update"),
  installUpdate: (version: string, withoutBackup: boolean) =>
    call<UpdateStatus>("install_update", { version, without_backup: withoutBackup }),
  setUpdateCheck: (on: boolean) => call<UpdateStatus>("set_update_check", { on }),
  openUpdatePage: () => call<void>("open_update_page"),

  bankConnections: () => call<ConnectionView[]>("bank_connections"),
  setBankProvider: (accountId: number, provider: BankProvider) =>
    call<Disconnected>("set_bank_provider", { account_id: accountId, provider }),
  saveBankToken: (accountId: number, token: string) =>
    call<void>("save_bank_token", { account_id: accountId, token }),
  removeBankToken: (accountId: number) =>
    call<Disconnected>("remove_bank_token", { account_id: accountId }),
  verifyBankConnection: (accountId: number) =>
    call<void>("verify_bank_connection", { account_id: accountId }),
  syncBankAccount: (accountId: number) =>
    call<SyncReport>("sync_bank_account", { account_id: accountId }),
  /** The user has checked the days of `seen` in internet banking. */
  clearBankGap: (accountId: number, seen: DateGap) =>
    call<void>("clear_bank_gap", { account_id: accountId, seen }),
  bankOverview: () => call<BankOverview>("bank_overview"),
  invoiceBankPayments: (id: Uuid) => call<InvoicePayments>("invoice_bank_payments", { id }),
  assignableInvoices: (movementId: number) =>
    call<InvoiceCandidate[]>("assignable_invoices", { movement_id: movementId }),
  /** `shown` is the match as the user saw it; core refuses one that has
   *  changed since. */
  confirmBankPayment: (movementId: number, shown: InvoiceCandidate) =>
    call<void>("confirm_bank_payment", {
      movement_id: movementId,
      invoice_id: shown.invoice_id,
      shown: {
        kind: shown.kind,
        reasons: [...shown.reasons],
        status: shown.status,
        expected: shown.expected,
        last_payment_on: shown.last_payment_on,
      },
    }),
  rejectBankMatch: (movementId: number, invoiceId: Uuid) =>
    call<void>("reject_bank_match", { movement_id: movementId, invoice_id: invoiceId }),
  setBankMovementsDismissed: (movementIds: number[], dismissed: boolean) =>
    call<void>("set_bank_movements_dismissed", { movement_ids: movementIds, dismissed }),
};

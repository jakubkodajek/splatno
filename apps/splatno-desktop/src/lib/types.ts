import type { TagIconName } from "./tagIcons";

// TypeScript mirrors of the Rust types the commands return. Field names are
// the serde names on the Rust side (snake_case). Keep in step with
// crates/splatno-core/src/domain and src-tauri/src/commands.
//
// Conventions:
// - Amounts are integers in minor units (haléře, cents), never floats.
// - Decimals (quantities, VAT rates) are strings, exactly as rust_decimal
//   serializes them.
// - Dates are "YYYY-MM-DD"; timestamps are RFC 3339 strings.

export type Uuid = string;
export type IsoDate = string;
export type Timestamp = string;
export type Minor = number;
export type DecimalText = string;

export type Currency = "CZK" | "EUR";
export type Language = "cs" | "en";
export type Actor = "gui" | "mcp" | "cli";
export type VatMode = "non_payer" | "payer" | "identified";
/** Flat-rate expense category (výdajový paušál) in percent. */
export type ExpenseRate = "80" | "60" | "40" | "30";
export type InvoiceStatus = "draft" | "issued" | "partially_paid" | "paid" | "cancelled";
export type InvoiceKind = "invoice" | "credit_note";
export type PendingActionKind = "issue" | "send" | "cancel";
export type PendingState = "pending" | "approved" | "rejected";

export interface Address {
  street: string;
  city: string;
  postal_code: string;
  country: string;
}

export interface ContactData {
  name: string;
  ico: string | null;
  dic: string | null;
  address: Address;
  email: string | null;
  default_due_days: number | null;
  language: Language;
  /** The customer counts the due days from delivery, not from issue. */
  due_from_delivery: boolean;
  /** Last month's invoice is sent by this day (1–28) of the month. */
  send_by_day: number | null;
  /** CZK per km for approved car travel. */
  mileage_rate: Minor | null;
  ares_snapshot: unknown;
  ares_fetched_at: Timestamp | null;
}

/** The contact form: the mileage rate as typed ("4,50"). */
export interface ContactForm extends ContactData {
  mileage_rate_input: string;
}

export interface Contact extends ContactData {
  id: number;
  /** Invoice design for this customer; null is the built-in look. */
  design_id: number | null;
  created_at: Timestamp;
  updated_at: Timestamp;
}

export interface InvoiceLine {
  position: number;
  description: string;
  quantity: DecimalText;
  unit: string;
  unit_price: Minor;
  vat_rate: DecimalText | null;
  total: Minor;
}

export interface StoredTotals {
  base: Minor;
  vat: Minor;
  total: Minor;
}

export interface RateTotal {
  rate: DecimalText | null;
  base: Minor;
  vat: Minor;
}

export interface Totals {
  by_rate: RateTotal[];
  stored: StoredTotals;
}

export interface BankAccountSnapshot {
  account_number: string;
  bank_code: string;
  iban: string | null;
  currency: Currency;
}

export interface SupplierSnapshot {
  name: string;
  address: Address;
  ico: string | null;
  dic: string | null;
  registration_note: string;
  vat_mode: VatMode;
  email: string | null;
  phone: string | null;
  bank_account: BankAccountSnapshot;
}

export interface CustomerSnapshot {
  name: string;
  address: Address;
  ico: string | null;
  dic: string | null;
  email: string | null;
}

export interface Invoice {
  id: Uuid;
  number: string | null;
  status: InvoiceStatus;
  kind: InvoiceKind;
  original_invoice_id: Uuid | null;
  contact_id: number | null;
  supplier: SupplierSnapshot | null;
  customer: CustomerSnapshot | null;
  issue_date: IsoDate | null;
  taxable_supply_date: IsoDate | null;
  due_days: number;
  due_date: IsoDate | null;
  variable_symbol: string | null;
  currency: Currency;
  exchange_rate: DecimalText | null;
  language: Language;
  note: string;
  totals: StoredTotals;
  revision: number;
  created_by: Actor;
  created_at: Timestamp;
  updated_at: Timestamp;
  issued_at: Timestamp | null;
  sent_at: Timestamp | null;
  paid_at: IsoDate | null;
  due_from_delivery: boolean;
  delivered_on: IsoDate | null;
  /** Appended to the e-mail text, never printed. */
  email_note: string;
  lines: InvoiceLine[];
}

export interface PendingAction {
  id: Uuid;
  action: PendingActionKind;
  invoice_id: Uuid;
  payload: unknown;
  draft_revision: number;
  requested_by: Actor;
  created_at: Timestamp;
  state: PendingState;
  decided_at: Timestamp | null;
  decision_reason: string | null;
}

export interface InvoiceRow {
  id: Uuid;
  number: string | null;
  status: InvoiceStatus;
  overdue: boolean;
  customer_name: string;
  issue_date: IsoDate | null;
  due_date: IsoDate | null;
  paid_at: IsoDate | null;
  total: Minor;
  /** Money received so far. */
  received: Minor;
  /** What is still owed; 0 for drafts and cancelled invoices. */
  outstanding: Minor;
  /** The bank took a linked payment back and money is owed, whatever the
   *  status says: "paid" cannot be undone. */
  payment_reversed: boolean;
  currency: Currency;
  created_by: Actor;
  tags: Tag[];
}

export interface InvoiceDetail {
  invoice: Invoice;
  contact: Contact | null;
  requests: PendingAction[];
  overdue: boolean;
  /** When the payment is expected; may be later than the printed due date. */
  payment_due: IsoDate | null;
  charges_vat: boolean;
  /** Money received so far. */
  received: Minor;
  /** What is still owed; 0 for drafts and cancelled invoices. */
  outstanding: Minor;
  /** The bank took a linked payment back and money is owed, whatever the
   *  status says: "paid" cannot be undone. */
  payment_reversed: boolean;
  tags: Tag[];
}

/** Mirrors `TagColor` in crates/splatno-core/src/domain/tag.rs. */
export type TagColor =
  | "gray"
  | "red"
  | "orange"
  | "amber"
  | "green"
  | "teal"
  | "blue"
  | "violet"
  | "pink";

export const tagColors: TagColor[] = [
  "gray",
  "red",
  "orange",
  "amber",
  "green",
  "teal",
  "blue",
  "violet",
  "pink",
];

/** The editable part of a tag; `icon` is a `TagIcon` (see lib/tagIcons.ts). */
export interface TagData {
  name: string;
  icon: TagIconName;
  color: TagColor;
}

export interface Tag extends TagData {
  id: number;
  created_at: string;
  updated_at: string;
}

export interface TagUsage extends Tag {
  invoice_count: number;
}

export interface LineForm {
  description: string;
  quantity: string;
  unit: string;
  unit_price: string;
  vat_rate: string;
}

export interface DraftForm {
  contact_id: number | null;
  issue_date: IsoDate | null;
  taxable_supply_date: IsoDate | null;
  due_days: number | null;
  /** null = the contact's or the profile's default. */
  currency: Currency | null;
  language: Language | null;
  note: string;
  due_from_delivery: boolean | null;
  email_note: string;
  lines: LineForm[];
}

export interface TripForm {
  date: IsoDate | null;
  route: string;
  purpose: string;
  km: string;
  approved_by: string;
  notes: string;
}

export interface TripExpense {
  line_description: string;
  amount: Minor;
  email_block: string;
}

export interface SavedAttachments {
  folder: string;
  files: string[];
}

export type SendState = "not_started" | "draft" | "not_sent";

export interface SendDeadline {
  contact_id: number;
  contact_name: string;
  year: number;
  month: number;
  deadline: IsoDate;
  state: SendState;
  late: boolean;
}

export interface EmailText {
  subject: string;
  body: string;
}

export interface TotalsPreview {
  line_totals: Minor[];
  totals: Totals;
}

export interface ListFilter {
  status: InvoiceStatus | null;
  contact_id: number | null;
  year: number | null;
  tag_id: number | null;
  offset: number;
}

export interface Profile {
  name: string;
  address: Address;
  ico: string | null;
  dic: string | null;
  registration_note: string;
  email: string | null;
  phone: string | null;
  default_due_days: number;
  number_pattern: string;
  expense_rate: ExpenseRate;
}

export interface BankAccount {
  id: number;
  label: string;
  account_number: string;
  bank_code: string;
  iban: string | null;
  currency: Currency;
  is_default: boolean;
}

export type NewBankAccount = Omit<BankAccount, "id">;

export interface VatModeChange {
  mode: VatMode;
  effective_from: IsoDate;
}

export interface Settings {
  profile: Profile;
  profile_saved: boolean;
  bank_accounts: BankAccount[];
  vat_history: VatModeChange[];
}

export interface ApprovalItem {
  request: PendingAction;
  detail: InvoiceDetail;
  profile: Profile | null;
  bank_account: BankAccount | null;
  is_current: boolean;
}

export interface PeriodTotals {
  from: IsoDate;
  to: IsoDate;
  invoiced: Minor;
  paid: Minor;
  other_currency_count: number;
}

export interface Outstanding {
  unpaid: Minor;
  overdue: Minor;
  unpaid_count: number;
  overdue_count: number;
}

export interface OverdueInvoice {
  id: Uuid;
  number: string;
  customer_name: string;
  due_date: IsoDate;
  total: Minor;
  /** What is still owed: less than `total` after a part payment. */
  outstanding: Minor;
  currency: Currency;
}

export interface ClientIncome {
  customer_name: string;
  invoiced: Minor;
  invoice_count: number;
}

export interface PaymentAlerts {
  today: IsoDate;
  overdue: OverdueInvoice[];
  due_soon: OverdueInvoice[];
  send_deadlines: SendDeadline[];
}

export interface Dashboard {
  today: IsoDate;
  currency: Currency;
  month: PeriodTotals;
  year: PeriodTotals;
  outstanding: Outstanding;
  overdue: OverdueInvoice[];
  clients: ClientIncome[];
  vat: {
    mode: VatMode;
    year: number;
    turnover: Minor;
    annual_limit: Minor;
    immediate_limit: Minor;
  };
  flat_tax: {
    year: number;
    income: Minor;
    expense_rate: ExpenseRate;
    band_limits: [Minor, Minor, Minor];
    lowest_band: 1 | 2 | 3 | null;
  };
  draft_count: number;
  pending_approvals: number;
  send_deadlines: SendDeadline[];
}

export interface AppInfo {
  version: string;
  db_path: string | null;
  db_error: string | null;
  today: IsoDate;
}

export type IssueCode =
  | "required"
  | "invalid_format"
  | "invalid_checksum"
  | "out_of_range"
  | "not_allowed_for_vat_mode"
  | "date_order"
  | "sequence_exhausted"
  | "unsupported_character"
  | "not_utf8"
  | "svg_doctype"
  | "cmyk_image"
  | "not_allowed_in_design"
  | "qr_amount_too_large";

export interface Issue {
  code: IssueCode;
  field: string;
  line?: number;
}

/** What every command rejects with. */
export interface CommandError {
  code: string;
  issues: Issue[];
  /** The booking day the error is about; only for `bank_movement_changed`,
   *  and not for the stored error of an account, which is just a code. */
  day?: IsoDate;
}

/** An AI app Splatno can add its MCP server to (splatno_mcp::assistants). */
export type AiAssistantId = "claude_desktop" | "codex" | "antigravity";

/** Whether an AI app starts Splatno's MCP server. */
export type AiConnectionState = "not_installed" | "not_connected" | "connected" | "outdated";

export interface AiAssistant {
  id: AiAssistantId;
  name: string;
  state: AiConnectionState;
  /** The settings files connecting writes. */
  files: string[];
}

export interface AiSetup {
  assistants: AiAssistant[];
  server: { command: string; args: string[] };
  json_config: string;
  claude_code_command: string;
}

export type AiConnectChange = "added" | "updated" | "unchanged";

// ---- Obligations watchdog (Hlídač) ------------------------------------------

export type Activity = "main" | "secondary";
export type TaxRegime = "standard" | "flat_tax";
export type DeadlineKind =
  | "social_advance"
  | "health_advance"
  | "tax_return"
  | "tax_return_electronic"
  | "social_overview_basic"
  | "health_overview_basic"
  | "social_overview"
  | "health_overview"
  | "income_tax_advance"
  | "flat_tax_advance"
  | "flat_tax_registration";

export interface ObligationSettings {
  activity: Activity;
  health_minimum: boolean;
  tax_regime: TaxRegime;
  flat_tax_band: number;
  student: boolean;
  started_on: IsoDate | null;
  reduced_start: boolean;
  social_advance: Minor | null;
  health_advance: Minor | null;
  last_tax: Minor | null;
}

/** What the settings form sends: the money fields as typed text. */
export interface ObligationSettingsForm {
  activity: Activity;
  health_minimum: boolean;
  tax_regime: TaxRegime;
  flat_tax_band: number;
  student: boolean;
  started_on: IsoDate | null;
  reduced_start: boolean;
  social_advance: string;
  health_advance: string;
  last_tax: string;
}

export interface IncomeTaxEstimate {
  base_rounded: Minor;
  tax_before_credits: Minor;
  credits: Minor;
  tax: Minor;
  /** The basic taxpayer credit counted in `credits`. */
  basic_credit: Minor;
  /** The student credit counted in `credits`; 0 when not claimed or the year has none. */
  student_credit: Minor;
  /** The year has a student credit at all. */
  student_credit_available: boolean;
}

export interface SocialEstimate {
  base: Minor;
  minimum_base: Minor;
  minimum_applied: boolean;
  maximum_applied: boolean;
  decisive_amount: Minor | null;
  below_decisive_amount: boolean;
  insurance: Minor;
  advances_paid: Minor;
  advances_known: boolean;
  balance: Minor;
  next_advance: Minor;
}

export interface HealthEstimate {
  base: Minor;
  minimum_base: Minor;
  minimum_applied: boolean;
  insurance: Minor;
  advances_paid: Minor;
  advances_known: boolean;
  balance: Minor;
  next_advance: Minor;
}

export interface FlatTaxEstimate {
  band: number;
  monthly: Minor | null;
  yearly: Minor | null;
  income_limit: Minor;
  within_limit: boolean;
}

export interface FlatTaxOption {
  band: number;
  income_limit: Minor;
  monthly: Minor | null;
  yearly: Minor | null;
}

export interface YearEstimate {
  year: number;
  tax_regime: TaxRegime;
  activity: Activity;
  active_months: number;
  /** The next year (for the new advances) has no parameters of its own. */
  next_params_estimated: boolean;
  income: Minor;
  expense_rate: ExpenseRate;
  expenses: Minor;
  expense_cap: Minor;
  tax_base: Minor;
  income_tax: IncomeTaxEstimate;
  social: SocialEstimate;
  health: HealthEstimate;
  flat_tax: FlatTaxEstimate | null;
  flat_tax_comparison: { options: FlatTaxOption[]; lowest_band: number | null } | null;
  /** null when the year's flat-tax amount is unknown; never show it as 0. */
  total: Minor | null;
  /** Percent with one decimal, as a decimal string ("12.3"); null when it
   *  must not be shown. */
  set_aside_share: DecimalText | null;
  /** False while the year runs: the figures rest on payments received so far. */
  year_finished: boolean;
  trackers: {
    higher_rate_threshold: Minor;
    expense_cap_income: Minor;
    decisive_amount: Minor;
  };
}

export interface Deadline {
  kind: DeadlineKind;
  /** The day to act by, after shifting for weekends and holidays. */
  date: IsoDate;
  statutory_date: IsoDate;
  period: { year: number; month: number | null };
  amount: Minor | null;
}

export interface ObligationsReport {
  today: IsoDate;
  year: number;
  settings: ObligationSettings;
  expense_rate: ExpenseRate;
  params_year: number;
  params_estimated: boolean;
  income: Minor;
  estimate: YearEstimate;
  deadlines: Deadline[];
  /** The entries of `deadlines` due within `alert_days`, to highlight. */
  due_soon: Deadline[];
  /** False until obligation settings were saved; the figures use defaults. */
  settings_saved: boolean;
  /** How many days ahead `deadlines` reaches. */
  horizon_days: number;
  /** How many days ahead counts as soon (and is notified). */
  alert_days: number;
  vat: Dashboard["vat"];
}

export type DesignLayout = "classic" | "band" | "stripe" | "minimal";
export type DesignFont = "sans" | "serif" | "mono";

export interface DesignSummary {
  id: number;
  name: string;
  layout: DesignLayout;
  font: DesignFont;
  /** `#RRGGBB` */
  accent: string;
  has_logo: boolean;
  /** Printed texts per invoice language, shown in full before use. */
  texts: Record<Language, { tagline: string; footer: string }>;
  contacts: number;
  issued_invoices: number;
  created_at: Timestamp;
}

export interface ImportedDesign {
  id: number;
  /** false when the same design was already imported. */
  created: boolean;
}

/** Where an account's movements come from; "none" = not connected. */
export type BankProvider = "none" | "fio" | "moneta" | "other";
/** How well a payment fits an invoice, best first. */
export type MatchKind =
  | "exact"
  | "check"
  | "vs_only"
  | "amount_only"
  | "already_paid"
  | "manual";
export type CheckReason = "several_invoices" | "several_movements" | "before_issue";

/** What disconnecting an account, or removing its token, could not do. */
export interface Disconnected {
  /** Forgotten here, but there was no password store to delete it from. */
  token_may_remain: boolean;
}

export interface ConnectionView {
  bank_account_id: number;
  label: string;
  account_number: string;
  bank_code: string;
  currency: Currency;
  provider: BankProvider;
  /** Whether a token is stored; the token itself never reaches the window. */
  token_set: boolean;
  verified_at: Timestamp | null;
  last_success_at: Timestamp | null;
  /** Movements up to and including this day were downloaded. */
  synced_to: IsoDate | null;
  /** Days nobody downloaded; stays until the user says they were checked. */
  gap: DateGap | null;
  /** The code of the newest failure that is not over yet. */
  last_error: string | null;
  last_error_at: Timestamp | null;
  /** The code of a download that failed before that and not succeeded since. */
  earlier_error: string | null;
  earlier_error_at: Timestamp | null;
  /** When the bank may be asked again; null = now. */
  next_request_at: Timestamp | null;
}

/** Both days included. */
export interface DateGap {
  from: IsoDate;
  to: IsoDate;
}

export interface SyncReport {
  from: IsoDate;
  to: IsoDate;
  received: number;
  inserted: number;
  exact: number;
  to_check: number;
  /** Days this sync found that can no longer be downloaded. All of them are
   *  in `ConnectionView.gap`. */
  gap: DateGap | null;
  /** Stored movements the bank now reports on another day. */
  changed: { bank_ref: string; stored_on: IsoDate; reported_on: IsoDate }[];
}

export interface MovementView {
  id: number;
  booked_on: IsoDate;
  amount: Minor;
  /** As the bank sent it, so not only `Currency`. */
  currency: string;
  variable_symbol: string | null;
  /** With the bank code, `number/code`. */
  counter_account: string | null;
  counter_name: string | null;
  message: string | null;
  user_note: string | null;
  payer_reference: string | null;
  /** The bank's own text. Display only. */
  kind_text: string;
}

export interface InvoiceCandidate {
  invoice_id: Uuid;
  number: string;
  customer_name: string;
  total: Minor;
  /** What a payment is compared with: the part of `total` no bank payment
   *  covers yet. For an open invoice that is what is still owed. */
  expected: Minor;
  /** What is still owed; 0 for an invoice marked paid by hand. */
  outstanding: Minor;
  /** The latest booking day of its valid payments so far. */
  last_payment_on: IsoDate | null;
  currency: Currency;
  status: InvoiceStatus;
  due_date: IsoDate | null;
  kind: MatchKind;
  /** Filled for "check" only. */
  reasons: CheckReason[];
}

export interface PaymentSuggestion {
  movement: MovementView;
  candidates: InvoiceCandidate[];
}

export interface UnmatchedMovement {
  movement: MovementView;
  reversed: boolean;
  /** The invoice the variable symbol belongs to, as a hint. */
  vs_invoice: { number: string; status: InvoiceStatus } | null;
}

export interface BankOverview {
  connected: boolean;
  suggestions: PaymentSuggestion[];
  unmatched: UnmatchedMovement[];
  dismissed: MovementView[];
  reversed_payments: { invoice_id: Uuid; number: string; movement: MovementView }[];
}

/** A confirmed payment; `reversed` = the bank took the money back later. */
export type LinkedPayment = MovementView & { reversed: boolean };

export interface InvoicePayments {
  linked: LinkedPayment[];
  suggestions: PaymentSuggestion[];
}

/** Settings › Zálohy (src-tauri/src/commands/backups.rs). */
export interface BackupStatus {
  /** `null` until the user has chosen one: nothing is backed up. */
  folder: string | null;
  last_backup_at: string | null;
  same_volume: boolean;
  /** Error code of what is wrong with the backups. */
  problem: string | null;
}

export type UpdatePhase =
  | "idle"
  | "checking"
  | "up_to_date"
  | "available"
  | "downloading"
  | "backing_up"
  | "waiting"
  | "installing"
  | "failed";

/** Settings › Aktualizace (src-tauri/src/commands/updates.rs). */
export interface UpdateStatus {
  phase: UpdatePhase;
  /** The version on offer. Stays after a failed install. */
  version: string | null;
  /** Untrusted plain text. */
  notes: string | null;
  checked_at: Timestamp | null;
  /** Error code, only when `phase` is "failed". */
  error: string | null;
  /** The error is about the backup before the install. */
  backup_failed: boolean;
  downloaded: number;
  total: number | null;
  /** False in a development build: it has no updater. */
  configured: boolean;
  /** False where the user installs by hand (Linux). */
  self_install: boolean;
  /** `null` when it cannot be read. */
  check_on_start: boolean | null;
}

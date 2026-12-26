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
  | "sequence_exhausted";

export interface Issue {
  code: IssueCode;
  field: string;
  line?: number;
}

/** What every command rejects with. */
export interface CommandError {
  code: string;
  issues: Issue[];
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

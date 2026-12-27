//! `splatno` command-line tool.
//!
//! Creates and inspects the database, exports issued invoices (PDF, e-mail
//! text), manages recurring templates, invoice designs, bank connections,
//! backups and full exports, and runs scheduled work (`run-due`). `splatno mcp` is a local MCP
//! server for AI clients (the `splatno-mcp` crate, `docs/mcp.md`); the
//! desktop app serves the same with `Splatno mcp`.
//!
//! Diagnostics go to stderr; stdout carries only command output (the `mcp`
//! subcommand needs stdout for the protocol alone). A command that
//! finds a problem exits with a non-zero status, so schedulers and scripts
//! notice.

mod backup_cmd;
mod bank_cmd;
mod console;

use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
use chrono::{Datelike, Local, NaiveDate, Utc};
use clap::{Args, Parser, Subcommand};
use splatno_core::Database;
use splatno_core::bank::fio::HttpTransport;
use splatno_core::db::migrations::LATEST_VERSION;
use splatno_core::domain::actor::Actor;
use splatno_core::domain::invoice::Invoice;
use splatno_core::domain::recurring::{RecurringTemplate, Schedule, TemplateData};
use splatno_core::output::email::EmailText;
use splatno_core::service;
use splatno_core::service::recurring;
use splatno_keychain::OsKeychain;

use console::{err, out, report_line};

/// Every change made through this tool is recorded with this actor.
const ACTOR: Actor = Actor::Cli;

#[derive(Debug, Parser)]
#[command(
    name = "splatno",
    version,
    about = "Local-first invoicing for a Czech sole trader"
)]
struct Cli {
    /// Path to the database file. Defaults to the platform data directory.
    #[arg(long, global = true, value_name = "PATH")]
    db: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Create the database (or migrate it to the current schema).
    Init,
    /// Print the database path and schema version.
    Info,
    /// Write an issued invoice's PDF to a file (after checking its hash).
    ExportPdf {
        /// Invoice number, e.g. 20260001.
        number: String,
        /// Output file. Defaults to faktura-<number>.pdf or invoice-<number>.pdf.
        out: Option<PathBuf>,
        /// Replace the output file if it exists.
        #[arg(long)]
        force: bool,
    },
    /// Write an issued invoice as ISDOC 6.0.2 XML, the Czech invoice
    /// exchange format that accounting systems import.
    ExportIsdoc {
        /// Invoice number, e.g. 20260001.
        number: String,
        /// Output file. Defaults to faktura-<number>.isdoc or invoice-<number>.isdoc.
        out: Option<PathBuf>,
        /// Replace the output file if it exists.
        #[arg(long)]
        force: bool,
    },
    /// Record the day an issued invoice was delivered to the customer. For a
    /// customer that counts the due days from delivery this moves the day
    /// the payment is expected.
    MarkDelivered {
        /// Invoice number, e.g. 20260001.
        number: String,
        /// Delivery date (YYYY-MM-DD). Defaults to today.
        #[arg(long, value_name = "DATE")]
        on: Option<NaiveDate>,
    },
    /// Print a ready-to-send e-mail subject and body for an issued invoice.
    EmailText {
        /// Invoice number, e.g. 20260001.
        number: String,
    },
    /// Back up, list, verify or restore snapshots, or set the backup folder.
    Backup(backup_cmd::BackupArgs),
    /// Export everything (JSON, CSV and documents) into a new folder.
    Export {
        /// Folder to create the export in.
        #[arg(long, value_name = "DIR")]
        to: PathBuf,
    },
    /// Do all scheduled work that is due: create drafts from recurring
    /// templates, back up, list overdue and soon-due invoices and tax and
    /// insurance deadlines of the next 7 days, and last download movements of
    /// connected bank accounts (at most once an hour). Meant for the OS
    /// scheduler (cron, launchd, Task Scheduler; see docs/scheduling.md);
    /// safe to run as often as you like. Exits with status 1 if any step
    /// failed.
    RunDue,
    /// Manage recurring templates, which create drafts (never issued
    /// invoices) on a monthly schedule.
    #[command(subcommand)]
    Recurring(RecurringCommand),
    /// Serve the database to an AI client over MCP (stdio). Started by the
    /// client (Claude Desktop, Claude Code), not by hand; see docs/mcp.md.
    /// The AI may read, edit drafts and contacts, and request issuing;
    /// issuing, marking paid and deleting stay in the desktop app.
    Mcp,
    /// Print the estimate of income tax, social and health insurance for a
    /// year and the deadlines of the next 120 days, as JSON. Amounts are in
    /// minor units (haléře). An estimate only, not a tax return.
    Obligations {
        /// Calendar year to estimate. Defaults to the current year.
        #[arg(long, value_name = "YYYY")]
        year: Option<i32>,
    },
    /// Manage invoice designs (the look of a customer's invoices); the file
    /// format is described in docs/invoice-designs.md.
    #[command(subcommand)]
    Design(DesignCommand),
    /// Connect bank accounts (Fio) and download their movements; see
    /// docs/bank-sync.md. Deciding which invoice a payment belongs to stays
    /// in the desktop app.
    #[command(subcommand)]
    Bank(bank_cmd::BankCommand),
}

#[derive(Debug, Subcommand)]
enum DesignCommand {
    /// List imported designs.
    List,
    /// Import a design file (JSON).
    Import {
        /// Path to the design file.
        file: PathBuf,
    },
    /// Print a design as a file to edit and import again; without an id,
    /// the built-in look.
    File { id: Option<i64> },
    /// Use a design for a contact's invoices; "none" for the built-in look.
    Assign {
        /// Contact id.
        contact: i64,
        /// Design id or "none".
        design: String,
    },
    /// Delete a design no issued invoice was printed with.
    Delete { id: i64 },
}

#[derive(Debug, Subcommand)]
enum RecurringCommand {
    /// List all templates.
    List,
    /// Create a template from an existing invoice (by number or id).
    FromInvoice {
        /// Invoice number (e.g. 20260001) or id.
        invoice: String,
        /// Name shown in the template list.
        #[arg(long)]
        name: String,
        #[command(flatten)]
        schedule: ScheduleArgs,
    },
    /// Create a template from a JSON file. Fields: name, contact_id,
    /// schedule {day_of_month, interval_months}, starts_on, ends_on, active,
    /// due_days, currency, language, note, lines [{description, quantity,
    /// unit, unit_price, vat_rate}]. `unit_price` is in minor units
    /// (haléře): 800 CZK is 80000. Note and descriptions may contain {MM},
    /// {YYYY}, {PREV_MM} and {PREV_YYYY}.
    Create {
        /// Path to the JSON file.
        file: PathBuf,
    },
    /// Stop creating drafts until resumed.
    Pause { id: i64 },
    /// Continue with the first date on or after today (missed dates are
    /// skipped).
    Resume { id: i64 },
    /// Delete a template. Drafts it already created stay.
    Delete { id: i64 },
}

#[derive(Debug, Args)]
struct ScheduleArgs {
    /// Day of month for the draft, 1-31 (31 means the last day).
    #[arg(long, default_value_t = 1)]
    day: u32,
    /// Months between drafts: 1 monthly, 3 quarterly, 12 yearly.
    #[arg(long, default_value_t = 1)]
    every: u32,
}

fn main() -> ExitCode {
    let cli = Cli::try_parse().unwrap_or_else(|error| {
        // `use_stderr` is false for --help and --version.
        if error.use_stderr()
            && bank_cmd::is_bank_command(std::env::args_os())
            && let Some(refusal) = bank_cmd::refusal(&error)
        {
            err(format_args!("{}", refusal.trim_end()));
            std::process::exit(error.exit_code());
        }
        error.exit()
    });
    let scheduled = matches!(cli.command, Command::RunDue);
    if let Err(error) = run(cli) {
        err(format_args!("Error: {}", console::report(&error)));
        return ExitCode::FAILURE;
    }
    match console::stdout_error() {
        None => ExitCode::SUCCESS,
        // The work is done; status 1 is for a step that failed.
        Some(error) if scheduled => {
            err(format_args!("warning: cannot print the results: {error}"));
            ExitCode::SUCCESS
        }
        Some(error) => {
            err(format_args!("Error: cannot print the results: {error}"));
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let path = match cli.db {
        Some(path) => path,
        None => splatno_core::paths::default_database_path()
            .context("cannot determine the data directory; pass --db")?,
    };
    let today = today()?;

    match cli.command {
        Command::Init => {
            open_or_create(&path)?;
            err(format_args!("database ready at {}", path.display()));
        }
        Command::Info => {
            let db = open(&path)?;
            out(format_args!("database: {}", path.display()));
            out(format_args!(
                "schema version: {} (this build: {LATEST_VERSION})",
                db.schema_version()?
            ));
        }
        Command::ExportPdf { number, out, force } => {
            let mut db = open(&path)?;
            let invoice = service::invoices::find(&db, &number)?;
            let out = out.unwrap_or_else(|| {
                PathBuf::from(service::documents::pdf_file_name(
                    printed_number(&invoice, &number),
                    invoice.language,
                ))
            });
            service::documents::export_pdf(&mut db, ACTOR, invoice.id, &out, force)
                .with_context(|| format!("cannot export invoice {number}"))?;
            err(format_args!("wrote {}", out.display()));
        }
        Command::ExportIsdoc { number, out, force } => {
            let mut db = open(&path)?;
            let invoice = service::invoices::find(&db, &number)?;
            let out = out.unwrap_or_else(|| {
                PathBuf::from(service::documents::isdoc_file_name(
                    printed_number(&invoice, &number),
                    invoice.language,
                ))
            });
            service::documents::export_isdoc(&mut db, ACTOR, invoice.id, &out, force)
                .with_context(|| format!("cannot export invoice {number}"))?;
            err(format_args!("wrote {}", out.display()));
        }
        Command::MarkDelivered { number, on } => {
            let mut db = open(&path)?;
            let invoice = service::invoices::find(&db, &number)?;
            let invoice = service::invoices::mark_delivered(
                &mut db,
                ACTOR,
                invoice.id,
                on.unwrap_or(today),
                today,
            )
            .with_context(|| format!("cannot mark invoice {number} delivered"))?;
            if let Some(due) = invoice.payment_due() {
                out(format_args!("{number}: delivered, payment due {due}"));
            }
        }
        Command::EmailText { number } => {
            let mut db = open(&path)?;
            let invoice = service::invoices::find(&db, &number)?;
            print_email(&service::documents::email_text(&mut db, invoice.id)?);
        }
        Command::Backup(args) => backup_cmd::run(&path, args)?,
        Command::Export { to } => backup_cmd::export(&path, &to)?,
        Command::RunDue => {
            if is_missing(&path) {
                err(format_args!(
                    "note: no database at {}; creating an empty one",
                    path.display()
                ));
            }
            let mut db = open_or_create(&path)?;
            with_bank_io(|io| run_due(&mut db, today, io))?;
        }
        Command::Recurring(command) => run_recurring(&mut open(&path)?, command, today)?,
        // The server asks the clock on every call (`crate::today`, not the
        // date above), so a session left open past midnight stays right.
        Command::Mcp => splatno_mcp::serve(&path, crate::today)?,
        Command::Obligations { year } => {
            let year = year.unwrap_or_else(|| today.year());
            // The default estimate needs no data, so a missing database is
            // worth a warning only; it is not created.
            let mut db = if is_missing(&path) {
                err(format_args!(
                    "warning: no database at {}; estimating with default settings and no invoices",
                    path.display()
                ));
                Database::open_in_memory()?
            } else {
                open(&path)?
            };
            let report = service::obligations::obligations(&mut db, today, year)?;
            out(format_args!("{}", serde_json::to_string_pretty(&report)?));
        }
        Command::Design(command) => run_design(&mut open(&path)?, command)?,
        Command::Bank(command) => {
            let mut db = open(&path)?;
            let stdin = std::io::stdin();
            let input = bank_cmd::TokenInput {
                is_terminal: stdin.is_terminal(),
                reader: &mut stdin.lock(),
            };
            with_bank_io(|io| bank_cmd::run(&mut db, command, io, input))?;
        }
    }
    Ok(())
}

/// The invoice's number for a file name; `typed` may be its id, or have
/// spaces around it.
fn printed_number<'a>(invoice: &'a Invoice, typed: &'a str) -> &'a str {
    invoice.number.as_deref().unwrap_or(typed)
}

/// Today's local date. Debug builds (tests) may override it with
/// `SPLATNO_TEST_TODAY=YYYY-MM-DD`; release builds always use the real
/// clock, so nobody can shift the recurring schedule by passing a fake date.
fn today() -> Result<NaiveDate> {
    #[cfg(debug_assertions)]
    if let Ok(value) = std::env::var("SPLATNO_TEST_TODAY") {
        let date = value
            .parse()
            .with_context(|| format!("SPLATNO_TEST_TODAY={value:?} is not a YYYY-MM-DD date"))?;
        err(format_args!(
            "warning: debug build, using SPLATNO_TEST_TODAY={date} instead of the clock"
        ));
        return Ok(date);
    }
    Ok(Local::now().date_naive())
}

/// Opens an existing database. A missing one is an error, not a reason to
/// create it: after a typo in `--db` every command would answer from an empty
/// database. Only `init`, `run-due`, `mcp` and a restore create one.
pub(crate) fn open(path: &Path) -> Result<Database> {
    if is_missing(path) {
        bail!(
            "no database at {}; check --db, or create one with `splatno init` or by starting \
             the desktop app",
            path.display()
        );
    }
    open_or_create(path)
}

/// False if that cannot be found out; opening then says why.
pub(crate) fn is_missing(path: &Path) -> bool {
    matches!(path.try_exists(), Ok(false))
}

fn open_or_create(path: &Path) -> Result<Database> {
    Database::open(path).with_context(|| format!("cannot open {}", path.display()))
}

/// Calls `f` with the real keychain, bank and clock. The clock is always the
/// real one, also under `SPLATNO_TEST_TODAY`: the bank's 30 seconds are.
fn with_bank_io<T>(f: impl FnOnce(&bank_cmd::Io<'_>) -> T) -> T {
    f(&bank_cmd::Io {
        secrets: &OsKeychain::new(),
        transport: &HttpTransport::new(),
        clock: &Utc::now,
        out: &out,
        err: &|line| err(format_args!("{line}")),
    })
}

/// Every scheduled step, in order. Each step runs even if an earlier one
/// failed; the command fails if any step did. The backup comes after the
/// drafts so it includes them. The bank comes last: the keychain may ask the
/// user for permission and wait without a limit, and nothing else may wait
/// with it. New movements are in the next backup; until then the bank has
/// them too.
fn run_due(db: &mut Database, today: NaiveDate, bank: &bank_cmd::Io<'_>) -> Result<()> {
    let mut failed = false;

    match recurring::run_due(db, ACTOR, today).context("recurring templates") {
        Ok(report) => failed |= print_recurring_report(&report),
        Err(error) => {
            err(format_args!("recurring: {}", report_line(&error)));
            failed = true;
        }
    }

    if let Err(error) = backup_cmd::run_due_step(db) {
        err(format_args!("backup: {}", report_line(&error)));
        failed = true;
    }

    // Listing is information, not a failure: overdue invoices never fail
    // the run, so a scheduler only reports real errors.
    match service::overview::payment_alerts(db, today).context("payment alerts") {
        Ok(alerts) => print_payment_alerts(&alerts),
        Err(error) => {
            err(format_args!("payments: {}", report_line(&error)));
            failed = true;
        }
    }

    match service::obligations::obligation_alerts(db, today).context("obligation alerts") {
        Ok(alerts) => print_obligation_alerts(&alerts),
        Err(error) => {
            err(format_args!("obligations: {}", report_line(&error)));
            failed = true;
        }
    }

    failed |= bank_cmd::run_due_step(db, bank);

    if failed {
        bail!("some scheduled work failed; see the messages above");
    }
    Ok(())
}

/// Lists overdue invoices and those due today or tomorrow.
fn print_payment_alerts(alerts: &service::overview::PaymentAlerts) {
    use splatno_core::domain::language::Language;
    use splatno_core::output::format;
    let line = |label: &str, inv: &splatno_core::db::overview::OverdueInvoice| {
        out(format_args!(
            "payments: {label} {} {} due {} {}",
            inv.number,
            inv.customer_name,
            inv.due_date,
            format::money(inv.total, inv.currency, Language::Czech).replace('\u{a0}', " ")
        ));
    };
    for inv in &alerts.overdue {
        line("overdue", inv);
    }
    for inv in &alerts.due_soon {
        line("due soon", inv);
    }
    for deadline in &alerts.send_deadlines {
        out(format_args!(
            "invoicing: {} {:02}/{} send by {}{} ({})",
            deadline.contact_name,
            deadline.month,
            deadline.year,
            deadline.deadline,
            if deadline.late { ", late" } else { "" },
            deadline.state.as_str()
        ));
    }
    if alerts.is_empty() {
        out(format_args!(
            "payments: nothing overdue or due soon, no invoice waiting to be sent"
        ));
    }
}

/// Lists tax and insurance deadlines of the next days. Kinds are the stable
/// codes of `DeadlineKind` (e.g. `health_advance`); amounts are CZK.
fn print_obligation_alerts(alerts: &[splatno_core::domain::obligations::deadlines::Deadline]) {
    use splatno_core::domain::language::Language;
    use splatno_core::money::Currency;
    use splatno_core::output::format;
    for deadline in alerts {
        let period = match deadline.period.month {
            Some(month) => format!("{}-{month:02}", deadline.period.year),
            None => deadline.period.year.to_string(),
        };
        let amount = deadline
            .amount
            .map(|amount| {
                format!(
                    " {}",
                    format::money(amount, Currency::Czk, Language::Czech).replace('\u{a0}', " ")
                )
            })
            .unwrap_or_default();
        out(format_args!(
            "obligations: {} for {period} due {}{amount}",
            deadline.kind, deadline.date
        ));
    }
    if alerts.is_empty() {
        out(format_args!(
            "obligations: nothing due in the next {} days",
            service::obligations::ALERT_HORIZON_DAYS
        ));
    }
}

/// Prints what `recurring::run_due` did; returns true if any template failed.
fn print_recurring_report(report: &recurring::RunReport) -> bool {
    let mut failed = false;
    for created in &report.created {
        out(format_args!(
            "recurring: draft {} created from \"{}\" for {}",
            created.invoice_id, created.template_name, created.occurrence_on
        ));
    }
    for failure in &report.failed {
        failed = true;
        let issues: Vec<String> = failure.issues.iter().map(ToString::to_string).collect();
        err(format_args!(
            "recurring: template {} \"{}\" failed ({}){}{}",
            failure.template_id,
            failure.template_name,
            failure.code,
            if issues.is_empty() { "" } else { ": " },
            issues.join(", ")
        ));
    }
    if report.created.is_empty() && report.failed.is_empty() {
        out(format_args!("recurring: nothing due"));
    }
    failed
}

fn run_design(db: &mut Database, command: DesignCommand) -> Result<()> {
    use service::designs;
    match command {
        DesignCommand::List => {
            let list = designs::list_designs(db)?;
            if list.is_empty() {
                out(format_args!("no designs (contacts use the built-in look)"));
            }
            for d in &list {
                out(format_args!(
                    "{}\t{}\t{}/{}\tcontacts: {}\tissued invoices: {}",
                    d.id, d.name, d.layout, d.font, d.contacts, d.issued_invoices
                ));
            }
        }
        DesignCommand::Import { file } => {
            let size = std::fs::metadata(&file)
                .with_context(|| format!("cannot read {}", file.display()))?
                .len();
            let max = splatno_core::domain::design::MAX_FILE_BYTES;
            if size > max as u64 {
                bail!(
                    "{} is larger than {max} bytes; a design file is at most that",
                    file.display()
                );
            }
            let bytes =
                std::fs::read(&file).with_context(|| format!("cannot read {}", file.display()))?;
            let imported = designs::import_design(db, ACTOR, &bytes)
                .with_context(|| format!("{} is not a valid design", file.display()))?;
            if imported.created {
                err(format_args!("imported design {}", imported.id));
            } else {
                err(format_args!(
                    "design {} is identical; nothing imported",
                    imported.id
                ));
            }
            out(format_args!("{}", imported.id));
        }
        DesignCommand::File { id } => out(format_args!("{}", designs::design_file(db, id)?)),
        DesignCommand::Assign { contact, design } => {
            let design = match design.as_str() {
                "none" => None,
                id => Some(
                    id.parse()
                        .with_context(|| format!("{id:?} is not a design id"))?,
                ),
            };
            designs::set_contact_design(db, ACTOR, contact, design)?;
            match design {
                Some(id) => err(format_args!("contact {contact} now uses design {id}")),
                None => err(format_args!("contact {contact} now uses the built-in look")),
            }
        }
        DesignCommand::Delete { id } => {
            designs::delete_design(db, ACTOR, id)?;
            err(format_args!("deleted design {id}"));
        }
    }
    Ok(())
}

fn run_recurring(db: &mut Database, command: RecurringCommand, today: NaiveDate) -> Result<()> {
    match command {
        RecurringCommand::List => {
            let templates = recurring::list_templates(db)?;
            if templates.is_empty() {
                out(format_args!("no recurring templates"));
            }
            for template in &templates {
                print_template(template);
            }
        }
        RecurringCommand::FromInvoice {
            invoice,
            name,
            schedule,
        } => {
            let found = service::invoices::find(db, &invoice)?;
            let schedule = Schedule {
                day_of_month: schedule.day,
                interval_months: schedule.every,
            };
            let template = recurring::create_template_from_invoice(
                db, ACTOR, found.id, name, schedule, today,
            )?;
            print_template(&template);
        }
        RecurringCommand::Create { file } => {
            let bytes =
                std::fs::read(&file).with_context(|| format!("cannot read {}", file.display()))?;
            let Ok(text) = splatno_core::domain::text::from_file(&bytes) else {
                bail!(
                    "{} is not UTF-8 text (it may be UTF-16); save it as UTF-8",
                    file.display()
                );
            };
            let data: TemplateData = serde_json::from_str(text)
                .with_context(|| format!("{} is not a valid template", file.display()))?;
            print_template(&recurring::create_template(db, ACTOR, data, today)?);
        }
        RecurringCommand::Pause { id } => {
            print_template(&recurring::set_active(db, ACTOR, id, false, today)?);
        }
        RecurringCommand::Resume { id } => {
            print_template(&recurring::set_active(db, ACTOR, id, true, today)?);
        }
        RecurringCommand::Delete { id } => {
            recurring::delete_template(db, ACTOR, id)?;
            out(format_args!("template {id} deleted"));
        }
    }
    Ok(())
}

fn print_template(template: &RecurringTemplate) {
    let data = &template.data;
    let next = match (data.active, template.next_run_on) {
        (false, _) => "paused".to_owned(),
        (true, Some(next)) => format!("next {next}"),
        (true, None) => "finished".to_owned(),
    };
    out(format_args!(
        "{:>4}  {}  (contact {}, day {}, every {} month(s), {})",
        template.id,
        data.name,
        data.contact_id,
        data.schedule.day_of_month,
        data.schedule.interval_months,
        next
    ));
}

fn print_email(email: &EmailText) {
    out(format_args!("Subject: {}\n\n{}", email.subject, email.body));
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use splatno_core::backup;
    use splatno_core::bank::fio::FioRequest;
    use splatno_core::bank::{
        BankToken, MemorySecretStore, Reply, SecretError, SecretStore, Transport, TransportFailure,
    };
    use splatno_core::domain::bank_movement::BankProvider;
    use splatno_core::domain::profile::NewBankAccount;
    use splatno_core::money::Currency;

    use super::*;

    /// A keychain that notes how many backups exist when it is asked, and
    /// then refuses.
    struct Watching<'a> {
        backups: &'a Path,
        seen: RefCell<Vec<usize>>,
    }

    impl SecretStore for Watching<'_> {
        fn get(&self, _key: &str) -> Result<Option<BankToken>, SecretError> {
            let count = backup::list_snapshots(self.backups).expect("list").len();
            self.seen.borrow_mut().push(count);
            Err(SecretError::Locked)
        }
        fn set(&self, _key: &str, _token: &BankToken) -> Result<(), SecretError> {
            Err(SecretError::Locked)
        }
        fn delete(&self, _key: &str) -> Result<(), SecretError> {
            Err(SecretError::Locked)
        }
    }

    struct NoBank;

    impl Transport for NoBank {
        fn get(&self, _request: &FioRequest) -> Result<Reply, TransportFailure> {
            panic!("nothing may be sent without a token");
        }
    }

    /// The same as `run_due_asks_the_bank_last` in `tests/bank.rs`, on every
    /// system.
    #[test]
    fn the_backup_exists_before_the_keychain_is_asked() {
        let dir = tempfile::tempdir().expect("temp dir");
        let backups = dir.path().join("backups");
        std::fs::create_dir(&backups).expect("backup folder");
        let mut db = Database::open(&dir.path().join("data").join("splatno.db")).expect("open");
        let account = NewBankAccount {
            label: "Main".into(),
            account_number: "1000000005".into(),
            bank_code: "2010".into(),
            iban: None,
            currency: Currency::Czk,
            is_default: true,
        };
        let id = service::profile::add_bank_account(&mut db, Actor::Gui, account).expect("account");
        let memory = MemorySecretStore::new();
        let token = "FakeToken".repeat(8);
        service::bank::set_provider(&mut db, ACTOR, id, BankProvider::Fio, &memory).expect("Fio");
        service::bank::save_token(&mut db, ACTOR, id, &token[..64], &memory).expect("token");
        let mut settings = service::settings::backup_settings(&db).expect("settings");
        settings.target_dir = Some(backups.clone());
        service::settings::save_backup_settings(&mut db, ACTOR, settings).expect("save");

        let watching = Watching {
            backups: &backups,
            seen: RefCell::default(),
        };
        let today = NaiveDate::from_ymd_opt(2026, 11, 30).expect("date");
        let result = run_due(
            &mut db,
            today,
            &bank_cmd::Io {
                secrets: &watching,
                transport: &NoBank,
                clock: &Utc::now,
                out: &|_| {},
                err: &|_| {},
            },
        );
        assert!(result.is_err(), "a locked keychain fails the run");
        assert_eq!(watching.seen.into_inner(), [1]);
    }
}

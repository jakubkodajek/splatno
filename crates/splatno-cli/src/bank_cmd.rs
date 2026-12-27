//! `splatno bank ...`.
//!
//! ```text
//! splatno bank status
//! splatno bank set-provider ACCOUNT_ID none|fio|other
//! splatno bank set-token ACCOUNT_ID    (the token comes from stdin)
//! splatno bank remove-token ACCOUNT_ID
//! splatno bank verify ACCOUNT_ID
//! splatno bank sync [ACCOUNT_ID]
//! splatno bank clear-gap ACCOUNT_ID FROM TO
//! ```
//!
//! The token is read from stdin only: arguments and environment variables
//! show up in the shell history and in process lists. It is never printed.
//! Output holds counts, dates and the bank's movement IDs, no names or
//! amounts, because a scheduler keeps it in its log.
//!
//! Confirming payments is missing on purpose; core allows it only in the
//! desktop app.

use std::ffi::OsString;
use std::io::{BufRead, Read};

use anyhow::{Context, Result, anyhow, bail};
use chrono::{DateTime, Local, NaiveDate, Utc};
use clap::error::{ContextKind, ContextValue, ErrorKind};
use clap::{Subcommand, ValueEnum};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::bank_movement::BankProvider;
use splatno_core::output::terminal;
use splatno_core::service::bank::{self, ConnectionView, DateGap, Disconnected};
/// The outside world, passed in so tests need no keychain, network or
/// terminal.
pub use splatno_core::service::scheduled::Io;
use splatno_core::service::scheduled::print_sync;
use splatno_core::{Database, Error};

const ACTOR: Actor = Actor::Cli;

/// Longest line read from stdin. A token has 64 characters; the limit only
/// stops a wrong file from being read whole.
const MAX_INPUT_BYTES: u64 = 4096;

#[derive(Debug, Subcommand)]
pub enum BankCommand {
    /// List bank accounts with their id and the state of their connection.
    Status,
    /// Choose where an account's movements come from. Leaving fio also
    /// deletes the saved token.
    SetProvider {
        /// Account id, see `splatno bank status`.
        account_id: i64,
        provider: ProviderArg,
    },
    /// Save the bank's API token in the system keychain. The token is read
    /// from stdin (one line); there is no argument for it, because arguments
    /// end up in the shell history.
    SetToken {
        /// Account id, see `splatno bank status`.
        account_id: i64,
    },
    /// Delete the saved token from the system keychain.
    RemoveToken {
        /// Account id, see `splatno bank status`.
        account_id: i64,
    },
    /// Ask the bank whether the token works and belongs to the account.
    /// Counts as a request; the bank allows one per 30 seconds.
    Verify {
        /// Account id, see `splatno bank status`.
        account_id: i64,
    },
    /// Download new movements. Payments are matched to invoices in the
    /// desktop app.
    Sync {
        /// Account id; without it, every account connected to a bank.
        account_id: Option<i64>,
    },
    /// Forget the days that were not downloaded, after you have checked them
    /// in internet banking. FROM and TO are the days `splatno bank status`
    /// shows; if they changed since, nothing happens.
    ClearGap {
        /// Account id, see `splatno bank status`.
        account_id: i64,
        /// First day, YYYY-MM-DD.
        from: NaiveDate,
        /// Last day, YYYY-MM-DD.
        to: NaiveDate,
    },
}

/// Whether the command line is for `splatno bank`: its first word that is not
/// an option is `bank`, also with something stuck to it.
pub fn is_bank_command(args: impl IntoIterator<Item = OsString>) -> bool {
    let mut args = args.into_iter().skip(1);
    while let Some(arg) = args.next() {
        let arg = arg.to_string_lossy();
        if arg == "--db" {
            args.next(); // its value
        } else if !arg.starts_with('-') {
            return arg.split('=').next() == Some("bank");
        }
    }
    false
}

/// What to print instead of clap's own message about a wrong `bank` command.
/// clap repeats the argument it refuses, and that may be a pasted token, so
/// this takes only the texts from `error` that come from the program itself.
/// `None` if something is only missing: that message repeats nothing.
pub fn refusal(error: &clap::Error) -> Option<String> {
    if matches!(
        error.kind(),
        ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
            | ErrorKind::MissingRequiredArgument
            | ErrorKind::MissingSubcommand
    ) {
        return None;
    }
    let mut text = format!(
        "error: {}. It is not shown here, because it could be the bank token\n",
        error.kind().as_str().unwrap_or("wrong command")
    );
    if let Some(ContextValue::Strings(values)) = error.get(ContextKind::ValidValue)
        && !values.is_empty()
    {
        text += &format!("possible values: {}\n", values.join(", "));
    }
    if let Some(ContextValue::StyledStr(usage)) = error.get(ContextKind::Usage) {
        text += &format!("\n{usage}\n");
    }
    text += "\nACCOUNT_ID is a number from `splatno bank status`. `splatno bank set-token` reads the \
             token from stdin.\nIf the token was in the command, it is in the shell history now: \
             cancel it at the bank and create a new one.\n";
    Some(text)
}

/// The providers that can be chosen. Moneta is known to core but not
/// available yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ProviderArg {
    /// Not connected.
    None,
    /// Fio banka (bank code 2010).
    Fio,
    /// A bank Splatno cannot connect to.
    Other,
}

impl From<ProviderArg> for BankProvider {
    fn from(provider: ProviderArg) -> Self {
        match provider {
            ProviderArg::None => BankProvider::None,
            ProviderArg::Fio => BankProvider::Fio,
            ProviderArg::Other => BankProvider::Other,
        }
    }
}

/// Where `set-token` reads the token from.
pub struct TokenInput<'a> {
    pub reader: &'a mut dyn BufRead,
    /// The user types it, so it shows on the screen.
    pub is_terminal: bool,
}

pub fn run(
    db: &mut Database,
    command: BankCommand,
    io: &Io<'_>,
    input: TokenInput<'_>,
) -> Result<()> {
    match command {
        BankCommand::Status => status(db, io),
        BankCommand::SetProvider {
            account_id,
            provider,
        } => {
            let provider = BankProvider::from(provider);
            let done = bank::set_provider(db, ACTOR, account_id, provider, io.secrets)
                .map_err(|error| failure("cannot set the provider of", account_id, &error))?;
            (io.out)(format_args!("account {account_id}: provider {provider}"));
            warn_token_may_remain(done, account_id, io);
            Ok(())
        }
        BankCommand::SetToken { account_id } => {
            let raw = read_token(input, io)?;
            bank::save_token(db, ACTOR, account_id, &raw, io.secrets)
                .map_err(|error| failure("cannot save the token of", account_id, &error))?;
            (io.out)(format_args!(
                "account {account_id}: token saved in the system keychain"
            ));
            (io.err)(format_args!(
                "check it with `splatno bank verify {account_id}`; the bank accepts a new token \
                 about 5 minutes after you confirm it"
            ));
            Ok(())
        }
        BankCommand::RemoveToken { account_id } => {
            let done = bank::remove_token(db, ACTOR, account_id, io.secrets)
                .map_err(|error| failure("cannot remove the token of", account_id, &error))?;
            if done.token_may_remain {
                (io.out)(format_args!("account {account_id}: token forgotten"));
            } else {
                (io.out)(format_args!("account {account_id}: token removed"));
            }
            warn_token_may_remain(done, account_id, io);
            Ok(())
        }
        BankCommand::Verify { account_id } => {
            bank::verify(db, ACTOR, account_id, io.secrets, io.transport, io.clock)
                .map_err(|error| failure("cannot verify", account_id, &error))?;
            (io.out)(format_args!(
                "account {account_id}: the token works and belongs to this account"
            ));
            Ok(())
        }
        BankCommand::Sync {
            account_id: Some(id),
        } => {
            let report = bank::sync(db, ACTOR, id, io.secrets, io.transport, io.clock)
                .map_err(|error| failure("cannot sync", id, &error))?;
            print_sync(&format!("account {id}"), &report, io);
            Ok(())
        }
        BankCommand::Sync { account_id: None } => sync_all(db, io),
        BankCommand::ClearGap {
            account_id,
            from,
            to,
        } => {
            bank::clear_gap(db, ACTOR, account_id, DateGap { from, to })
                .map_err(|error| failure("cannot clear the gap of", account_id, &error))?;
            (io.out)(format_args!(
                "account {account_id}: no days left to check by hand"
            ));
            Ok(())
        }
    }
}

/// Without a working keychain the connection ends, but nobody can look
/// whether the token is still in there.
fn warn_token_may_remain(done: Disconnected, account_id: i64, io: &Io<'_>) {
    if done.token_may_remain {
        (io.err)(format_args!(
            "warning: account {account_id}: Splatno will not use the token until you connect the \
             account again or restore an older backup, but the system keychain could not be \
             reached, so the token may still be in it; to be sure, cancel the token at the bank"
        ));
    }
}

/// One account's failure does not stop the others.
fn sync_all(db: &mut Database, io: &Io<'_>) -> Result<()> {
    let connected: Vec<ConnectionView> = bank::connections(db, ACTOR)?
        .into_iter()
        .filter(|view| view.provider == BankProvider::Fio)
        .collect();
    if connected.is_empty() {
        bail!("no account is connected to a bank; see `splatno bank set-provider --help`");
    }
    let mut failed = false;
    for view in &connected {
        let id = view.bank_account_id;
        let who = format!("account {id} ({})", view.label);
        match bank::sync(db, ACTOR, id, io.secrets, io.transport, io.clock) {
            Ok(report) => print_sync(&who, &report, io),
            Err(error) => {
                (io.err)(format_args!("{who}: {}", terminal::describe(&error)));
                failed = true;
            }
        }
    }
    if failed {
        bail!("some accounts could not be synced; see the messages above");
    }
    Ok(())
}

fn status(db: &mut Database, io: &Io<'_>) -> Result<()> {
    let views = bank::connections(db, ACTOR)?;
    if views.is_empty() {
        (io.out)(format_args!("no bank accounts"));
    }
    for view in &views {
        let mut line = format!(
            "{}\t{}\t{}/{} {}\tprovider: {}\ttoken: {}",
            view.bank_account_id,
            view.label,
            view.account_number,
            view.bank_code,
            view.currency,
            view.provider,
            if view.token_set { "saved" } else { "none" },
        );
        if let Some(at) = view.verified_at {
            line += &format!("\tverified: {}", local(at));
        }
        if let Some(at) = view.last_success_at {
            line += &format!("\tlast sync: {}", local(at));
        }
        if let Some(day) = view.synced_to {
            line += &format!("\tmovements to: {day}");
        }
        if let Some(gap) = view.gap {
            line += &format!("\tnot downloaded: {} to {}", gap.from, gap.to);
        }
        if let (Some(code), Some(at)) = (&view.last_error, view.last_error_at) {
            line += &format!("\tlast error: {code} ({})", local(at));
        }
        if let (Some(code), Some(at)) = (&view.earlier_error, view.earlier_error_at) {
            line += &format!("\tdownload error: {code} ({})", local(at));
        }
        (io.out)(format_args!("{line}"));
        if let Some(gap) = view.gap {
            (io.err)(format_args!(
                "check the days not downloaded in internet banking, then run \
                 `splatno bank clear-gap {} {} {}`",
                view.bank_account_id, gap.from, gap.to
            ));
        }
    }
    Ok(())
}

/// Reads one line. Whether it is a token is decided in core; the text itself
/// must not get into any message here.
fn read_token(input: TokenInput<'_>, io: &Io<'_>) -> Result<String> {
    if input.is_terminal {
        (io.err)(format_args!(
            "warning: the token will be visible as you type; to avoid that, enter it in the \
             desktop app or pipe it here from a password manager"
        ));
        (io.err)(format_args!("paste the token and press Enter:"));
    }
    let mut line = String::new();
    input
        .reader
        .take(MAX_INPUT_BYTES)
        .read_line(&mut line)
        .context("cannot read the token from stdin")?;
    // Windows editors may start a text file with a byte order mark.
    if let Some(rest) = line.strip_prefix('\u{feff}') {
        return Ok(rest.to_owned());
    }
    Ok(line)
}

fn failure(what: &str, account_id: i64, error: &Error) -> anyhow::Error {
    anyhow!("{what} account {account_id}: {}", terminal::describe(error))
}

fn local(at: DateTime<Utc>) -> impl std::fmt::Display {
    at.with_timezone(&Local).format("%Y-%m-%d %H:%M")
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    use chrono::{Duration, TimeZone};
    use splatno_core::bank::fio::FioRequest;
    use splatno_core::bank::{
        BankToken, MemorySecretStore, Reply, SecretError, SecretStore, Transport, TransportFailure,
    };
    use splatno_core::domain::profile::NewBankAccount;
    use splatno_core::money::Currency;
    use splatno_core::service;
    use splatno_core::service::scheduled;

    use super::*;

    /// The bank step of `run-due`; true if any account failed.
    fn run_due_step(db: &mut Database, io: &Io<'_>) -> bool {
        !scheduled::sync_banks(db, ACTOR, io)
    }

    /// 64 characters, obviously not a real token.
    const TOKEN: &str = "FakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenF";

    /// Hands out queued answers and counts requests; an unexpected request
    /// fails the test.
    #[derive(Default)]
    struct FakeBank {
        replies: RefCell<VecDeque<Reply>>,
        calls: Cell<usize>,
    }

    impl Transport for FakeBank {
        fn get(&self, _request: &FioRequest) -> Result<Reply, TransportFailure> {
            self.calls.set(self.calls.get() + 1);
            Ok(self
                .replies
                .borrow_mut()
                .pop_front()
                .expect("unexpected request"))
        }
    }

    /// A keychain that is locked.
    struct Locked;

    impl SecretStore for Locked {
        fn get(&self, _key: &str) -> Result<Option<BankToken>, SecretError> {
            Err(SecretError::Locked)
        }
        fn set(&self, _key: &str, _token: &BankToken) -> Result<(), SecretError> {
            Err(SecretError::Locked)
        }
        fn delete(&self, _key: &str) -> Result<(), SecretError> {
            Err(SecretError::Locked)
        }
    }

    /// A computer without a password store.
    struct NoKeychain;

    impl SecretStore for NoKeychain {
        fn get(&self, _key: &str) -> Result<Option<BankToken>, SecretError> {
            Err(SecretError::Unavailable)
        }
        fn set(&self, _key: &str, _token: &BankToken) -> Result<(), SecretError> {
            Err(SecretError::Unavailable)
        }
        fn delete(&self, _key: &str) -> Result<(), SecretError> {
            Err(SecretError::Unavailable)
        }
    }

    /// What one call printed.
    struct Printed<T> {
        result: T,
        out: String,
        err: String,
    }

    struct Bench {
        db: Database,
        secrets: Box<dyn SecretStore>,
        bank: FakeBank,
        now: DateTime<Utc>,
        _dir: tempfile::TempDir,
    }

    impl Bench {
        /// The demo account `1000000005/2010`, not connected.
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("temp dir");
            let mut bench = Bench {
                db: Database::open(&dir.path().join("splatno.db")).expect("open"),
                secrets: Box::new(MemorySecretStore::new()),
                bank: FakeBank::default(),
                now: Utc
                    .with_ymd_and_hms(2026, 12, 15, 12, 0, 0)
                    .single()
                    .expect("time"),
                _dir: dir,
            };
            assert_eq!(bench.add_account("Main", "1000000005"), 1);
            bench
        }

        fn connected() -> Self {
            let mut bench = Bench::new();
            bench.connect(1);
            bench
        }

        fn connect(&mut self, account_id: i64) {
            let provider = ProviderArg::Fio;
            self.run(BankCommand::SetProvider {
                account_id,
                provider,
            })
            .result
            .expect("set provider");
            self.set_token(account_id, &format!("{TOKEN}\n"), false)
                .result
                .expect("set token");
        }

        fn add_account(&mut self, label: &str, number: &str) -> i64 {
            let account = NewBankAccount {
                label: label.into(),
                account_number: number.into(),
                bank_code: "2010".into(),
                iban: None,
                currency: Currency::Czk,
                is_default: false,
            };
            service::profile::add_bank_account(&mut self.db, Actor::Gui, account).expect("account")
        }

        fn reply(&self, status: u16, body: String) {
            let body = body.into_bytes();
            self.bank
                .replies
                .borrow_mut()
                .push_back(Reply { status, body });
        }

        fn call<T>(&mut self, f: impl FnOnce(&mut Database, &Io<'_>) -> T) -> Printed<T> {
            let (out, err) = (RefCell::new(String::new()), RefCell::new(String::new()));
            let now = self.now;
            let result = f(
                &mut self.db,
                &Io {
                    secrets: &*self.secrets,
                    transport: &self.bank,
                    clock: &|| now,
                    out: &|line| *out.borrow_mut() += &format!("{line}\n"),
                    err: &|line| *err.borrow_mut() += &format!("{line}\n"),
                },
            );
            let (out, err) = (out.into_inner(), err.into_inner());
            for text in [&out, &err] {
                assert!(!text.contains("FakeToken"), "{text}");
            }
            Printed { result, out, err }
        }

        fn run_with(
            &mut self,
            command: BankCommand,
            mut stdin: &[u8],
            is_terminal: bool,
        ) -> Printed<Result<()>> {
            let printed = self.call(|db, io| {
                let reader = &mut stdin;
                run(
                    db,
                    command,
                    io,
                    TokenInput {
                        reader,
                        is_terminal,
                    },
                )
            });
            if let Err(error) = &printed.result {
                assert!(!format!("{error:?}").contains("FakeToken"), "{error:?}");
            }
            printed
        }

        fn run(&mut self, command: BankCommand) -> Printed<Result<()>> {
            self.run_with(command, b"", false)
        }

        fn set_token(
            &mut self,
            account_id: i64,
            stdin: &str,
            is_terminal: bool,
        ) -> Printed<Result<()>> {
            let command = BankCommand::SetToken { account_id };
            self.run_with(command, stdin.as_bytes(), is_terminal)
        }

        fn sync(&mut self, account_id: Option<i64>) -> Printed<Result<()>> {
            self.run(BankCommand::Sync { account_id })
        }

        fn run_due(&mut self) -> Printed<bool> {
            self.call(run_due_step)
        }

        fn token_set(&mut self) -> bool {
            bank::connections(&mut self.db, ACTOR).expect("connections")[0].token_set
        }
    }

    /// The bank's answer for an account, with one incoming payment.
    fn answer(account: &str, iban: &str) -> String {
        format!(
            r#"{{"accountStatement":{{"info":{{"accountId":"{account}","bankId":"2010",
            "currency":"CZK","iban":"{iban}"}},"transactionList":{{"transaction":[{{
            "column22":{{"value":26000000001,"name":"ID pohybu","id":22}},
            "column0":{{"value":"2026-12-10+0100","name":"Datum","id":0}},
            "column1":{{"value":1234.50,"name":"Objem","id":1}},
            "column14":{{"value":"CZK","name":"Měna","id":14}},
            "column10":{{"value":"Jan Demo","name":"Název protiúčtu","id":10}}
            }}]}}}}}}"#
        )
    }

    fn main_answer() -> String {
        answer("1000000005", "CZ8920100000001000000005")
    }

    fn message(result: Result<()>) -> String {
        format!("{:#}", result.expect_err("the command must fail"))
    }

    #[test]
    fn the_first_line_of_stdin_is_the_token() {
        for input in [
            TOKEN.to_owned(),
            format!("{TOKEN}\n"),
            format!("{TOKEN}\r\nsecond line\r\n"),
            format!("\u{feff}{TOKEN}\r\n"),
        ] {
            let mut bench = Bench::connected();
            bench
                .run(BankCommand::RemoveToken { account_id: 1 })
                .result
                .expect("remove");
            assert!(!bench.token_set());
            let printed = bench.set_token(1, &input, false);
            printed.result.expect("set token");
            assert_eq!(
                printed.out,
                "account 1: token saved in the system keychain\n"
            );
            assert!(!printed.err.contains("visible"), "{}", printed.err);
            assert!(bench.token_set());
            let stored = bench.secrets.get("fio:CZ8920100000001000000005:CZK");
            assert_eq!(stored, Ok(Some(BankToken::parse(TOKEN).expect("token"))));
        }
    }

    #[test]
    fn typing_the_token_in_a_terminal_warns() {
        let mut bench = Bench::connected();
        let printed = bench.set_token(1, &format!("{TOKEN}\n"), true);
        printed.result.expect("set token");
        assert!(printed.err.contains("visible"), "{}", printed.err);
    }

    /// A file with the token stays in backups and in the editor's history.
    #[test]
    fn the_terminal_warning_does_not_suggest_a_file() {
        let mut bench = Bench::connected();
        let printed = bench.set_token(1, &format!("{TOKEN}\n"), true);
        printed.result.expect("set token");
        assert!(printed.err.contains("visible"), "{}", printed.err);
        assert!(
            !printed.err.to_lowercase().contains("file"),
            "{}",
            printed.err
        );
    }

    #[test]
    fn unreadable_input_is_refused_without_repeating_it() {
        let mut bench = Bench::connected();
        let mut not_text = TOKEN.as_bytes().to_vec();
        not_text.push(0xff);
        for input in [not_text, TOKEN.repeat(1000).into_bytes()] {
            let command = BankCommand::SetToken { account_id: 1 };
            let printed = bench.run_with(command, &input, false);
            assert!(printed.result.is_err());
            assert_eq!(printed.out, "");
        }
    }

    #[test]
    fn a_locked_keychain_is_named() {
        let mut bench = Bench::connected();
        bench.secrets = Box::new(Locked);
        let text = message(bench.set_token(1, TOKEN, false).result);
        assert!(text.contains("keychain_locked"), "{text}");
        let printed = bench.run_due();
        assert!(printed.result, "a locked keychain fails the scheduled run");
        assert!(printed.err.contains("keychain_locked"), "{}", printed.err);
        assert_eq!(bench.bank.calls.get(), 0);
    }

    #[test]
    fn verify_reports_success_and_the_bank_s_refusal() {
        let mut bench = Bench::connected();
        bench.reply(200, main_answer());
        let printed = bench.run(BankCommand::Verify { account_id: 1 });
        printed.result.expect("verify");
        assert!(printed.out.contains("the token works"), "{}", printed.out);

        bench.now += Duration::minutes(1);
        bench.reply(500, "FakeToken".into());
        let printed = bench.run(BankCommand::Verify { account_id: 1 });
        assert_eq!(printed.out, "");
        let text = message(printed.result);
        assert!(text.contains("bank_token_rejected"), "{text}");
    }

    #[test]
    fn sync_prints_counts_but_no_bank_data() {
        let mut bench = Bench::connected();
        bench.reply(200, main_answer());
        let printed = bench.sync(Some(1));
        printed.result.expect("sync");
        assert_eq!(
            printed.out,
            "account 1: 2026-09-18 to 2026-12-15, movements received: 1, new: 1, \
             payments matching an invoice: 0, to check: 0\n"
        );
        let status = bench.run(BankCommand::Status).out;
        assert!(status.contains("token: saved"), "{status}");
        assert!(status.contains("movements to: 2026-12-15"), "{status}");
        for text in [printed.out, status] {
            assert!(!text.contains("Demo") && !text.contains("1234"), "{text}");
        }

        // The 30-second rule is an error when asked for by hand.
        let text = message(bench.sync(Some(1)).result);
        assert!(text.contains("bank_too_soon"), "{text}");
        assert_eq!(bench.bank.calls.get(), 1);
    }

    #[test]
    fn a_long_pause_names_the_days_to_check() {
        let mut bench = Bench::connected();
        bench.reply(200, main_answer());
        bench.sync(Some(1)).result.expect("sync");
        bench.now += Duration::days(200);
        bench.reply(200, main_answer());
        let printed = bench.sync(Some(1));
        printed.result.expect("sync");
        assert!(
            printed.out.contains("can no longer be downloaded"),
            "{}",
            printed.out
        );
    }

    /// `run-due` prints the gap into a log nobody may read, so the status
    /// keeps naming the days, also after the next sync.
    #[test]
    fn the_status_names_the_days_nobody_downloaded() {
        let mut bench = Bench::connected();
        bench.reply(200, main_answer());
        bench.sync(Some(1)).result.expect("sync");
        // Until 3 July 2027; the oldest day to ask for is 6 April.
        bench.now += Duration::days(200);
        bench.reply(200, main_answer());
        assert!(!bench.run_due().result);
        bench.now += Duration::hours(2);
        bench.reply(200, main_answer());
        assert!(!bench.run_due().result);
        let status = bench.run(BankCommand::Status).out;
        for day in ["2026-12-15", "2027-04-05"] {
            assert!(status.contains(day), "{day} missing in {status}");
        }
    }

    #[test]
    fn clear_gap_takes_the_days_the_status_shows() {
        let mut bench = Bench::connected();
        bench.reply(200, main_answer());
        bench.sync(Some(1)).result.expect("sync");
        bench.now += Duration::days(200);
        bench.reply(200, main_answer());
        bench.sync(Some(1)).result.expect("sync");
        let status = bench.run(BankCommand::Status);
        let command = "splatno bank clear-gap 1 2026-12-15 2027-04-05";
        assert!(status.err.contains(command), "{}", status.err);

        let day = |text: &str| text.parse::<NaiveDate>().expect("day");
        let clear = |from: &str, to: &str| BankCommand::ClearGap {
            account_id: 1,
            from: day(from),
            to: day(to),
        };
        let text = message(bench.run(clear("2026-12-15", "2027-04-04")).result);
        assert!(text.contains("bank_gap_changed"), "{text}");
        assert!(bench.run(BankCommand::Status).out.contains("2027-04-05"));

        let printed = bench.run(clear("2026-12-15", "2027-04-05"));
        printed.result.expect("clear");
        let status = bench.run(BankCommand::Status);
        assert!(!status.out.contains("not downloaded"), "{}", status.out);
        assert_eq!(status.err, "");
    }

    #[test]
    fn sync_names_a_movement_the_bank_moved_to_another_day() {
        let mut bench = Bench::connected();
        bench.reply(200, main_answer());
        bench.sync(Some(1)).result.expect("sync");
        bench.now += Duration::minutes(1);
        bench.reply(200, main_answer().replace("2026-12-10", "2026-12-11"));
        let printed = bench.sync(Some(1));
        printed.result.expect("another day is no failure");
        assert!(
            printed.out.contains(
                "account 1: the bank moved movement 26000000001 from 2026-12-10 to 2026-12-11"
            ),
            "{}",
            printed.out
        );

        // Other money is one, and names the stored day.
        bench.now += Duration::minutes(1);
        bench.reply(200, main_answer().replace("1234.50", "1234.51"));
        let text = message(bench.sync(Some(1)).result);
        assert!(text.contains("bank_movement_changed"), "{text}");
        assert!(text.contains("2026-12-10"), "{text}");
        assert!(!text.contains("1234"), "{text}");
    }

    /// A newer failure does not hide that the download itself is stuck.
    #[test]
    fn the_status_shows_both_errors() {
        let mut bench = Bench::connected();
        bench.reply(200, main_answer());
        bench.sync(Some(1)).result.expect("sync");
        bench.now += Duration::minutes(1);
        bench.reply(200, main_answer().replace("1234.50", "1234.51"));
        assert!(bench.sync(Some(1)).result.is_err());
        bench.now += Duration::minutes(1);
        bench.reply(503, String::new());
        let verify = BankCommand::Verify { account_id: 1 };
        assert!(bench.run(verify).result.is_err());
        let status = bench.run(BankCommand::Status).out;
        for error in [
            "last error: bank_unavailable",
            "download error: bank_movement_changed",
        ] {
            assert!(status.contains(error), "{error} missing in {status}");
        }
    }

    #[test]
    fn sync_without_an_id_goes_on_after_a_failure() {
        let mut bench = Bench::new();
        let text = message(bench.sync(None).result);
        assert!(text.contains("no account is connected"), "{text}");

        bench.connect(1);
        let second = bench.add_account("Second", "1000000013");
        bench.connect(second);
        bench.reply(503, String::new());
        bench.reply(200, answer("1000000013", "CZ6720100000001000000013"));
        let printed = bench.sync(None);
        assert!(printed.result.is_err());
        assert!(printed.err.contains("account 1 (Main)"), "{}", printed.err);
        assert!(printed.err.contains("bank_unavailable"), "{}", printed.err);
        assert!(printed.out.contains("(Second): 20"), "{}", printed.out);
        assert_eq!(bench.bank.calls.get(), 2);
    }

    #[test]
    fn run_due_syncs_at_most_once_an_hour() {
        let mut bench = Bench::connected();
        bench.reply(200, main_answer());
        let printed = bench.run_due();
        assert!(!printed.result);
        assert!(
            printed.out.starts_with("bank: account 1 (Main): "),
            "{}",
            printed.out
        );
        assert_eq!(printed.err, "");

        bench.now += Duration::minutes(10);
        let printed = bench.run_due();
        assert!(!printed.result);
        assert_eq!((printed.out.as_str(), printed.err.as_str()), ("", ""));
        assert_eq!(bench.bank.calls.get(), 1);
    }

    #[test]
    fn run_due_reports_a_failed_account() {
        let mut bench = Bench::connected();
        bench.reply(503, String::new());
        let printed = bench.run_due();
        assert!(printed.result);
        assert_eq!(printed.out, "");
        assert!(printed.err.contains("bank_unavailable"), "{}", printed.err);
    }

    #[test]
    fn run_due_without_a_connection_is_silent() {
        let mut bench = Bench::new();
        bench.secrets = Box::new(Locked);
        let printed = bench.run_due();
        assert!(!printed.result);
        assert_eq!((printed.out.as_str(), printed.err.as_str()), ("", ""));
    }

    #[test]
    fn leaving_fio_removes_the_token() {
        let mut bench = Bench::connected();
        let provider = ProviderArg::None;
        let printed = bench.run(BankCommand::SetProvider {
            account_id: 1,
            provider,
        });
        printed.result.expect("set provider");
        assert_eq!(printed.out, "account 1: provider none\n");
        assert_eq!(
            bench.secrets.get("fio:CZ8920100000001000000005:CZK"),
            Ok(None)
        );
    }

    /// The token may still be in the store, so the tool must not say that it
    /// was removed.
    #[test]
    fn without_a_keychain_the_token_is_not_called_removed() {
        for command in [
            BankCommand::RemoveToken { account_id: 1 },
            BankCommand::SetProvider {
                account_id: 1,
                provider: ProviderArg::None,
            },
        ] {
            let mut bench = Bench::connected();
            bench.secrets = Box::new(NoKeychain);
            let printed = bench.run(command);
            printed.result.expect("the connection ends anyway");
            assert!(!printed.out.contains("removed"), "{}", printed.out);
            assert!(
                printed.err.contains("may still be in it"),
                "{}",
                printed.err
            );
            assert!(!bench.token_set());
        }
        let mut bench = Bench::connected();
        let printed = bench.run(BankCommand::RemoveToken { account_id: 1 });
        printed.result.expect("remove");
        assert_eq!(printed.out, "account 1: token removed\n");
        assert_eq!(printed.err, "");
    }

    /// A refusal is a sentence, not only a code.
    #[test]
    fn a_refused_bank_command_is_worded() {
        let mut bench = Bench::new();
        let text = message(bench.sync(Some(1)).result);
        assert!(
            text.contains("is not connected to a bank (bank_not_connected)"),
            "{text}"
        );
    }
}

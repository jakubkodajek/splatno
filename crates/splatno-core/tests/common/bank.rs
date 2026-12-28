//! Fakes and builders for the bank tests. No network, no real keychain, no
//! sleeping: the bank is a queue of prepared answers and the clock is set by
//! hand. Accounts, names and tokens are made up.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use splatno_core::bank::fio::FioRequest;
use splatno_core::bank::{
    BankToken, MemorySecretStore, Reply, SecretError, SecretStore, Transport, TransportFailure,
};
use splatno_core::domain::actor::Actor;
use splatno_core::domain::audit::AuditEntry;
use splatno_core::domain::bank_movement::BankProvider;
use splatno_core::domain::contact::Contact;
use splatno_core::domain::invoice::{DraftInput, Invoice, InvoiceStatus};
use splatno_core::domain::payment_match::MatchKind;
use splatno_core::domain::profile::NewBankAccount;
use splatno_core::money::Amount;
use splatno_core::service::bank::{
    self, BankOverview, ConnectionView, InvoiceCandidate, SeenMatch, SyncReport,
};
use splatno_core::{Database, Result, db, service};
use uuid::Uuid;

use super::{demo_account, line, ready_db, ready_db_at};

/// 64 characters, obviously not a real token.
pub const TOKEN: &str = "FakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenF";
pub const OTHER_TOKEN: &str = "OtherFakeOtherFakeOtherFakeOtherFakeOtherFakeOtherFakeOtherFakeO";

/// The demo account `1000000005/2010` and its IBAN.
pub const ACCOUNT: &str = "1000000005";
pub const IBAN: &str = "CZ8920100000001000000005";
/// A second made-up account that passes the checksum.
pub const OTHER_ACCOUNT: &str = "1000000013";
pub const OTHER_IBAN: &str = "CZ6720100000001000000013";

/// The keychain key of the demo account (plan, section 8).
pub const TOKEN_KEY: &str = "fio:CZ8920100000001000000005:CZK";

/// 15 December 2026, 13:00 in Prague.
pub fn noon() -> DateTime<Utc> {
    utc(2026, 12, 15, 12, 0, 0)
}

pub fn utc(y: i32, m: u32, d: u32, h: u32, min: u32, s: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, m, d, h, min, s)
        .single()
        .expect("valid time")
}

/// A clock that moves only when told to.
#[derive(Debug)]
pub struct TestClock(Cell<DateTime<Utc>>);

impl TestClock {
    pub fn at(now: DateTime<Utc>) -> Self {
        TestClock(Cell::new(now))
    }

    pub fn now(&self) -> DateTime<Utc> {
        self.0.get()
    }

    pub fn set(&self, now: DateTime<Utc>) {
        self.0.set(now);
    }

    pub fn advance(&self, by: Duration) {
        self.0.set(self.0.get() + by);
    }
}

type Outcome = std::result::Result<Reply, TransportFailure>;

/// The bank: hands out queued answers in order and records what was asked.
/// A request without a queued answer fails the test.
#[derive(Default)]
pub struct FakeTransport {
    replies: RefCell<VecDeque<Outcome>>,
    requests: RefCell<Vec<FioRequest>>,
    /// Runs while the "request" is on its way.
    during: RefCell<Option<Box<dyn Fn()>>>,
}

impl FakeTransport {
    pub fn push(&self, outcome: Outcome) {
        self.replies.borrow_mut().push_back(outcome);
    }

    pub fn push_ok(&self, body: impl Into<Vec<u8>>) {
        self.push_status(200, body);
    }

    pub fn push_status(&self, status: u16, body: impl Into<Vec<u8>>) {
        self.push(Ok(Reply {
            status,
            body: body.into(),
        }));
    }

    /// Calls `hook` during every following request.
    pub fn during_request(&self, hook: impl Fn() + 'static) {
        *self.during.borrow_mut() = Some(Box::new(hook));
    }

    pub fn calls(&self) -> usize {
        self.requests.borrow().len()
    }

    pub fn windows(&self) -> Vec<(NaiveDate, NaiveDate)> {
        self.requests.borrow().iter().map(|r| r.window()).collect()
    }

    pub fn last_window(&self) -> (NaiveDate, NaiveDate) {
        *self.windows().last().expect("a request was sent")
    }

    pub fn urls(&self) -> Vec<String> {
        self.requests.borrow().iter().map(|r| r.url()).collect()
    }
}

impl Transport for FakeTransport {
    fn get(&self, request: &FioRequest) -> Outcome {
        self.requests.borrow_mut().push(request.clone());
        if let Some(hook) = self.during.borrow().as_ref() {
            hook();
        }
        self.replies
            .borrow_mut()
            .pop_front()
            .expect("the bank was asked more often than the test expects")
    }
}

/// A keychain that always fails.
#[derive(Debug)]
pub struct BrokenSecretStore(pub SecretError);

impl SecretStore for BrokenSecretStore {
    fn get(&self, _key: &str) -> std::result::Result<Option<BankToken>, SecretError> {
        Err(self.0)
    }

    fn set(&self, _key: &str, _token: &BankToken) -> std::result::Result<(), SecretError> {
        Err(self.0)
    }

    fn delete(&self, _key: &str) -> std::result::Result<(), SecretError> {
        Err(self.0)
    }
}

/// A keychain nobody may touch.
#[derive(Debug)]
pub struct UntouchableSecretStore;

impl SecretStore for UntouchableSecretStore {
    fn get(&self, _key: &str) -> std::result::Result<Option<BankToken>, SecretError> {
        panic!("the keychain was read");
    }

    fn set(&self, _key: &str, _token: &BankToken) -> std::result::Result<(), SecretError> {
        panic!("the keychain was written");
    }

    fn delete(&self, _key: &str) -> std::result::Result<(), SecretError> {
        panic!("a keychain entry was deleted");
    }
}

/// A keychain that takes its time over a read, as one that asks the user for
/// permission does. `during` runs after the entry was read and before the
/// caller gets it.
pub struct SlowSecretStore<'a> {
    pub inner: &'a dyn SecretStore,
    pub during: &'a dyn Fn(),
}

impl SecretStore for SlowSecretStore<'_> {
    fn get(&self, key: &str) -> std::result::Result<Option<BankToken>, SecretError> {
        let token = self.inner.get(key);
        (self.during)();
        token
    }

    fn set(&self, key: &str, token: &BankToken) -> std::result::Result<(), SecretError> {
        self.inner.set(key, token)
    }

    fn delete(&self, key: &str) -> std::result::Result<(), SecretError> {
        self.inner.delete(key)
    }
}

/// One movement in a fake answer. `amount` and `date` are raw JSON, so the
/// number text reaches the parser as written.
#[derive(Debug, Clone)]
pub struct Row {
    columns: Vec<(u8, String)>,
}

/// An incoming or outgoing movement in CZK. `date` is `YYYY-MM-DD`.
pub fn row(id: u64, date: &str, amount: &str) -> Row {
    Row {
        columns: vec![
            (22, id.to_string()),
            (0, format!("\"{date}+0100\"")),
            (1, amount.to_owned()),
            (14, "\"CZK\"".to_owned()),
            (8, "\"Bezhotovostní příjem\"".to_owned()),
        ],
    }
}

impl Row {
    /// Sets a column to a JSON string.
    pub fn text(self, column: u8, value: &str) -> Self {
        self.raw(column, &serde_json::to_string(value).expect("json"))
    }

    /// Sets a column to raw JSON.
    pub fn raw(mut self, column: u8, json: &str) -> Self {
        self.columns.retain(|(id, _)| *id != column);
        self.columns.push((column, json.to_owned()));
        self
    }

    pub fn vs(self, value: &str) -> Self {
        self.text(5, value)
    }

    /// ID pokynu, shared by a movement and its reversal.
    pub fn order(self, id: u64) -> Self {
        self.raw(17, &id.to_string())
    }

    fn json(&self) -> String {
        let mut out = String::from("{");
        for (index, (id, value)) in self.columns.iter().enumerate() {
            let comma = if index == 0 { "" } else { "," };
            write!(
                out,
                "{comma}\"column{id}\":{{\"value\":{value},\"name\":\"x\",\"id\":{id}}}"
            )
            .expect("write to string");
        }
        out.push('}');
        out
    }
}

/// An answer for the demo account.
pub fn answer(rows: &[Row]) -> String {
    answer_for(ACCOUNT, IBAN, "CZK", rows)
}

pub fn answer_for(account: &str, iban: &str, currency: &str, rows: &[Row]) -> String {
    let rows: Vec<String> = rows.iter().map(Row::json).collect();
    format!(
        "{{\"accountStatement\":{{\"info\":{{\"accountId\":\"{account}\",\"bankId\":\"2010\",\
         \"currency\":\"{currency}\",\"iban\":\"{iban}\",\"bic\":\"FIOBCZPPXXX\",\
         \"openingBalance\":0.00,\"closingBalance\":0.00}},\
         \"transactionList\":{{\"transaction\":[{}]}}}}}}",
        rows.join(",")
    )
}

/// A match with an issued invoice that expects nothing: for calls that are
/// refused before the match is compared.
pub fn unseen(kind: MatchKind) -> SeenMatch {
    SeenMatch {
        kind,
        reasons: vec![],
        status: InvoiceStatus::Issued,
        expected: Amount::ZERO,
        last_payment_on: None,
    }
}

/// An exact match with an issued invoice of which nothing was paid yet.
pub fn exact_match(invoice: &Invoice) -> SeenMatch {
    SeenMatch {
        expected: invoice.totals.total,
        ..unseen(MatchKind::Exact)
    }
}

/// A database with one connected Fio account, its bank, keychain and clock.
pub struct Bench {
    pub db: Database,
    pub customer: Contact,
    pub account: i64,
    pub secrets: Rc<MemorySecretStore>,
    pub bank: FakeTransport,
    pub clock: Rc<TestClock>,
}

impl Bench {
    /// Connected to Fio, with a token, never synced.
    pub fn connected() -> Self {
        let mut bench = Self::unconnected();
        bench.connect();
        bench
    }

    /// Like [`Bench::connected`], in a file.
    pub fn connected_at(path: &Path) -> Self {
        let mut bench = Self::with_db(ready_db_at(path));
        bench.connect();
        bench
    }

    pub fn unconnected() -> Self {
        Self::with_db(ready_db())
    }

    fn with_db((db, customer): (Database, Contact)) -> Self {
        let account = db::profile::bank_accounts(db.conn()).expect("accounts")[0].id;
        Bench {
            db,
            customer,
            account,
            secrets: Rc::new(MemorySecretStore::new()),
            bank: FakeTransport::default(),
            clock: Rc::new(TestClock::at(noon())),
        }
    }

    fn connect(&mut self) {
        let account = self.account;
        self.connect_account(account);
    }

    /// Chooses Fio for `account` and stores [`TOKEN`].
    pub fn connect_account(&mut self, account: i64) {
        bank::set_provider(
            &mut self.db,
            Actor::Gui,
            account,
            BankProvider::Fio,
            &*self.secrets,
        )
        .expect("choose Fio");
        bank::save_token(&mut self.db, Actor::Gui, account, TOKEN, &*self.secrets)
            .expect("save token");
    }

    /// Adds another account; not the default one.
    pub fn add_account(&mut self, account: NewBankAccount) -> i64 {
        service::profile::add_bank_account(&mut self.db, Actor::Gui, account).expect("account")
    }

    /// Syncs at the current time with whatever answers are queued.
    pub fn sync_now(&mut self) -> Result<SyncReport> {
        let clock = Rc::clone(&self.clock);
        bank::sync(
            &mut self.db,
            Actor::Gui,
            self.account,
            &*self.secrets,
            &self.bank,
            &|| clock.now(),
        )
    }

    pub fn verify_now(&mut self) -> Result<()> {
        let clock = Rc::clone(&self.clock);
        bank::verify(
            &mut self.db,
            Actor::Gui,
            self.account,
            &*self.secrets,
            &self.bank,
            &|| clock.now(),
        )
    }

    /// Waits a minute, then syncs an answer with `rows`.
    pub fn try_sync(&mut self, rows: &[Row]) -> Result<SyncReport> {
        self.clock.advance(Duration::minutes(1));
        self.bank.push_ok(answer(rows));
        self.sync_now()
    }

    /// [`Bench::try_sync`] that must succeed.
    pub fn sync(&mut self, rows: &[Row]) -> SyncReport {
        self.try_sync(rows).expect("sync")
    }

    pub fn connection(&mut self) -> ConnectionView {
        let account = self.account;
        bank::connections(&mut self.db, Actor::Gui)
            .expect("connections")
            .into_iter()
            .find(|c| c.bank_account_id == account)
            .expect("the account is listed")
    }

    pub fn overview(&mut self) -> BankOverview {
        bank::overview(&mut self.db, Actor::Gui).expect("overview")
    }

    /// The row id of the movement the bank calls `bank_ref`.
    pub fn movement(&self, bank_ref: u64) -> i64 {
        self.db
            .conn()
            .query_row(
                "SELECT id FROM bank_movements WHERE bank_ref = ?1",
                [bank_ref.to_string()],
                |r| r.get(0),
            )
            .expect("the movement is stored")
    }

    /// The day on the bench's clock.
    pub fn today(&self) -> NaiveDate {
        self.clock.now().date_naive()
    }

    /// Confirms as someone who sees everything but the kind as it is now.
    pub fn confirm(&mut self, bank_ref: u64, invoice: Uuid, expected: MatchKind) -> Result<()> {
        let movement = self.movement(bank_ref);
        let today = self.today();
        let shown = bank::assignable_invoices(&mut self.db, Actor::Gui, movement)?
            .into_iter()
            .find(|candidate| candidate.invoice_id == invoice);
        let seen = SeenMatch {
            kind: expected,
            ..shown
                .as_ref()
                .map_or_else(|| unseen(expected), SeenMatch::from)
        };
        bank::confirm_payment(&mut self.db, Actor::Gui, movement, invoice, &seen, today)
    }

    /// Confirms a candidate as a screen showed it: everything the user saw goes
    /// back to core, so that core can compare it with the present.
    pub fn confirm_seen(&mut self, bank_ref: u64, seen: &InvoiceCandidate) -> Result<()> {
        let movement = self.movement(bank_ref);
        let today = self.today();
        bank::confirm_payment(
            &mut self.db,
            Actor::Gui,
            movement,
            seen.invoice_id,
            &seen.into(),
            today,
        )
    }

    /// Issues an invoice over `total` on `issue_date`, due in 14 days.
    pub fn issue(&mut self, total: &str, issue_date: NaiveDate) -> Invoice {
        self.issue_due_in(total, issue_date, 14)
    }

    pub fn issue_due_in(&mut self, total: &str, issue_date: NaiveDate, due_days: u32) -> Invoice {
        let draft = self.draft(total, issue_date, due_days);
        service::issuing::issue_invoice(&mut self.db, Actor::Gui, draft.id, issue_date)
            .expect("issue")
    }

    pub fn draft(&mut self, total: &str, issue_date: NaiveDate, due_days: u32) -> Invoice {
        let input = DraftInput {
            contact_id: Some(self.customer.id),
            issue_date: Some(issue_date),
            due_days: Some(due_days),
            lines: vec![line("Vývoj", 1.into(), total)],
            ..DraftInput::default()
        };
        service::invoices::create_draft(&mut self.db, Actor::Gui, input, issue_date).expect("draft")
    }

    pub fn invoice(&self, id: Uuid) -> Invoice {
        db::invoices::get(self.db.conn(), id)
            .expect("query")
            .expect("invoice")
    }

    /// Sets the status directly; the schema allows forward moves only.
    pub fn set_status(&self, id: Uuid, status: &str) {
        self.db
            .conn()
            .execute(
                "UPDATE invoices SET status = ?2 WHERE id = ?1",
                [&id.to_string(), status],
            )
            .expect("status");
    }

    /// Copies an issued invoice under another number and with `changes` (a
    /// SQL `SET` list), for states the service cannot produce yet, such as
    /// credit notes.
    pub fn copy_invoice(&self, source: Uuid, number: &str, changes: &str) -> Uuid {
        let id = Uuid::new_v4();
        self.db
            .conn()
            .execute_batch(&format!(
                "CREATE TEMP TABLE invoice_copy AS SELECT * FROM invoices WHERE id = '{source}';
                 UPDATE invoice_copy SET id = '{id}', number = '{number}'{comma} {changes};
                 INSERT INTO main.invoices SELECT * FROM invoice_copy;
                 DROP TABLE invoice_copy;",
                comma = if changes.is_empty() { "" } else { "," },
            ))
            .expect("copy invoice");
        id
    }

    pub fn count(&self, table: &str) -> i64 {
        count(&self.db, table)
    }

    pub fn audit(&self, entity: &str, id: impl ToString) -> Vec<AuditEntry> {
        db::audit::for_entity(self.db.conn(), entity, &id.to_string()).expect("audit")
    }

    /// The audit entries of the connected account with this action.
    pub fn account_audit(&self, action: &str) -> Vec<AuditEntry> {
        let mut entries = self.audit("bank_account", self.account);
        entries.retain(|entry| entry.action == action);
        entries
    }
}

pub fn count(db: &Database, table: &str) -> i64 {
    db.conn()
        .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
        .expect("count")
}

/// The second demo account.
pub fn other_account() -> NewBankAccount {
    NewBankAccount {
        label: "Second".into(),
        account_number: OTHER_ACCOUNT.into(),
        is_default: false,
        ..demo_account()
    }
}

/// Every file below `dir` whose bytes contain `needle`.
pub fn files_containing(dir: &Path, needle: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            found.extend(files_containing(&path, needle));
        } else {
            let bytes = std::fs::read(&path).expect("read file");
            if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                found.push(path);
            }
        }
    }
    found
}

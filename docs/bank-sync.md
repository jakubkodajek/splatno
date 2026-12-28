# Bank sync (Fio)

Splatno can download the movements of a Fio account and suggest which issued
invoice each incoming payment belongs to. You confirm; the invoice becomes
paid on the day the bank booked the payment, or partially paid if less came.
Income is the money that arrived, see [How income is counted](#how-income-is-counted).
Access is read-only: Splatno has
no code that sends a payment order.

**Status (2026-12-26): in progress.** The code is written and tested with made-up
answers. Nothing has been tested against the real bank or a real keychain yet; see
[What must be verified](#what-must-be-verified-with-a-real-token).

| Bank | State |
| --- | --- |
| Fio banka | in milestone M1, read-only |
| Moneta | not yet; shown in Settings but disabled |
| other banks, statement files, payment orders | deferred |

Rules marked **[Fio ch. N]** come from Fio banka, *API Bankovnictví*, version
1.9, 16.10.2025, <https://www.fio.cz/docs/cz/API_Bankovnictvi.pdf>. Rules
marked **[A-N]** are our assumptions, listed at the end. Everything else is
Splatno's own rule.

## Set up

### 1. Create a read-only token at Fio

1. In Fio internet banking open **Nastavení → API** and create a token
   [Fio ch. 2].
2. Choose the right **Sledování účtu** (view the account). Do not choose the
   one that also allows payment and collection orders (*Sledování účtu a
   zadávání platebních a inkasních příkazů*): Splatno never needs it, and a
   leaked token could then do more than read.
3. Set the validity. It is mandatory and at most 180 days. The optional
   automatic extension renews it to 180 days each time you log in to internet
   or mobile banking [Fio ch. 2].
4. Confirm the token by SMS or push. It starts working 5 minutes later
   [Fio ch. 2].

Create a **separate token only for Splatno**. The bank allows one use of a
token per 30 seconds [Fio 5.2, ch. 8], so another program with the same token would
block Splatno and the other way round. One token is valid for exactly one
account [Fio ch. 2]; each account needs its own.

### 2. Connect the account in Splatno

In **Nastavení → Napojení na banku**:

1. Choose **Fio** at the bank account (possible only for bank code 2010) and
   press **Uložit napojení**.
2. Paste the token into **Token z Fio** and press **Uložit token**.
3. If you have just created the token, wait 5 minutes [Fio ch. 2]. Then press
   **Ověřit připojení**. This asks the bank for today only, checks that
   the token belongs to this account, and stores no movement. It counts as a
   request, so the next one must wait.
4. Press **Stáhnout nové platby** to download the movements. Payments to confirm
   are then in **Platby**, on the dashboard and in the invoice detail.

With the CLI:

```sh
splatno bank status                      # shows the account IDs
splatno bank set-provider 1 fio          # or none, other; leaving fio deletes the token
splatno bank set-token 1                 # reads one line from stdin, see below
splatno bank verify 1
splatno bank sync 1                      # without an ID: every connected account
splatno bank clear-gap 1 2026-08-14 2026-09-28   # you have checked these days yourself
splatno bank remove-token 1
```

The desktop app's password field is the best place to enter the token. With the
CLI, pipe it from a password manager, for example
`pass show fio | splatno bank set-token 1`. Do not put it in a file: deleting a file does not remove it from
backups, synced folders or an editor's copies. There is no token argument on
purpose: arguments end up in the shell history and in process lists. If you put
one anywhere in a `splatno bank` command, the refusal does not repeat it; it is
still in the history, so cancel the token. If you type the token in a terminal,
it is visible while you type.

## Where the token is stored

Only in the operating system's keychain, never in the database, a file, a
backup, an export, a log or an error message ([ADR-0003](adr/0003-bank-sync-and-os-keychain.md)).

| System | Store | Notes |
| --- | --- | --- |
| macOS | Keychain | Access is granted per program. The app and the CLI are two programs, so macOS may ask on the first scheduled run and again after an update. Refusing or closing the prompt gives `keychain_locked`. |
| Windows | Credential Manager | Saved for this computer only; it does not roam with the user profile. |
| Linux | Secret Service (for example GNOME Keyring or KWallet) | Without one there is no sync (`keychain_unavailable`). There is no fallback to a file. If the keyring is locked, the system asks for its password and Splatno waits for the answer, without a time limit; closing the prompt gives `keychain_locked`. |

The entry belongs to the service `cz.splatno.bank` and is named after the IBAN
and currency, not the row in the database, so a demo database cannot delete the
real token. The database only records *that* a token was saved. After restoring
a backup on another computer you must enter the token again. An entry that no
longer holds a well-formed token, for example one edited in the system's
password manager, counts as missing (`bank_token_missing`); saving the token
again replaces it. If saving fails halfway, the previous token is put back; if
even that fails, there is none (`bank_token_missing`). A token that Settings do
not show as saved is not used, even if the keychain still holds one.

**The keychain does not protect against programs that run as you.** An AI client
with shell access, for example, can read the downloaded movements in the
database file, run `splatno bank sync` and, while the keyring is unlocked, on
Linux ask it for the token. That is one more reason to use only a read-only token.

**Odebrat token**, or choosing another provider, deletes the keychain entry. The
token itself stays valid until it expires. To make it useless everywhere, cancel
it at the bank; the Fio document does not say how a token is cancelled, so ask
Fio. If the keychain is locked or refuses to delete the token (`keychain_locked`),
nothing changes: the account stays connected, and the app says so. If the
keychain cannot be reached (`keychain_unavailable`), for example after restoring
a backup on a computer without one, the account is disconnected all the same:
Splatno forgets the token and warns that it could not delete it from the password
store. A token left there is not used until you connect the account again or
restore an older backup from the time it was connected; to rule that out, cancel
it at the bank. A token removed or replaced while the
keychain is still asking for permission is not sent (`bank_connection_changed`).

After removing the token, choose **Bez napojení** too if you do not want
downloads any more: as long as the account uses Fio, the dashboard reminds you
that nothing is downloaded.

## What is downloaded and stored

One request: `GET https://fioapi.fio.cz/v1/rest/periods/{token}/{from}/{to}/transactions.json`
[Fio ch. 5; the file name is A-1]. The token is part of the address, so
Splatno uses HTTPS only, follows no redirect and never shows the address.

| Stored per movement | Not stored |
| --- | --- |
| bank's movement ID (*ID pohybu*) and order ID (*ID pokynu*) | account balances |
| booking date, amount, currency | bank name, BIC |
| variable, constant and specific symbol | who entered the order (*Provedl*) |
| counterparty account, bank code and name | *Upřesnění* and *Komentář* |
| message, your own note, payer's reference, type text | the raw answer |

Outgoing movements are stored too, because a reversal (*storno*) can only be
recognised against them: it has its own movement ID, the same order ID and the
opposite sign (Fio document v1.9). Stored movements cannot be changed or, once
linked to an invoice, deleted; you can hide one that is not an invoice payment.

Movements and links are part of [backups and exports](backups.md), which are
not encrypted. The export's JSON file holds `bank_connections` (without the
token), `bank_movements`, `bank_payment_links` and `bank_match_rejections`;
`bank_movements.csv` is the spreadsheet view.

### Which days are asked for

- **First sync:** today and the 88 days before it. Fio refuses data older than
  90 days but does not say whether it counts days or hours. At the end of a day,
  midnight 89 days ago is almost 90 x 24 hours back, and more than that after
  the clocks change in autumn; 88 days pass either way [A-6].
- **Later:** from 10 days before the last downloaded day, never earlier than
  today - 88. The overlap catches late bookings [A-4]; the movement ID is
  unique [Fio document v1.9], so nothing is stored twice.
- **After a long pause,** days that can no longer be read are stored as a gap.
  It starts with the last downloaded day, because that one was read only up to
  the time of that sync. A later gap widens it.

The gap stays visible on the dashboard, in Platby, in Settings and in `splatno
bank status`, also when the automatic download found it. Check those days in
internet banking and mark the invoices by hand, then press **Mám
zkontrolováno** or run `splatno bank clear-gap ACCOUNT_ID FROM TO` with the days
`bank status` shows. If a sync has changed the gap since, nothing is cleared
(`bank_gap_changed`).

### If the computer's clock was wrong

The days to ask for come from the computer's clock. A last downloaded day that
lies more than 2 days in the future was stored under a wrong clock. The next
request, also a failed one, replaces it with the day of the newest stored
movement, because the bank dated that one, or, without any movement, with the
day 88 days ago. If days since then can no longer be downloaded, they are a gap
as above. While the last successful download lies in the future, all 88 days are
read again. The gap may also hold days that were downloaded, for example after the
clock was months behind: Splatno rather asks you to check too much.

What Splatno **cannot** notice:

- A download succeeded while the clock was ahead, and nothing asked the bank
  again until 2 days before that false day (a failed request in those last
  2 days does not notice the wrong clock either). By then it looks like any last
  downloaded day. The days between the real day of that download and 10 days
  before the false one are missing without a gap (if the next download comes
  more than 78 days after the false day, up to the false day itself). With a
  clock at most 10 days ahead and a shorter pause, nothing is missing.
- The false day was noticed, but the account has no stored movement, and either
  the very first download ran under the wrong clock or you cleared the gap it
  found. Splatno then does not know since when days are missing and shows no
  gap, although days older than 88 days may be missing.

The app and `run-due` ask at every start (at most once an hour), so both need
weeks without either. If you find that the clock was ahead, compare the incoming
payments of that time with internet banking.

### When the bank changes a movement

The document says only that a movement's ID is unique, not that the movement
never changes [A-10].

- **Another day:** the stored day stays, everything else is downloaded, and the
  sync names the movement and both days.
- **Another amount or currency:** the whole answer is refused with
  `bank_movement_changed`, because one of the two answers is wrong about money.
  The error names the stored day; the error kept with the account is only the
  code, so to see the day again, download again. New payments are not downloaded
  until the bank reports the old value or the movement leaves the period (up to
  88 days, about 3 months). Compare the movement in internet banking and, if in
  doubt, ask the bank. Until then mark invoices by hand.
- **Other text:** ignored; the first one stays.

### The 30-second rule

The bank accepts one use of a token per 30 seconds and answers 409 otherwise
[Fio 5.2, ch. 8]. Splatno waits 31 seconds between requests of one account, also
after a failed one and across the app, the CLI and the scheduler. The app shows
the remaining seconds next to the buttons. If the keychain gave no token,
nothing was sent and there is no wait.

### Movements older than 90 days

Movements younger than 90 days need no extra authorisation. For older ones the
bank answers 422 until you unlock the history: **Nastavení → API**, the lock
icon; the unlock lasts 10 minutes [Fio 5.2, ch. 8]. Splatno never asks for older
days, so you should not need it. If `bank_history_locked` appears anyway, unlock
and download again, and report it: assumption A-6 is then wrong.

## Matching payments

| Kind | In the app | Meaning | Confirm |
| --- | --- | --- | --- |
| `exact` | Sedí | variable symbol, amount and currency agree, nothing competes, not before the issue date | one click |
| `already_paid` | Už označená jako uhrazená | the same, but the invoice is paid already: you marked it by hand, or the bank took its payment back; confirming only links them | one click |
| `check` | Zkontrolujte | they agree, but several invoices or payments fit, or the money came before issue | second click |
| `vs_only` | Jiná částka nebo měna | only the variable symbol agrees (part payment, overpayment; another currency cannot be confirmed) | second click |
| `amount_only` | Sedí jen částka | no usable variable symbol; amount and currency agree | second click |
| `manual` | Ruční výběr | you chose the invoice yourself | second click |

- Splatno never marks an invoice paid by itself. Only the desktop app can
  confirm, reject or hide.
- **A confirmation cannot be undone,** because an invoice's status only moves
  forward. That is why weaker matches need a second click.
- The dashboard offers only `exact` matches to confirm; the others are a count
  that opens **Platby**. The result of a sync counts `exact` and `already_paid`
  together, because one click confirms both, and the rest as to be checked.
- "Amount agrees" means the part of the total that no bank payment covers yet.
  After a part payment, the rest fits as `exact`.
- A payment that covers what is still owed marks the invoice paid. A smaller one
  marks it **partially paid**, without a payment date. The invoice is paid on the
  latest booking day of its payments, in whatever order you confirm them; a
  reversed payment does not count. If the
  invoice is paid already, the payment is only linked, and the second step asks
  whether it belongs there.
- A payment in another currency than the invoice cannot be linked
  (`bank_movement_other_currency`), because the two amounts cannot be added up.
  Mark such an invoice paid by hand.
- The due date shown with a match is the day the payment is expected, as
  everywhere else: for customers who count from delivery it can be later than
  the printed one.
- **Nepatří k této faktuře** stops suggesting that invoice for the payment;
  **Přiřadit k jiné faktuře** (in Platby) picks another one by hand;
  **Skrýt** hides a payment that is not for an invoice, and **Vrátit** brings
  it back.
- Leading zeros in a variable symbol are ignored.
- If the bank reverses a payment you already confirmed, the invoice keeps its
  status, but the payment no longer counts as income and the money is owed again.
  The invoice list and the invoice detail say so next to the status. The dashboard and Platby say so until you press **Beru na vědomí** in Platby;
  the invoice detail always does. A reversal is recognised only if it has the
  same order ID (*ID pokynu*) and exactly the opposite amount [A-11]. With
  several equal payments in one order, the first reversal belongs to the payment
  stored first, the second to the second one; movements that arrive later never
  change that.

## How income is counted

"Přijato" on the dashboard, the flat-tax tracker and the obligations estimate
count money received, on the day it arrived (cash basis). The rules are in
`domain/received.rs` and are worked out on every read; nothing is stored. How a
payment is split between days and what a reversal does are Splatno's
conventions, without a cited source.

| What happened | What counts |
| --- | --- |
| the bank brought a payment and you confirmed it | its real amount, also when it is less or more than the invoice, on the booking day |
| you marked the invoice paid by hand | the total less every linked payment, on the day you entered |
| you link the bank payment to an invoice marked by hand | the payment on its booking day; the part by hand shrinks by it, so nothing counts twice |
| the bank reversed a linked payment | nothing, also not in the month or year it first arrived |

What is still owed is the total less what was received, never below zero. The
unpaid sum on the dashboard, the lists of overdue and soon-due invoices, the
notification, `run-due` and the payment reminder use it. The reminder for the
rest does not mention the QR code, because the code on the invoice carries the
whole total. `invoices.csv` in an export has the column `received`.

### Known limits

- **A paid invoice whose payment was reversed stays "paid".** The status only
  moves forward. The invoice is in the unpaid sum again and the app warns, but it
  is not reported as overdue: it is missing from the overdue sum and list, the
  notification and `run-due`, and there is no reminder text for it.
- **It cannot be marked paid by hand again.** A new bank payment links to it as
  `already_paid` and counts on its booking day. Money that comes another way, for
  example in cash or to an account that is not connected, cannot be recorded, so
  add it to your income yourself.
- **The same holds for a part payment that was reversed before you mark the
  invoice paid by hand:** only the total less the reversed payment counts, and the
  reversed amount stays owed. If the customer paid that part again another way,
  add it to your income yourself.
- **A reversal in the next year** lowers the income of the year in which the
  payment first arrived. Check a tax return you have already filed.
- An overpayment counts in full. Splatno does not record money you send back.
- An invoice that an older version marked paid by a smaller payment counts the
  missing part on that payment's day, as if you had marked the rest by hand.

## Automatic download

The desktop app at start and `splatno run-due` sync every connected account with
a saved token whose last request is more than an hour old. Both do it last,
after the backup, so that a keychain prompt cannot hold up the other work; that
backup therefore lacks the movements downloaded after it, and the next one has
them. Without a connected account it does and prints nothing. The dashboard says
when the downloads of a connected account fail or its token is missing. After an
outage, a refused second request or a locked keychain it says only that the last
download failed, because the next one may work. A failed sync makes `run-due`
exit non-zero, except `bank_too_soon`. A scheduled run needs an unlocked
keychain; see [scheduling.md](scheduling.md#bank-sync-and-the-keychain).

## Error codes

Core returns the code; the app words it in Czech (`src/lib/i18n/cs.ts`). There
is no English catalog yet (F24), so the English column is the reference for
it. After any error nothing from that request is stored.

The app and `bank status` show an error until it is over. There are two kinds:

- **The download itself failed** (`bank_bad_response`,
  `bank_too_many_movements`, `bank_history_locked`, `bank_request_refused`,
  `bank_movement_changed` from a download): only a successful download clears
  it. Checking the connection or saving a token does not, because neither brings
  the movements. Switching the account away from Fio and back also clears
  it, because that starts the connection afresh.
- **Any other error, and every error of Ověřit připojení:** a successful check
  or download, or a new token, clears it.

If both are open, both are shown, the newer one first (`last error` and
`download error` in `bank status`).

| Code | When | Czech | English |
| --- | --- | --- | --- |
| `bank_too_soon` | Splatno's own 30 s rule | Banka dovoluje jeden dotaz za 30 sekund. Zkuste to za chvíli. | The bank allows one request per 30 seconds. Try again in a moment. |
| `bank_busy` | 409 [Fio 5.2, ch. 8] | Token právě použil jiný program nebo jste se ptali příliš brzy. Počkejte 30 sekund. Pro Splatno si vytvořte vlastní token. | Another program has just used the token, or you asked too soon. Wait 30 seconds. Create a separate token for Splatno. |
| `bank_too_many_movements` | 413, over 50,000 movements [Fio 5.2, ch. 8] | Banka má za toto období víc než 50 000 pohybů a nevydá je najednou. Úhrady označte ručně u faktury. | The bank has more than 50,000 movements for this period and will not send them at once. Mark payments by hand at the invoice. |
| `bank_history_locked` | 422, data older than 90 days [Fio 5.2, ch. 8] | Banka chce pro pohyby starší 90 dní zvláštní povolení. V internetbankingu otevřete Nastavení → API a klikněte na ikonu zámku; povolení platí 10 minut. Pak stažení zopakujte. | The bank requires extra authorisation for movements older than 90 days. In internet banking open Nastavení → API and click the lock icon; it lasts 10 minutes. Then download again. |
| `bank_token_rejected` | 500, token does not exist or is inactive [Fio 5.2, ch. 8] | Banka token nepřijala: vypršel, byl zrušený nebo ještě nezačal platit. Nový token začne fungovat 5 minut po potvrzení. Pokud vypršel, vytvořte v internetbankingu Fio nový a v Nastavení klikněte na Nahradit token. Pokud platí, může jít o výpadek banky. | The bank did not accept the token: it has expired, was cancelled or is not valid yet. A new token starts working 5 minutes after you confirm it. If it has expired, create a new one in Fio internet banking and choose Nahradit token in Settings. If it is valid, the bank may have an outage. |
| `bank_request_refused` | 404, malformed request [Fio 5.2, ch. 8] | Banka dotazu nerozuměla. Jde nejspíš o chybu Splatna; nahlaste ji. | The bank did not understand the request. This is probably a bug in Splatno; please report it. |
| `bank_unavailable` | any other status, a redirect, DNS, TLS, timeout | Banka teď neodpovídá. Zkuste to později. | The bank is not responding. Try again later. |
| `bank_bad_response` | status 200, but unreadable, too large or missing a mandatory field | Banka vrátila odpověď, které Splatno nerozumí. Nic se neuložilo. | The bank sent an answer Splatno does not understand. Nothing was saved. |
| `bank_movement_changed` | a stored movement now has another amount or currency; see [above](#when-the-bank-changes-a-movement) | Banka teď u jednoho už staženého pohybu uvádí jinou částku nebo měnu, proto se nic neuložilo a nové platby se nestahují. Spusťte stažení znovu a Splatno ukáže den toho pohybu. Úhrady zatím označujte ručně u faktury. | The bank now reports another amount or currency for a movement already downloaded, so nothing was saved and new payments are not downloaded. Start the download again and Splatno shows the day of that movement. Until then mark payments by hand at the invoice. |
| `bank_account_mismatch` | the token is for another account | Token patří k jinému účtu. Vytvořte token pro účet, který máte v Nastavení. Nic se neuložilo. | The token belongs to another account. Create a token for the account in Settings. Nothing was saved. |
| `bank_currency_mismatch` | the currency differs | Účet v bance má jinou měnu než v Nastavení. Přidejte účet se správnou měnou a napojte ho. | The account at the bank has a different currency than in Settings. Add an account with the right currency and connect it. |
| `bank_token_missing` | no token in this computer's keychain | V tomto počítači není uložený token. Vložte ho v Nastavení do pole „Token z Fio“. | No token is saved on this computer. Enter it in Settings, in the field "Token z Fio". |
| `keychain_unavailable` | the system has no working keychain | Splatno se nedostane k úložišti hesel v počítači (Klíčenka na Macu, Správce přihlašovacích údajů ve Windows, GNOME Keyring nebo KWallet na Linuxu). Bez něj token nejde uložit ani přečíst. Zkontrolujte, že úložiště běží, a zkuste to znovu. | Splatno cannot reach the password store of this computer (Keychain on a Mac, Credential Manager on Windows, GNOME Keyring or KWallet on Linux). Without it a token can be neither saved nor read. Check that the store is running and try again. |
| `keychain_locked` | the keychain is locked or refused access | Úložiště hesel v počítači je zamčené nebo Splatnu nepovolilo přístup. Odemkněte ho, přístup povolte a zkuste to znovu. | The password store of this computer is locked or did not give Splatno access. Unlock it, allow the access and try again. |

A badly formed token is a validation issue on the field `bank.token`
(`required` or `invalid_format`); the message never repeats the input.

Refused actions; nothing changes:

| Code | When | Czech | English |
| --- | --- | --- | --- |
| `bank_not_connected` | the account does not use Fio | Účet není napojený na banku. Napojení vyberete v Nastavení. | This account is not connected to a bank. Choose the connection in Settings. |
| `bank_provider_unavailable` | Moneta was chosen | Napojení na tuto banku Splatno zatím neumí. | Splatno cannot connect to this bank yet. |
| `bank_provider_wrong_bank` | Fio was chosen for another bank code | Fio lze vybrat jen u účtu s kódem banky 2010. | Fio can be chosen only for an account with bank code 2010. |
| `bank_account_duplicate` | the same number and currency is connected as another account | Stejný účet už je napojený. | The same account is already connected. |
| `bank_connection_changed` | the account was disconnected, or its token replaced, during a request or while the token was being saved | Napojení se mezitím změnilo. Nic se neuložilo. | The connection was changed in the meantime. Nothing was saved. |
| `bank_gap_changed` | the days not downloaded are no longer the ones shown | Nestažené dny se mezitím změnily. Zkontrolujte nově uvedené období a potvrďte znovu. | The days not downloaded have changed in the meantime. Check the period shown now and confirm again. |
| `bank_match_changed` | the match, the invoice's status or what it still expects is no longer as shown | Návrh se mezitím změnil, takže se nic nepotvrdilo. Zkontrolujte ho a potvrďte znovu. | The suggestion has changed in the meantime, so nothing was confirmed. Check it and confirm again. |
| `bank_movement_assigned` | confirming, rejecting or hiding a linked payment | Tato platba už patří k faktuře. | This payment already belongs to an invoice. |
| `bank_movement_not_incoming` | confirming or hiding an outgoing movement | Tohle není příchozí platba. | This is not an incoming payment. |
| `bank_movement_other_currency` | confirming a payment for an invoice in another currency | Platba je v jiné měně než faktura, proto ji k ní nelze přiřadit. Fakturu označte jako uhrazenou ručně. | The payment is in another currency than the invoice, so it cannot be assigned to it. Mark the invoice paid by hand. |
| `bank_movement_reversed` | confirming a reversed payment | Banka tuto platbu vrátila, proto ji nelze přiřadit. | The bank reversed this payment, so it cannot be assigned. |
| `bank_movement_dismissed` | confirming a hidden payment | Tato platba je skrytá. Nejprve ji vraťte. | This payment is hidden. Bring it back first. |

`invoice_not_payable` also comes back when the invoice is a draft, cancelled or a
credit note. The CLI prints the code with its English message. A test in the
desktop crate (`every_bank_error_code_is_worded`) fails if a code has no Czech
wording.

## What AI clients see

The MCP server ([mcp.md](mcp.md)) has no bank tool, and core refuses
`Actor::Mcp` in every function of `service::bank`. It never sees the token,
movements, counterparties, suggestions or links. It does see an invoice's status,
the date it was paid and how much is still owed (`outstanding`), the same in every
tool. Two things follow from that:

- An invoice that is `paid` and still has something outstanding had a payment the
  bank took back. The server does not say so, but an AI can infer it.
- The paid date of an invoice settled through the bank is the booking day of its
  last payment. No other booking day is shown.

## For developers

```text
begin (short transaction)     no transaction              finish (short transaction)
30 s rule, reserve time  ->   read token, GET, parse  ->  insert movements, move cursor, audit
```

| Part | Place |
| --- | --- |
| request, status mapping, parser; HTTPS client behind the feature `fio-client` | `crates/splatno-core/src/bank/` |
| matching rules (pure) | `crates/splatno-core/src/domain/payment_match.rs` |
| what counts as received and owed (pure) | `crates/splatno-core/src/domain/received.rs` |
| use cases and actor rules | `crates/splatno-core/src/service/bank.rs` (connections), `bank/download.rs` (requests), `bank/payments.rs` (matching, confirming) |
| tables and triggers | migration `0009_bank_sync.sql` |
| keychain | `crates/splatno-keychain` (CLI and desktop only) |

- Core sees two traits, `Transport` and `SecretStore`; tests use fakes, never
  the network or a real keychain. `splatno-mcp` enables neither
  `fio-client` nor `splatno-keychain`.
- Amounts are read from the JSON number text, never through `f64`.
- The Fio document shows dates in two forms: `2012-07-27+0200` in the field
  table and epoch milliseconds in the JSON example. The parser accepts both; a
  number is read as midnight in Prague [A-8].
- The document does not describe the body of an error answer, so only the
  status is used.
- One movement without an ID, date, amount or currency refuses the whole
  answer: skipping it could hide a payment.
- Never log `FioRequest::url()` or an error of `ureq`; both can contain the
  token. Never paste a real answer into an issue or a fixture.
- Never call `last`, `set-last-id`, `set-last-date` or the import endpoint.

## What must be verified with a real token

| | Assumption (not stated by Fio) | If it is wrong |
| --- | --- | --- |
| A-1 | The file name is `transactions.json`. | 404, `bank_request_refused`. |
| A-2 | A token is 64 ASCII letters or digits. The document gives only the length. | A valid token is refused at input. |
| A-3 | A period without movements is status 200 with an empty or missing list. | An error code; nothing is stored. |
| A-4 | Bookings appear at most 10 days late. | An older one is missed; mark that invoice by hand. |
| A-5 | `periods` does not move the token's `last` cursor. | Another program with the same token could miss movements. |
| A-6 | Midnight 88 days ago is never "older than 90 days", counted in days or in hours. | `bank_history_locked`. |
| A-7 | `info.iban` is always sent (the XML table marks it mandatory). | The account number and bank code are compared instead. |
| A-8 | **Check first.** A date sent as a number is midnight in Prague. | Booking days, and so "paid on", are a day off without any error. |
| A-9 | The end day of a period is included, and a period from today to today is valid (used by the check of the connection). | Today's payments come a day later (the overlap reads them); the check asks for an empty period or fails. |
| A-10 | A booked movement never changes its amount or currency. | `bank_movement_changed`, see [above](#when-the-bank-changes-a-movement). |
| A-11 | A reversal always carries the *ID pokynu* of the payment. | It is not recognised; the payment still counts as income, without a warning. |

Before a release: save a new read-only token, verify, sync, sync again after
31 seconds (it must add nothing), then compare the number and sum of incoming
payments, and the booking day of a few of them (A-8), with internet banking. Do this on each system you use, because the
keychains were not tested either. Report only pass or fail and the error code,
never the answer itself.

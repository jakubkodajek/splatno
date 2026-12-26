# Bank sync (Fio)

Splatno can download the movements of a Fio account and suggest which issued
invoice each incoming payment belongs to. You confirm; the invoice becomes
paid on the day the bank booked the payment. Access is read-only: Splatno has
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
3. Press **Ověřit připojení**. This asks the bank for today only, checks that
   the token belongs to this account, and stores no movement. It counts as a
   request, so the next one must wait.
4. Press **Synchronizovat** to download the movements. Payments to confirm are
   then in **Platby**, on the dashboard and in the invoice detail.

With the CLI:

```sh
splatno bank status                      # shows the account IDs
splatno bank set-provider 1 fio          # or none, other; leaving fio deletes the token
splatno bank set-token 1 < token.txt     # one line from stdin, then delete the file
splatno bank verify 1
splatno bank sync 1                      # without an ID: every connected account
splatno bank remove-token 1
```

There is no token argument on purpose: arguments end up in the shell history
and in process lists. If you type the token in a terminal, it is visible while
you type.

## Where the token is stored

Only in the operating system's keychain, never in the database, a file, a
backup, an export, a log or an error message ([ADR-0003](adr/0003-bank-sync-and-os-keychain.md)).

| System | Store | Notes |
| --- | --- | --- |
| macOS | Keychain | Access is granted per program. The app and the CLI are two programs, so macOS may ask on the first scheduled run and again after an update. Refusing or closing the prompt gives `keychain_locked`. |
| Windows | Credential Manager | Saved for this computer only; it does not roam with the user profile. |
| Linux | Secret Service (for example GNOME Keyring or KWallet) | Without one there is no sync (`keychain_unavailable`). There is no fallback to a file. If the keyring is locked, the system asks for its password and Splatno waits for the answer, without a time limit; closing the prompt gives `keychain_locked`. |

The entry belongs to the service `cz.splatno.bank` and is named after the
IBAN and currency, not the row in the database, so a demo database cannot
delete the real token. The database only records *that* a token was saved.
After restoring a backup on another computer you must enter the token again. An
entry that no longer holds a well-formed token, for example one edited in the
system's password manager, counts as missing (`bank_token_missing`); saving the
token again replaces it.

**Odebrat token**, or choosing another provider, deletes the keychain entry.
To make the token useless everywhere, also cancel it at the bank; the Fio
document does not describe how.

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

- **First sync:** the last 90 calendar days including today (from today - 89).
- **Later:** from 10 days before the last downloaded day, never earlier than
  today - 89. The overlap catches late bookings [A-4]; the movement ID is
  unique [Fio document v1.9], so nothing is stored twice.
- **After a long pause,** days that can no longer be read are reported as a
  gap. Check those in internet banking and mark the invoices by hand.

### The 30-second rule

The bank accepts one use of a token per 30 seconds and answers 409 otherwise
[Fio 5.2, ch. 8]. Splatno waits 31 seconds between requests of one account, also
after a failed one and across the app, the CLI and the scheduler. The app shows
the remaining seconds next to the buttons. If the keychain gave no token,
nothing was sent and there is no wait.

### Movements older than 90 days

Movements younger than 90 days need no extra authorisation. For older ones the
bank answers 422 until you unlock the history: **Nastavení → API**, the lock
icon at the token; the unlock lasts 10 minutes [Fio 5.2, ch. 8]. Splatno never asks
for older days, so you should not need it. If `bank_history_locked` appears
anyway, unlock and sync again, and report it: assumption A-6 is then wrong.

## Matching payments

| Kind | In the app | Meaning | Confirm |
| --- | --- | --- | --- |
| `exact` | Sedí | variable symbol, amount and currency agree, nothing competes, not before the issue date | one click |
| `already_paid` | Už označená jako uhrazená | the same, but you marked the invoice paid by hand; confirming only links them | one click |
| `check` | Zkontrolujte | they agree, but several invoices or payments fit, or the money came before issue | second click |
| `vs_only` | Jiná částka nebo měna | only the variable symbol agrees (part payment, other currency) | second click |
| `amount_only` | Sedí jen částka | no usable variable symbol; amount and currency agree | second click |
| `manual` | Ruční výběr | you chose the invoice yourself | second click |

- Splatno never marks an invoice paid by itself. Only the desktop app can
  confirm, reject or hide.
- **A confirmation cannot be undone,** because an invoice's status only moves
  forward. That is why weaker matches need a second click.
- The dashboard offers only `exact` matches to confirm; the others are a count
  that opens **Platby**. The result of a sync counts `exact` and `already_paid`
  together, because one click confirms both, and the rest as to be checked.
- **Nepatří k faktuře** stops suggesting that invoice for the payment;
  **Skrýt** hides a payment that is not for an invoice, and **Vrátit** brings
  it back.
- Leading zeros in a variable symbol are ignored.
- If the bank reverses a payment you already confirmed, the invoice stays paid
  and the app lists it for you to check.

## Automatic download

The desktop app at start and `splatno run-due` sync every connected account
with a saved token whose last request is more than an hour old. In `run-due`
this happens after the recurring drafts and before the backup. The app does it
last, after its start-up backup, so that a keychain prompt cannot hold up the
backup; that backup therefore lacks the movements downloaded after it. Without a
connected account it does and prints nothing. A failed sync makes `run-due`
exit non-zero, except `bank_too_soon`. A scheduled run needs an unlocked
keychain; see [scheduling.md](scheduling.md#bank-sync-and-the-keychain).

## Error codes

Core returns the code; the app words it in Czech (`src/lib/i18n/cs.ts`). There
is no English catalog yet (F24), so the English column is the reference for
it. After any error nothing from that request is stored.

| Code | When | Czech | English |
| --- | --- | --- | --- |
| `bank_too_soon` | Splatno's own 30 s rule | Banka dovoluje jeden dotaz za 30 sekund. Zkuste to za chvíli. | The bank allows one request per 30 seconds. Try again in a moment. |
| `bank_busy` | 409 [Fio 5.2, ch. 8] | Token právě použil jiný program nebo jste se ptali příliš brzy. Počkejte 30 sekund. Pro Splatno si vytvořte vlastní token. | Another program has just used the token, or you asked too soon. Wait 30 seconds. Create a separate token for Splatno. |
| `bank_too_many_movements` | 413, over 50,000 movements [Fio 5.2, ch. 8] | Banka má za období víc než 50 000 pohybů a nevydá je najednou. | The bank has more than 50,000 movements for the period and will not send them at once. |
| `bank_history_locked` | 422, data older than 90 days [Fio 5.2, ch. 8] | Banka chce pro pohyby starší 90 dní zvláštní povolení. V internetbankingu otevřete Nastavení, API a klikněte na zámek u tokenu; povolení platí 10 minut. Pak synchronizaci zopakujte. | The bank requires extra authorisation for movements older than 90 days. In internet banking open Nastavení, API and click the lock at the token; it lasts 10 minutes. Then sync again. |
| `bank_token_rejected` | 500, token does not exist or is inactive [Fio 5.2, ch. 8] | Banka token nepřijala: neexistuje, vypršel nebo není aktivní. Nový token funguje až 5 minut po potvrzení. Pokud je token v pořádku, může jít o výpadek banky. | The bank did not accept the token: it does not exist, has expired or is not active. A new token works only 5 minutes after you confirm it. If the token is fine, the bank may have an outage. |
| `bank_request_refused` | 404, malformed request [Fio 5.2, ch. 8] | Banka dotazu nerozuměla. Jde nejspíš o chybu Splatna; nahlaste ji. | The bank did not understand the request. This is probably a bug in Splatno; please report it. |
| `bank_unavailable` | any other status, a redirect, DNS, TLS, timeout | Banka teď neodpovídá. Zkuste to později. | The bank is not responding. Try again later. |
| `bank_bad_response` | status 200, but unreadable, too large or missing a mandatory field | Banka vrátila odpověď, které Splatno nerozumí. Nic se neuložilo. | The bank sent an answer Splatno does not understand. Nothing was saved. |
| `bank_account_mismatch` | the token is for another account | Token patří k jinému účtu, než který máte v Nastavení. Nic se neuložilo. | The token belongs to a different account than the one in Settings. Nothing was saved. |
| `bank_currency_mismatch` | the currency differs | Účet v bance má jinou měnu než účet v Nastavení. | The account at the bank has a different currency than the one in Settings. |
| `bank_token_missing` | no token in this computer's keychain | Token na tomto počítači není uložený. Vložte ho v Nastavení. | No token is saved on this computer. Enter it in Settings. |
| `keychain_unavailable` | the system has no working keychain | Úložiště hesel systému není dostupné. | The system keychain is not available. |
| `keychain_locked` | the keychain is locked or refused access | Úložiště hesel systému je zamčené nebo přístup odmítlo. | The system keychain is locked or refused access. |

A badly formed token is a validation issue on the field `bank.token`
(`required` or `invalid_format`); the message never repeats the input.

Refused actions; nothing changes:

| Code | When | Czech | English |
| --- | --- | --- | --- |
| `bank_not_connected` | the account does not use Fio | Účet není napojený na banku. Napojení vyberete v Nastavení. | This account is not connected to a bank. Choose the connection in Settings. |
| `bank_provider_unavailable` | Moneta was chosen | Napojení na tuto banku Splatno zatím neumí. | Splatno cannot connect to this bank yet. |
| `bank_provider_wrong_bank` | Fio was chosen for another bank code | Fio lze vybrat jen u účtu s kódem banky 2010. | Fio can be chosen only for an account with bank code 2010. |
| `bank_account_duplicate` | the same number and currency is connected as another account | Stejný účet už je napojený. | The same account is already connected. |
| `bank_connection_changed` | the account was disconnected during a request or while the token was being saved | Napojení se mezitím změnilo. Nic se neuložilo. | The connection was changed in the meantime. Nothing was saved. |
| `bank_match_changed` | the match is no longer the one shown | Návrh se mezitím změnil, takže se nic nepotvrdilo. Zkontrolujte ho a potvrďte znovu. | The suggestion has changed in the meantime, so nothing was confirmed. Check it and confirm again. |
| `bank_movement_assigned` | confirming, rejecting or hiding a linked payment | Tato platba už patří k faktuře. | This payment already belongs to an invoice. |
| `bank_movement_not_incoming` | confirming or hiding an outgoing movement | Tohle není příchozí platba. | This is not an incoming payment. |
| `bank_movement_reversed` | confirming a reversed payment | Banka tuto platbu vrátila, proto ji nelze přiřadit. | The bank reversed this payment, so it cannot be assigned. |
| `bank_movement_dismissed` | confirming a hidden payment | Tato platba je skrytá. Nejprve ji vraťte. | This payment is hidden. Bring it back first. |

`invoice_not_payable` also comes back when the invoice is a draft, cancelled or a
credit note. The CLI prints the code with its English message. A test in the
desktop crate (`every_bank_error_code_is_worded`) fails if a code has no Czech
wording.

## What AI clients see

The MCP server ([mcp.md](mcp.md)) has no bank tool, and core refuses
`Actor::Mcp` in every function of `service::bank`. It never sees the token,
movements, counterparties, suggestions or links. It does see, as before, that
an invoice is paid and since when.

## For developers

```text
begin (short transaction)     no transaction              finish (short transaction)
30 s rule, reserve time  ->   read token, GET, parse  ->  insert movements, move cursor, audit
```

| Part | Place |
| --- | --- |
| request, status mapping, parser; HTTPS client behind the feature `fio-client` | `crates/splatno-core/src/bank/` |
| matching rules (pure) | `crates/splatno-core/src/domain/payment_match.rs` |
| use cases and actor rules | `crates/splatno-core/src/service/bank.rs` (connections), `bank/download.rs` (requests), `bank/payments.rs` (matching, confirming) |
| tables and triggers | migration `0009_bank_sync.sql` |
| keychain | `crates/splatno-keychain` (CLI and desktop only) |

- Core sees two traits, `Transport` and `SecretStore`; tests use fakes, never
  the network or a real keychain. `splatno-mcp` enables neither
  `fio-client` nor `splatno-keychain`.
- Amounts are read from the JSON number text, never through `f64`.
- The Fio document shows dates in two forms: `2012-07-27+0200` in the field
  table and epoch milliseconds in the JSON example. The parser accepts both; a
  number is read as midnight in Prague [our inference].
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
| A-6 | "Older than 90 days" counts calendar days. | `bank_history_locked`; there is one day of margin. |
| A-7 | `info.iban` is always sent (the XML table marks it mandatory). | The account number and bank code are compared instead. |

Before a release: save a new read-only token, verify, sync, sync again after
31 seconds (it must add nothing), then compare the number and sum of incoming
payments with internet banking. Do this on each system you use, because the
keychains were not tested either. Report only pass or fail and the error code,
never the answer itself.

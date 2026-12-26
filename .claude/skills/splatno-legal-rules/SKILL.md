---
name: splatno-legal-rules
description: Czech invoicing rules Splatno enforces (fields per VAT mode, numbering, dates, retention, VAT thresholds, QR Platba) with their legal sources, and how to change a rule in code. Use before touching invoice validation, VAT modes, numbering, due dates, the PDF text, QR Platba or the VAT-threshold tracker.
---

# Czech legal rules

Splatno must never issue an invoice that misses a field its VAT mode
requires, and must keep every issued invoice unchanged. These rules were
checked against the law in force on 2026-01-01 in a legal review on
2026-11-02. When you are not sure a rule is still current, say so and ask
Jakub; never invent a rule or a paragraph number.

## VAT modes (`domain/vat.rs`)

Three modes, not flags:

- **Non-payer (neplátce DPH).** VAT fields are impossible to fill: a
  non-payer who prints VAT on an invoice becomes liable to pay it
  (iDoklad, "Faktura pro neplátce DPH",
  <https://www.idoklad.cz/blog/faktura-pro-neplatce-dph-jak-ma-vypadat-a-na-co-si-dat-pozor>).
  The supplier DIČ is not printed on domestic invoices. "Nejsem plátce DPH"
  is printed (recommended, not mandatory).
- **Payer (plátce DPH).** The § 29 field set of the VAT act 235/2004 Sb.
  (text: Portál POHODA,
  <https://portal.pohoda.cz/dane-ucetnictvi-mzdy/dph/danovy-doklad/danovy-doklad-a-jeho-nalezitosti/>).
  The tax document is issued within 15 days of the taxable supply (§ 28
  odst. 8); reverse charge adds "daň odvede zákazník" (§ 29 odst. 2).
- **Identified person (identifikovaná osoba).** Charges no VAT. Domestic
  invoices use the non-payer field set; the § 29 set applies only to
  supplies to businesses in other EU states (`prints_supplier_dic`).

## Fields every invoice has

- Supplier name, registered address, IČO and the registration note
  (zápis v živnostenském rejstříku) in every mode: § 435 of the civil code
  89/2012 Sb. Issue is blocked when the profile lacks them.
- Customer name and address, description and quantity of the supply,
  issue date, invoice number, due date: required by Splatno in every mode
  (recommended for non-payers, mandatory for payers under § 29).
- Taxable supply date (DUZP) is stored always (VAT turnover is counted by
  it) but printed only on invoices with the § 29 field set: payer mode, or
  an identified person invoicing abroad. A non-payer's invoice shows nothing
  that reads as VAT (Fakturoid, "Jak správně určit DUZP",
  <https://www.fakturoid.cz/almanach/zacatky-podnikani/duzp>).

The legal-fields table lives in `domain/validation.rs` (`check_issue`),
one block per row, each with its source in a comment. Each row has one
unit test.

## Numbers, symbols, dates

- Invoice numbers are unique and gap-free per series, allocated inside the
  issue transaction; a pattern must contain a year token (`{YYYY}` or
  `{YY}`) because the counter restarts every year (`domain/numbering.rs`).
- The variable symbol is the digits of the number, at most 10 digits
  [no source — common convention for Czech bank symbols].
- Default due date: 30 days applies only between businesses and runs from
  delivery of the invoice (§ 1963 of the civil code); otherwise payment is
  due on demand (§ 1958). Splatno always prints an explicit due date.

## Flat-tax bands (dashboard tracker)

The income limits of the three flat-tax bands (§ 2a of the income tax act
586/1992 Sb.) depend on the expense category (výdajový paušál) of at least
75 % of income, so the profile stores that category (`expense_rate`,
default 60 %). For 60 %: band 1 up to 1.5 mil. CZK, bands 2 and 3 up to
2 mil. (Finanční správa,
<https://financnisprava.gov.cz/cs/dane/dane/dan-z-prijmu/pausalni-dan/informace-k-institutu-pausalni-dane-pro-rok-2025>).
The limits are tested against the previous year's income.

## Rules checked for 2027 (review of 2026-11-28)

No 2027 change touches a non-payer's invoice: VAT registration limits stay
2,000,000 / 2,536,500 CZK, flat-tax band limits stay, the new accounting act
is not in force in 2027. EET 2.0 (from 1 January 2027) records payments
taken in personal contact; an invoice paid by remote bank transfer is not
recorded (MF brochure "EET 2.0 jednoduše, moderně a přehledně",
<https://mf.gov.cz/assets/attachments/2026-09-09_Brozura-EET-2-0-jednoduse-moderne-a-prehledne.pdf>).
Re-check these before relying on them in a later year.

## Retention

Splatno keeps every issued invoice and its PDF for at least 10 years and
never deletes one. The longest period is 10 years from the end of the tax
period for a VAT payer's tax documents (§ 35 of the VAT act); for a
non-payer the basis is § 148 of the tax code 280/2009 Sb. (Fakturoid,
"Jak dlouho archivovat doklady",
<https://www.fakturoid.cz/almanach/legislativa/jak-archivovat-dokumenty>).
Electronic archives must stay readable and unchanged, so PDFs are PDF/A
with a SHA-256 in the database.

## VAT-registration thresholds (dashboard tracker)

Turnover is counted per **calendar year** by date of supply, without
exempt supplies and supplies with place of supply abroad (§ 4a of the VAT
act). Above 2,000,000 CZK in a year the supplier becomes a payer from
1 January of the next year; above 2,536,500 CZK within a year, from the
next day (iDoklad, link above). Not a rolling 12 months: the spec's first
version said so and was wrong.

## QR Platba (SPAYD)

- QR Platba is CZK-only; an EUR invoice gets no QR code (or a different
  standard, to be decided).
- The payload is the Short Payment Descriptor (SPAYD) format of the Czech
  Banking Association (ČBA standard, January 2021,
  <https://cbaonline.cz/upload/1408-standard-qr-kody-leden-2021.pdf>).
  `*` separates fields, so free text (message, names) must never carry a
  raw `*`; follow the standard's rules for allowed characters and
  lengths. Read it before changing the builder, and test every string
  against a golden file.
- Account: IBAN from the profile's bank account, validated (mod-97 for
  IBAN, the Czech mod-11 check for the domestic number).

## Exchange rates (later, EUR invoices)

The rate for VAT purposes is the rate valid on the date of the taxable
supply, not the issue date. Store the rate, its date and its source on the
invoice.

## Changing a rule

1. Find the source (law text, a reputable Czech guide) and put it in the
   doc comment next to the code. Mark anything without a source as
   `[no source — common convention]` or ask Jakub.
2. Change `check_issue` / `check_draft` and add or update the unit test
   for that row.
3. If the rule changes what is printed, change the PDF template and its
   golden text in the same PR.
4. A rule never relaxes for already issued invoices: they keep what they
   were issued with.
5. The owner's own situation decides priorities, not which rules are
   enforced.

Then run the `splatno-verify` skill.

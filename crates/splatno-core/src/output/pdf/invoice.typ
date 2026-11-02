// Splatno invoice template.
//
// All data arrives as JSON in `sys.inputs.data` (see `view.rs` for the
// fields) and the QR Platba code as SVG text in `sys.inputs.qr`. Every value
// is already formatted for the invoice language; this file only lays it out.
// Values are inserted as plain text, never evaluated as markup.

#let data = json(bytes(sys.inputs.data))
#let qr-svg = sys.inputs.at("qr", default: none)

// --- Labels ---------------------------------------------------------------

#let labels = (
  cs: (
    invoice: "Faktura",
    tax-document: "Faktura – daňový doklad",
    preview: "NÁHLED – neplatný doklad",
    number: "Číslo",
    supplier: "Dodavatel",
    customer: "Odběratel",
    ico: "IČO",
    dic: "DIČ",
    non-payer: "Nejsem plátce DPH.",
    issue-date: "Datum vystavení",
    supply-date: "Datum zdanitelného plnění",
    due-date: "Datum splatnosti",
    payment: "Platba",
    payment-method: "Bankovním převodem",
    account: "Číslo účtu",
    iban: "IBAN",
    vs: "Variabilní symbol",
    description: "Popis",
    quantity: "Množství",
    unit-price: "Cena za jedn.",
    vat-rate: "Sazba DPH",
    line-total: "Celkem",
    line-total-base: "Základ",
    vat-summary: "Rekapitulace DPH",
    base: "Základ",
    vat: "DPH",
    total-with-vat: "Celkem s DPH",
    to-pay: "Celkem k úhradě",
    qr: "QR Platba",
    email: "E-mail",
    phone: "Telefon",
  ),
  en: (
    invoice: "Invoice",
    tax-document: "Invoice – tax document",
    preview: "PREVIEW – not a valid document",
    number: "Number",
    supplier: "Supplier",
    customer: "Customer",
    ico: "Company ID",
    dic: "VAT ID",
    non-payer: "Not a VAT payer.",
    issue-date: "Issue date",
    supply-date: "Date of taxable supply",
    due-date: "Due date",
    payment: "Payment",
    payment-method: "Bank transfer",
    account: "Account number",
    iban: "IBAN",
    vs: "Variable symbol",
    description: "Description",
    quantity: "Quantity",
    unit-price: "Unit price",
    vat-rate: "VAT rate",
    line-total: "Total",
    line-total-base: "Base",
    vat-summary: "VAT summary",
    base: "Base",
    vat: "VAT",
    total-with-vat: "Total incl. VAT",
    to-pay: "Total to pay",
    qr: "QR payment",
    email: "E-mail",
    phone: "Phone",
  ),
)
#let t = labels.at(data.lang)

// --- Page and text --------------------------------------------------------

#let accent = rgb("#1F4ED8")
#let muted = rgb("#5F6368")
#let rule = rgb("#D9DCE1")

#let title = if data.shows_vat { t.tax-document } else { t.invoice }

#set document(
  title: if data.number == "" { title } else { title + " " + data.number },
  author: data.supplier.name,
)
#set page(
  paper: "a4",
  margin: (x: 18mm, top: 16mm, bottom: 18mm),
  background: if data.preview {
    rotate(-35deg, text(64pt, fill: rgb("#E8EAED"), weight: "bold", t.preview))
  },
)
#set text(font: "Inter", size: 9.5pt, lang: data.lang, number-width: "tabular")
#set par(leading: 0.55em)

// --- Helpers --------------------------------------------------------------

#let caption(body) = text(size: 7.5pt, fill: muted, weight: "bold", upper(body))

// One "label: value" row, skipped when the value is empty.
#let field(label, value) = if value != "" {
  grid(columns: (auto, 1fr), column-gutter: 6pt, text(fill: muted, label + ":"), value)
}

#let party(heading, p, is-supplier: false) = block(width: 100%)[
  #caption(heading)
  #v(2pt)
  #text(size: 11pt, weight: "bold", p.name) \
  #for line in p.address_lines [#line \ ]
  #v(4pt)
  #field(t.ico, p.ico)
  #field(t.dic, p.dic)
  #if is-supplier and data.vat_mode == "non_payer" [#t.non-payer \ ]
  #if p.registration_note != "" {
    v(2pt)
    text(size: 8pt, fill: muted, p.registration_note)
  }
  #field(t.email, p.email)
  #field(t.phone, p.phone)
]

// --- Header ---------------------------------------------------------------

#grid(
  columns: (1fr, auto),
  align: (left + bottom, right + bottom),
  text(size: 20pt, weight: "bold", fill: accent, title),
  if data.number != "" {
    text(size: 13pt)[#text(fill: muted, t.number + " ") #text(weight: "bold", data.number)]
  },
)
#v(4pt)
#line(length: 100%, stroke: 0.6pt + rule)
#v(8pt)

// --- Parties --------------------------------------------------------------

#grid(
  columns: (1fr, 1fr),
  column-gutter: 16pt,
  party(t.supplier, data.supplier, is-supplier: true),
  party(t.customer, data.customer),
)

#v(12pt)

// --- Dates and payment ----------------------------------------------------

#block(
  width: 100%,
  inset: 10pt,
  radius: 4pt,
  fill: rgb("#F4F5F7"),
  grid(
    columns: (1fr, 1fr),
    column-gutter: 16pt,
    [
      #field(t.issue-date, data.issue_date)
      #field(t.supply-date, data.taxable_supply_date)
      #field(t.due-date, data.due_date)
    ],
    [
      #field(t.payment, t.payment-method)
      #field(t.account, data.payment.account)
      #field(t.iban, data.payment.iban)
      #field(t.vs, data.variable_symbol)
    ],
  ),
)

#v(12pt)

// --- Lines ----------------------------------------------------------------

#let head(body) = text(size: 8pt, fill: muted, weight: "bold", body)

#if data.shows_vat {
  table(
    columns: (1fr, auto, auto, auto, auto, auto),
    align: (left, right, left, right, right, right),
    stroke: (x, y) => if y == 0 { (bottom: 0.6pt + rule) } else { (bottom: 0.3pt + rule) },
    inset: (x: 5pt, y: 6pt),
    table.header(
      head(t.description), head(t.quantity), [], head(t.unit-price), head(t.vat-rate),
      head(t.line-total-base),
    ),
    ..data.lines.map(l => (l.description, l.quantity, l.unit, l.unit_price, l.vat_rate, l.total)).flatten(),
  )
} else {
  table(
    columns: (1fr, auto, auto, auto, auto),
    align: (left, right, left, right, right),
    stroke: (x, y) => if y == 0 { (bottom: 0.6pt + rule) } else { (bottom: 0.3pt + rule) },
    inset: (x: 5pt, y: 6pt),
    table.header(
      head(t.description), head(t.quantity), [], head(t.unit-price), head(t.line-total),
    ),
    ..data.lines.map(l => (l.description, l.quantity, l.unit, l.unit_price, l.total)).flatten(),
  )
}

// --- VAT summary (payers only) -------------------------------------------

#if data.shows_vat {
  v(8pt)
  align(right, block(width: 60%)[
    #caption(t.vat-summary)
    #table(
      columns: (1fr, auto, auto, auto),
      align: right,
      stroke: (x, y) => if y == 0 { (bottom: 0.6pt + rule) } else { none },
      inset: (x: 5pt, y: 4pt),
      table.header(head(t.vat-rate), head(t.base), head(t.vat), head(t.total-with-vat)),
      ..data.vat_summary.map(r => (r.rate, r.base, r.vat, r.total)).flatten(),
    )
  ])
}

// --- Total and QR ---------------------------------------------------------

#v(12pt)
#grid(
  columns: (1fr, auto),
  column-gutter: 16pt,
  align: (left + top, right + top),
  [
    #if data.note != "" {
      text(fill: muted, data.note)
    }
  ],
  [
    #if data.shows_vat [
      #field(t.base, data.total_base)
      #field(t.vat, data.total_vat)
      #v(4pt)
    ]
    #block(
      inset: 10pt,
      radius: 4pt,
      stroke: 1pt + accent,
      align(right)[
        #text(fill: muted, t.to-pay) \
        #text(size: 16pt, weight: "bold", data.total)
      ],
    )
    #if qr-svg != none {
      v(8pt)
      align(right, box(width: 32mm)[
        #image(bytes(qr-svg), format: "svg", width: 32mm)
        #align(center, text(size: 7.5pt, fill: muted, t.qr))
      ])
    }
  ],
)

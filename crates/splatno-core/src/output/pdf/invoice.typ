// Splatno invoice template.
//
// All data arrives as JSON in `sys.inputs.data` (see `view.rs` for the
// fields) and the QR Platba code as SVG text in `sys.inputs.qr`. Every value
// is already formatted for the invoice language; this file only lays it out.
// Values are inserted as plain text, never evaluated as markup.
//
// The look comes from `sys.inputs.design` (JSON of `DesignView`: layout,
// font, colours, corner radius, logo format and height, tagline, footer) and
// the logo bytes from `sys.inputs.logo`. A layout may move and colour
// things, but every layout prints the same sections below; only the header
// and the box styles differ.

#let data = json(bytes(sys.inputs.data))
#let design = json(bytes(sys.inputs.design))
#let qr-svg = sys.inputs.at("qr", default: none)
#let logo-bytes = sys.inputs.at("logo", default: none)
#let layout = design.layout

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

#let accent = rgb(design.colors.accent)
#let on-accent = rgb(design.colors.on_accent)
#let ink = rgb(design.colors.text)
#let muted = rgb(design.colors.muted)
#let rule = rgb(design.colors.rule)
#let panel = rgb(design.colors.panel)
#let radius = design.radius_mm * 1mm
#let margin-x = 18mm
#let margin-top = 16mm

#let title = if data.shows_vat { t.tax-document } else { t.invoice }

// The logo keeps its height unless that would make it wider than
// `logo-max-width`; then it is scaled down to that width, so a very wide
// image can never push the title and the number into each other.
#let logo-max-width = 60mm
#let logo = if logo-bytes != none and design.logo_format != none {
  context {
    let tall = image(logo-bytes, format: design.logo_format, height: design.logo_height_mm * 1mm)
    if measure(tall).width > logo-max-width {
      image(logo-bytes, format: design.logo_format, width: logo-max-width)
    } else {
      tall
    }
  }
}

#set document(
  title: if data.number == "" { title } else { title + " " + data.number },
  author: data.supplier.name,
)
#set page(
  paper: "a4",
  margin: (x: margin-x, top: margin-top, bottom: 18mm),
  background: {
    if layout == "stripe" {
      place(left + top, rect(width: 7mm, height: 100%, fill: accent))
    }
    if data.preview {
      place(center + horizon, rotate(-35deg, text(64pt, fill: rgb("#E8EAED"), weight: "bold", t.preview)))
    }
  },
)
#set text(font: (design.font, "Inter"), size: 9.5pt, fill: ink, lang: data.lang, number-width: "tabular")
#set par(leading: 0.55em)

// --- Helpers --------------------------------------------------------------

#let caption(body) = text(size: 7.5pt, fill: muted, weight: "bold", upper(body))

// Width of the text area and of one of the two party columns (A4 is 210 mm).
#let content-width = 210mm - 2 * margin-x
#let party-width = (content-width - 16pt) / 2
// Widest unit column; a longer unit wraps instead of squeezing the others.
#let unit-max-width = 25mm

// A line only breaks between words, so one long word (an e-mail address, a
// file name) would run off the page and over the amounts. A word wider than
// `width` is broken into lines that fit; all other text stays byte for byte
// what the invoice holds. Plain line breaks, not zero-width spaces, so text
// copied from the PDF has no invisible characters.
//
// Issuing renders while it holds the database's write lock, so this must be
// cheap for the longest texts a draft may hold. Measuring after every letter
// is not. A row holds about as many letters as the one before it, so the
// search for its end starts there, in steps that double, and then halves the
// interval found: a few measurements per row.
// Needs a known context (`measure`).
#let long-word = regex("\\S{16,}")
#let fit(body, width) = body.replace(long-word, m => {
  if measure(m.text).width <= width { return m.text }
  let letters = m.text.clusters()
  let rows = ()
  let start = 0
  let guess = calc.max(1, int(letters.len() * (width / measure(m.text).width)))
  while start < letters.len() {
    let left = letters.len() - start
    let fits(count) = measure(letters.slice(start, count: count).join()).width <= width
    // `good` letters fit (one always goes on the row), `bad` ones do not.
    let good = 1
    let bad = left + 1
    let step = 1
    let try = calc.min(guess, left)
    while bad - good > 1 {
      if try <= good or try >= bad { try = calc.quo(good + bad, 2) }
      if fits(try) {
        good = try
        try += step
      } else {
        bad = try
        try -= step
      }
      step *= 2
    }
    rows.push(letters.slice(start, count: good).join())
    start += good
    guess = good
  }
  rows.join("\n")
})

// `fit` for text that fills its cell, whatever the cell's width is
// (`std.layout`, because `layout` here is the design's layout name).
#let fill-cell(body) = if body.contains(long-word) {
  std.layout(size => fit(body, size.width))
} else { body }

#let unit-cell(unit) = context {
  if measure(unit).width > unit-max-width {
    block(width: unit-max-width, fit(unit, unit-max-width))
  } else { unit }
}

// One "label: value" row, skipped when the value is empty.
#let field(label, value) = if value != "" {
  grid(columns: (auto, 1fr), column-gutter: 6pt, text(fill: muted, label + ":"), fill-cell(value))
}

#let party(heading, p, is-supplier: false) = block(width: 100%)[
  #caption(heading)
  #v(2pt)
  #text(size: 11pt, weight: "bold", context fit(p.name, party-width)) \
  #for line in p.address_lines [#context fit(line, party-width) \ ]
  #v(4pt)
  #field(t.ico, p.ico)
  #field(t.dic, p.dic)
  #if is-supplier and data.vat_mode == "non_payer" [#t.non-payer \ ]
  #if p.registration_note != "" {
    v(2pt)
    text(size: 8pt, fill: muted, context fit(p.registration_note, party-width))
  }
  #field(t.email, p.email)
  #field(t.phone, p.phone)
]

// --- Header ---------------------------------------------------------------

#let number-text(fill-label, fill-number) = if data.number != "" {
  text(size: 13pt)[#text(fill: fill-label, t.number + " ") #text(weight: "bold", fill: fill-number, data.number)]
}

#let tagline(fill) = if design.tagline != "" {
  v(3pt)
  text(size: 9pt, fill: fill, context fit(design.tagline, content-width))
}

// Title row: optional logo, the title, the number on the right.
#let title-row(title-fill, label-fill, number-fill, size: 20pt) = grid(
  columns: if logo != none { (auto, 1fr, auto) } else { (1fr, auto) },
  column-gutter: 10pt,
  align: if logo != none { (left + horizon, left + bottom, right + bottom) } else { (left + bottom, right + bottom) },
  ..if logo != none { (logo,) } else { () },
  text(size: size, weight: "bold", fill: title-fill, title),
  number-text(label-fill, number-fill),
)

#if layout == "band" {
  // Full-bleed coloured band: negative padding cancels the page margins.
  pad(left: -margin-x, right: -margin-x, top: -margin-top, block(
    width: 100%,
    fill: accent,
    inset: (x: margin-x, top: margin-top, bottom: 10pt),
    [
      #title-row(on-accent, on-accent, on-accent)
      #tagline(on-accent)
    ],
  ))
  v(10pt)
} else if layout == "minimal" {
  title-row(ink, muted, ink, size: 24pt)
  tagline(muted)
  v(14pt)
} else {
  // classic and stripe
  title-row(if layout == "stripe" { ink } else { accent }, muted, ink)
  tagline(muted)
  v(4pt)
  line(length: 100%, stroke: 0.6pt + if layout == "stripe" { accent } else { rule })
  v(8pt)
}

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
  inset: if layout == "minimal" { (x: 0pt, y: 10pt) } else { 10pt },
  radius: radius,
  fill: if layout == "minimal" { none } else { panel },
  stroke: if layout == "minimal" { (top: 0.6pt + rule, bottom: 0.6pt + rule) } else { none },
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
    ..data.lines.map(l => (fill-cell(l.description), l.quantity, unit-cell(l.unit), l.unit_price, l.vat_rate, l.total)).flatten(),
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
    ..data.lines.map(l => (fill-cell(l.description), l.quantity, unit-cell(l.unit), l.unit_price, l.total)).flatten(),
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

// The total and its QR code stay together: the code alone on the next page
// would not say what it pays.

#v(12pt)
#grid(
  columns: (1fr, auto),
  column-gutter: 16pt,
  align: (left + top, right + top),
  [
    #if data.note != "" {
      text(fill: muted, fill-cell(data.note))
    }
  ],
  block(breakable: false)[
    #if data.shows_vat {
      // Not `field`: its `1fr` would take the whole page width and leave
      // the note no column of its own.
      grid(
        columns: 2,
        column-gutter: 6pt,
        row-gutter: 8pt,
        text(fill: muted, t.base + ":"), data.total_base,
        text(fill: muted, t.vat + ":"), data.total_vat,
      )
      v(4pt)
    }
    #if layout == "band" {
      block(
        inset: 10pt,
        radius: radius,
        fill: accent,
        align(right)[
          #text(fill: on-accent, t.to-pay) \
          #text(size: 16pt, weight: "bold", fill: on-accent, data.total)
        ],
      )
    } else if layout == "minimal" {
      align(right)[
        #text(fill: muted, t.to-pay) \
        #text(size: 22pt, weight: "bold", fill: accent, data.total)
      ]
    } else {
      block(
        inset: 10pt,
        radius: radius,
        stroke: 1pt + accent,
        align(right)[
          #text(fill: muted, t.to-pay) \
          #text(size: 16pt, weight: "bold", data.total)
        ],
      )
    }
    #if qr-svg != none {
      v(8pt)
      align(right, box(width: 32mm)[
        #image(bytes(qr-svg), format: "svg", width: 32mm)
        #align(center, text(size: 7.5pt, fill: muted, t.qr))
      ])
    }
  ],
)

// --- Footer text from the design -------------------------------------------

#if design.footer != "" {
  v(1fr)
  line(length: 100%, stroke: 0.4pt + rule)
  v(4pt)
  align(center, text(size: 8.5pt, fill: muted, context fit(design.footer, content-width)))
}

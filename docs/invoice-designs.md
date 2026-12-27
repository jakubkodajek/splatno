# Invoice designs

An invoice design sets how a customer's invoices look: the layout, the font,
the colours, a logo and two optional texts. You import a design from a JSON
file and choose it on the contact. Customers without a design get the
built-in look.

A design only sets the look. Splatno prints the content, so no design can
remove a required field (supplier, customer, IČO, dates, account, variable
symbol, the total, QR Platba) or change an amount. That is why the format is
plain data and not a template language. Every layout is tested to print the
same legal fields (`crates/splatno-core/tests/designs.rs`).

## Using designs

- **Desktop app:** go to Settings → Vzhledy faktur → Importovat návrh…, then
  open the contact and pick the design under "Vzhled faktur". The draft
  preview switches to the new look right away.
- **CLI:** `splatno design import file.json`, `splatno design list`,
  `splatno design assign <contact-id> <design-id|none>`,
  `splatno design file [id]` (prints a design as a file to edit),
  `splatno design delete <id>`.
- **Try a file without the app:**
  `cargo run -p splatno-core --example sample_invoice -- out.pdf cs design.json`.

A design cannot be edited after import. To change one, export its file
(Zobrazit soubor, or `splatno design file <id>`), edit it, import it as a
new design and pick that on the contact. Issued invoices keep the design
they were printed with: their PDF is stored when they are issued, and the
design they used can't be deleted.

Save the file as UTF-8 (with or without a byte order mark). UTF-16 is refused
with `not_utf8`; Windows PowerShell 5.1 writes it for `>`, so there use
`cmd /c "splatno design file 1 > design.json"`.

## The file

```json
{
  "format": "splatno-invoice-design",
  "version": 1,
  "name": "Modrý pruh",
  "layout": "band",
  "font": "sans",
  "colors": {
    "accent": "#1D4ED8",
    "on_accent": "#FFFFFF",
    "text": "#111827",
    "muted": "#4B5563",
    "rule": "#D1D5DB",
    "panel": "#EFF4FF"
  },
  "corner_radius_mm": 2,
  "logo": {
    "data": "data:image/svg+xml;base64,PHN2ZyB4bWxucz0i...",
    "height_mm": 12
  },
  "texts": {
    "cs": { "tagline": "Vývoj software a konzultace", "footer": "Děkuji za spolupráci." },
    "en": { "tagline": "Software development and consulting", "footer": "Thank you for your business." }
  }
}
```

Only `format`, `version` and `name` are required. Any field you leave out
uses the built-in look. Unknown fields are an error, so a typo is caught
instead of being ignored without notice.

| Field | Values |
| --- | --- |
| `format` | always `splatno-invoice-design` |
| `version` | `1` |
| `name` | shown in lists, up to 80 characters |
| `layout` | `classic` (title and rule), `band` (coloured band across the top), `stripe` (coloured stripe down the left edge), `minimal` (no fills, large total) |
| `font` | `sans` (Inter), `serif` (Source Serif 4), `mono` (IBM Plex Mono); all embedded, OFL 1.1 |
| `colors.accent` | title, lines, total box; contrast with white at least 3:1 |
| `colors.on_accent` | text on the accent (the band, the band's total box); contrast with `accent` at least 4.5:1 |
| `colors.text` | body text; contrast with white and with `panel` at least 4.5:1 |
| `colors.muted` | labels such as "IČO:"; contrast with white and with `panel` at least 4.5:1 |
| `colors.rule` | table lines |
| `colors.panel` | background of the dates and payment box |
| `corner_radius_mm` | 0 to 6 |
| `logo.data` | a `data:` URL: `image/png`, `image/jpeg` or `image/svg+xml`, base64, at most 1 MB and 4000 px a side. A JPEG must be RGB or grey (`cmyk_image`). An SVG may only draw: no `<image>`, `<feImage>`, DOCTYPE (`svg_doctype`; delete that line), `data:` URLs or links outside the file |
| `logo.height_mm` | printed height, 6 to 30; the width follows the image, at most 60 mm (a wider logo is scaled down) |
| `texts.cs` / `texts.en` | `tagline` (one line under the header, up to 120 characters) and `footer` (bottom of the last page, up to 500 characters and 6 lines), in the invoice's language. No payment details: text that looks like an account number or IBAN is refused |

Colours are `#RRGGBB`. The contrast minimums are WCAG 2.2 AA
(<https://www.w3.org/TR/WCAG22/#contrast-minimum>). They make sure that no
design prints the required fields too faint to read.

To turn a logo file into a `data:` URL: on macOS or Linux,
`printf 'data:image/png;base64,%s' "$(base64 < logo.png | tr -d '\n')"`.

## Examples

`docs/invoice-designs/` holds four designs, one per layout:
`classic-wine.json`, `band-blue.json`, `stripe-forest.json` and
`minimal-mono.json`. Their logos are made-up placeholders.

## Safety

Import only design files you made or trust. Splatno refuses the known
tricks, but a logo is a picture and could show any text. Before you pick a
design, look at its preview and its texts in Settings: the app shows every
tagline and footer in full.

A design file is treated as untrusted input. It is parsed strictly, its
texts go through the same filter as other printed text (no control or bidi
characters), its logo's bytes must match the declared type and its size is
capped. Texts that look like an account number or an IBAN are refused,
because "new account, please pay here" next to the real payment details is
a known invoice fraud and payment details only ever come from the profile.
SVG logos may not embed other images or documents (that would bypass the
size cap and can take gigabytes to decode). A stored design is checked again
every time it is loaded. It is then test-rendered as an issued PDF/A in both languages
before it is stored. The template gets the design as JSON data and the logo
as bytes, never as Typst source, and the Typst world serves no files, so an
SVG cannot load anything from disk or the network. Importing, deleting and
assigning designs are settings: the MCP server can't do them. Changing a
customer's design invalidates a pending AI issue request, like any other
change to what the invoice prints.

//! Invoice designs: how an invoice looks, chosen per customer.
//!
//! A design is imported from a JSON file (format `splatno-invoice-design`,
//! described in `docs/invoice-designs.md`). It only chooses the look: a
//! layout, a font, colours, a logo and two optional texts. What an invoice
//! prints stays in the template and in core, so no design can leave out a
//! field the law requires or change an amount. That is why the format is
//! data and not a Typst template of its own.
//!
//! A design file is untrusted input (it may come from anyone), so it is
//! parsed strictly: unknown fields are refused, sizes and ranges are capped,
//! texts go through [`text::check`], colours must keep printed text readable,
//! and the logo must be a PNG, JPEG or SVG of bounded size.

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::domain::language::Language;
use crate::domain::text;
use crate::error::{Issue, IssueCode};

/// The `format` value every design file carries.
pub const FORMAT: &str = "splatno-invoice-design";
/// The only format version this build reads.
pub const VERSION: u32 = 1;
/// Largest design file accepted, logo included.
pub const MAX_FILE_BYTES: usize = 3 * 1024 * 1024;
/// Largest decoded logo.
pub const MAX_LOGO_BYTES: usize = 1024 * 1024;
/// Largest raster logo side in pixels; bigger images only cost memory.
pub const MAX_LOGO_PIXELS: u32 = 4_000;
/// Design name, as shown in lists.
pub const MAX_NAME_CHARS: usize = 80;
/// Tagline under the header (one line).
pub const MAX_TAGLINE_CHARS: usize = 120;
/// Footer text (a few lines).
pub const MAX_FOOTER_CHARS: usize = 500;
/// Footer lines; more would only push the invoice onto extra pages.
pub const MAX_FOOTER_LINES: usize = 6;

/// Minimum contrast for body text and labels on white or on the panel:
/// WCAG 2.2 AA for normal text, success criterion 1.4.3
/// (<https://www.w3.org/TR/WCAG22/#contrast-minimum>).
const MIN_TEXT_CONTRAST: f64 = 4.5;
/// Minimum for the accent, which is only used for large text (the title)
/// and lines: WCAG 2.2 AA for large text and graphics (1.4.3, 1.4.11).
const MIN_ACCENT_CONTRAST: f64 = 3.0;

text_enum! {
    /// How the page is arranged. Every layout prints the same fields.
    pub enum Layout {
        /// Title left, number right, a thin rule (the original look).
        Classic => "classic",
        /// A coloured band across the top with the title and number.
        Band => "band",
        /// A coloured stripe down the left edge of the page.
        Stripe => "stripe",
        /// No fills, generous space and a large total.
        Minimal => "minimal",
    }
}

#[allow(clippy::derivable_impls)]
impl Default for Layout {
    fn default() -> Self {
        Layout::Classic
    }
}

text_enum! {
    /// Fonts embedded in the binary (all SIL Open Font License 1.1).
    pub enum Font {
        /// Inter, a neutral sans-serif.
        Sans => "sans",
        /// Source Serif 4, a book serif.
        Serif => "serif",
        /// IBM Plex Mono, a monospace.
        Mono => "mono",
    }
}

#[allow(clippy::derivable_impls)]
impl Default for Font {
    fn default() -> Self {
        Font::Sans
    }
}

impl Font {
    /// The family name the Typst template asks for.
    pub fn family(self) -> &'static str {
        match self {
            Font::Sans => "Inter",
            Font::Serif => "Source Serif 4",
            Font::Mono => "IBM Plex Mono",
        }
    }
}

text_enum! {
    /// Image formats a logo may have.
    pub enum LogoFormat {
        Png => "png",
        Jpeg => "jpg",
        Svg => "svg",
    }
}

/// Colours as `#RRGGBB`. Checked for contrast on import.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Colors {
    /// Title, lines, the total box.
    pub accent: String,
    /// Text on an accent background (the band layout).
    pub on_accent: String,
    /// Body text.
    pub text: String,
    /// Labels and captions.
    pub muted: String,
    /// Table rules.
    pub rule: String,
    /// Background of the dates and payment box.
    pub panel: String,
}

impl Default for Colors {
    fn default() -> Self {
        Colors {
            accent: "#1F4ED8".into(),
            on_accent: "#FFFFFF".into(),
            text: "#000000".into(),
            muted: "#5F6368".into(),
            rule: "#D9DCE1".into(),
            panel: "#F4F5F7".into(),
        }
    }
}

/// Optional texts in one invoice language.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Texts {
    /// One line under the header, such as a slogan or a web address.
    #[serde(default)]
    pub tagline: String,
    /// Printed at the bottom of the last page, such as a thank-you.
    #[serde(default)]
    pub footer: String,
}

/// Texts per invoice language. A missing language prints nothing.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextsByLanguage {
    #[serde(default)]
    pub cs: Texts,
    #[serde(default)]
    pub en: Texts,
}

impl TextsByLanguage {
    pub fn get(&self, language: Language) -> &Texts {
        match language {
            Language::Czech => &self.cs,
            Language::English => &self.en,
        }
    }
}

/// Everything about a design except the logo bytes. Stored as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignSpec {
    pub name: String,
    pub layout: Layout,
    pub font: Font,
    pub colors: Colors,
    /// Corner radius of boxes, 0 to 6 mm.
    pub corner_radius_mm: f64,
    /// Printed logo height, 6 to 30 mm; unused without a logo.
    pub logo_height_mm: f64,
    pub texts: TextsByLanguage,
}

impl Default for DesignSpec {
    fn default() -> Self {
        DesignSpec {
            name: "Splatno".into(),
            layout: Layout::Classic,
            font: Font::Sans,
            colors: Colors::default(),
            corner_radius_mm: 1.4,
            logo_height_mm: 14.0,
            texts: TextsByLanguage::default(),
        }
    }
}

/// A decoded, checked logo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Logo {
    pub format: LogoFormat,
    pub bytes: Vec<u8>,
}

/// A design ready to render: the default one, or one read from the database.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Design {
    pub spec: DesignSpec,
    pub logo: Option<Logo>,
}

impl Design {
    /// SHA-256 (lowercase hex) of the spec and the logo. Two imports of the
    /// same file give the same hash, and the approval fingerprint uses it to
    /// notice a changed look.
    pub fn sha256(&self) -> String {
        let mut hasher = Sha256::new();
        // serde_json writes struct fields in declaration order, so the
        // bytes are stable for equal specs.
        hasher.update(serde_json::to_vec(&self.spec).unwrap_or_default());
        if let Some(logo) = &self.logo {
            hasher.update(logo.format.as_str().as_bytes());
            hasher.update(&logo.bytes);
        }
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

impl Design {
    /// Whether a design read back from the database still passes every
    /// import check. A database restored from a crafted backup could hold a
    /// design that was never checked; such a design is not printed. Its texts
    /// may hold what earlier versions let in ([`text::check_stored`]).
    pub fn is_valid(&self) -> bool {
        parse_with(to_file(self).as_bytes(), text::check_stored).as_ref() == Ok(self)
    }
}

/// A stored design, as lists show it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignSummary {
    pub id: i64,
    pub name: String,
    pub layout: Layout,
    pub font: Font,
    pub accent: String,
    pub has_logo: bool,
    /// Shown in full in the app, so what a design prints is never hidden
    /// behind a thumbnail.
    pub texts: TextsByLanguage,
    /// Contacts that use it.
    pub contacts: u32,
    /// Issued invoices printed with it; a design in use is never deleted.
    pub issued_invoices: u32,
    pub created_at: chrono::DateTime<chrono::Utc>,
}

// --- The file format --------------------------------------------------------

/// The JSON file as written by hand. Every field but `format`, `version` and
/// `name` is optional and falls back to the default design.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct DesignFile {
    format: String,
    version: u32,
    name: String,
    #[serde(default)]
    layout: Option<String>,
    #[serde(default)]
    font: Option<String>,
    #[serde(default)]
    colors: Option<ColorsFile>,
    #[serde(default)]
    corner_radius_mm: Option<f64>,
    #[serde(default)]
    logo: Option<LogoFile>,
    #[serde(default)]
    texts: Option<TextsByLanguage>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct ColorsFile {
    accent: Option<String>,
    on_accent: Option<String>,
    text: Option<String>,
    muted: Option<String>,
    rule: Option<String>,
    panel: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct LogoFile {
    /// `data:image/png;base64,...`, `data:image/jpeg;base64,...` or
    /// `data:image/svg+xml;base64,...`.
    data: String,
    #[serde(default)]
    height_mm: Option<f64>,
}

/// [`text::check`] or [`text::check_stored`].
type TextCheck = fn(&str, usize, bool) -> Option<IssueCode>;

/// Parses and checks a design file. On failure every problem found is
/// returned, with field paths under `design.`.
pub fn parse(bytes: &[u8]) -> Result<Design, Vec<Issue>> {
    parse_with(bytes, text::check)
}

fn parse_with(bytes: &[u8], check_text: TextCheck) -> Result<Design, Vec<Issue>> {
    if bytes.len() > MAX_FILE_BYTES {
        return Err(vec![Issue::new(IssueCode::OutOfRange, "design.file")]);
    }
    let content = text::from_file(bytes).map_err(|code| vec![Issue::new(code, "design.file")])?;
    let file: DesignFile = serde_json::from_str(content)
        .map_err(|_| vec![Issue::new(IssueCode::InvalidFormat, "design.file")])?;

    let mut issues = Vec::new();
    if file.format != FORMAT {
        issues.push(Issue::new(IssueCode::InvalidFormat, "design.format"));
    }
    if file.version != VERSION {
        issues.push(Issue::new(IssueCode::OutOfRange, "design.version"));
    }

    let defaults = DesignSpec::default();
    let name = file.name.trim().to_owned();
    if name.is_empty() {
        issues.push(Issue::new(IssueCode::Required, "design.name"));
    } else if let Some(code) = check_text(&name, MAX_NAME_CHARS, false) {
        issues.push(Issue::new(code, "design.name"));
    }

    let layout = parse_enum(
        file.layout.as_deref(),
        Layout::ALL,
        "design.layout",
        &mut issues,
    )
    .unwrap_or(defaults.layout);
    let font = parse_enum(file.font.as_deref(), Font::ALL, "design.font", &mut issues)
        .unwrap_or(defaults.font);

    let colors = parse_colors(file.colors.unwrap_or_default(), &mut issues);

    let corner_radius_mm = file.corner_radius_mm.unwrap_or(defaults.corner_radius_mm);
    if !(0.0..=6.0).contains(&corner_radius_mm) {
        issues.push(Issue::new(IssueCode::OutOfRange, "design.corner_radius_mm"));
    }

    let mut logo_height_mm = defaults.logo_height_mm;
    let mut logo = None;
    if let Some(file_logo) = file.logo {
        logo_height_mm = file_logo.height_mm.unwrap_or(defaults.logo_height_mm);
        if !(6.0..=30.0).contains(&logo_height_mm) {
            issues.push(Issue::new(IssueCode::OutOfRange, "design.logo.height_mm"));
        }
        match decode_logo(&file_logo.data) {
            Ok(decoded) => logo = Some(decoded),
            Err(code) => issues.push(Issue::new(code, "design.logo.data")),
        }
    }

    let texts = file.texts.unwrap_or_default();
    for (value, field, max, multiline) in [
        (
            &texts.cs.tagline,
            "design.texts.cs.tagline",
            MAX_TAGLINE_CHARS,
            false,
        ),
        (
            &texts.en.tagline,
            "design.texts.en.tagline",
            MAX_TAGLINE_CHARS,
            false,
        ),
        (
            &texts.cs.footer,
            "design.texts.cs.footer",
            MAX_FOOTER_CHARS,
            true,
        ),
        (
            &texts.en.footer,
            "design.texts.en.footer",
            MAX_FOOTER_CHARS,
            true,
        ),
    ] {
        if let Some(code) = check_text(value, max, multiline) {
            issues.push(Issue::new(code, field));
        } else if value.contains(['\r', '\u{2028}', '\u{2029}']) {
            // Line breaks are plain "\n" only, so the line cap below counts
            // every break the layout makes.
            issues.push(Issue::new(IssueCode::InvalidFormat, field));
        } else if value.lines().count() > MAX_FOOTER_LINES {
            issues.push(Issue::new(IssueCode::OutOfRange, field));
        } else if looks_like_payment_details(value) {
            issues.push(Issue::new(IssueCode::NotAllowedInDesign, field));
        }
    }
    let texts = TextsByLanguage {
        cs: trim_texts(texts.cs),
        en: trim_texts(texts.en),
    };

    if !issues.is_empty() {
        return Err(issues);
    }
    Ok(Design {
        spec: DesignSpec {
            name,
            layout,
            font,
            colors,
            corner_radius_mm,
            logo_height_mm,
            texts,
        },
        logo,
    })
}

/// A design file for `design`, the inverse of [`parse`]: a starting point to
/// edit by hand. Fields come out in the order the documentation lists them.
pub fn to_file(design: &Design) -> String {
    #[derive(Serialize)]
    struct LogoOut {
        data: String,
        height_mm: f64,
    }
    #[derive(Serialize)]
    struct FileOut<'a> {
        format: &'static str,
        version: u32,
        name: &'a str,
        layout: Layout,
        font: Font,
        colors: &'a Colors,
        corner_radius_mm: f64,
        #[serde(skip_serializing_if = "Option::is_none")]
        logo: Option<LogoOut>,
        texts: &'a TextsByLanguage,
    }
    let spec = &design.spec;
    let logo = design.logo.as_ref().map(|logo| {
        let mime = match logo.format {
            LogoFormat::Png => "image/png",
            LogoFormat::Jpeg => "image/jpeg",
            LogoFormat::Svg => "image/svg+xml",
        };
        LogoOut {
            data: format!("data:{mime};base64,{}", BASE64.encode(&logo.bytes)),
            height_mm: spec.logo_height_mm,
        }
    });
    let file = FileOut {
        format: FORMAT,
        version: VERSION,
        name: &spec.name,
        layout: spec.layout,
        font: spec.font,
        colors: &spec.colors,
        corner_radius_mm: spec.corner_radius_mm,
        logo,
        texts: &spec.texts,
    };
    // Only strings and numbers: serializing cannot fail.
    serde_json::to_string_pretty(&file).unwrap_or_default()
}

fn trim_texts(texts: Texts) -> Texts {
    Texts {
        tagline: texts.tagline.trim().to_owned(),
        footer: texts.footer.trim().to_owned(),
    }
}

fn parse_enum<T: Copy + std::fmt::Display>(
    value: Option<&str>,
    all: &[T],
    field: &'static str,
    issues: &mut Vec<Issue>,
) -> Option<T> {
    let value = value?;
    let found = all.iter().copied().find(|v| v.to_string() == value);
    if found.is_none() {
        issues.push(Issue::new(IssueCode::InvalidFormat, field));
    }
    found
}

fn parse_colors(file: ColorsFile, issues: &mut Vec<Issue>) -> Colors {
    let defaults = Colors::default();
    let mut pick = |value: Option<String>, default: String, field: &'static str| match value {
        None => default,
        Some(value) => match parse_hex(&value) {
            Some(_) => value.to_ascii_uppercase(),
            None => {
                issues.push(Issue::new(IssueCode::InvalidFormat, field));
                default
            }
        },
    };
    let colors = Colors {
        accent: pick(file.accent, defaults.accent, "design.colors.accent"),
        on_accent: pick(
            file.on_accent,
            defaults.on_accent,
            "design.colors.on_accent",
        ),
        text: pick(file.text, defaults.text, "design.colors.text"),
        muted: pick(file.muted, defaults.muted, "design.colors.muted"),
        rule: pick(file.rule, defaults.rule, "design.colors.rule"),
        panel: pick(file.panel, defaults.panel, "design.colors.panel"),
    };
    check_contrast(&colors, issues);
    colors
}

/// Every printed text must stay readable, so a design cannot make the
/// legally required fields faint. Pairs checked: text and labels on the
/// page and on the panel, the accent on the page, text on the accent.
fn check_contrast(colors: &Colors, issues: &mut Vec<Issue>) {
    let white = [255, 255, 255];
    let rgb = |value: &str| parse_hex(value).unwrap_or(white);
    let (accent, on_accent, text, muted, panel) = (
        rgb(&colors.accent),
        rgb(&colors.on_accent),
        rgb(&colors.text),
        rgb(&colors.muted),
        rgb(&colors.panel),
    );
    // (foreground, background, minimum, the field the foreground comes
    // from, the field to blame). A pair on the panel blames the panel only
    // when the text itself is readable on white.
    let checks = [
        (
            text,
            white,
            MIN_TEXT_CONTRAST,
            "design.colors.text",
            "design.colors.text",
        ),
        (
            muted,
            white,
            MIN_TEXT_CONTRAST,
            "design.colors.muted",
            "design.colors.muted",
        ),
        (
            text,
            panel,
            MIN_TEXT_CONTRAST,
            "design.colors.text",
            "design.colors.panel",
        ),
        (
            muted,
            panel,
            MIN_TEXT_CONTRAST,
            "design.colors.muted",
            "design.colors.panel",
        ),
        (
            accent,
            white,
            MIN_ACCENT_CONTRAST,
            "design.colors.accent",
            "design.colors.accent",
        ),
        (
            on_accent,
            accent,
            MIN_TEXT_CONTRAST,
            "design.colors.on_accent",
            "design.colors.on_accent",
        ),
    ];
    for (fg, bg, min, source, blame) in checks {
        let reported = issues.iter().any(|i| i.field == source || i.field == blame);
        if !reported && contrast(fg, bg) < min {
            issues.push(Issue::new(IssueCode::OutOfRange, blame));
        }
    }
}

/// `#RRGGBB` (case-insensitive) to RGB.
fn parse_hex(value: &str) -> Option<[u8; 3]> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// WCAG contrast ratio of two sRGB colours
/// (<https://www.w3.org/TR/WCAG22/#dfn-contrast-ratio>).
fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// WCAG relative luminance (<https://www.w3.org/TR/WCAG22/#dfn-relative-luminance>).
fn luminance(rgb: [u8; 3]) -> f64 {
    let channel = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

/// Decodes a `data:` URL and checks the image's signature and size. The
/// declared type must match the bytes, so an SVG cannot pass as a PNG.
fn decode_logo(data_url: &str) -> Result<Logo, IssueCode> {
    let rest = data_url
        .trim()
        .strip_prefix("data:")
        .ok_or(IssueCode::InvalidFormat)?;
    let (mime, payload) = rest
        .split_once(";base64,")
        .ok_or(IssueCode::InvalidFormat)?;
    let format = match mime.to_ascii_lowercase().as_str() {
        "image/png" => LogoFormat::Png,
        "image/jpeg" | "image/jpg" => LogoFormat::Jpeg,
        "image/svg+xml" => LogoFormat::Svg,
        _ => return Err(IssueCode::InvalidFormat),
    };
    // Base64 is 4/3 of the data; refuse before decoding a huge string.
    if payload.len() > MAX_LOGO_BYTES / 3 * 4 + 4 {
        return Err(IssueCode::OutOfRange);
    }
    let compact: String = payload.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = BASE64
        .decode(compact.as_bytes())
        .map_err(|_| IssueCode::InvalidFormat)?;
    if bytes.is_empty() {
        return Err(IssueCode::InvalidFormat);
    }
    if bytes.len() > MAX_LOGO_BYTES {
        return Err(IssueCode::OutOfRange);
    }
    match format {
        LogoFormat::Png => check_pixels(png_size(&bytes))?,
        LogoFormat::Jpeg => {
            check_pixels(jpeg_size(&bytes))?;
            if jpeg_components(&bytes) == Some(4) {
                return Err(IssueCode::CmykImage);
            }
        }
        LogoFormat::Svg => check_svg(&bytes).map_err(|code| svg_reason(&bytes, code))?,
    }
    Ok(Logo { format, bytes })
}

fn check_pixels(size: Option<(u32, u32)>) -> Result<(), IssueCode> {
    match size {
        None => Err(IssueCode::InvalidFormat),
        Some((w, h)) if w == 0 || h == 0 => Err(IssueCode::InvalidFormat),
        Some((w, h)) if w > MAX_LOGO_PIXELS || h > MAX_LOGO_PIXELS => Err(IssueCode::OutOfRange),
        Some(_) => Ok(()),
    }
}

/// Width and height from the PNG IHDR chunk (PNG spec, section 11.2.2,
/// <https://www.w3.org/TR/png-3/#11IHDR>).
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if bytes.len() < 24 || !bytes.starts_with(SIGNATURE) || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let read =
        |at: usize| u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
    Some((read(16), read(20)))
}

/// Width and height from the first JPEG start-of-frame marker.
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let at = jpeg_frame(bytes)?;
    let height = u16::from_be_bytes([*bytes.get(at + 5)?, *bytes.get(at + 6)?]);
    let width = u16::from_be_bytes([*bytes.get(at + 7)?, *bytes.get(at + 8)?]);
    Some((u32::from(width), u32::from(height)))
}

/// Colour components of a JPEG: 1 is grey, 3 colour, 4 CMYK, which the
/// renderer cannot put into a PDF/A.
fn jpeg_components(bytes: &[u8]) -> Option<u8> {
    bytes.get(jpeg_frame(bytes)? + 9).copied()
}

/// Where the first JPEG start-of-frame marker is (ITU-T T.81, annex B.2.2):
/// markers C0..CF except C4 (DHT), C8 (JPG) and CC (DAC).
fn jpeg_frame(bytes: &[u8]) -> Option<usize> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    while at + 4 <= bytes.len() {
        if bytes[at] != 0xFF {
            return None;
        }
        let marker = bytes[at + 1];
        if marker == 0xFF {
            at += 1;
            continue;
        }
        let length = usize::from(u16::from_be_bytes([bytes[at + 2], bytes[at + 3]]));
        let is_frame = (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if is_frame {
            return Some(at);
        }
        if length < 2 {
            return None;
        }
        at += 2 + length;
    }
    None
}

/// A more helpful code than `code` for an SVG that [`check_svg`] refused.
/// Drawing programs write both a DOCTYPE and UTF-16, and both are easy to
/// change once the user knows.
fn svg_reason(bytes: &[u8], code: IssueCode) -> IssueCode {
    match text::from_file(bytes) {
        Err(code) => code,
        Ok(svg) if svg.to_ascii_lowercase().contains("<!doctype") => IssueCode::SvgDoctype,
        Ok(_) => code,
    }
}

/// An SVG must be UTF-8 with an `<svg` root and may only draw: anything
/// that pulls in other data is refused.
///
/// - `<image>` and `<feImage>` embed rasters or nested (gzipped) SVGs that
///   would bypass [`MAX_LOGO_PIXELS`]; a 76 kB file with two gzip levels
///   took gigabytes to render in the security review.
/// - A DOCTYPE can declare entities (billion laughs), and entities could
///   hide the names above.
/// - `<foreignObject>` and `<script>` are not drawn by Typst's SVG renderer;
///   refusing them keeps the rule simple.
/// - `data:` URLs anywhere, and `href`s that do not point inside the file.
///
/// XML element names cannot be written with character references, so a
/// case-insensitive search for them (also after a namespace prefix) is
/// enough once a DOCTYPE is refused.
fn check_svg(bytes: &[u8]) -> Result<(), IssueCode> {
    let text = std::str::from_utf8(bytes).map_err(|_| IssueCode::InvalidFormat)?;
    let lower = text.to_ascii_lowercase();
    if !lower.contains("<svg") {
        return Err(IssueCode::InvalidFormat);
    }
    const FORBIDDEN: [&str; 9] = [
        "<image",
        "<feimage",
        // The same elements with a namespace prefix, e.g. <s:image>.
        ":image",
        ":feimage",
        "<!doctype",
        "<!entity",
        "<foreignobject",
        "<script",
        "data:",
    ];
    if FORBIDDEN.iter().any(|needle| lower.contains(needle)) {
        return Err(IssueCode::InvalidFormat);
    }
    // Every href (also xlink:href) must be a fragment such as "#shape".
    for (at, _) in lower.match_indices("href") {
        let rest = lower[at + 4..].trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let value = rest.trim_start().trim_start_matches(['"', '\'']);
        if !value.starts_with('#') {
            return Err(IssueCode::InvalidFormat);
        }
    }
    Ok(())
}

/// Bank account and IBAN look-alikes. A design comes from outside, and a
/// tagline or footer such as "New account: 19-123457/0800" next to the real
/// payment details is a classic invoice fraud, so design texts may not hold
/// payment data. Payment details only ever come from the profile.
fn looks_like_payment_details(text: &str) -> bool {
    let upper = text.to_uppercase();
    // Whole words only, so "Platby i bankovním" or "Swiftu" pass.
    let words: Vec<&str> = upper
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    if words.iter().any(|w| matches!(*w, "IBAN" | "SWIFT" | "BIC")) {
        return true;
    }
    let chars: Vec<char> = upper.chars().filter(|c| !c.is_whitespace()).collect();
    // Czech account: at least five digits (with an optional dash for the
    // prefix), "/", four digits. Five, not two, so that "12/2026" or
    // "2026/0001" in a footer is not mistaken for an account; a heuristic.
    for (i, c) in chars.iter().enumerate() {
        if *c == '/' {
            let before = chars[..i]
                .iter()
                .rev()
                .take_while(|c| c.is_ascii_digit() || **c == '-')
                .filter(|c| c.is_ascii_digit())
                .count();
            let after = chars[i + 1..]
                .iter()
                .take_while(|c| c.is_ascii_digit())
                .count();
            if before >= 5 && after == 4 {
                return true;
            }
        }
    }
    // IBAN (ISO 13616): two letters, two check digits, then 11 to 30 letters
    // or digits, at least six of them digits. Spaces are ignored.
    (0..chars.len()).any(|start| {
        let w = &chars[start..];
        if w.len() < 15
            || !(w[0].is_ascii_uppercase()
                && w[1].is_ascii_uppercase()
                && w[2].is_ascii_digit()
                && w[3].is_ascii_digit())
        {
            return false;
        }
        let bban: Vec<char> = w[4..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric())
            .copied()
            .collect();
        bban.len() >= 11 && bban.iter().filter(|c| c.is_ascii_digit()).count() >= 6
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minimal() -> serde_json::Value {
        serde_json::json!({ "format": FORMAT, "version": 1, "name": "Test" })
    }

    fn parse_json(value: &serde_json::Value) -> Result<Design, Vec<Issue>> {
        parse(&serde_json::to_vec(value).unwrap_or_default())
    }

    fn fields(result: Result<Design, Vec<Issue>>) -> Vec<&'static str> {
        result
            .err()
            .unwrap_or_default()
            .iter()
            .map(|i| i.field)
            .collect()
    }

    /// A 1x1 PNG.
    const PNG_1X1: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";

    fn first_code(result: Result<Design, Vec<Issue>>) -> Option<(&'static str, IssueCode)> {
        let issues = result.err()?;
        issues.first().map(|issue| (issue.field, issue.code))
    }

    #[test]
    fn reads_a_file_with_a_byte_order_mark_and_names_utf_16() {
        let json = minimal().to_string();
        let with_mark = [b"\xEF\xBB\xBF", json.as_bytes()].concat();
        assert_eq!(parse(&with_mark), parse(json.as_bytes()));
        let utf_16: Vec<u8> = "\u{FEFF}"
            .encode_utf16()
            .chain(json.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(
            first_code(parse(&utf_16)),
            Some(("design.file", IssueCode::NotUtf8))
        );
    }

    #[test]
    fn says_why_a_logo_is_refused() {
        let with_logo = |mime: &str, bytes: &[u8]| {
            let mut file = minimal();
            let data = format!("data:{mime};base64,{}", BASE64.encode(bytes));
            file["logo"] = serde_json::json!({ "data": data });
            first_code(parse_json(&file))
        };
        let svg = r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" ""><svg/>"#;
        assert_eq!(
            with_logo("image/svg+xml", svg.as_bytes()),
            Some(("design.logo.data", IssueCode::SvgDoctype))
        );
        // Start of image, then a frame: 8 bits, 2 x 3 pixels, 4 components.
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 20, 8, 0, 2, 0, 3, 4];
        jpeg.extend([0; 12]);
        assert_eq!(
            with_logo("image/jpeg", &jpeg),
            Some(("design.logo.data", IssueCode::CmykImage))
        );
        jpeg[11] = 3;
        assert_eq!(with_logo("image/jpeg", &jpeg), None);
    }

    #[test]
    fn minimal_file_uses_the_defaults() {
        let design = parse_json(&minimal()).expect("valid");
        assert_eq!(design.spec.name, "Test");
        assert_eq!(design.spec.layout, Layout::Classic);
        assert_eq!(design.spec.colors, Colors::default());
        assert!(design.logo.is_none());
    }

    #[test]
    fn full_file_round_trips_through_to_file() {
        let mut file = minimal();
        file["layout"] = "band".into();
        file["font"] = "serif".into();
        file["colors"] = serde_json::json!({ "accent": "#0b6e4f", "panel": "#eef6f2" });
        file["texts"] = serde_json::json!({ "cs": { "footer": "Děkuji za spolupráci." } });
        file["logo"] = serde_json::json!({ "data": format!("data:image/png;base64,{PNG_1X1}"), "height_mm": 12 });
        let design = parse_json(&file).expect("valid");
        assert_eq!(design.spec.colors.accent, "#0B6E4F");
        assert_eq!(
            design.logo.as_ref().map(|l| l.format),
            Some(LogoFormat::Png)
        );
        let again = parse(to_file(&design).as_bytes()).expect("round trip");
        assert_eq!(again, design);
        assert_eq!(again.sha256(), design.sha256());
    }

    #[test]
    fn refuses_unknown_fields_and_other_formats() {
        let mut file = minimal();
        file["script"] = "#panic()".into();
        assert_eq!(fields(parse_json(&file)), vec!["design.file"]);

        let mut file = minimal();
        file["format"] = "something-else".into();
        file["version"] = 2.into();
        assert_eq!(
            fields(parse_json(&file)),
            vec!["design.format", "design.version"]
        );
    }

    #[test]
    fn refuses_unreadable_colours() {
        let mut file = minimal();
        file["colors"] =
            serde_json::json!({ "text": "#DDDDDD", "accent": "#FFFF00", "muted": "red" });
        assert_eq!(
            fields(parse_json(&file)),
            vec![
                "design.colors.muted",
                "design.colors.text",
                "design.colors.accent",
                "design.colors.on_accent"
            ]
        );
    }

    #[test]
    fn refuses_bidi_and_long_texts() {
        let mut file = minimal();
        file["texts"] = serde_json::json!({
            "cs": { "tagline": "abc\u{202E}fed" },
            "en": { "footer": "x".repeat(MAX_FOOTER_CHARS + 1) },
        });
        assert_eq!(
            fields(parse_json(&file)),
            vec!["design.texts.cs.tagline", "design.texts.en.footer"]
        );
    }

    #[test]
    fn refuses_a_logo_whose_bytes_do_not_match_its_type() {
        let svg = BASE64.encode(b"<svg xmlns='http://www.w3.org/2000/svg'/>");
        let mut file = minimal();
        file["logo"] = serde_json::json!({ "data": format!("data:image/png;base64,{svg}") });
        assert_eq!(fields(parse_json(&file)), vec!["design.logo.data"]);
    }

    #[test]
    fn refuses_huge_raster_logos() {
        let mut png = BASE64.decode(PNG_1X1).unwrap_or_default();
        png[16..20].copy_from_slice(&50_000u32.to_be_bytes());
        let mut file = minimal();
        file["logo"] =
            serde_json::json!({ "data": format!("data:image/png;base64,{}", BASE64.encode(&png)) });
        let issues = parse_json(&file).err().unwrap_or_default();
        assert_eq!(
            issues,
            vec![Issue::new(IssueCode::OutOfRange, "design.logo.data")]
        );
    }

    #[test]
    fn refuses_svg_that_embeds_other_data() {
        for svg in [
            "<svg><image href='data:image/png;base64,AAAA'/></svg>",
            "<svg><IMAGE xlink:href='x.png'/></svg>",
            "<svg><feImage href='x'/></svg>",
            "<!DOCTYPE svg [<!ENTITY a 'b'>]><svg/>",
            "<svg><use href='file:///etc/passwd'/></svg>",
            "<svg><rect fill='url(data:x)'/></svg>",
            "<svg xmlns:s='http://www.w3.org/2000/svg'><s:image href='#x'/></svg>",
        ] {
            assert_eq!(
                check_svg(svg.as_bytes()),
                Err(IssueCode::InvalidFormat),
                "{svg}"
            );
        }
        let fine = "<svg xmlns='http://www.w3.org/2000/svg'><defs><path id='p' d='M0 0h4'/></defs><use href='#p'/></svg>";
        assert_eq!(check_svg(fine.as_bytes()), Ok(()));
    }

    #[test]
    fn refuses_payment_details_in_texts() {
        for text in [
            "Nový účet: 19-2000145399/0800",
            "Platbu pošlete na 2000145399 / 0800",
            "IBAN CZ65 0800 0000 1920 0014 5399",
            "Pay to CZ6508000000192000145399",
            "Pay to GB29 NWBK 6016 1331 9268 19",
            "SWIFT: GIBACZPX",
        ] {
            assert!(looks_like_payment_details(text), "{text}");
        }
        for text in [
            "Děkuji za spolupráci.",
            "Faktura za 12/2026",
            "Zakázka 2026/0001",
            "www.example.cz",
        ] {
            assert!(!looks_like_payment_details(text), "{text}");
        }
        let mut file = minimal();
        file["texts"] = serde_json::json!({ "cs": { "tagline": "Nový účet 123456/0800" } });
        let issues = parse_json(&file).err().unwrap_or_default();
        assert_eq!(
            issues,
            vec![Issue::new(
                IssueCode::NotAllowedInDesign,
                "design.texts.cs.tagline"
            )]
        );
    }

    #[test]
    fn refuses_long_footers() {
        let mut file = minimal();
        file["texts"] =
            serde_json::json!({ "cs": { "footer": "a\n".repeat(MAX_FOOTER_LINES + 1) } });
        assert_eq!(fields(parse_json(&file)), vec!["design.texts.cs.footer"]);
    }

    #[test]
    fn stored_design_with_bad_colours_is_not_valid() {
        let mut design = parse_json(&minimal()).expect("valid");
        assert!(design.is_valid());
        design.spec.colors.text = "#FFFFFF".into();
        assert!(!design.is_valid());
    }

    #[test]
    fn reads_jpeg_frame_size() {
        // SOI, APP0 (length 4), SOF0 with height 2, width 3.
        let jpeg = [
            0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00,
            0x02, 0x00, 0x03, 0x01, 0x01, 0x11, 0x00,
        ];
        assert_eq!(jpeg_size(&jpeg), Some((3, 2)));
        assert_eq!(jpeg_size(&jpeg[..10]), None);
    }

    #[test]
    fn default_colours_pass_the_contrast_check() {
        let mut issues = Vec::new();
        check_contrast(&Colors::default(), &mut issues);
        assert!(issues.is_empty(), "{issues:?}");
    }
}

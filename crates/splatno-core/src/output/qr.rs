//! QR code rendering for QR Platba.

use qrcode::render::svg;
use qrcode::{EcLevel, QrCode};

/// Renders `payload` as an SVG QR code: black modules on white, with the
/// standard 4-module quiet zone.
///
/// Error correction level M (about 15 % of the code may be damaged) is the
/// level QR Platba generators commonly use [no source — common convention];
/// it keeps the code small enough for a 3 cm print.
pub fn svg(payload: &str) -> Result<String, qrcode::types::QrError> {
    let code = QrCode::with_error_correction_level(payload.as_bytes(), EcLevel::M)?;
    Ok(code
        .render::<svg::Color<'_>>()
        .module_dimensions(4, 4)
        .quiet_zone(true)
        .dark_color(svg::Color("#000000"))
        .light_color(svg::Color("#ffffff"))
        .build())
}

#[cfg(test)]
mod tests {
    #[test]
    fn renders_svg() {
        let svg = super::svg("SPD*1.0*ACC:CZ5855000000001265098001*AM:480.50*CC:CZK");
        assert!(svg.is_ok_and(|s| s.contains("<svg") && s.contains("<path")));
    }
}

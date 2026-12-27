//! Documents produced from an invoice (F4, F8): the QR Platba payload, the
//! PDF and the e-mail text. Pure functions of an [`crate::domain::invoice::Invoice`];
//! storing the results is the service layer's job. [`terminal`] words errors.

pub mod email;
pub mod format;
pub mod isdoc;
pub mod pdf;
pub mod qr;
pub mod spayd;
pub mod terminal;

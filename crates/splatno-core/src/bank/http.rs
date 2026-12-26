//! The HTTPS client for the Fio API (feature `fio-client`).

use super::fio::FioRequest;
use super::{Reply, Transport, TransportFailure};

/// Calls the bank over HTTPS. Blocking; call it off the UI thread and never
/// inside a transaction.
///
/// Skeleton: sends nothing and reports the bank as unavailable.
#[derive(Debug, Clone, Copy, Default)]
pub struct HttpTransport;

impl HttpTransport {
    pub fn new() -> Self {
        HttpTransport
    }
}

impl Transport for HttpTransport {
    fn get(&self, _request: &FioRequest) -> Result<Reply, TransportFailure> {
        Err(TransportFailure::Unavailable)
    }
}

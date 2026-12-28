//! The HTTPS client for the Fio API (feature `fio-client`).
//!
//! The token is in the URL, and `ureq`'s errors can quote the URL, so no error
//! of the library leaves this file, not even as text. `ureq` logs the path at
//! trace level through the `log` crate; Splatno installs no logger, and one
//! added later must filter out `ureq`.

use std::io::Read;
use std::time::Duration;

use ureq::Agent;
use ureq::config::Config;

use super::fio::FioRequest;
use super::{Reply, Transport, TransportFailure};

/// For the whole request, connecting and reading the body included.
const TIMEOUT: Duration = Duration::from_secs(30);
/// Largest body read, counted after decompression. The bank sends at most
/// 50 000 movements (ch. 8), which take about 37 MiB in the documented shape;
/// the reserve is for fuller rows. Our own limit, so that a wrong answer
/// cannot fill the memory.
const MAX_BODY_BYTES: u64 = 64 * 1024 * 1024;

/// Calls the bank over HTTPS. Blocking; call it off the UI thread and never
/// inside a transaction.
#[derive(Debug, Clone, Copy, Default)]
pub struct HttpTransport;

impl HttpTransport {
    pub fn new() -> Self {
        HttpTransport
    }
}

impl Transport for HttpTransport {
    fn get(&self, request: &FioRequest) -> Result<Reply, TransportFailure> {
        send(&config().into(), &request.url(), MAX_BODY_BYTES)
    }
}

/// HTTPS only, and no redirects: following one would hand the token in the
/// URL to another address. Statuses are data here, not errors.
fn config() -> Config {
    Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(TIMEOUT))
        .user_agent(concat!("splatno/", env!("CARGO_PKG_VERSION")))
        .build()
}

fn send(agent: &Agent, url: &str, max_body: u64) -> Result<Reply, TransportFailure> {
    let response = agent
        .get(url)
        .header("Accept", "application/json")
        .call()
        .map_err(|_| TransportFailure::Unavailable)?;
    let status = response.status().as_u16();
    // The body of a refusal is not documented and may repeat the request, so
    // it is not even read.
    if status != 200 {
        return Ok(Reply {
            status,
            body: Vec::new(),
        });
    }
    // `ureq`'s limit counts the bytes on the wire, which gzip can blow up a
    // thousand times, so `take` limits the decoded ones. One byte more than
    // allowed tells "too large" from "exactly the limit".
    let mut body = Vec::new();
    response
        .into_body()
        .into_with_config()
        .limit(max_body + 1)
        .reader()
        .take(max_body + 1)
        .read_to_end(&mut body)
        .map_err(|error| match ureq::Error::from(error) {
            ureq::Error::BodyExceedsLimit(_) => TransportFailure::TooLarge,
            _ => TransportFailure::Unavailable,
        })?;
    if body.len() as u64 > max_body {
        return Err(TransportFailure::TooLarge);
    }
    Ok(Reply { status, body })
}

/// Against a server on this computer, never the real bank.
#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread::{self, JoinHandle};

    use super::*;

    const TOKEN: &str = "FakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenFakeTokenF";

    /// Answers one request with `answer` and returns the request head.
    fn serve_once(answer: impl Into<Vec<u8>>) -> (String, JoinHandle<String>) {
        let answer = answer.into();
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        let address = listener.local_addr().expect("address");
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut head = String::new();
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            while !head.ends_with("\r\n\r\n") {
                if reader.read_line(&mut head).expect("read") == 0 {
                    break;
                }
            }
            // The client may hang up early (body over the limit).
            let _ = stream.write_all(&answer);
            head
        });
        (format!("http://{address}/periods/{TOKEN}/x"), server)
    }

    fn answer(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// The real settings, except that plain HTTP to this computer is allowed
    /// and a proxy from the environment is not used.
    fn local_agent() -> Agent {
        let config = Agent::config_builder()
            .https_only(false)
            .proxy(None)
            .max_redirects(config().max_redirects())
            .http_status_as_error(config().http_status_as_error())
            .timeout_global(config().timeouts().global)
            .build();
        config.into()
    }

    #[test]
    fn the_real_settings_are_strict() {
        let config = config();
        assert!(config.https_only());
        assert_eq!(config.max_redirects(), 0);
        assert!(!config.http_status_as_error());
        assert_eq!(config.timeouts().global, Some(TIMEOUT));
    }

    /// Nothing is sent: the server never sees a connection.
    #[test]
    fn plain_http_is_refused_before_connecting() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        listener.set_nonblocking(true).expect("nonblocking");
        let url = format!("http://{}/{TOKEN}", listener.local_addr().expect("address"));
        assert_eq!(
            send(&config().into(), &url, 100),
            Err(TransportFailure::Unavailable)
        );
        let accepted = listener.accept().map(drop);
        assert_eq!(
            accepted.expect_err("no connection").kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn success_returns_the_body() {
        let (url, server) = serve_once(answer("200 OK", "", "{\"a\":1}"));
        let reply = send(&local_agent(), &url, 100).expect("reply");
        assert_eq!(
            (reply.status, reply.body.as_slice()),
            (200, &b"{\"a\":1}"[..])
        );
        let head = server.join().expect("server");
        assert!(head.starts_with("GET /periods/"), "wrong request line");
    }

    #[test]
    fn refusals_keep_the_status_and_drop_the_body() {
        for (line, status) in [
            ("404 Not Found", 404),
            ("409 Conflict", 409),
            ("413 Payload Too Large", 413),
            ("422 Unprocessable Entity", 422),
            ("500 Internal Server Error", 500),
            ("503 Service Unavailable", 503),
        ] {
            let (url, server) = serve_once(answer(line, "", &format!("bad token {TOKEN}")));
            let reply = send(&local_agent(), &url, 100).expect("reply");
            assert_eq!((reply.status, reply.body.len()), (status, 0));
            server.join().expect("server");
        }
    }

    /// The target would receive a second connection if the redirect were
    /// followed.
    #[test]
    fn redirects_are_not_followed() {
        let target = TcpListener::bind(("127.0.0.1", 0)).expect("bind");
        target.set_nonblocking(true).expect("nonblocking");
        let location = format!(
            "Location: http://{}/\r\n",
            target.local_addr().expect("address")
        );
        let (url, server) = serve_once(answer("302 Found", &location, ""));
        let reply = send(&local_agent(), &url, 100).expect("reply");
        assert_eq!(reply.status, 302);
        server.join().expect("server");
        assert!(target.accept().is_err(), "the redirect was followed");
    }

    #[test]
    fn a_body_over_the_limit_is_too_large() {
        let (url, server) = serve_once(answer("200 OK", "", &"x".repeat(101)));
        assert_eq!(
            send(&local_agent(), &url, 100),
            Err(TransportFailure::TooLarge)
        );
        server.join().expect("server");
    }

    /// 10 000 times `x`, compressed to 45 bytes.
    const SMALL_GZIP: [u8; 45] = [
        31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 237, 193, 1, 13, 0, 0, 0, 194, 160, 218, 143, 111, 14,
        55, 160, 0, 0, 0, 0, 0, 0, 0, 0, 0, 224, 223, 0, 163, 164, 85, 13, 16, 39, 0, 0,
    ];

    /// The memory is filled by the decoded body, so that is what counts.
    #[test]
    fn a_small_gzip_body_over_the_limit_is_too_large() {
        let get = |max_body| {
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                SMALL_GZIP.len()
            );
            let (url, server) = serve_once([head.as_bytes(), &SMALL_GZIP].concat());
            let result = send(&local_agent(), &url, max_body).map(|reply| reply.body.len());
            server.join().expect("server");
            result
        };
        assert_eq!(get(10_000), Ok(10_000), "exactly the limit is allowed");
        assert_eq!(get(9_999), Err(TransportFailure::TooLarge));
        assert_eq!(get(100), Err(TransportFailure::TooLarge));
    }

    /// The bank sends at most 50 000 movements (API Bankovnictví v1.9, ch. 8).
    /// The row is the document's example (5.3.1.6); fuller rows are longer,
    /// hence the reserve above it.
    #[test]
    fn the_limit_fits_50_000_movements() {
        let row = r#"{"column22":{"value":1148734530,"name":"ID pohybu","id":22},"column0":{"value":1340661600000,"name":"Datum","id":0},"column1":{"value":1.00,"name":"Objem","id":1},"column14":{"value":"CZK","name":"Měna","id":14},"column2":{"value":"2900233333","name":"Protiúčet","id":2},"column10":{"value":"Pavel, Novák","name":"Název protiúčtu","id":10},"column3":{"value":"2010","name":"Kód banky","id":3},"column12":{"value":"Fio banka, a.s.","name":"Název banky","id":12},"column4":{"value":"0558","name":"KS","id":4},"column5":null,"column6":null,"column7":null,"column16":null,"column8":{"value":"Příjem převodem uvnitř banky","name":"Typ","id":8},"column9":null,"column18":null,"column25":null,"column26":null,"column17":{"value":2105685816,"name":"ID pokynu","id":17}}"#;
        let documented = 50_000 * (row.len() as u64 + 1);
        assert!(
            documented < MAX_BODY_BYTES,
            "{documented} bytes do not fit into {MAX_BODY_BYTES}"
        );
        assert_eq!(MAX_BODY_BYTES, 64 * 1024 * 1024);
    }

    #[test]
    fn a_cut_off_body_and_a_dead_server_are_unavailable() {
        let cut = answer("200 OK", "", "{\"a\":1}").replace("Length: 7", "Length: 70");
        let (url, server) = serve_once(cut);
        assert_eq!(
            send(&local_agent(), &url, 100),
            Err(TransportFailure::Unavailable)
        );
        server.join().expect("server");
        // The listener is gone now.
        assert_eq!(
            send(&local_agent(), &url, 100),
            Err(TransportFailure::Unavailable)
        );
    }
}

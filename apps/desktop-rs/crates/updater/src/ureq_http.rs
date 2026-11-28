use std::time::Duration;

use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

use crate::download::{Http, HttpResponse};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

const MAX_REDIRECTS: u32 = 5;

/// rustls speaks TLS 1.2 and 1.3 only; roots come from the system's own verifier, as a browser's would.
pub struct UreqHttp {
    agent: Agent,
}

impl UreqHttp {
    pub fn new() -> Self {
        Self::with(true)
    }

    fn with(https_only: bool) -> Self {
        let agent = Agent::config_builder()
            .tls_config(
                TlsConfig::builder()
                    .root_certs(RootCerts::PlatformVerifier)
                    .build(),
            )
            .https_only(https_only)
            .http_status_as_error(false)
            .max_redirects(MAX_REDIRECTS)
            .timeout_connect(Some(CONNECT_TIMEOUT))
            .build()
            .new_agent();

        Self { agent }
    }
}

impl Default for UreqHttp {
    fn default() -> Self {
        Self::new()
    }
}

impl Http for UreqHttp {
    fn get(&self, url: &str, from: u64) -> Result<HttpResponse, String> {
        let mut request = self.agent.get(url);

        if from > 0 {
            request = request.header("Range", format!("bytes={from}-"));
        }

        let response = request.call().map_err(|error| error.to_string())?;
        let status = response.status().as_u16();

        Ok(HttpResponse {
            status,
            body: Box::new(response.into_body().into_reader()),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    fn serve_once(answer: impl FnOnce(Option<u64>) -> Vec<u8> + Send + 'static) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
        let address = listener.local_addr().expect("address");

        thread::spawn(move || {
            let Ok((stream, _)) = listener.accept() else {
                return;
            };
            let mut reader = BufReader::new(&stream);
            let mut range = None;
            let mut line = String::new();

            while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
                    range = value.trim().trim_end_matches('-').parse().ok();
                }
                line.clear();
            }

            let _ = (&stream).write_all(&answer(range));
        });

        format!("http://{address}/app/stable/release.json")
    }

    fn reply(status: &str, body: &[u8]) -> Vec<u8> {
        let mut out = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();

        out.extend_from_slice(body);
        out
    }

    #[test]
    fn a_plain_get_reads_the_body() {
        let url = serve_once(|_| reply("200 OK", b"{}"));
        let response = UreqHttp::with(false).get(&url, 0).expect("get");
        let mut body = String::new();

        response
            .body
            .take(10)
            .read_to_string(&mut body)
            .expect("read");

        assert_eq!(response.status, 200);
        assert_eq!(body, "{}");
    }

    #[test]
    fn a_resume_asks_for_the_missing_range() {
        let url = serve_once(|range| match range {
            Some(4) => reply("206 Partial Content", b"456789"),
            _ => reply("200 OK", b"0123456789"),
        });

        let response = UreqHttp::with(false).get(&url, 4).expect("get");

        assert_eq!(response.status, 206);
    }

    #[test]
    fn an_error_status_is_an_answer_not_a_failure() {
        let url = serve_once(|_| reply("404 Not Found", b""));

        assert_eq!(
            UreqHttp::with(false).get(&url, 0).map(|r| r.status).ok(),
            Some(404)
        );
    }

    #[test]
    fn the_real_client_refuses_plain_http() {
        let url = serve_once(|_| reply("200 OK", b"{}"));

        assert!(UreqHttp::new().get(&url, 0).is_err());
    }
}

//! Panics reach Sentry only from a build handed `PPT_DESKTOP_SENTRY_DSN`; nothing names the reader, the machine or a path of theirs.

use std::sync::{Arc, LazyLock};

use regex::Regex;
use sentry::protocol::Event;
use sentry::transports::UreqHttpTransportOptions;
use sentry::types::Dsn;
use sentry::{ClientInitGuard, ClientOptions, Transport, TransportFactory, TransportOptions};
use ureq::Agent;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};

const DSN: Option<&str> = option_env!("PPT_DESKTOP_SENTRY_DSN");

static SCRUBBERS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"[\w.%+-]+@[\w-]+(?:\.[\w-]+)+", "<email>"),
        (r"\b(?:\d{1,3}\.){3}\d{1,3}\b", "<ip>"),
        (r"(?i)\b[0-9a-f]{1,4}(?:::?[0-9a-f]{1,4}){2,7}\b", "<ip>"),
        (r"(/Users|/home)/[^/\s:]+", "$1/<user>"),
        (r"(?i)\b([a-z]:\\Users)\\[^\\\s:]+", r"$1\<user>"),
    ]
    .into_iter()
    .filter_map(|(pattern, replacement)| Regex::new(pattern).ok().map(|regex| (regex, replacement)))
    .collect()
});

/// Held by `main` for the whole run: dropping it flushes what is still queued.
pub fn install() -> Option<ClientInitGuard> {
    let dsn: Dsn = DSN?.parse().ok()?;
    let options = ClientOptions::new()
        .release(concat!(
            env!("CARGO_PKG_NAME"),
            "@",
            env!("CARGO_PKG_VERSION")
        ))
        .environment("production")
        .send_default_pii(false)
        .max_breadcrumbs(0)
        .before_send(|event| Some(anonymize(event)))
        .transport(RustlsTransport);

    Some(sentry::init((dsn, options)))
}

fn scrub(text: &str) -> String {
    SCRUBBERS
        .iter()
        .fold(text.to_owned(), |text, (regex, replacement)| {
            regex.replace_all(&text, *replacement).into_owned()
        })
}

fn anonymize(mut event: Event<'static>) -> Event<'static> {
    event.server_name = None;
    event.user = None;
    event.request = None;
    event.extra.clear();
    event.breadcrumbs.values.clear();
    event.message = event.message.as_deref().map(scrub);

    if let Some(entry) = event.logentry.as_mut() {
        entry.message = scrub(&entry.message);
        entry.params.clear();
    }

    for exception in &mut event.exception.values {
        exception.value = exception.value.as_deref().map(scrub);
    }

    event
}

struct RustlsTransport;

impl TransportFactory for RustlsTransport {
    fn create_transport_with_options(&self, options: TransportOptions) -> Arc<dyn Transport> {
        Arc::new(
            UreqHttpTransportOptions::from(options)
                .with_agent(agent())
                .build(),
        )
    }
}

/// The same TLS as the platform client: graviola, verified against the system's roots.
fn agent() -> Agent {
    let roots = rustls_native_certs::load_native_certs()
        .certs
        .iter()
        .map(|der| Certificate::from_der(der).to_owned())
        .collect();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(roots)))
        .unversioned_rustls_crypto_provider(Arc::new(rustls_graviola::default_provider()))
        .build();

    Agent::config_builder().tls_config(tls).build().new_agent()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentry::protocol::{Exception, User};

    #[test]
    fn a_report_keeps_the_fault_and_drops_who_and_where() {
        let event = anonymize(Event {
            server_name: Some("jordans-macbook".into()),
            user: Some(User {
                username: Some("jordan".into()),
                ..User::default()
            }),
            message: Some("cannot open /Users/jordan/Projets/app for jo@example.com".into()),
            exception: vec![Exception {
                ty: "panic".into(),
                value: Some(
                    r"read C:\Users\Jordan\AppData failed on 192.168.1.20 and fe80::1:2:3".into(),
                ),
                ..Exception::default()
            }]
            .into(),
            ..Event::default()
        });

        assert_eq!(event.server_name, None);
        assert!(event.user.is_none());
        assert_eq!(
            event.message.as_deref(),
            Some("cannot open /Users/<user>/Projets/app for <email>")
        );
        assert_eq!(
            event.exception.values[0].value.as_deref(),
            Some(r"read C:\Users\<user>\AppData failed on <ip> and <ip>")
        );
    }

    #[test]
    fn a_development_build_reports_nothing() {
        if DSN.is_none() {
            assert!(install().is_none());
        }
    }
}

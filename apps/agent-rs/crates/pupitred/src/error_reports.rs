//! A panic reaches Sentry only from a build handed `PPT_AGENT_SENTRY_DSN`, and nothing goes out before one strikes:
//! no host name, no user, no path, address or e-mail of the customer's machine.

use std::panic::PanicHookInfo;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use regex::Regex;
use selfupdate::VERSION;
use sentry::integrations::backtrace::ProcessStacktraceIntegration;
use sentry::integrations::contexts::ContextIntegration;
use sentry::integrations::panic::PanicIntegration;
use sentry::protocol::Event;
use sentry::transports::UreqHttpTransportOptions;
use sentry::types::Dsn;
use sentry::{Client, ClientOptions, Transport, TransportFactory, TransportOptions};
use ureq::Agent;
use ureq::tls::{Certificate, RootCerts, TlsConfig, TlsProvider};

const DSN: Option<&str> = option_env!("PPT_AGENT_SENTRY_DSN");

/// The panicking thread waits this long at most for the report to leave.
const SEND_TIMEOUT: Duration = Duration::from_secs(2);

static SCRUBBERS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"\bhttps?://\S+", "<url>"),
        (r"[\w.%+-]+@[\w-]+(?:\.[\w-]+)+", "<email>"),
        (r"\b(?:\d{1,3}\.){3}\d{1,3}\b", "<ip>"),
        (r"(?i)\b[0-9a-f]{1,4}(?:::?[0-9a-f]{1,4}){2,7}\b", "<ip>"),
        (r"/home/[^/\s:]+", "/home/<user>"),
    ]
    .into_iter()
    .filter_map(|(pattern, replacement)| Regex::new(pattern).ok().map(|regex| (regex, replacement)))
    .collect()
});

/// Chained before the hooks already in place, which still print, or stay silent, as they did.
pub(crate) fn install() {
    let Some(dsn) = DSN.and_then(|dsn| dsn.parse::<Dsn>().ok()) else {
        return;
    };
    let previous = std::panic::take_hook();

    std::panic::set_hook(Box::new(move |info| {
        report(&dsn, info);
        previous(info);
    }));
}

fn report(dsn: &Dsn, info: &PanicHookInfo<'_>) {
    let options = ClientOptions::new()
        .release(format!("pupitred@{VERSION}"))
        .environment("production")
        .send_default_pii(false)
        .max_breadcrumbs(0)
        .default_integrations(false)
        .add_integration(ContextIntegration::default())
        .add_integration(ProcessStacktraceIntegration)
        .before_send(|event| Some(anonymize(event)))
        .transport(RustlsTransport);
    let client = Client::from((dsn.clone(), options));

    client.capture_event(PanicIntegration::new().event_from_panic_info(info), None);
    client.close(Some(SEND_TIMEOUT));
}

fn scrub(text: &str) -> String {
    SCRUBBERS.iter().fold(text.to_owned(), |text, (regex, replacement)| regex.replace_all(&text, *replacement).into_owned())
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
        Arc::new(UreqHttpTransportOptions::from(options).with_agent(agent()).build())
    }
}

/// The same TLS as the platform client: graviola, verified against the system's roots.
fn agent() -> Agent {
    let roots = rustls_native_certs::load_native_certs().certs.iter().map(|der| Certificate::from_der(der).to_owned()).collect();
    let tls = TlsConfig::builder()
        .provider(TlsProvider::Rustls)
        .root_certs(RootCerts::Specific(Arc::new(roots)))
        .unversioned_rustls_crypto_provider(Arc::new(rustls_graviola::default_provider()))
        .build();

    Agent::config_builder().tls_config(tls).proxy(None).build().new_agent()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sentry::protocol::{Exception, User};

    #[test]
    fn a_report_keeps_the_fault_and_drops_the_machine_and_its_people() {
        let event = anonymize(Event {
            server_name: Some("vps-acme-01".into()),
            user: Some(User { username: Some("dev".into()), ..User::default() }),
            message: Some("cannot read /home/alice/app/.env for ops@acme.test".into()),
            exception: vec![Exception {
                ty: "panic".into(),
                value: Some("connect to 10.0.0.12 and 2001:db8::7 for https://api.acme.test/hook?token=x failed".into()),
                ..Exception::default()
            }]
            .into(),
            ..Event::default()
        });

        assert_eq!(event.server_name, None);
        assert!(event.user.is_none());
        assert_eq!(event.message.as_deref(), Some("cannot read /home/<user>/app/.env for <email>"));
        assert_eq!(event.exception.values[0].value.as_deref(), Some("connect to <ip> and <ip> for <url> failed"));
    }
}

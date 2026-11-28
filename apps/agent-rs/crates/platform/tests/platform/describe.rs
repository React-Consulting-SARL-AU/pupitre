use std::time::Duration;

use gocompat::context::Context;
use platform::{Cause, Client, Enrollment, Error, Failure};

use crate::support::{Reply, serve};

fn exchange(client: &Client) -> Error {
    client.exchange(&Context::background(), &Enrollment { token: "x".into(), ..Enrollment::default() }).unwrap_err()
}

#[test]
fn describe_tells_an_edge_without_the_platform_behind_it() {
    let server = serve(|_| Reply::status(530));

    i18n::isolated(|| {
        i18n::use_locale("fr");

        let error = exchange(&Client { base_url: server.url.clone(), ..Client::default() });

        assert!(platform::down(&error), "a 530 is the platform's edge answering alone, got {error}");

        let described = platform::describe(&error);
        assert_eq!(described, "la plateforme ne répond pas derrière son adresse (HTTP 530)");
        assert!(!described.contains("/agent/exchange") && !described.contains("answered"), "{described}");
    });
}

#[test]
fn describe_keeps_the_platforms_own_refusal() {
    let server = serve(|_| Reply::status(409).body(r#"{"error":{"code":"enrollment_used","message":"jeton déjà échangé"}}"#));

    let error = exchange(&Client { base_url: server.url.clone(), ..Client::default() });

    assert!(!platform::down(&error), "a refusal with a body is the platform speaking, not its edge");
    assert_eq!(platform::describe(&error), "jeton déjà échangé (409)");
}

#[test]
fn describe_names_the_host_the_dns_does_not_know() {
    let mut error = Error::default();
    error.cause = Some(Box::new(Cause::Request {
        op: "Post".into(),
        url: "https://nowhere.invalid/agent/exchange".into(),
        failure: Failure::Dns { name: "nowhere.invalid".into() },
    }));

    i18n::isolated(|| {
        i18n::use_locale("en");

        assert_eq!(platform::describe(&error), "nowhere.invalid has no address known to this server's DNS");
    });
}

#[test]
fn describe_tells_a_timeout_from_the_rest() {
    let server = serve(|_| Reply::ok("").after(Duration::from_millis(200)));

    let error = exchange(&Client { base_url: server.url.clone(), control_timeout: Duration::from_millis(20), ..Client::default() });

    i18n::isolated(|| {
        i18n::use_locale("en");

        assert_eq!(platform::describe(&error), "the platform did not answer in time");
    });
}

#[test]
fn describe_tells_an_answer_nobody_can_read() {
    let server = serve(|_| Reply::ok("not json"));

    let error = exchange(&Client { base_url: server.url.clone(), ..Client::default() });

    i18n::isolated(|| {
        i18n::use_locale("en");

        assert_eq!(platform::describe(&error), "the platform's answer is incomplete");
    });
    assert_eq!(
        error.cause.as_deref(),
        Some(&Cause::IncompleteAnswer("without a server token")),
        "the cause must stay reachable for the code"
    );
}

#[test]
fn describe_says_nothing_listens() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);

    let error = exchange(&Client { base_url: format!("http://{address}"), ..Client::default() });

    i18n::isolated(|| {
        i18n::use_locale("en");

        assert_eq!(platform::describe(&error), "nothing listens at the platform's address");
    });
}

#[test]
fn describe_leaves_a_foreign_error_alone() {
    let foreign = std::io::Error::other("disk full");

    assert_eq!(platform::describe(&foreign), "disk full");
    assert!(!platform::down(&foreign));
}

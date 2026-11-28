use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use gpui::TestAppContext;

use super::*;
use crate::i18n::Locale;
use crate::testing;

/// A provider on 127.0.0.1: each path answers its JSON; the bearer tokens it saw are kept to be checked.
fn provider(
    routes: &'static [(&'static str, u16, &'static str)],
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|error| panic!("{error}"));
    let base = format!(
        "http://{}",
        listener
            .local_addr()
            .unwrap_or_else(|error| panic!("{error}"))
    );
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = seen.clone();

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut first = String::new();
            let mut line = String::new();

            if reader.read_line(&mut first).is_err() {
                continue;
            }

            while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                if let Some(bearer) = line.to_lowercase().strip_prefix("authorization: bearer ") {
                    kept.lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .push(bearer.trim().to_owned());
                }

                line.clear();
            }

            let path = first.split_whitespace().nth(1).unwrap_or_default();
            let (status, body) = routes
                .iter()
                .find(|(route, _, _)| path.starts_with(route))
                .map_or((404, "{}"), |(_, status, body)| (*status, *body));
            let answer = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );

            let _ = (&stream).write_all(answer.as_bytes());
        }
    });

    (base, seen)
}

fn endpoints(base: &str) -> Endpoints {
    Endpoints {
        github: base.to_owned(),
        neon: base.to_owned(),
        vercel: base.to_owned(),
        supabase: base.to_owned(),
        stripe: base.to_owned(),
        cloudflare: base.to_owned(),
    }
}

fn store_on(
    base: &str,
    folder: &std::path::Path,
    cx: &mut TestAppContext,
) -> Entity<ConnectionsStore> {
    let holder = Holder::new(
        Records::Disk(Connections::new(folder)),
        Secrets::for_tests(),
        Arc::new(Public(endpoints(base))),
    );

    cx.update(|cx| {
        testing::app(Locale::En, cx);
        ConnectionsStore::with(holder, cx)
    })
}

const GITHUB: &[(&str, u16, &str)] =
    &[("/user", 200, r#"{ "id": 4217, "login": "atelier-studio" }"#)];

const CLOUDFLARE_TWO: &[(&str, u16, &str)] = &[
    (
        "/accounts",
        200,
        r#"{ "success": true, "result": [ { "id": "a1", "name": "Atelier" }, { "id": "b2", "name": "Personal" } ] }"#,
    ),
    (
        "/zones",
        200,
        r#"{ "success": true, "result": [ { "id": "z1", "name": "atelier.example" } ] }"#,
    ),
];

const REFUSING: &[(&str, u16, &str)] = &[("/user", 401, r#"{ "message": "Bad credentials" }"#)];

#[gpui::test]
fn a_token_is_kept_in_the_vault_and_the_account_named_by_the_provider(cx: &mut TestAppContext) {
    let (base, seen) = provider(GITHUB);
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let store = store_on(&base, folder.path(), cx);

    store.update(cx, |store, cx| {
        store.connect("github", "  ghp_example  ", None, Settings::new(), cx);
    });
    testing::settle(&cx.executor());

    let written = std::fs::read_to_string(folder.path().join("github.json"))
        .unwrap_or_else(|error| panic!("{error}"));

    store.read_with(cx, |store, _| {
        assert_eq!(
            store.status("github"),
            Status::Connected {
                account: Some(ConnectionAccount {
                    id: "4217".to_owned(),
                    name: "atelier-studio".to_owned(),
                }),
                sealed: true,
            }
        );
        assert_eq!(
            store.holder().token("github").as_deref(),
            Some("ghp_example")
        );
    });
    assert!(!written.contains("ghp_example"));
    assert_eq!(
        seen.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_slice(),
        ["ghp_example"]
    );
    assert!(cx.update(|cx| Catalog::get(cx).read(cx).problems().is_empty()));

    store.update(cx, |store, cx| store.verify("github", cx));
    testing::settle(&cx.executor());

    store.read_with(cx, |store, _| {
        assert!(matches!(
            store.health.get("github"),
            Some(Health::Answered { account, .. }) if account == "atelier-studio"
        ));
    });

    store.update(cx, |store, cx| store.forget("github", cx));

    store.read_with(cx, |store, _| {
        assert_eq!(store.status("github"), Status::Absent);
        assert!(store.holder().token("github").is_none());
    });
    assert!(!folder.path().join("github.json").exists());
}

#[gpui::test]
fn a_token_opening_two_accounts_asks_which_one_then_reads_its_zones(cx: &mut TestAppContext) {
    let (base, _) = provider(CLOUDFLARE_TWO);
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let store = store_on(&base, folder.path(), cx);

    store.update(cx, |store, cx| {
        store.connect(CLOUDFLARE, "cf-token", None, Settings::new(), cx);
    });
    testing::settle(&cx.executor());

    store.read_with(cx, |store, _| {
        assert_eq!(store.status(CLOUDFLARE), Status::Absent);
        assert_eq!(store.choices.get(CLOUDFLARE).map(Vec::len), Some(2));
    });

    store.update(cx, |store, cx| {
        store.connect(
            CLOUDFLARE,
            "cf-token",
            Some("b2".to_owned()),
            Settings::new(),
            cx,
        );
    });
    testing::settle(&cx.executor());

    store.read_with(cx, |store, _| {
        assert!(store.choices.is_empty());
        assert!(matches!(
            store.status(CLOUDFLARE),
            Status::Connected { account: Some(account), .. } if account.id == "b2"
        ));
        assert_eq!(
            store
                .zones
                .iter()
                .map(|zone| zone.name.as_str())
                .collect::<Vec<_>>(),
            ["atelier.example"]
        );
    });
}

#[gpui::test]
fn a_refused_token_is_worded_with_the_providers_reason_and_nothing_is_kept(
    cx: &mut TestAppContext,
) {
    let (base, _) = provider(REFUSING);
    let folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let store = store_on(&base, folder.path(), cx);

    store.update(cx, |store, cx| {
        store.connect("github", "ghp_wrong", None, Settings::new(), cx);
        store.connect("neon", "   ", None, Settings::new(), cx);
    });
    testing::settle(&cx.executor());

    store.read_with(cx, |store, _| {
        let (message, _) = store
            .problems
            .get("github")
            .map(|refused| refused.worded(Locale::En.strings()))
            .unwrap_or_default();

        assert_eq!(message, "github refused: Bad credentials.");
        assert_eq!(store.problems.get("neon"), Some(&Refused::TokenNone));
        assert_eq!(store.status("github"), Status::Absent);
    });
    assert!(!folder.path().join("github.json").exists());
}

#[test]
fn infisical_settings_need_an_address_and_a_client_id_infisical_gives() {
    let given = |domain: &str, client: &str| {
        Settings::from([
            ("domain".to_owned(), domain.to_owned()),
            ("client_id".to_owned(), client.to_owned()),
        ])
    };

    assert_eq!(
        checked_settings(INFISICAL, &given("eu.infisical.com", "abc")),
        Err(Refused::InfisicalDomain)
    );
    assert_eq!(
        checked_settings(INFISICAL, &given("https://eu.infisical.com", "a b")),
        Err(Refused::InfisicalClientId)
    );
    assert_eq!(
        checked_settings(INFISICAL, &given(" https://eu.infisical.com// ", " 0f-12 ")),
        Ok(given("https://eu.infisical.com", "0f-12"))
    );
    assert_eq!(
        checked_settings("github", &given("x", "y")),
        Ok(Settings::new())
    );
}

#[test]
fn forgetting_names_the_installed_modules_that_declare_the_account() {
    let module = |id: &str, connection: Option<&str>| {
        serde_json::from_value::<Module>(serde_json::json!({
            "id": id, "name": id, "summary": id, "category": "tool", "connection": connection,
        }))
        .unwrap_or_else(|error| panic!("{error}"))
    };
    let manifests = [
        module("exposure.cloudflare", Some(CLOUDFLARE)),
        module("tool.wrangler", Some("wrangler")),
        module("tool.github", Some("github")),
    ];
    let installed = ["exposure.cloudflare".to_owned(), "tool.github".to_owned()];

    assert_eq!(forget_scope(CLOUDFLARE, &installed, None), Scope::default());
    assert_eq!(
        forget_scope(CLOUDFLARE, &installed, Some(&manifests)),
        Scope {
            known: true,
            modules: vec!["exposure.cloudflare".to_owned()],
        }
    );
    assert!(
        forget_scope("wrangler", &installed, Some(&manifests))
            .modules
            .is_empty()
    );
}

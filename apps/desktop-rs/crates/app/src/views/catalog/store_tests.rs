use std::collections::BTreeSet;

use gpui::TestAppContext;
use serde_json::{Value, json};

use super::*;
use crate::i18n::Locale;
use crate::testing;
use crate::views::catalog::fixtures::{catalog, catalog_next, machine, strings};

const SERVER: &str = "demo-atelier";

fn shown(cx: &mut TestAppContext, installed: &[&str], probe: Option<&str>) -> Entity<Catalog> {
    cx.update(|cx| {
        testing::app(Locale::Fr, cx);

        let store = Catalog::get(cx);

        store.update(cx, |store, cx| {
            store.show(
                SERVER,
                catalog(),
                strings(installed),
                probe.map(machine),
                cx,
            );
        });
        store
    })
}

#[gpui::test]
fn the_catalogue_ticks_its_mandatory_modules_on_arrival(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.read_with(cx, |store, _| {
        assert_eq!(store.selected, strings(&["core.system", "core.hardening"]));
        assert_eq!(store.view().map(|view| view.presets.len()), Some(3));
    });
}

#[gpui::test]
fn a_module_the_app_does_not_know_is_shown_without_a_line_more(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.update(cx, |store, cx| {
        store.show(SERVER, catalog_next(), Vec::new(), None, cx);
        store.toggle("db.clickhouse", cx);
    });

    store.read_with(cx, |store, _| {
        assert!(store.selected.contains(&"db.clickhouse".to_owned()));
        assert!(
            store.secrets["db.clickhouse"]["app_password"].generated,
            "its generated secret is drawn on selection"
        );
    });
}

#[gpui::test]
fn the_selection_pulls_in_dependencies_and_sets_default_values(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.update(cx, |store, cx| store.toggle("editor.jetbrains", cx));

    store.read_with(cx, |store, _| {
        assert!(store.selected.contains(&"runtime.java".to_owned()));
        assert_eq!(
            Value::Object(store.values["editor.jetbrains"].clone()),
            json!({ "ide": "idea", "version": "2026.2" })
        );
    });

    store.update(cx, |store, cx| store.toggle("runtime.java", cx));

    store.read_with(cx, |store, _| {
        assert!(!store.selected.contains(&"editor.jetbrains".to_owned()));
        assert!(!store.values.contains_key("editor.jetbrains"));
    });
}

#[gpui::test]
fn a_deferred_service_stops_counting_and_counts_again(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.update(cx, |store, cx| store.toggle("exposure.caddy", cx));

    let count = |store: &Catalog| {
        store
            .problems()
            .iter()
            .filter(|one| one.module == "exposure.caddy")
            .count()
    };

    store.read_with(cx, |store, _| assert_eq!(count(store), 1));
    store.update(cx, |store, cx| store.defer("exposure.caddy", true, cx));
    store.read_with(cx, |store, _| assert_eq!(count(store), 0));
    store.update(cx, |store, cx| store.defer("exposure.caddy", false, cx));
    store.read_with(cx, |store, _| assert_eq!(count(store), 1));
}

#[gpui::test]
fn a_preset_never_ticks_what_the_machine_cannot_run(cx: &mut TestAppContext) {
    let store = shown(cx, &[], Some("arm"));

    store.update(cx, |store, cx| {
        store.use_preset("web-js", None, cx);
    });

    store.read_with(cx, |store, _| {
        assert_eq!(
            store.selected,
            strings(&[
                "core.system",
                "core.hardening",
                "runtime.node",
                "db.mysql",
                "editor.vscode"
            ])
        );
        assert!(store.warnings().is_empty());
    });

    store.update(cx, |store, cx| {
        store.use_preset("full", Some("exposure.caddy"), cx);
    });

    store.read_with(cx, |store, _| {
        assert!(store.selected.contains(&"exposure.caddy".to_owned()));
        assert!(!store.selected.contains(&"exposure.cloudflare".to_owned()));
    });
}

#[gpui::test]
fn jetbrains_and_postgres_on_four_gigabytes_warn(cx: &mut TestAppContext) {
    let store = shown(cx, &[], Some("small"));

    store.update(cx, |store, cx| {
        store.toggle("editor.jetbrains", cx);
        store.toggle("db.postgres", cx);
    });

    store.read_with(cx, |store, _| assert_eq!(store.warnings().len(), 1));
}

#[gpui::test]
fn no_secret_value_lives_in_the_store(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.update(cx, |store, cx| {
        store.toggle("ai.hermes", cx);
        store.set_secret("ai.hermes", "providers.0", "sk-typed", cx);
        store.set_secret("ai.hermes", "invented", "sk-nowhere", cx);
    });

    store.read_with(cx, |store, _| {
        let dumped = format!("{:?} {:?}", store.secrets, store.values);

        assert!(store.secrets["ai.hermes"]["providers.0"].filled);
        assert!(!store.secrets["ai.hermes"].contains_key("invented"));
        assert!(!dumped.contains("sk-typed"));
        assert!(store.typed_secrets());
        assert!(
            !store
                .problems()
                .iter()
                .any(|one| one.module == "ai.hermes" && one.field == "providers")
        );
    });
}

#[gpui::test]
fn a_generated_secret_is_revealed_once(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.update(cx, |store, cx| store.toggle("db.postgres", cx));

    let first = store.update(cx, |store, cx| {
        store.reveal("db.postgres", "app_password", cx)
    });
    let second = store.update(cx, |store, cx| {
        store.reveal("db.postgres", "app_password", cx)
    });

    assert!(first.is_some());
    assert_eq!(second, None);
    store.read_with(cx, |store, cx| {
        assert!(store.secrets["db.postgres"]["app_password"].revealed);
        assert!(cx.global::<Vault>().holds_any(SERVER));
    });
}

#[gpui::test]
fn a_fresh_form_is_not_all_red(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.read_with(cx, |store, _| {
        assert_eq!(store.problems().len(), 2);
        assert!(store.shown().is_empty());
    });

    store.update(cx, |store, cx| {
        store.set_value("core.system", "git_name", json!("Jordan"), cx);
        store.set_value("core.system", "git_email", json!("pas-une-adresse"), cx);
    });
    store.read_with(cx, |store, _| {
        assert_eq!(store.shown().len(), 1);
        assert_eq!(store.shown()[0].code, "format");
    });
}

#[gpui::test]
fn a_connection_missing_is_said_at_once_and_a_connected_one_is_not(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.update(cx, |store, cx| store.toggle("exposure.cloudflare", cx));
    store.read_with(cx, |store, _| {
        assert!(store.shown().iter().any(|one| one.code == "connection"));
    });

    store.update(cx, |store, cx| {
        store.set_connected(BTreeSet::from(["cloudflare".to_owned()]), cx)
    });
    store.read_with(cx, |store, _| {
        assert!(!store.problems().iter().any(|one| one.code == "connection"));
    });
}

#[gpui::test]
fn the_server_refusal_lands_on_the_field_and_leaves_with_a_new_value(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.update(cx, |store, cx| {
        store.toggle("exposure.cloudflare", cx);
        store.note_problems(
            vec![
                Problem {
                    module: "core.system".to_owned(),
                    field: "projects_dir".to_owned(),
                    code: "pattern".to_owned(),
                    expected: None,
                    message: Some("is owned by root".to_owned()),
                },
                Problem {
                    module: "exposure.cloudflare".to_owned(),
                    field: "tunnel_id".to_owned(),
                    code: "required".to_owned(),
                    expected: None,
                    message: None,
                },
            ],
            cx,
        );
    });

    store.read_with(cx, |store, _| {
        assert_eq!(store.refused().len(), 1, "a managed field is never asked");
        assert!(
            store
                .shown()
                .iter()
                .any(|one| one.message.as_deref() == Some("is owned by root"))
        );
    });

    store.update(cx, |store, cx| {
        store.set_value("core.system", "projects_dir", json!("/srv/projects"), cx)
    });
    store.read_with(cx, |store, _| assert!(store.refused().is_empty()));
}

#[gpui::test]
fn restoring_keeps_held_secrets_and_never_redraws_them(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.update(cx, |store, cx| {
        store.adopt_restore(
            &strings(&["db.postgres", "core.system"]),
            Values::new(),
            BTreeMap::from([(
                "db.postgres".to_owned(),
                strings(&["app_password", "remote_password"]),
            )]),
            Vec::new(),
            cx,
        );
    });

    store.read_with(cx, |store, _| {
        assert!(!store.secrets.contains_key("db.postgres"));
        assert!(
            !store
                .problems()
                .iter()
                .any(|one| one.module == "db.postgres")
        );
    });
}

#[gpui::test]
fn the_configuration_carries_the_selection_only(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);

    store.update(cx, |store, cx| {
        store.toggle("runtime.node", cx);
        store.set_value("runtime.node", "bun", json!(false), cx);
    });

    store.read_with(cx, |store, _| {
        let config = Value::Object(store.config());

        assert_eq!(config["runtime.node"]["bun"], json!(false));
        assert!(config.get("db.postgres").is_none());
    });
}

#[gpui::test]
fn a_check_with_no_answer_lets_the_install_through(cx: &mut TestAppContext) {
    let store = shown(cx, &[], None);
    let answered = std::rc::Rc::new(std::cell::Cell::new(None));
    let seen = answered.clone();

    store.update(cx, |store, cx| {
        store.check(strings(&["core.system"]), cx, move |_, refused, _| {
            seen.set(Some(refused.len()));
        });
    });
    cx.run_until_parked();

    assert_eq!(answered.get(), Some(0));
}

use gpui::{TestAppContext, VisualTestContext};
use serde_json::json;

use super::*;
use crate::i18n::Locale;
use crate::testing;
use crate::views::catalog::fixtures::catalog;
use crate::views::config::module_config::ModuleConfig;

const SERVER: &str = "demo-atelier";
const MODULE: &str = "db.postgres";

fn recorded(values: Value, secrets: &[&str]) -> Recorded {
    Recorded {
        values: values.as_object().cloned().unwrap_or_default(),
        secrets: secrets.iter().map(|key| (*key).to_owned()).collect(),
    }
}

/// The draft as if the server had just said what it recorded of `module`.
fn opened(
    cx: &mut TestAppContext,
    module: &str,
    said: Recorded,
    owed: bool,
) -> Entity<ModuleDraft> {
    let draft = cx.update(|cx| {
        testing::app(Locale::Fr, cx);
        ModuleDraft::open(SERVER, module, !owed, cx)
    });

    cx.run_until_parked();
    draft.update(cx, |draft, cx| {
        let read = Read {
            view: catalog(),
            recorded: said,
        };

        draft.adopt(Ok(read), None, owed, cx);
    });
    draft
}

#[gpui::test]
fn a_service_opens_on_what_the_server_recorded_with_its_secrets_held(cx: &mut TestAppContext) {
    let draft = opened(
        cx,
        "db.mysql",
        recorded(json!({ "engine": "mariadb" }), &["app_password"]),
        false,
    );

    draft.read_with(cx, |draft, cx| {
        assert!(matches!(draft.state, DraftState::Ready));
        assert_eq!(draft.value("engine", cx), Some(json!("mariadb")));
        assert!(
            draft.value("buffer_pool", cx).is_some(),
            "defaults complete the record"
        );
        assert!(!draft.dirty(cx));
        assert!(
            draft.answers().read(cx).problems().is_empty(),
            "a held secret is not asked"
        );
        assert!(!draft.answers().read(cx).typed_secrets(), "nor drawn again");
    });
}

#[gpui::test]
fn a_changed_value_or_a_typed_secret_makes_it_dirty_and_discard_puts_it_back(
    cx: &mut TestAppContext,
) {
    let draft = opened(
        cx,
        "db.mysql",
        recorded(json!({ "engine": "mariadb" }), &["app_password"]),
        false,
    );

    draft.update(cx, |draft, cx| {
        let before = draft.revision();

        draft.set_value("engine", json!("mysql"), cx);
        assert!(draft.dirty(cx));

        draft.discard(cx);
        assert!(!draft.dirty(cx));
        assert_eq!(draft.value("engine", cx), Some(json!("mariadb")));
        assert_eq!(draft.revision(), before + 1);

        draft.answers().clone().update(cx, |answers, cx| {
            answers.set_secret("db.mysql", "app_password", "hunter2", cx);
        });
        assert!(draft.dirty(cx));

        draft.discard(cx);
        assert!(!draft.dirty(cx));
    });
}

#[gpui::test]
fn a_service_installed_for_later_is_given_the_passwords_it_owes(cx: &mut TestAppContext) {
    let draft = opened(cx, MODULE, recorded(json!({}), &[]), true);

    draft.read_with(cx, |draft, cx| {
        assert!(draft.answers().read(cx).typed_secrets());
        assert!(draft.dirty(cx));
    });
}

#[gpui::test]
fn a_form_the_draft_refuses_is_not_sent(cx: &mut TestAppContext) {
    let draft = opened(cx, "db.mysql", recorded(json!({}), &[]), false);

    draft.update(cx, |draft, cx| {
        assert!(
            !draft.answers().read(cx).problems().is_empty(),
            "the password is missing"
        );

        draft.reconfigure(cx);
    });
    cx.run_until_parked();

    draft.read_with(cx, |draft, cx| {
        assert!(!draft.applying(cx));
        assert!(matches!(draft.run().read(cx).state, InstallState::Idle));
        assert!(
            !draft.answers().read(cx).shown().is_empty(),
            "the refusal shows under its field"
        );
    });
}

#[gpui::test]
fn an_apply_checks_then_starts_the_run_with_the_whole_configuration(cx: &mut TestAppContext) {
    let draft = opened(
        cx,
        "db.mysql",
        recorded(json!({ "engine": "mariadb" }), &["app_password"]),
        false,
    );

    draft.update(cx, |draft, cx| {
        draft.set_value("engine", json!("mysql"), cx);
        draft.reconfigure(cx);
    });
    cx.run_until_parked();

    draft.read_with(cx, |draft, cx| {
        let run = draft.run().read(cx);

        assert_eq!(run.requested.modules, vec!["db.mysql".to_owned()]);
        assert_eq!(run.requested.config["db.mysql"]["engine"], json!("mysql"));
        assert!(
            run.requested.config["db.mysql"]
                .get("buffer_pool")
                .is_some()
        );
    });
}

#[gpui::test]
fn the_embedded_form_draws_only_the_fields_asked_of_it(cx: &mut TestAppContext) {
    let draft = opened(
        cx,
        "db.mysql",
        recorded(json!({ "engine": "mariadb" }), &["app_password"]),
        false,
    );
    let (_, window) = cx.add_window_view(|window, cx| {
        let config = cx.new(|cx| ModuleConfig::new(draft, Some(vec!["engine".to_owned()]), cx));

        gpui_base::Root::new(config, window, cx)
    });
    let window: &mut VisualTestContext = window;

    window.run_until_parked();

    assert!(window.debug_bounds("module-config").is_some());
    assert!(window.debug_bounds("config-group-db.mysql").is_some());
    assert!(window.debug_bounds("config-later").is_none());
}

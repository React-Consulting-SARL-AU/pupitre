use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use contract::Event;
use gpui::{AppContext, HeadlessAppContext};
use serde_json::{Map, json};

use super::flow::{AddFlow, AddLabels};
use super::store::{Ending, Install, InstallResult};
use crate::i18n::Locale;
use crate::screenshots::{both_themes, open};
use crate::testing;
use crate::views::catalog::fixtures::{catalog, machine, strings};
use crate::views::catalog::store::Catalog;

const SERVER: &str = "demo-atelier";

fn headless() -> HeadlessAppContext {
    HeadlessAppContext::with_platform(
        Arc::new(gpui_apple::AppleTextSystem::new()),
        Arc::new(ui::Assets),
        gpui_platform::current_headless_renderer,
    )
}

fn labels() -> AddLabels {
    AddLabels {
        quit: "Quitter l'ajout".into(),
        submit: "Ajouter".into(),
        replay: "Réinstaller ce service".into(),
    }
}

/// The add flow on the demo catalogue, the catalogue shown as if read, on a machine of `probe`.
fn flow(
    cx: &mut HeadlessAppContext,
    probe: &str,
) -> (gpui::AnyWindowHandle, gpui::Entity<AddFlow>) {
    cx.update(|cx| testing::app(Locale::Fr, cx));

    let held = Rc::new(RefCell::new(None));
    let kept = held.clone();
    let window = open(cx, 1280., 1500., move |window, cx| {
        let flow = cx.new(|cx| {
            AddFlow::new(
                SERVER,
                Some("Atelier".into()),
                Vec::new(),
                labels(),
                window,
                cx,
            )
        });

        kept.replace(Some(flow.clone()));
        flow
    });

    cx.run_until_parked();
    cx.update(|cx| {
        Catalog::get(cx).update(cx, |store, cx| {
            store.show(SERVER, catalog(), Vec::new(), Some(machine(probe)), cx);
        });
    });

    let flow = held
        .borrow()
        .clone()
        .unwrap_or_else(|| panic!("the flow was built"));

    (window, flow)
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_catalog() {
    let mut cx = headless();
    let (window, _) = flow(&mut cx, "small");

    both_themes(&mut cx, window, "catalog-fresh");

    cx.update(|cx| {
        Catalog::get(cx).update(cx, |store, cx| {
            store.use_preset("web-js", None, cx);
            store.toggle("editor.jetbrains", cx);
            store.toggle("exposure.cloudflare", cx);
        });
    });
    both_themes(&mut cx, window, "catalog-chosen");
}

fn step(module: &str, step: &str, status: &str, ms: u64, extra: &[(&str, &str)]) -> Event {
    let mut fields = Map::new();

    fields.insert("module".to_owned(), json!(module));
    fields.insert("step".to_owned(), json!(step));
    fields.insert("status".to_owned(), json!(status));
    fields.insert("ms".to_owned(), json!(ms));

    for (key, value) in extra {
        fields.insert((*key).to_owned(), json!(value));
    }

    Event {
        id: 2,
        event: "step".to_owned(),
        fields,
    }
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_config() {
    let mut cx = headless();
    let (window, flow) = flow(&mut cx, "large");

    cx.update(|cx| {
        Catalog::get(cx).update(cx, |store, cx| {
            store.toggle("db.postgres", cx);
            store.toggle("ai.hermes", cx);
            store.toggle("editor.vscode", cx);
            store.set_value("core.system", "git_email", json!("pas-une-adresse"), cx);
        });
        flow.update(cx, |flow, cx| {
            flow.step = super::flow::Step::Config;
            cx.notify();
        });
    });
    both_themes(&mut cx, window, "config-core");

    cx.update(|cx| {
        Catalog::get(cx).update(cx, |store, cx| store.attempt(cx));
    });
    both_themes(&mut cx, window, "config-attempted");
}

#[test]
#[ignore = "draws with Metal; run with --ignored"]
fn screenshots_install() {
    let mut cx = headless();
    let (window, flow) = flow(&mut cx, "large");
    let modules = strings(&["core.system", "core.hardening", "db.mysql", "runtime.node"]);

    cx.update(|cx| {
        flow.update(cx, |flow, cx| {
            flow.step = super::flow::Step::Install;
            cx.notify();
        });
        Install::get(cx).update(cx, |install, cx| {
            install.begin(&modules, false);
            install.note(&step("core.system", "create-user", "ok", 1200, &[]), cx);
            install.note(&step("core.system", "set-timezone", "ok", 300, &[]), cx);
            install.note(
                &step(
                    "core.hardening",
                    "configure-firewall",
                    "ok",
                    2100,
                    &[("message", "ufw was already active; rules kept")],
                ),
                cx,
            );
            install.note(&step("db.mysql", "install-engine", "start", 0, &[]), cx);
            cx.notify();
        });
    });
    both_themes(&mut cx, window, "install-running");

    cx.update(|cx| {
        Install::get(cx).update(cx, |install, cx| {
            install.note(
                &step(
                    "db.mysql",
                    "install-engine",
                    "fail",
                    4200,
                    &[
                        ("message", "E: Unable to locate package mysql-server"),
                        ("replay", "sudo pupitred install db.mysql"),
                    ],
                ),
                cx,
            );
            install.finish(
                SERVER,
                &modules,
                Ending {
                    answer: Ok(InstallResult {
                        failed: strings(&["db.mysql"]),
                        warned: strings(&["core.hardening"]),
                        report_path: "/var/lib/pupitre/report.json".to_owned(),
                    }),
                    vault_held: false,
                },
                cx,
            );
        });
    });
    both_themes(&mut cx, window, "install-done");
}
